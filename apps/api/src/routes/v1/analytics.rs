//! `/analytics/*` — performance by window and by post, the CSV a person opens in a spreadsheet,
//! and the signed link that shows one period's numbers to somebody with no account.
//!
//! Reads only the snapshots the worker fetched; nothing here calls `ViceVox`.
//! The export is one row per post per account, the same rows as `GET /analytics/posts`.
//! Report links reuse the review token with their own `SealPurpose`. Minting is on `/api/v1`
//! because a link shows a subset of what `analytics:read` already reads.

use axum::extract::State;
use axum::response::{IntoResponse as _, Response};
use looptake_core::WorkspaceId;
use looptake_db::analytics::{DateRange, Period, PostSort, RangeError, SortOrder, Window};

use crate::envelope::{Envelope, created, ok, paged};
use crate::error::ApiError;
use crate::extract::{Body, Id, Query, Scoped};
use crate::routes::common::PageQuery;
use crate::routes::{common, view};
use crate::state::AppState;
use crate::store::PerformanceQuery;

/// The most rows one export may contain.
///
/// The file is built in memory, so the cap bounds the allocation. It is large enough for a busy
/// 90-day window across many accounts.
const MAX_EXPORT_ROWS: i64 = 10_000;

/// The longest a shared report link may live, in days.
///
/// Same as [`crate::review::MAX_LIFETIME_DAYS`]: a link must not outlive a session.
const MAX_REPORT_DAYS: i64 = crate::review::MAX_LIFETIME_DAYS;

/// The shortest a shared report link may live, in days.
///
/// A test compares it with the TypeScript copies in `apps/web`.
const MIN_REPORT_DAYS: i64 = 1;

/// The default report link lifetime, in days.
const DEFAULT_REPORT_DAYS: i64 = 7;

/// The longest label a report may be minted with.
const MAX_LABEL: usize = 120;

#[derive(Debug, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OverviewQuery {
    pub window: Option<String>,
    pub from: Option<String>,
    pub to: Option<String>,
    pub platform: Option<String>,
    pub workspace_id: Option<WorkspaceId>,
}

#[derive(Debug, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MintReport {
    pub recipient_label: Option<String>,
    pub window: Option<String>,
    pub from: Option<String>,
    pub to: Option<String>,
    pub expires_in_days: Option<i64>,
    pub workspace_id: Option<WorkspaceId>,
}

#[derive(Debug, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PostsQuery {
    pub sort: Option<String>,
    pub order: Option<String>,
    pub from: Option<String>,
    pub to: Option<String>,
    pub platform: Option<String>,
    pub workspace_id: Option<WorkspaceId>,
    // Not flattened: `serde_urlencoded` cannot deserialise a flattened struct.
    pub page: Option<u32>,
    pub limit: Option<u32>,
}

/// `GET /analytics/overview`.
///
/// Returns the previous window too, so a change is a subtraction rather than a second request.
/// `range` is the resolved period, so callers need not re-derive dates. `coverage` says whether
/// the period starts before the workspace existed, so a zero there is not read as "posted nothing".
pub async fn overview(
    State(state): State<AppState>,
    auth: Scoped<crate::extract::AnalyticsRead>,
    Query(query): Query<OverviewQuery>,
) -> Result<Response, ApiError> {
    let now = state.clock.now();
    let period = parse_period(
        query.window.as_deref(),
        query.from.as_deref(),
        query.to.as_deref(),
        now.date_naive(),
    )?;
    let network = common::account_network(query.platform.as_deref())?;
    let workspace = common::workspace(&state, &auth, query.workspace_id).await?;

    let (from, to) = period.range(now);
    let (previous_from, previous_to) = period.previous_range(now);

    let totals = state
        .store
        .totals(auth.team, workspace.id, network, from, to)
        .await?;
    let previous = state
        .store
        .totals(auth.team, workspace.id, network, previous_from, previous_to)
        .await?;
    let by_platform = state
        .store
        .totals_by_platform(auth.team, workspace.id, from, to)
        .await?;

    Ok(ok(serde_json::json!({
        // The named window, or `null` when a range was given. Never a fourth value.
        "window": period.named().map(Window::as_str),
        // The closed interval counted. `from` is the excluded end (`published_at > $lower`), so
        // publish `first_instant(from)` instead.
        "range": {
            "from": view::stamp_micros(looptake_db::analytics::first_instant(from)),
            "to": view::stamp_micros(to),
            "days": period.days(),
        },
        "coverage": {
            "since": view::stamp(workspace.created_at),
            // The lower bound is exclusive, so a period starting on the creation day is incomplete.
            "complete": from >= workspace.created_at,
        },
        // Followers are not recorded yet, so they are zero.
        "totals": view::totals(&totals, 0),
        "previous": view::totals(&previous, 0),
        "byPlatform": by_platform.iter().map(|row| serde_json::json!({
            "platform": row.network,
            "views": row.totals.views,
            "followers": 0,
        })).collect::<Vec<_>>(),
    })))
}

/// `GET /analytics/posts` — one row per post per account, sortable.
pub async fn posts(
    State(state): State<AppState>,
    auth: Scoped<crate::extract::AnalyticsRead>,
    Query(query): Query<PostsQuery>,
) -> Result<Response, ApiError> {
    let filter = performance_filter(&query)?;
    let workspace = common::workspace(&state, &auth, query.workspace_id).await?;

    let page = state
        .store
        .performance(
            auth.team,
            workspace.id,
            filter,
            PageQuery {
                page: query.page,
                limit: query.limit,
            }
            .page(),
        )
        .await?;

    Ok(Envelope::respond(
        paged(page, |row| view::performance(&row)),
        axum::http::StatusCode::OK,
    ))
}

/// The filters `GET /analytics/posts` and `GET /analytics/export` share, read once.
///
/// One reader, so the export holds exactly the rows the JSON endpoint returns.
///
/// `from`/`to` are list filters, not a period: a backwards pair is refused, but a future `to`,
/// a long span and a single bound are allowed, because nothing here is compared.
fn performance_filter(query: &PostsQuery) -> Result<PerformanceQuery, ApiError> {
    let sort = parse_sort(query.sort.as_deref())?;
    let order = parse_order(query.order.as_deref())?;
    let network = common::account_network(query.platform.as_deref())?;

    // Dates, each read as the whole UTC day. Converted through `since` and `until`, the same
    // functions the overview period uses.
    let from_day = query
        .from
        .as_deref()
        .map(|raw| common::day(raw, "from"))
        .transpose()?;
    let to_day = query
        .to
        .as_deref()
        .map(|raw| common::day(raw, "to"))
        .transpose()?;

    // A backwards pair can match nothing, so refuse it as the overview does instead of
    // returning an empty list that looks like a real answer.
    if let (Some(from), Some(to)) = (from_day, to_day)
        && from > to
    {
        return Err(ApiError::Invalid(RANGE_BACKWARDS));
    }

    let from = from_day.map(looptake_db::analytics::since);
    let to = to_day.map(looptake_db::analytics::until);

    Ok(PerformanceQuery {
        network,
        from,
        to,
        sort,
        order,
    })
}

/// `GET /analytics/export` — the same rows as `GET /analytics/posts`, as a file.
///
/// Adds `caption` (a spreadsheet row cannot follow `postId`) and omits `signups` (an empty cell
/// reads as zero, but the JSON value is `null`).
///
/// Over the cap, it answers 400 instead of truncating: a CSV has nowhere to put a warning, so a
/// cut file looks complete. The store returns one row more than the cap to detect this.
pub async fn export(
    State(state): State<AppState>,
    auth: Scoped<crate::extract::AnalyticsRead>,
    Query(query): Query<PostsQuery>,
) -> Result<Response, ApiError> {
    let filter = performance_filter(&query)?;
    let workspace = common::workspace(&state, &auth, query.workspace_id).await?;

    let rows = state
        .store
        .export_performance(auth.team, workspace.id, filter, MAX_EXPORT_ROWS)
        .await?;

    if i64::try_from(rows.len()).unwrap_or(i64::MAX) > MAX_EXPORT_ROWS {
        return Err(ApiError::Invalid(
            "That range holds more rows than one export may contain. Narrow `from` and `to`.",
        ));
    }

    let mut writer = crate::csv::Writer::new();
    writer.row([
        "postId",
        "platform",
        "publishedAt",
        "format",
        "angle",
        "caption",
        "views",
        "likes",
        "comments",
        "shares",
        "saves",
        "clicks",
    ]);
    for row in &rows {
        writer.row([
            row.post_id.to_string(),
            row.network.clone(),
            row.published_at.map_or_default(view::stamp),
            row.format
                .map_or_default(looptake_core::Format::as_str)
                .to_owned(),
            row.angle.clone().unwrap_or_default(),
            row.caption.clone(),
            row.views.to_string(),
            row.likes.to_string(),
            row.comments.to_string(),
            row.shares.to_string(),
            row.saves.to_string(),
            row.clicks.to_string(),
        ]);
    }

    // The one `/api/v1` endpoint without the success envelope: the file is the whole response.
    Ok((
        axum::http::StatusCode::OK,
        [
            (
                axum::http::header::CONTENT_TYPE,
                "text/csv; charset=utf-8".to_owned(),
            ),
            (
                axum::http::header::CONTENT_DISPOSITION,
                // No caller text in the filename, so customer text cannot inject header content.
                format!(
                    "attachment; filename=\"looptake-analytics-{}.csv\"",
                    state.clock.now().format("%Y-%m-%d")
                ),
            ),
        ],
        writer.finish(),
    )
        .into_response())
}

/// `POST /analytics/reports` — mint a link that shows one period's numbers to somebody with no
/// account.
pub async fn mint_report(
    State(state): State<AppState>,
    auth: Scoped<crate::extract::AnalyticsRead>,
    Body(body): Body<MintReport>,
) -> Result<Response, ApiError> {
    let label = common::required_text(
        body.recipient_label.as_deref(),
        MAX_LABEL,
        "`recipientLabel` is required: a link nobody can attribute is a set of numbers that left \
         the product with no record of who received them.",
        "`recipientLabel` is too long.",
    )?;
    let now = state.clock.now();
    // The same reader `GET /analytics/overview` uses, so both accept the same periods.
    let period = parse_period(
        body.window.as_deref(),
        body.from.as_deref(),
        body.to.as_deref(),
        now.date_naive(),
    )?;
    let days = body.expires_in_days.unwrap_or(DEFAULT_REPORT_DAYS);
    if !(MIN_REPORT_DAYS..=MAX_REPORT_DAYS).contains(&days) {
        return Err(ApiError::Invalid(
            "`expiresInDays` must be between 1 and 30.",
        ));
    }

    let workspace = common::workspace(&state, &auth, body.workspace_id).await?;
    // Resolved once and stored, so the shared period stays frozen.
    let (period_from, period_to) = period.range(now);
    let expires_at = now + chrono::Duration::days(days);

    // Sealed with its own purpose; never stored in the clear.
    let secret = crate::review::mint_secret(state.entropy.as_ref());
    let sealed = state
        .sealer
        .seal(
            &secret,
            looptake_providers::SealPurpose::ReportToken,
            state.entropy.as_ref(),
        )
        .map_err(|error| {
            tracing::error!(%error, "could not seal a shared report secret");
            ApiError::Internal
        })?;

    let id = looptake_core::uuid_v4(state.entropy.as_ref());
    let report = state
        .store
        .create_analytics_report(
            auth.team,
            looptake_db::reports::NewAnalyticsReport {
                id,
                workspace_id: workspace.id,
                created_by: auth.user,
                recipient_label: label,
                secret: sealed,
                period_from,
                period_to,
                window_label: period.label(),
                expires_at,
            },
        )
        .await?;

    let token = crate::review::mint(report.id, expires_at.timestamp(), &secret);

    Ok(created(serde_json::json!({
        "id": report.id,
        "recipientLabel": report.recipient_label,
        "window": report.window_label,
        // Closed form, as in the overview `range`: stored `period_from` is the excluded end.
        "periodStart": view::stamp_micros(looptake_db::analytics::first_instant(report.period_from)),
        "periodEnd": view::stamp_micros(report.period_to),
        "expiresAt": view::stamp(report.expires_at),
        // Shown once: the secret cannot be read back in the clear.
        "url": format!("{}/report/{token}", state.config.public_url.trim_end_matches('/')),
    })))
}

/// `DELETE /analytics/reports/{id}` — kill a link.
///
/// Clears the signing secret, so copies of the URL already sent stop verifying.
pub async fn revoke_report(
    State(state): State<AppState>,
    auth: Scoped<crate::extract::AnalyticsRead>,
    Id(id): Id<uuid::Uuid>,
) -> Result<Response, ApiError> {
    let report = state
        .store
        .revoke_analytics_report(auth.team, id, state.clock.now())
        .await?;
    Ok(ok(serde_json::json!({
        "id": report.id,
        "revokedAt": report.revoked_at.map(view::stamp),
    })))
}

/// What a caller sent when they sent both ways of naming a period.
///
/// Refused rather than resolved by precedence, so no sent value is silently ignored.
const BOTH_SHAPES: &str = "`window` and `from`/`to` are two ways of naming the same period. Send \
                           one or the other, not both.";

/// What half a range earns.
///
/// A period needs a length to pick its comparison window, so one bound alone is refused.
/// (`GET /analytics/posts` accepts one, because there the dates are list filters.)
const HALF_A_RANGE: &str = "A range needs both ends: send `from` and `to` together, or neither.";

/// What a backwards range earns.
const RANGE_BACKWARDS: &str = "`from` must be on or before `to`.";

/// What a range whose end has not happened earns.
///
/// Refused rather than clipped: a partial period compared with a full one looks like a collapse.
const RANGE_NOT_YET: &str = "`to` may not be after today: a period that has not finished cannot be \
                             compared with the period before it.";

/// What a span over [`looptake_db::analytics::MAX_RANGE_DAYS`] earns.
///
/// [`ApiError::Invalid`] takes a `&'static str`, so the cap is copied into the text;
/// [`tests::the_refusal_names_the_number_it_is_enforcing`] keeps the two in step.
const RANGE_TOO_LONG: &str = "`from` and `to` may not span more than 366 days. Ask for a shorter \
                              period, or ask twice.";

/// Which period a request is about, from the two shapes that can name one.
///
/// Shared by the overview and report minting, so both accept the same periods. `today` is passed
/// in so the boundary is reproducible.
fn parse_period(
    window: Option<&str>,
    from: Option<&str>,
    to: Option<&str>,
    today: chrono::NaiveDate,
) -> Result<Period, ApiError> {
    let named = window.is_some();
    let ends = (from.is_some(), to.is_some());

    if named && (ends.0 || ends.1) {
        return Err(ApiError::Invalid(BOTH_SHAPES));
    }
    if ends.0 != ends.1 {
        return Err(ApiError::Invalid(HALF_A_RANGE));
    }

    if let (Some(from), Some(to)) = (from, to) {
        // The same date reader `GET /analytics/posts` uses.
        let from = common::day(from, "from")?;
        let to = common::day(to, "to")?;
        return DateRange::new(from, to, today)
            .map(Period::Custom)
            .map_err(|error| {
                ApiError::Invalid(match error {
                    RangeError::Backwards => RANGE_BACKWARDS,
                    RangeError::NotYet => RANGE_NOT_YET,
                    RangeError::TooLong => RANGE_TOO_LONG,
                })
            });
    }

    parse_window(window).map(Period::Named)
}

fn parse_window(value: Option<&str>) -> Result<Window, ApiError> {
    match value {
        None | Some("28d") => Ok(Window::Days28),
        Some("7d") => Ok(Window::Days7),
        Some("90d") => Ok(Window::Days90),
        Some(_) => Err(ApiError::Invalid("`window` must be 7d, 28d or 90d.")),
    }
}

fn parse_sort(value: Option<&str>) -> Result<PostSort, ApiError> {
    match value {
        None | Some("views") => Ok(PostSort::Views),
        Some("likes") => Ok(PostSort::Likes),
        Some("comments") => Ok(PostSort::Comments),
        Some("shares") => Ok(PostSort::Shares),
        Some("saves") => Ok(PostSort::Saves),
        Some("clicks") => Ok(PostSort::Clicks),
        Some("publishedAt") => Ok(PostSort::PublishedAt),
        Some(_) => Err(ApiError::Invalid(
            "`sort` must be views, likes, comments, shares, saves, clicks or publishedAt.",
        )),
    }
}

fn parse_order(value: Option<&str>) -> Result<SortOrder, ApiError> {
    match value {
        None | Some("desc") => Ok(SortOrder::Descending),
        Some("asc") => Ok(SortOrder::Ascending),
        Some(_) => Err(ApiError::Invalid("`order` must be asc or desc.")),
    }
}

#[cfg(test)]
mod tests {
    use looptake_db::analytics::Window;

    use crate::routes::view;
    use crate::testing::Harness;

    /// The header row every export starts with, after the byte-order mark.
    const HEADER: &str = "\"postId\",\"platform\",\"publishedAt\",\"format\",\"angle\",\"caption\",\
                          \"views\",\"likes\",\"comments\",\"shares\",\"saves\",\"clicks\"";

    /// The report link lifetime bounds match `apps/web/src/lib/reports.ts` and the published
    /// `expiresInDays` in `apps/web/src/data/api-spec.ts`. `MAX_LABEL` is not checked: the
    /// registry publishes no length for it.
    #[test]
    fn the_screen_and_the_registry_agree_with_the_handler_about_a_report_link() {
        let web = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../..")
            .join("apps/web/src");

        let island = std::fs::read_to_string(web.join("lib/reports.ts"))
            .expect("apps/web/src/lib/reports.ts must be readable");
        for (name, ours) in [
            ("MIN_REPORT_DAYS", super::MIN_REPORT_DAYS),
            ("MAX_REPORT_DAYS", super::MAX_REPORT_DAYS),
            ("DEFAULT_REPORT_DAYS", super::DEFAULT_REPORT_DAYS),
        ] {
            assert_eq!(
                exported_number(&island, name),
                ours,
                "apps/web/src/lib/reports.ts publishes a different {name} from the handler"
            );
        }

        let registry = std::fs::read_to_string(web.join("data/api-spec.ts"))
            .expect("apps/web/src/data/api-spec.ts must be readable");
        let row = registry
            .lines()
            .find(|line| line.contains("name: 'expiresInDays'"))
            .expect(
                "no `expiresInDays` parameter in api-spec.ts, so this test is asserting nothing \
                 about the published bounds",
            );
        for (key, ours) in [
            ("min", super::MIN_REPORT_DAYS),
            ("max", super::MAX_REPORT_DAYS),
            ("default", super::DEFAULT_REPORT_DAYS),
        ] {
            assert_eq!(
                field_number(row, key),
                ours,
                "api-spec.ts publishes a different `{key}` for expiresInDays from the one \
                 mint_report enforces, so the reference and the 400 disagree"
            );
        }
    }

    /// `export const NAME = 12;` read out of a TypeScript module.
    fn exported_number(source: &str, name: &str) -> i64 {
        let needle = format!("export const {name} = ");
        let at = source
            .find(&needle)
            .unwrap_or_else(|| panic!("{name} is not exported"));
        let rest = &source[at + needle.len()..];
        let end = rest
            .find(';')
            .unwrap_or_else(|| panic!("{name} has no terminated value"));
        rest[..end]
            .trim()
            .parse()
            .unwrap_or_else(|_| panic!("{name} is not a plain number"))
    }

    /// `key: 12,` read out of one line of a TypeScript object literal.
    fn field_number(line: &str, key: &str) -> i64 {
        let needle = format!("{key}: ");
        let at = line
            .find(&needle)
            .unwrap_or_else(|| panic!("no `{key}` on that row"));
        let rest = &line[at + needle.len()..];
        let end = rest
            .find([',', ' ', '}'])
            .unwrap_or_else(|| panic!("`{key}` has no terminated value"));
        rest[..end]
            .trim()
            .parse()
            .unwrap_or_else(|_| panic!("`{key}` is not a plain number"))
    }

    #[test]
    fn a_report_link_cannot_outlive_a_review_link_or_a_session() {
        // A link handed outside the team cannot outlive a session inside it.
        const { assert!(super::MAX_REPORT_DAYS == crate::review::MAX_LIFETIME_DAYS) };
        const { assert!(super::MAX_REPORT_DAYS <= crate::state::SESSION_DAYS) };
        const { assert!(super::DEFAULT_REPORT_DAYS < super::MAX_REPORT_DAYS) };
    }

    #[tokio::test]
    async fn the_export_is_a_csv_file_with_the_rows_the_json_endpoint_would_have_returned() {
        let harness = Harness::new().await;
        let response = harness.get("/api/v1/analytics/export").await;
        assert_eq!(response.status, 200, "{}", response.text());

        // A file, not the success envelope.
        assert_eq!(
            response.header("content-type").as_deref(),
            Some("text/csv; charset=utf-8")
        );
        let disposition = response.header("content-disposition").expect("a filename");
        assert!(
            disposition.starts_with("attachment; filename=\"looptake-analytics-"),
            "{disposition}"
        );
        assert!(disposition.ends_with(".csv\""), "{disposition}");

        let body = response.text();
        assert!(body.starts_with(crate::csv::BOM), "no byte-order mark");
        let lines: Vec<&str> = body
            .trim_start_matches(crate::csv::BOM)
            .split("\r\n")
            .filter(|line| !line.is_empty())
            .collect();
        assert_eq!(lines[0], HEADER, "{body}");

        // The seeded target `GET /analytics/posts` returns, plus the caption.
        assert_eq!(lines.len(), 2, "{body}");
        assert!(lines[1].contains("\"tiktok\""), "{}", lines[1]);
        assert!(lines[1].contains("\"4820\""), "{}", lines[1]);
        assert!(
            lines[1].contains("\"The maths nobody runs before they run out.\""),
            "{}",
            lines[1]
        );
        // No `signups`: an empty cell would read as zero.
        assert!(!body.contains("signups"), "{body}");
    }

    #[tokio::test]
    async fn a_hostile_caption_reaches_the_file_quoted_and_inert() {
        // `crate::csv` tests the escaping; this tests the wiring end to end.
        let harness = Harness::new().await;
        let hostile = "=HYPERLINK(\"https://evil.example\",\"free\"),\nline two";
        let post = looptake_core::PostId::generate(harness.state.entropy.as_ref());
        let now = harness.state.clock.now();
        harness.store.put_post(
            looptake_db::posts::Post {
                id: post,
                workspace_id: harness.workspace,
                content_id: None,
                status: looptake_core::PostStatus::Posted,
                render_status: looptake_core::RenderStatus::Ready,
                schedule_kind: looptake_db::ScheduleKind::Scheduled,
                scheduled_time: Some(now - chrono::Duration::days(1)),
                timezone: "Europe/Lisbon".to_owned(),
                caption: hostile.to_owned(),
                hashtags: Vec::new(),
                owner_type: looptake_db::OwnerType::Brand,
                influencer_id: None,
                automation_id: None,
                idempotency_key: None,
                approval_status: None,
                declarations: looptake_core::Declarations::default(),
                approval_batch_id: None,
                approval_decided_by: None,
                approval_decided_at: None,
                approval_note: None,
                sandbox: false,
                published_at: Some(now - chrono::Duration::days(1)),
                last_error: None,
                created_at: now - chrono::Duration::days(2),
                updated_at: now,
            },
            vec![looptake_db::posts::PostTarget {
                id: looptake_core::uuid_v4(harness.state.entropy.as_ref()),
                post_id: post,
                account_id: harness.tiktok_account,
                status: looptake_core::PostStatus::Posted,
                platform_post_id: None,
                post_url: None,
                last_error: None,
                copy: looptake_core::CopyOverride::default(),
                views: 1,
                likes: 0,
                comments: 0,
                shares: 0,
                saves: 0,
                analytics_fetched_at: Some(now),
                published_at: Some(now - chrono::Duration::days(1)),
            }],
        );

        let body = harness.get("/api/v1/analytics/export").await.text();
        // Quoted, with the inner quotes doubled, and prefixed so no spreadsheet evaluates it.
        assert!(
            body.contains("\"'=HYPERLINK(\"\"https://evil.example\"\",\"\"free\"\"),\nline two\""),
            "{body}"
        );
        // And the caption's own newline did not become a record boundary: two data rows, not three.
        let records = body
            .trim_start_matches(crate::csv::BOM)
            .split("\r\n")
            .filter(|line| !line.is_empty())
            .count();
        assert_eq!(records, 3, "{body}");
    }

    #[tokio::test]
    async fn the_export_takes_the_same_filters_and_refuses_the_same_values() {
        // Both endpoints read parameters through one function, so they refuse the same values.
        let harness = Harness::new().await;
        for query in [
            "sort=vibes",
            "order=sideways",
            "platform=myspace",
            "from=last-tuesday",
        ] {
            let refused = harness
                .get(&format!("/api/v1/analytics/export?{query}"))
                .await;
            assert_eq!(refused.status, 400, "{query} was accepted");
            assert_eq!(
                harness
                    .get(&format!("/api/v1/analytics/posts?{query}"))
                    .await
                    .status,
                400,
                "{query}: the two endpoints disagree"
            );
        }

        // A filter that matches nothing gives the header only, not a 404.
        let empty = harness
            .get("/api/v1/analytics/export?from=2099-01-01")
            .await;
        assert_eq!(empty.status, 200, "{}", empty.text());
        let text = empty.text();
        let lines: Vec<&str> = text
            .trim_start_matches(crate::csv::BOM)
            .split("\r\n")
            .filter(|line| !line.is_empty())
            .collect();
        assert_eq!(lines, vec![HEADER]);
    }

    /// Add one published post carrying `targets` target rows to a workspace.
    ///
    /// One post with many targets keeps the double's per-target lookup fast at 10,000 rows.
    fn add_rows(harness: &Harness, workspace: looptake_core::WorkspaceId, targets: usize) {
        let now = harness.state.clock.now();
        let post = looptake_core::PostId::generate(harness.state.entropy.as_ref());
        harness.store.put_post(
            looptake_db::posts::Post {
                id: post,
                workspace_id: workspace,
                content_id: None,
                status: looptake_core::PostStatus::Posted,
                render_status: looptake_core::RenderStatus::Ready,
                schedule_kind: looptake_db::ScheduleKind::Scheduled,
                scheduled_time: Some(now - chrono::Duration::days(1)),
                timezone: "Europe/Lisbon".to_owned(),
                caption: "Bulk".to_owned(),
                hashtags: Vec::new(),
                owner_type: looptake_db::OwnerType::Brand,
                influencer_id: None,
                automation_id: None,
                idempotency_key: None,
                approval_status: None,
                declarations: looptake_core::Declarations::default(),
                approval_batch_id: None,
                approval_decided_by: None,
                approval_decided_at: None,
                approval_note: None,
                sandbox: false,
                published_at: Some(now - chrono::Duration::days(1)),
                last_error: None,
                created_at: now - chrono::Duration::days(2),
                updated_at: now,
            },
            (0..targets)
                .map(|_| looptake_db::posts::PostTarget {
                    id: looptake_core::uuid_v4(harness.state.entropy.as_ref()),
                    post_id: post,
                    account_id: harness.tiktok_account,
                    status: looptake_core::PostStatus::Posted,
                    platform_post_id: None,
                    post_url: None,
                    last_error: None,
                    copy: looptake_core::CopyOverride::default(),
                    views: 1,
                    likes: 0,
                    comments: 0,
                    shares: 0,
                    saves: 0,
                    analytics_fetched_at: Some(now),
                    published_at: Some(now - chrono::Duration::days(1)),
                })
                .collect(),
        );
    }

    #[tokio::test]
    async fn an_export_that_would_overflow_is_refused_rather_than_truncated() {
        // The cap boundary, from both sides.
        let harness = Harness::new().await;
        let cap = usize::try_from(super::MAX_EXPORT_ROWS).expect("a sane cap");

        // Count the seeded rows instead of assuming them, so fixture growth cannot break this.
        let seeded = harness.get("/api/v1/analytics/export").await;
        assert_eq!(seeded.status, 200, "{}", seeded.text());
        let already = seeded
            .text()
            .trim_start_matches(crate::csv::BOM)
            .split("\r\n")
            .filter(|line| !line.is_empty())
            .count()
            - 1;

        add_rows(&harness, harness.workspace, cap - already);
        let ok = harness.get("/api/v1/analytics/export").await;
        assert_eq!(ok.status, 200, "exactly the cap must still be a file");
        let text = ok.text();
        let records = text
            .trim_start_matches(crate::csv::BOM)
            .split("\r\n")
            .filter(|line| !line.is_empty())
            .count();
        assert_eq!(records, cap + 1, "the header plus every row");

        // One more row, and the same request is a refusal that names the way out.
        add_rows(&harness, harness.workspace, 1);
        let refused = harness.get("/api/v1/analytics/export").await;
        assert_eq!(refused.status, 400, "{}", refused.text());
        assert_eq!(refused.error_type().as_deref(), Some("invalid_input"));
        assert!(
            refused.message().contains("Narrow"),
            "{}",
            refused.message()
        );

        // The paged JSON endpoint is unaffected.
        let paged = harness.get("/api/v1/analytics/posts?limit=5").await;
        assert_eq!(paged.status, 200, "{}", paged.body());
    }

    #[tokio::test]
    async fn a_report_must_name_who_it_is_for_and_may_not_outlive_the_ceiling() {
        let harness = Harness::new().await;
        for body in [
            serde_json::json!({}),
            serde_json::json!({ "recipientLabel": "  " }),
            serde_json::json!({ "recipientLabel": "Dana", "window": "1y" }),
            serde_json::json!({ "recipientLabel": "Dana", "expiresInDays": 0 }),
            serde_json::json!({ "recipientLabel": "Dana", "expiresInDays": 400 }),
        ] {
            let response = harness
                .post("/api/v1/analytics/reports", body.clone())
                .await;
            assert_eq!(response.status, 400, "{body} was accepted");
        }
    }

    #[tokio::test]
    async fn minting_shows_the_url_once_and_names_the_period_it_froze() {
        let harness = Harness::new().await;
        let minted = harness
            .post(
                "/api/v1/analytics/reports",
                serde_json::json!({ "recipientLabel": "Dana at Acme", "window": "90d" }),
            )
            .await;
        assert_eq!(minted.status, 201, "{}", minted.body());

        let data = minted.data();
        assert_eq!(data["window"], serde_json::json!("90d"));
        assert!(data["periodStart"].is_string() && data["periodEnd"].is_string());
        assert!(data["expiresAt"].is_string());
        let url = data["url"].as_str().expect("a url");
        assert!(url.contains("/report/"), "{url}");

        // The URL is shown once; it is not stored for a later read.
        let token = url.rsplit('/').next().expect("a token");
        assert_eq!(token.split('.').count(), 3, "{token}");
        assert!(
            token.starts_with(data["id"].as_str().expect("an id")),
            "{token}"
        );
    }

    #[tokio::test]
    async fn a_key_without_analytics_read_can_neither_export_nor_share() {
        // A key that cannot read the numbers cannot share them.
        let harness = Harness::new().await;
        let key = harness.mint_key(&[looptake_core::Scope::PostsRead]);
        assert_eq!(
            harness
                .get_as(&key, "/api/v1/analytics/export")
                .await
                .status,
            403
        );
        assert_eq!(
            harness
                .post_as(
                    &key,
                    "/api/v1/analytics/reports",
                    serde_json::json!({ "recipientLabel": "Dana" }),
                )
                .await
                .status,
            403
        );
    }

    #[tokio::test]
    async fn the_overview_returns_the_window_and_the_one_before_it() {
        let harness = Harness::new().await;
        let response = harness.get("/api/v1/analytics/overview?window=28d").await;
        assert_eq!(response.status, 200);

        let data = response.data();
        assert_eq!(data["window"], serde_json::json!("28d"));
        assert_eq!(data["totals"]["views"], serde_json::json!(4820));
        // The previous window is a subtraction away rather than a second request.
        assert!(data["previous"]["views"].is_number());
        // One row per network an account published to: the seeded post went to TikTok.
        assert_eq!(
            data["byPlatform"],
            serde_json::json!([{ "platform": "tiktok", "views": 4820, "followers": 0 }])
        );
    }

    #[tokio::test]
    async fn the_platform_filter_is_the_accounts_network() {
        let harness = Harness::new().await;
        let views = |query: &'static str| {
            let harness = &harness;
            async move {
                harness
                    .get(&format!("/api/v1/analytics/overview?window=28d&{query}"))
                    .await
                    .data()["totals"]["views"]
                    .clone()
            }
        };
        assert_eq!(views("platform=tiktok").await, serde_json::json!(4820));
        assert_eq!(views("platform=youtube").await, serde_json::json!(0));
        let rows = harness
            .get("/api/v1/analytics/posts?platform=youtube")
            .await
            .data();
        assert_eq!(rows.as_array().expect("an array").len(), 0, "{rows}");

        let refused = harness
            .get("/api/v1/analytics/posts?platform=vicevox")
            .await;
        assert_eq!(refused.status, 400);
        assert!(
            refused.message().contains("tiktok"),
            "{}",
            refused.message()
        );
    }

    #[tokio::test]
    async fn an_unknown_window_or_sort_is_refused() {
        let harness = Harness::new().await;
        assert_eq!(
            harness
                .get("/api/v1/analytics/overview?window=1y")
                .await
                .status,
            400
        );
        assert_eq!(
            harness
                .get("/api/v1/analytics/posts?sort=vibes")
                .await
                .status,
            400
        );
        assert_eq!(
            harness
                .get("/api/v1/analytics/posts?order=sideways")
                .await
                .status,
            400
        );
    }

    /// Add one published post to a workspace at a chosen instant, with a chosen caption.
    ///
    /// The boundary tests below need exact instants.
    fn add_row_at(harness: &Harness, at: chrono::DateTime<chrono::Utc>, caption: &str) {
        let now = harness.state.clock.now();
        let post = looptake_core::PostId::generate(harness.state.entropy.as_ref());
        harness.store.put_post(
            looptake_db::posts::Post {
                id: post,
                workspace_id: harness.workspace,
                content_id: None,
                status: looptake_core::PostStatus::Posted,
                render_status: looptake_core::RenderStatus::Ready,
                schedule_kind: looptake_db::ScheduleKind::Scheduled,
                scheduled_time: Some(at),
                timezone: "Europe/Lisbon".to_owned(),
                caption: caption.to_owned(),
                hashtags: Vec::new(),
                owner_type: looptake_db::OwnerType::Brand,
                influencer_id: None,
                automation_id: None,
                idempotency_key: None,
                approval_status: None,
                declarations: looptake_core::Declarations::default(),
                approval_batch_id: None,
                approval_decided_by: None,
                approval_decided_at: None,
                approval_note: None,
                sandbox: false,
                published_at: Some(at),
                last_error: None,
                created_at: at - chrono::Duration::days(1),
                updated_at: now,
            },
            vec![looptake_db::posts::PostTarget {
                id: looptake_core::uuid_v4(harness.state.entropy.as_ref()),
                post_id: post,
                account_id: harness.tiktok_account,
                status: looptake_core::PostStatus::Posted,
                platform_post_id: None,
                post_url: None,
                last_error: None,
                copy: looptake_core::CopyOverride::default(),
                views: 7,
                likes: 0,
                comments: 0,
                shares: 0,
                saves: 0,
                analytics_fetched_at: Some(now),
                published_at: Some(at),
            }],
        );
    }

    /// An instant, for the boundary tests.
    fn at(rfc3339: &str) -> chrono::DateTime<chrono::Utc> {
        chrono::DateTime::parse_from_rfc3339(rfc3339)
            .expect("a valid instant")
            .with_timezone(&chrono::Utc)
    }

    #[tokio::test]
    async fn an_arbitrary_range_is_a_period_this_api_answers() {
        let harness = Harness::new().await;
        let response = harness
            .get("/api/v1/analytics/overview?from=2026-05-12&to=2026-08-11")
            .await;
        assert_eq!(response.status, 200, "{}", response.text());

        let data = response.data();
        // `null`, not a fourth value such as `"custom"`.
        assert_eq!(data["window"], serde_json::json!(null));
        assert_eq!(data["range"]["days"], serde_json::json!(92));
        assert!(data["range"]["from"].is_string() && data["range"]["to"].is_string());
        // The numbers are still numbers, and the comparison period is still answered.
        assert!(data["totals"]["views"].is_number());
        assert!(data["previous"]["views"].is_number());
        assert!(data["byPlatform"].is_array());
    }

    #[tokio::test]
    async fn a_named_window_still_answers_exactly_what_it_did() {
        // `window` or nothing still answers as before, plus `range` and `coverage`.
        let harness = Harness::new().await;
        for query in ["", "?window=28d"] {
            let response = harness
                .get(&format!("/api/v1/analytics/overview{query}"))
                .await;
            assert_eq!(response.status, 200, "{}", response.text());
            let data = response.data();
            assert_eq!(data["window"], serde_json::json!("28d"), "{query}");
            assert_eq!(data["totals"]["views"], serde_json::json!(4820), "{query}");
            assert_eq!(data["range"]["days"], serde_json::json!(28), "{query}");
        }
        assert_eq!(
            harness
                .get("/api/v1/analytics/overview?window=7d")
                .await
                .data()["range"]["days"],
            serde_json::json!(7)
        );
    }

    #[tokio::test]
    async fn the_resolved_period_comes_back_so_nothing_has_to_re_derive_it() {
        // `range` is the interval the statements ran against. Known limit: for a named window the
        // screen's per-post table uses whole days, so it can differ from the totals by up to a
        // day at each end. For a custom range both use the same dates.
        let harness = Harness::new().await;
        let now = harness.state.clock.now();
        let data = harness
            .get("/api/v1/analytics/overview?window=90d")
            .await
            .data();

        let (from, to) = Window::Days90.range(now);
        assert_eq!(
            data["range"]["from"],
            serde_json::json!(view::stamp_micros(looptake_db::analytics::first_instant(
                from
            )))
        );
        assert_eq!(
            data["range"]["to"],
            serde_json::json!(view::stamp_micros(to))
        );
    }

    #[tokio::test]
    async fn the_published_interval_holds_every_instant_the_totals_counted() {
        // The first and last counted microseconds must fall inside the published `range`.
        let harness = Harness::new().await;
        let data = harness
            .get("/api/v1/analytics/overview?from=2026-06-01&to=2026-08-12")
            .await
            .data();

        let published_from = data["range"]["from"].as_str().expect("a from").to_owned();
        let published_to = data["range"]["to"].as_str().expect("a to").to_owned();

        // Parsed, not compared as text: `...59.999999Z` sorts before `...59Z` as a string.
        let instant = |text: &str, which: &str| {
            chrono::DateTime::parse_from_rfc3339(text)
                .unwrap_or_else(|e| {
                    panic!("`range.{which}` is not a readable instant: {text} ({e})")
                })
                .with_timezone(&chrono::Utc)
        };
        let published_from_at = instant(&published_from, "from");
        let published_to_at = instant(&published_to, "to");

        // The interval the statements really ran against, from the same type the handler used.
        let range = looptake_db::analytics::DateRange::new(
            "2026-06-01".parse().expect("a date"),
            "2026-08-12".parse().expect("a date"),
            harness.state.clock.now().date_naive(),
        )
        .expect("a legal range");
        let period = looptake_db::analytics::Period::Custom(range);
        let (lower_excluded, upper) = period.range(harness.state.clock.now());

        for (label, at) in [
            (
                "the first instant in the period",
                looptake_db::analytics::first_instant(lower_excluded),
            ),
            ("the last instant in the period", upper),
        ] {
            assert!(
                at >= published_from_at && at <= published_to_at,
                "{label} ({}) is counted by `totals` and is outside the interval the same \
                 response publishes: {published_from}..{published_to}",
                view::stamp_micros(at),
            );
        }

        // The start is the day the customer typed.
        assert!(
            published_from.starts_with("2026-06-01T00:00:00"),
            "a range beginning 2026-06-01 was published as {published_from}",
        );
    }

    #[tokio::test]
    async fn both_ends_are_validated_and_every_refusal_names_which_end_is_wrong() {
        // Each refusal has its own sentence, so the caller knows which parameter to change.
        let harness = Harness::new().await;
        for (query, needle) in [
            // Both shapes at once.
            ("window=7d&from=2026-01-01&to=2026-03-31", "not both"),
            // Half a range, from each side.
            ("from=2026-01-01", "both ends"),
            ("to=2026-03-31", "both ends"),
            // Unparseable, from each side, through the reader `/analytics/posts` already uses.
            ("from=last-tuesday&to=2026-03-31", "`from` must be an ISO"),
            ("from=2026-01-01&to=whenever", "`to` must be an ISO"),
            // Backwards.
            ("from=2026-03-31&to=2026-01-01", "on or before"),
            // An end that has not happened. The harness clock is fixed at 2026-08-12.
            ("from=2026-08-01&to=2026-08-13", "may not be after today"),
            // A span over the cap: 2024 is 366 days, so one more day is 367.
            ("from=2024-01-01&to=2025-01-01", "366 days"),
        ] {
            let refused = harness
                .get(&format!("/api/v1/analytics/overview?{query}"))
                .await;
            assert_eq!(refused.status, 400, "{query} was accepted");
            assert_eq!(
                refused.error_type().as_deref(),
                Some("invalid_input"),
                "{query}"
            );
            assert!(
                refused.message().contains(needle),
                "{query}: {} does not name what is wrong",
                refused.message()
            );
        }

        // The boundary values on the other side are accepted.
        for query in [
            // `to` is today.
            "from=2026-08-01&to=2026-08-12",
            // One day, both ends the same.
            "from=2026-08-01&to=2026-08-01",
            // Exactly the cap: a whole leap year.
            "from=2024-01-01&to=2024-12-31",
            // A window on its own.
            "window=90d",
        ] {
            let accepted = harness
                .get(&format!("/api/v1/analytics/overview?{query}"))
                .await;
            assert_eq!(accepted.status, 200, "{query}: {}", accepted.text());
        }
    }

    #[test]
    fn the_refusal_names_the_number_it_is_enforcing() {
        // The cap is copied into the `&'static str` message; keep the two in step.
        assert!(
            super::RANGE_TOO_LONG.contains(&looptake_db::analytics::MAX_RANGE_DAYS.to_string()),
            "{}",
            super::RANGE_TOO_LONG
        );
    }

    #[test]
    fn the_screen_and_the_handler_agree_about_the_longest_range() {
        // `MAX_RANGE_DAYS` must match the handler. `MAX_TREND_DAYS` (the chart's per-day loop
        // guard) must stay strictly above it, or a legal range draws a silently truncated chart.
        let island = std::fs::read_to_string(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../..")
                .join("apps/web/src/lib/analyticsRange.ts"),
        )
        .expect("apps/web/src/lib/analyticsRange.ts must be readable");

        let cap = exported_number(&island, "MAX_RANGE_DAYS");
        let guard = exported_number(&island, "MAX_TREND_DAYS");
        assert_eq!(
            cap,
            looptake_db::analytics::MAX_RANGE_DAYS,
            "the browser and the handler publish different longest ranges"
        );
        assert!(
            guard > cap,
            "the trend's day guard is {guard} and a legal range is {cap} days, so a range this \
             API accepts would be drawn truncated with nothing saying so"
        );
    }

    #[tokio::test]
    async fn a_range_the_overview_answers_is_a_range_a_report_can_be_minted_for() {
        // The overview and the report mint must accept and refuse the same periods.
        let harness = Harness::new().await;
        for (query, body) in [
            (
                "from=2026-05-12&to=2026-08-11",
                serde_json::json!({ "recipientLabel": "Dana", "from": "2026-05-12", "to": "2026-08-11" }),
            ),
            (
                "window=7d",
                serde_json::json!({ "recipientLabel": "Dana", "window": "7d" }),
            ),
        ] {
            assert_eq!(
                harness
                    .get(&format!("/api/v1/analytics/overview?{query}"))
                    .await
                    .status,
                200,
                "{query}"
            );
            let minted = harness
                .post("/api/v1/analytics/reports", body.clone())
                .await;
            assert_eq!(minted.status, 201, "{body}: {}", minted.body());
        }

        for (query, body) in [
            (
                "window=7d&from=2026-01-01&to=2026-03-31",
                serde_json::json!({ "recipientLabel": "Dana", "window": "7d", "from": "2026-01-01", "to": "2026-03-31" }),
            ),
            (
                "from=2026-03-31&to=2026-01-01",
                serde_json::json!({ "recipientLabel": "Dana", "from": "2026-03-31", "to": "2026-01-01" }),
            ),
            (
                "from=2024-01-01&to=2025-01-01",
                serde_json::json!({ "recipientLabel": "Dana", "from": "2024-01-01", "to": "2025-01-01" }),
            ),
            (
                "from=2026-01-01",
                serde_json::json!({ "recipientLabel": "Dana", "from": "2026-01-01" }),
            ),
        ] {
            let read = harness
                .get(&format!("/api/v1/analytics/overview?{query}"))
                .await;
            assert_eq!(read.status, 400, "{query} was accepted by the overview");
            let minted = harness
                .post("/api/v1/analytics/reports", body.clone())
                .await;
            assert_eq!(minted.status, 400, "{body} was accepted by the mint");
            // The same sentence, not only the same status.
            assert_eq!(read.message(), minted.message(), "{query}");
        }
    }

    #[tokio::test]
    async fn all_four_endpoints_refuse_a_backwards_range_with_one_sentence() {
        // A backwards range is a 400, not an empty list or an empty CSV that looks complete.
        let harness = Harness::new().await;
        let backwards = "from=2026-08-12&to=2026-08-01";

        for path in [
            "/api/v1/analytics/overview",
            "/api/v1/analytics/posts",
            "/api/v1/analytics/export",
        ] {
            let response = harness.get(&format!("{path}?{backwards}")).await;
            assert_eq!(response.status, 400, "{path} served {}", response.body());
            assert_eq!(
                response.message(),
                super::RANGE_BACKWARDS,
                "{path} refuses in its own words",
            );
        }

        let minted = harness
            .post(
                "/api/v1/analytics/reports",
                serde_json::json!({
                    "recipientLabel": "Dana at Acme",
                    "from": "2026-08-12",
                    "to": "2026-08-01",
                }),
            )
            .await;
        assert_eq!(minted.status, 400, "{}", minted.body());
        assert_eq!(minted.message(), super::RANGE_BACKWARDS);
    }

    #[tokio::test]
    async fn an_unfinished_end_is_a_filter_on_a_list_and_a_refusal_on_a_period() {
        // `to` after today is refused where the period is compared, and accepted where the dates
        // are list filters (an open upper bound).
        let harness = Harness::new().await;
        let future = "from=2026-08-01&to=2099-01-01";

        let overview = harness
            .get(&format!("/api/v1/analytics/overview?{future}"))
            .await;
        assert_eq!(overview.status, 400, "{}", overview.body());
        assert_eq!(overview.message(), super::RANGE_NOT_YET);

        for path in ["/api/v1/analytics/posts", "/api/v1/analytics/export"] {
            let response = harness.get(&format!("{path}?{future}")).await;
            assert_eq!(
                response.status,
                200,
                "{path} refused an open upper bound: {}",
                response.body(),
            );
        }
    }

    #[tokio::test]
    async fn a_minted_range_freezes_both_its_ends_onto_the_row() {
        // A link's period is resolved once and stored; the label carries both ends.
        let harness = Harness::new().await;
        let minted = harness
            .post(
                "/api/v1/analytics/reports",
                serde_json::json!({
                    "recipientLabel": "Dana at Acme",
                    "from": "2026-04-01",
                    "to": "2026-06-30",
                }),
            )
            .await;
        assert_eq!(minted.status, 201, "{}", minted.body());

        let data = minted.data();
        assert_eq!(data["window"], serde_json::json!("2026-04-01..2026-06-30"));
        // Closed form: `periodStart` is not `since(..)`, which is the excluded end on 2026-03-31.
        assert_eq!(
            data["periodStart"],
            serde_json::json!(view::stamp_micros(looptake_db::analytics::first_instant(
                looptake_db::analytics::since("2026-04-01".parse().expect("a date"))
            )))
        );
        assert_eq!(
            data["periodStart"],
            serde_json::json!("2026-04-01T00:00:00.000000Z"),
            "the frozen start is not the day that was asked for",
        );
        assert_eq!(
            data["periodEnd"],
            serde_json::json!(view::stamp_micros(looptake_db::analytics::until(
                "2026-06-30".parse().expect("a date")
            )))
        );
        assert_eq!(
            data["periodEnd"],
            serde_json::json!("2026-06-30T23:59:59.999999Z"),
            "the frozen end is not the last instant of the day that was asked for",
        );
    }

    #[tokio::test]
    async fn a_period_that_reaches_before_the_brand_existed_says_so_instead_of_answering_zero() {
        // Performance data is never swept, so the horizon is the workspace's creation. Before it,
        // zero means "not watching", and `coverage` must say so.
        let harness = Harness::new().await;

        // The seeded workspace was made at the frozen `now`, so this range is entirely before it.
        let early = harness
            .get("/api/v1/analytics/overview?from=2026-06-01&to=2026-08-11")
            .await;
        assert_eq!(early.status, 200, "{}", early.text());
        let data = early.data();
        assert_eq!(data["coverage"]["complete"], serde_json::json!(false));
        assert_eq!(
            data["coverage"]["since"],
            serde_json::json!(view::stamp(harness.state.clock.now()))
        );

        // A period wholly after creation is complete. Move the clock, not the fixture.
        harness
            .clock
            .set(harness.state.clock.now() + chrono::Duration::days(40));
        let later = harness
            .get("/api/v1/analytics/overview?from=2026-09-01&to=2026-09-15")
            .await;
        assert_eq!(later.status, 200, "{}", later.text());
        assert_eq!(
            later.data()["coverage"]["complete"],
            serde_json::json!(true)
        );
    }

    #[tokio::test]
    async fn the_last_second_of_the_last_day_is_in_the_customers_own_numbers() {
        // Posts in the last second of `to` and at exactly midnight on `from` are inside the range,
        // in both the table and the export.
        let harness = Harness::new().await;
        add_row_at(&harness, at("2026-08-10T23:59:59.500Z"), "The last second");
        add_row_at(&harness, at("2026-08-09T00:00:00.000Z"), "Exactly midnight");

        let rows = harness
            .get("/api/v1/analytics/posts?from=2026-08-09&to=2026-08-10&sort=publishedAt")
            .await;
        assert_eq!(rows.status, 200, "{}", rows.text());
        let data = rows.data();
        let published: Vec<&str> = data
            .as_array()
            .expect("an array")
            .iter()
            .filter_map(|row| row["publishedAt"].as_str())
            .collect();
        // By instant, not count: the fixture already has posts in these days.
        for edge in ["2026-08-10T23:59:59Z", "2026-08-09T00:00:00Z"] {
            assert!(
                published.contains(&edge),
                "{edge} is inside the range that was asked for and is not in the answer: {data}"
            );
        }

        // The file agrees with the table.
        let csv = harness
            .get("/api/v1/analytics/export?from=2026-08-09&to=2026-08-10")
            .await
            .text();
        assert!(csv.contains("The last second"), "{csv}");
        assert!(csv.contains("Exactly midnight"), "{csv}");

        // A day outside does not include them, so the filter still filters.
        let outside = harness
            .get("/api/v1/analytics/posts?from=2026-08-11&to=2026-08-11")
            .await
            .data();
        assert_eq!(outside.as_array().expect("an array").len(), 0, "{outside}");
    }

    #[tokio::test]
    async fn per_post_rows_carry_the_angle_they_came_from() {
        let harness = Harness::new().await;
        let response = harness
            .get("/api/v1/analytics/posts?sort=views&order=desc&limit=1")
            .await;
        assert_eq!(response.status, 200);

        let rows = response.data();
        let rows = rows.as_array().expect("an array");
        assert_eq!(rows[0]["platform"], serde_json::json!("tiktok"));
        assert_eq!(rows[0]["views"], serde_json::json!(4820));
        assert_eq!(
            rows[0]["angle"],
            serde_json::json!("The cost of one stockout")
        );
    }
}
