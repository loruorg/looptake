//! `/workspaces` — a workspace is a brand, and everything content-shaped hangs off one.

use axum::extract::State;
use axum::response::Response;
use looptake_core::WorkspaceId;

use crate::envelope::{created, ok};
use crate::error::ApiError;
use crate::extract::{Body, Id, Scoped};
use crate::routes::{common, view};
use crate::state::AppState;

/// The longest workspace name accepted. Long enough for a real brand, short enough that it fits
/// the switcher without being truncated to something ambiguous.
const MAX_NAME: usize = 80;

#[derive(Debug, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Create {
    pub name: Option<String>,
    pub website_url: Option<String>,
    pub logo_url: Option<String>,
}

/// `GET /workspaces`.
pub async fn list(
    State(state): State<AppState>,
    auth: Scoped<crate::extract::WorkspacesRead>,
) -> Result<Response, ApiError> {
    let rows = state.store.workspaces(auth.team).await?;
    let mut out = Vec::with_capacity(rows.len());
    for row in rows {
        // A key pinned to one workspace lists only that one. Listing the rest would show a
        // customer's agency the names of brands the key cannot read.
        if auth.may_reach(row.id).is_err() {
            continue;
        }
        let refreshed = state
            .store
            .brand_context(auth.team, row.id)
            .await?
            .map(|stored| view::stamp(stored.context.refreshed_at));
        out.push(view::workspace(&row, refreshed.as_deref()));
    }
    Ok(ok(out))
}

/// `POST /workspaces` — 201, and queues the first crawl when a URL was given.
pub async fn create(
    State(state): State<AppState>,
    auth: Scoped<crate::extract::WorkspacesWrite>,
    Body(body): Body<Create>,
) -> Result<Response, ApiError> {
    let name = common::required_text(
        body.name.as_deref(),
        MAX_NAME,
        "`name` is required.",
        "`name` is too long.",
    )?;
    let website = body
        .website_url
        .as_deref()
        .filter(|value| !value.trim().is_empty())
        .map(|value| common::web_url(value, "websiteUrl"))
        .transpose()?;
    if let Some(logo) = body.logo_url.as_deref().filter(|v| !v.trim().is_empty()) {
        common::web_url(logo, "logoUrl")?;
    }

    // The cap is a `429 usage_limit_reached`, not a 400: the remedy is a plan change, not a
    // different request.
    let held = state.store.count_workspaces(auth.team).await?;
    if !looptake_core::LIMITS
        .workspaces
        .allows(u32::try_from(held).unwrap_or(u32::MAX))
    {
        return Err(ApiError::QuotaLimit(
            "The team's workspace limit has been reached.",
        ));
    }

    let id = WorkspaceId::generate(state.entropy.as_ref());
    let workspace = state
        .store
        .create_workspace(
            auth.team,
            looptake_db::workspaces::NewWorkspace {
                id,
                name: name.clone(),
                slug: common::slugify(&name),
                website_url: website.clone(),
                // UTC until the customer chooses: a wrong guessed zone shifts every post silently.
                timezone: "UTC".to_owned(),
                is_default: held == 0,
            },
        )
        .await?;

    // Creating a workspace with a URL queues the crawl, so brand context is building by the time
    // the response arrives.
    if let Some(url) = website.as_deref() {
        let job = crate::jobs::brand_analyze(
            looptake_core::JobId::generate(state.entropy.as_ref()),
            workspace.id,
            url,
        );
        state.store.enqueue(auth.team, job).await?;
    }

    Ok(created(view::workspace(&workspace, None)))
}

/// `GET /workspaces/{id}` — the workspace and its brand context.
///
/// Answers for an archived workspace too, carrying `archivedAt`. Refusing would make the archive
/// irreversible through the API: the restore call needs the id, and the id comes from here.
pub async fn fetch(
    State(state): State<AppState>,
    auth: Scoped<crate::extract::WorkspacesRead>,
    Id(id): Id<WorkspaceId>,
) -> Result<Response, ApiError> {
    let workspace = common::workspace(&state, &auth, Some(id)).await?;
    let brand = state.store.brand_context(auth.team, workspace.id).await?;
    Ok(ok(view::workspace_detail(&workspace, brand.as_ref())))
}

/// A workspace edit.
///
/// `name`, `slug` and `timezone` are not null, so they cannot be cleared. `websiteUrl` and `logo`
/// are nullable and use the nested option, so an omitted field is left alone and `null` clears it.
#[derive(Debug, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Update {
    pub name: Option<String>,
    pub slug: Option<String>,
    #[serde(default, deserialize_with = "present")]
    pub website_url: Option<Option<String>>,
    #[serde(default, deserialize_with = "present")]
    pub logo_url: Option<Option<String>>,
    pub timezone: Option<String>,
}

/// Deserialize a field so that **being there** is distinguishable from being `null`.
///
/// serde collapses an explicit `null` into the outer `None`, so the outer layer is filled only by
/// `#[serde(default)]` (absence). See `routes/session/account.rs::present`.
#[allow(
    clippy::option_option,
    reason = "the nesting is the distinction between an absent field and an explicit null, and \
              `UPDATE_WORKSPACE` assigns each nullable column under a flag the caller supplies. \
              Flattening it would clear a logo on every rename that did not mention one."
)]
fn present<'de, D>(deserializer: D) -> Result<Option<Option<String>>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    serde::Deserialize::deserialize(deserializer).map(Some)
}

/// `PATCH /workspaces/{id}` — correct the brand's name, handle, site, logo or zone.
///
/// A taken handle is checked with `workspaces::find_by_slug` (as `lower(slug)`, like
/// `workspaces_slug_key`) so the refusal names the field. The check races; the index still
/// decides and answers `409`.
pub async fn update(
    State(state): State<AppState>,
    auth: Scoped<crate::extract::WorkspacesWrite>,
    Id(id): Id<WorkspaceId>,
    Body(body): Body<Update>,
) -> Result<Response, ApiError> {
    // Resolves tenancy and the key's pin: another team's id is a 404 and a key pinned elsewhere
    // cannot reach this workspace.
    let workspace = common::workspace(&state, &auth, Some(id)).await?;

    let name = match body.name.as_deref().map(str::trim) {
        Some(value) => Some(common::required_text(
            Some(value),
            MAX_NAME,
            "`name` cannot be empty. A workspace always has one.",
            "`name` is too long.",
        )?),
        None => None,
    };

    let slug = match body.slug.as_deref().map(str::trim) {
        Some(value) => {
            let slug = common::slugify(value);
            if slug.is_empty() {
                return Err(ApiError::Invalid(
                    "`slug` must contain at least one letter or digit.",
                ));
            }
            // Only when it is actually changing: re-sending a workspace's own handle must not be
            // refused because the workspace holds it.
            if !slug.eq_ignore_ascii_case(&workspace.slug)
                && state
                    .store
                    .workspace_by_slug(auth.team, &slug)
                    .await?
                    .is_some()
            {
                return Err(ApiError::Invalid(
                    "`slug` is already taken by another workspace on this team.",
                ));
            }
            Some(slug)
        }
        None => None,
    };

    let website_url = match &body.website_url {
        Some(Some(value)) if !value.trim().is_empty() => {
            Some(Some(common::web_url(value, "websiteUrl")?))
        }
        // An explicit `null` or an empty string both mean "remove it".
        Some(_) => Some(None),
        None => None,
    };
    let logo_url = match &body.logo_url {
        Some(Some(value)) if !value.trim().is_empty() => {
            Some(Some(common::web_url(value, "logoUrl")?))
        }
        Some(_) => Some(None),
        None => None,
    };
    let timezone = match body.timezone.as_deref().map(str::trim) {
        Some(value) => Some(common::timezone(value)?.name().to_owned()),
        None => None,
    };

    if name.is_none()
        && slug.is_none()
        && website_url.is_none()
        && logo_url.is_none()
        && timezone.is_none()
    {
        return Err(ApiError::Invalid(
            "Name at least one of `name`, `slug`, `websiteUrl`, `logoUrl` or `timezone`.",
        ));
    }

    let updated = state
        .store
        .update_workspace(
            auth.team,
            workspace.id,
            looptake_db::workspaces::WorkspacePatch {
                name,
                slug,
                website_url,
                logo_url,
                timezone,
            },
        )
        .await?;
    let refreshed = state
        .store
        .brand_context(auth.team, updated.id)
        .await?
        .map(|stored| view::stamp(stored.context.refreshed_at));
    Ok(ok(view::workspace(&updated, refreshed.as_deref())))
}

/// `POST /workspaces/{id}/archive` — stop the brand without losing it.
///
/// Writes one column and cancels nothing, because [`restore`] must be able to undo it; the worker
/// guards (`refuse_archived` in publish, the workspace check in launch) withhold the work. The
/// response counts what is withheld. Archiving the default is a `409` while live siblings exist,
/// so no brand is chosen silently; archiving the last one is allowed and leaves no default.
pub async fn archive(
    State(state): State<AppState>,
    auth: Scoped<crate::extract::WorkspacesWrite>,
    Id(id): Id<WorkspaceId>,
) -> Result<Response, ApiError> {
    // Resolves tenancy and the key's pin. A pinned key may archive its own workspace: archiving
    // only stops work already scheduled in that brand.
    let workspace = common::workspace(&state, &auth, Some(id)).await?;
    if !workspace.is_active() {
        return Err(ApiError::Conflict("This workspace is already archived."));
    }

    if workspace.is_default {
        // `count_workspaces` counts live workspaces, this one included, so more than one means
        // the default has active siblings.
        let live = state.store.count_workspaces(auth.team).await?;
        if live > 1 {
            return Err(ApiError::Conflict(
                "This is the team's default workspace and other workspaces are still active. \
                 Choose the new default with POST /workspaces/{id}/default, then archive this one.",
            ));
        }
    }

    // Counted before the write: "scheduled" is the set the archive is about to withhold.
    let withheld = state.store.withheld_by_archiving(auth.team, id).await?;
    let archived = state
        .store
        .archive_workspace(auth.team, id, state.clock.now())
        .await?;

    Ok(ok(view::workspace_lifecycle(&archived, withheld)))
}

/// `POST /workspaces/{id}/restore` — resume a brand.
///
/// It does not become the default again; `POST /workspaces/{id}/default` is one call. A full plan
/// refuses with `429 usage_limit_reached`, since archiving freed the slot. Withheld posts whose
/// slot passed are re-queued by [`resume_withheld_posts`], because `refuse_archived` is a
/// terminal skip and nothing else sweeps for due work.
pub async fn restore(
    State(state): State<AppState>,
    auth: Scoped<crate::extract::WorkspacesWrite>,
    Id(id): Id<WorkspaceId>,
) -> Result<Response, ApiError> {
    let workspace = common::workspace(&state, &auth, Some(id)).await?;
    if workspace.is_active() {
        return Err(ApiError::Conflict("This workspace is not archived."));
    }

    let held = state.store.count_workspaces(auth.team).await?;
    if !looptake_core::LIMITS
        .workspaces
        .allows(u32::try_from(held).unwrap_or(u32::MAX))
    {
        return Err(ApiError::QuotaLimit(
            "The team's workspace limit has been reached, so this workspace cannot be restored. \
             Archive another one, or move to a plan with more workspaces.",
        ));
    }

    let restored = state.store.restore_workspace(auth.team, id).await?;
    // After the row is live, never before: `publish_plan` reads the workspace when the job runs,
    // and a second refusal would be permanent.
    resume_withheld_posts(&state, auth.team, id).await;
    // Zero, not omitted, so both calls return one shape.
    Ok(ok(view::workspace_lifecycle(
        &restored,
        crate::store::WithheldWork::default(),
    )))
}

/// How many pages of a restored workspace's calendar are re-queued.
///
/// A ceiling because this runs inside the request. Ten pages of `MAX_PAGE_SIZE` is a thousand
/// posts, more than any plan produces in a month; hitting it logs and leaves the rest.
const RESUME_PAGES: u32 = 10;

/// Queue a publisher for every post the archive withheld and whose slot has already passed.
///
/// Future slots still have their original job. The comparison is made here against the request's
/// clock, so the in-memory store and Postgres agree. A failure only warns: the restore already
/// happened. Posts that were `publishing` or `partial` at archive time are not re-queued, because
/// `requeue_publish` refuses those statuses; `looptake_db::posts::due` is the general fix.
async fn resume_withheld_posts(state: &AppState, team: looptake_core::TeamId, id: WorkspaceId) {
    let now = state.clock.now();
    for page in 1..=RESUME_PAGES {
        let filter = crate::store::PostFilter {
            status: Some(looptake_core::PostStatus::Scheduled),
            ..crate::store::PostFilter::default()
        };
        let listed = state
            .store
            .posts(
                team,
                id,
                filter,
                looptake_db::Page::new(Some(page), Some(looptake_db::MAX_PAGE_SIZE)),
            )
            .await;
        let listed = match listed {
            Ok(listed) => listed,
            Err(error) => {
                tracing::warn!(
                    workspace = %id,
                    %error,
                    "restored a workspace but could not read its calendar; posts whose slot passed \
                     while it was archived will not publish until something queues them"
                );
                return;
            }
        };

        let full = listed.items.len() == looptake_db::MAX_PAGE_SIZE as usize;
        for post in listed.items {
            // `requeue_publish` decides the rest. This only asks whether the slot is one the
            // archive made the queue forget.
            if post.scheduled_time.is_some_and(|at| at <= now) {
                super::posts::requeue_publish(state, team, &post).await;
            }
        }
        if !full {
            return;
        }
    }
    tracing::warn!(
        workspace = %id,
        pages = RESUME_PAGES,
        "restored a workspace with more scheduled posts than one restore re-queues; the rest keep \
         their slots and will not publish until they are approved, rescheduled or re-queued"
    );
}

/// `POST /workspaces/{id}/default` — point every request that omits `workspaceId` here.
///
/// A workspace-pinned key may not call this: it changes a team-wide setting and would redirect
/// other credentials' traffic. An archived workspace is refused with a `409` that names the fix
/// (the statement alone would answer 404).
pub async fn set_default(
    State(state): State<AppState>,
    auth: Scoped<crate::extract::WorkspacesWrite>,
    Id(id): Id<WorkspaceId>,
) -> Result<Response, ApiError> {
    if auth.workspace_pin.is_some() {
        return Err(ApiError::ForbiddenCredential(
            "This API key is pinned to one workspace, so it cannot change the team's default \
             workspace. Use a key that is not pinned.",
        ));
    }

    let workspace = common::workspace(&state, &auth, Some(id)).await?;
    if !workspace.is_active() {
        return Err(ApiError::Conflict(
            "An archived workspace cannot be the team's default. Restore it first with \
             POST /workspaces/{id}/restore.",
        ));
    }

    let updated = state.store.set_default_workspace(auth.team, id).await?;
    Ok(ok(view::workspace_lifecycle(
        &updated,
        crate::store::WithheldWork::default(),
    )))
}

#[cfg(test)]
mod tests {
    use looptake_core::Clock as _;

    use crate::testing::Harness;

    #[tokio::test]
    async fn a_patch_changes_what_it_names_and_leaves_the_rest_alone() {
        // A workspace's name, site, logo and timezone can be corrected after creation.
        let harness = Harness::new().await;
        let id = harness.workspace;
        let before = harness.get(&format!("/api/v1/workspaces/{id}")).await;
        let website = before.data()["websiteUrl"].clone();
        assert!(website.is_string(), "the fixture must have one: {website}");

        let patched = harness
            .patch(
                &format!("/api/v1/workspaces/{id}"),
                serde_json::json!({ "name": "Northwind Supply" }),
            )
            .await;
        assert_eq!(patched.status, 200, "{}", patched.body());
        assert_eq!(
            patched.data()["name"],
            serde_json::json!("Northwind Supply")
        );
        assert_eq!(
            patched.data()["websiteUrl"],
            website,
            "a rename cleared the site, which is exactly what a flattened Option would do"
        );
    }

    #[tokio::test]
    async fn an_explicit_null_clears_the_logo_and_an_absent_field_does_not() {
        // `Option<Option<String>>` end to end: "leave the logo alone" and "remove the logo" must
        // stay two requests.
        let harness = Harness::new().await;
        let id = harness.workspace;
        let with_logo = harness
            .patch(
                &format!("/api/v1/workspaces/{id}"),
                serde_json::json!({ "logoUrl": "https://northwind.example/mark.png" }),
            )
            .await;
        assert_eq!(
            with_logo.data()["logoUrl"],
            serde_json::json!("https://northwind.example/mark.png"),
            "{}",
            with_logo.body()
        );

        // A rename that says nothing about the logo keeps it.
        let renamed = harness
            .patch(
                &format!("/api/v1/workspaces/{id}"),
                serde_json::json!({ "name": "Northwind" }),
            )
            .await;
        assert_eq!(
            renamed.data()["logoUrl"],
            serde_json::json!("https://northwind.example/mark.png"),
            "an omitted field cleared a column"
        );

        // An explicit null removes it.
        let cleared = harness
            .patch(
                &format!("/api/v1/workspaces/{id}"),
                serde_json::json!({ "logoUrl": null }),
            )
            .await;
        assert_eq!(cleared.data()["logoUrl"], serde_json::json!(null));
    }

    #[tokio::test]
    async fn a_handle_another_workspace_holds_is_refused_by_name() {
        // Without the pre-check this is a 409 whose message is an index name.
        let harness = Harness::new().await;
        let taken = harness
            .get(&format!("/api/v1/workspaces/{}", harness.bare_workspace))
            .await;
        let name = taken.data()["name"].as_str().expect("a name").to_owned();

        let refused = harness
            .patch(
                &format!("/api/v1/workspaces/{}", harness.workspace),
                serde_json::json!({ "slug": name }),
            )
            .await;
        assert_eq!(refused.status, 400, "{}", refused.body());
        assert_eq!(refused.error_type().as_deref(), Some("invalid_input"));
        let message = refused.body()["error"]["message"]
            .as_str()
            .unwrap_or_default()
            .to_owned();
        assert!(
            message.contains("slug"),
            "the refusal has to name the field: {message}"
        );

        // And a workspace re-sending its own handle is not refused for holding it.
        let own = harness
            .patch(
                &format!("/api/v1/workspaces/{}", harness.bare_workspace),
                serde_json::json!({ "slug": name }),
            )
            .await;
        assert_eq!(own.status, 200, "{}", own.body());
    }

    #[tokio::test]
    async fn a_patch_that_names_nothing_is_refused_rather_than_answered() {
        // `{}` must not return a 200 that changed nothing.
        let harness = Harness::new().await;
        let response = harness
            .patch(
                &format!("/api/v1/workspaces/{}", harness.workspace),
                serde_json::json!({}),
            )
            .await;
        assert_eq!(response.status, 400, "{}", response.body());
        assert_eq!(response.error_type().as_deref(), Some("invalid_input"));
    }

    #[tokio::test]
    async fn an_unknown_timezone_is_refused_before_it_is_stored() {
        // A zone the scheduler cannot parse would shift every post silently.
        let harness = Harness::new().await;
        let response = harness
            .patch(
                &format!("/api/v1/workspaces/{}", harness.workspace),
                serde_json::json!({ "timezone": "Europe/Atlantis" }),
            )
            .await;
        assert_eq!(response.status, 400, "{}", response.body());

        let accepted = harness
            .patch(
                &format!("/api/v1/workspaces/{}", harness.workspace),
                serde_json::json!({ "timezone": "Europe/Lisbon" }),
            )
            .await;
        assert_eq!(accepted.status, 200, "{}", accepted.body());
    }

    #[tokio::test]
    async fn patching_needs_the_write_scope() {
        let harness = Harness::new().await;
        let reader = harness.mint_key(&[looptake_core::Scope::WorkspacesRead]);
        let response = harness
            .patch_as(
                &reader,
                &format!("/api/v1/workspaces/{}", harness.workspace),
                serde_json::json!({ "name": "Renamed" }),
            )
            .await;
        assert_eq!(response.status, 403);
        assert_eq!(response.error_type().as_deref(), Some("forbidden_scope"));
    }

    #[tokio::test]
    async fn a_workspace_is_created_and_its_crawl_is_queued() {
        let harness = Harness::new().await;
        let response = harness
            .post(
                "/api/v1/workspaces",
                serde_json::json!({ "name": "Second Brand", "websiteUrl": "https://second.example" }),
            )
            .await;
        assert_eq!(response.status, 201);

        let data = response.data();
        assert_eq!(data["name"], serde_json::json!("Second Brand"));
        // Not the default: the team already had one.
        assert_eq!(data["isDefault"], serde_json::json!(false));
        assert_eq!(data["brandRefreshedAt"], serde_json::Value::Null);

        let jobs = harness.store.queued_jobs();
        assert!(
            jobs.iter()
                .any(|(_, job)| job.kind == crate::jobs::BRAND_ANALYZE),
            "creating a workspace with a URL queues the first crawl"
        );
    }

    #[tokio::test]
    async fn a_workspace_without_a_url_queues_nothing() {
        let harness = Harness::new().await;
        let before = harness.store.queued_jobs().len();
        let response = harness
            .post(
                "/api/v1/workspaces",
                serde_json::json!({ "name": "No Site" }),
            )
            .await;
        assert_eq!(response.status, 201);
        assert_eq!(harness.store.queued_jobs().len(), before);
    }

    #[tokio::test]
    async fn a_missing_name_is_invalid_input() {
        let harness = Harness::new().await;
        let response = harness
            .post(
                "/api/v1/workspaces",
                serde_json::json!({ "websiteUrl": "https://x.example" }),
            )
            .await;
        assert_eq!(response.status, 400);
        assert_eq!(response.error_type().as_deref(), Some("invalid_input"));
    }

    #[tokio::test]
    async fn a_javascript_url_is_refused() {
        let harness = Harness::new().await;
        let response = harness
            .post(
                "/api/v1/workspaces",
                serde_json::json!({ "name": "Hostile", "websiteUrl": "javascript:alert(1)" }),
            )
            .await;
        assert_eq!(response.status, 400);
    }

    /// Seed workspaces until the team holds `held`, straight into the store: the cap is the
    /// subject, not creation.
    fn hold(harness: &Harness, held: usize) {
        let now = harness.clock.now();
        // The fixture seeds two.
        for index in 2..held {
            harness
                .store
                .put_workspace(looptake_db::workspaces::Workspace {
                    id: looptake_core::WorkspaceId::from_uuid(uuid::Uuid::from_u128(
                        0x0057_0000 + index as u128,
                    )),
                    team_id: harness.team,
                    name: format!("Seeded {index}"),
                    slug: format!("seeded-{index}"),
                    website_url: None,
                    logo_url: None,
                    timezone: "UTC".to_owned(),
                    is_default: false,
                    approval_required: false,
                    archived_at: None,
                    created_at: now,
                    updated_at: now,
                });
        }
    }

    /// The workspace cap every team works under.
    fn cap() -> usize {
        looptake_core::LIMITS
            .workspaces
            .limit()
            .map_or(usize::MAX, |cap| cap as usize)
    }

    #[tokio::test]
    async fn the_cap_is_a_usage_limit_and_not_a_bad_request() {
        let harness = Harness::new().await;
        // One short of the cap: one more lands; the next is refused.
        hold(&harness, cap() - 1);
        for index in 0..1 {
            let response = harness
                .post(
                    "/api/v1/workspaces",
                    serde_json::json!({ "name": format!("Brand {index}") }),
                )
                .await;
            assert_eq!(response.status, 201);
        }
        let refused = harness
            .post(
                "/api/v1/workspaces",
                serde_json::json!({ "name": "One too many" }),
            )
            .await;
        assert_eq!(refused.status, 429);
        assert_eq!(
            refused.error_type().as_deref(),
            Some("quota_exceeded"),
            "a cap is not a rate limit"
        );
    }

    #[tokio::test]
    async fn reading_one_returns_the_brand_context() {
        let harness = Harness::new().await;
        let response = harness
            .get(&format!("/api/v1/workspaces/{}", harness.workspace))
            .await;
        assert_eq!(response.status, 200);

        let brand = &response.data()["brandContext"];
        assert_eq!(
            brand["identity"],
            serde_json::json!("Inventory forecasting for independent retailers.")
        );
        assert!(brand["palette"].is_array());
        assert_eq!(
            brand["sourceUrl"],
            serde_json::json!("https://northwind.example")
        );
    }

    #[tokio::test]
    async fn another_teams_workspace_is_a_not_found() {
        let harness = Harness::new().await;
        let response = harness
            .get(&format!("/api/v1/workspaces/{}", harness.other_workspace))
            .await;
        // Not a 403: the difference would confirm the id is real.
        assert_eq!(response.status, 404);
        assert_eq!(response.error_type().as_deref(), Some("not_found"));
    }

    #[tokio::test]
    async fn a_malformed_id_is_invalid_input_rather_than_a_five_hundred() {
        let harness = Harness::new().await;
        let response = harness.get("/api/v1/workspaces/not-a-uuid").await;
        assert_eq!(response.status, 400);
    }

    // ── the lifecycle ────────────────────────────────────────────────────

    /// Every row this team has, keyed by id, as `GET /workspaces` renders them.
    async fn listed(harness: &Harness) -> serde_json::Map<String, serde_json::Value> {
        let response = harness.get("/api/v1/workspaces").await;
        assert_eq!(response.status, 200);
        response.data().as_array().map_or_default(|rows| {
            rows.iter()
                .filter_map(|row| Some((row["id"].as_str()?.to_owned(), row.clone())))
                .collect()
        })
    }

    #[tokio::test]
    async fn the_listing_returns_archived_rows_carrying_archived_at() {
        // An archived workspace must be listed: its id is needed to restore it.
        let harness = Harness::new().await;
        let before = listed(&harness).await;
        assert_eq!(before.len(), 2);
        assert!(before.values().all(|row| row["archivedAt"].is_null()));

        let archived = harness
            .post_empty(&format!(
                "/api/v1/workspaces/{}/archive",
                harness.bare_workspace
            ))
            .await;
        assert_eq!(archived.status, 200);

        let after = listed(&harness).await;
        assert_eq!(after.len(), 2, "the row is kept, not deleted");
        let row = &after[&harness.bare_workspace.to_string()];
        assert!(
            row["archivedAt"].is_string(),
            "an archived row has to say so: {row}"
        );
        // And live first, so a switcher drawn from this list opens on a brand that works.
        let order = harness.get("/api/v1/workspaces").await;
        assert_eq!(
            order.data()[0]["id"],
            serde_json::json!(harness.workspace.to_string()),
            "the live default sorts above the archived row"
        );
    }

    #[tokio::test]
    async fn reading_an_archived_workspace_still_answers_two_hundred_and_says_it_is_archived() {
        let harness = Harness::new().await;
        harness
            .post_empty(&format!(
                "/api/v1/workspaces/{}/archive",
                harness.bare_workspace
            ))
            .await;
        let response = harness
            .get(&format!("/api/v1/workspaces/{}", harness.bare_workspace))
            .await;
        assert_eq!(response.status, 200, "the restore path starts with a read");
        assert!(response.data()["archivedAt"].is_string());
    }

    #[tokio::test]
    async fn archiving_reports_what_it_withheld_and_cancels_none_of_it() {
        // The counts come back, and the counted posts and automation are untouched, so `restore`
        // can undo the archive.
        let harness = Harness::new().await;
        let launched = harness
            .post_empty(&format!(
                "/api/v1/automations/{}/launch",
                harness.automation
            ))
            .await;
        assert_eq!(launched.status, 200);

        let scheduled_before: Vec<_> = harness
            .store
            .post_rows()
            .into_iter()
            .filter(|row| {
                row.workspace_id == harness.workspace
                    && row.status == looptake_core::PostStatus::Scheduled
            })
            .map(|row| row.id)
            .collect();
        assert!(
            !scheduled_before.is_empty(),
            "the fixture has to have something to withhold"
        );

        // Move the default to the sibling first; this test is about the counts.
        assert_eq!(
            harness
                .post_empty(&format!(
                    "/api/v1/workspaces/{}/default",
                    harness.bare_workspace
                ))
                .await
                .status,
            200
        );

        let response = harness
            .post_empty(&format!("/api/v1/workspaces/{}/archive", harness.workspace))
            .await;
        assert_eq!(response.status, 200);
        let data = response.data();
        assert_eq!(
            data["withheldPosts"],
            serde_json::json!(scheduled_before.len()),
            "the count is the posts that stop being publishable: {data}"
        );
        assert_eq!(
            data["withheldAutomations"],
            serde_json::json!(1),
            "and the launched automations, counted apart because they resume differently: {data}"
        );
        assert!(data["archivedAt"].is_string());
        assert_eq!(
            data["isDefault"],
            serde_json::json!(false),
            "archiving gives up the default slot, or `find_default` keeps returning it"
        );

        // Nothing was cancelled.
        for id in scheduled_before {
            let row = harness.store.post_row(id).expect("the post row survives");
            assert_eq!(
                row.status,
                looptake_core::PostStatus::Scheduled,
                "archiving must not cancel a post: `cancelled` is terminal and restore exists"
            );
        }
        let automation = harness
            .get(&format!("/api/v1/automations/{}", harness.automation))
            .await;
        assert_eq!(automation.data()["status"], serde_json::json!("launched"));
    }

    #[tokio::test]
    async fn archiving_the_default_with_live_siblings_is_a_conflict_naming_the_default_route() {
        // Promoting a sibling automatically would send unqualified requests to a brand nobody
        // chose.
        let harness = Harness::new().await;
        let response = harness
            .post_empty(&format!("/api/v1/workspaces/{}/archive", harness.workspace))
            .await;
        assert_eq!(response.status, 409);
        assert_eq!(response.error_type().as_deref(), Some("conflict"));
        let message = response.body()["error"]["message"]
            .as_str()
            .unwrap_or_default()
            .to_owned();
        assert!(
            message.contains("POST /workspaces/{id}/default"),
            "the refusal has to name the way out: {message}"
        );
        // And it really is still the default.
        assert_eq!(
            listed(&harness).await[&harness.workspace.to_string()]["isDefault"],
            serde_json::json!(true)
        );
    }

    #[tokio::test]
    async fn archiving_the_last_workspace_is_allowed_and_leaves_the_team_with_no_default() {
        // With no row carrying `is_default`, `find_default` answers `None`.
        let harness = Harness::new().await;
        for id in [harness.bare_workspace, harness.workspace] {
            let response = harness
                .post_empty(&format!("/api/v1/workspaces/{id}/archive"))
                .await;
            assert_eq!(response.status, 200, "archiving {id} was refused");
        }

        let none = harness
            .state
            .store
            .default_workspace(harness.team)
            .await
            .expect("the store answers");
        assert!(
            none.is_none(),
            "no row carries `is_default`, so there is no default — not the oldest live one"
        );

        // And the API says so, naming the parameter that is now required.
        let unqualified = harness.get("/api/v1/posts").await;
        assert_eq!(unqualified.status, 400);
        assert_eq!(
            unqualified.error_type().as_deref(),
            Some("invalid_input"),
            "a 404 here sends the caller looking for a post id they never sent"
        );
        assert!(
            unqualified.body()["error"]["message"]
                .as_str()
                .unwrap_or_default()
                .contains("workspaceId"),
            "the message has to name the parameter"
        );
        // Naming one explicitly still works: the workspace is archived, not gone.
        let named = harness
            .get(&format!("/api/v1/posts?workspaceId={}", harness.workspace))
            .await;
        assert_eq!(named.status, 200);
    }

    #[tokio::test]
    async fn a_restored_workspace_is_live_and_still_not_the_default() {
        // A team with a live workspace and no default: archive the last one and restore it,
        // because `ARCHIVE` gives up the flag and `RESTORE` does not take it back.
        // `find_default` answers `None`; the in-memory store must not fall back to the oldest.
        let harness = Harness::new().await;
        for id in [harness.bare_workspace, harness.workspace] {
            assert_eq!(
                harness
                    .post_empty(&format!("/api/v1/workspaces/{id}/archive"))
                    .await
                    .status,
                200
            );
        }
        assert_eq!(
            harness
                .post_empty(&format!("/api/v1/workspaces/{}/restore", harness.workspace))
                .await
                .status,
            200
        );

        let live = listed(&harness).await;
        assert!(
            live[&harness.workspace.to_string()]["archivedAt"].is_null(),
            "it is back"
        );
        assert_eq!(
            live[&harness.workspace.to_string()]["isDefault"],
            serde_json::json!(false),
            "restoring does not hand the flag back"
        );

        assert!(
            harness
                .state
                .store
                .default_workspace(harness.team)
                .await
                .expect("the store answers")
                .is_none(),
            "a live workspace that does not carry `is_default` is not the default"
        );
        // And the API says so rather than publishing under a brand nobody named.
        let unqualified = harness.get("/api/v1/posts").await;
        assert_eq!(unqualified.status, 400);
        assert_eq!(unqualified.error_type().as_deref(), Some("invalid_input"));

        // One call fixes it, which is why the refusal names that call.
        assert_eq!(
            harness
                .post_empty(&format!("/api/v1/workspaces/{}/default", harness.workspace))
                .await
                .status,
            200
        );
        assert_eq!(harness.get("/api/v1/posts").await.status, 200);
    }

    #[tokio::test]
    async fn a_second_archive_and_a_restore_of_a_live_workspace_are_both_conflicts() {
        let harness = Harness::new().await;
        let path = format!("/api/v1/workspaces/{}/archive", harness.bare_workspace);
        assert_eq!(harness.post_empty(&path).await.status, 200);
        let again = harness.post_empty(&path).await;
        assert_eq!(again.status, 409, "a second archive must not move the date");

        let live = harness
            .post_empty(&format!("/api/v1/workspaces/{}/restore", harness.workspace))
            .await;
        assert_eq!(live.status, 409);
    }

    #[tokio::test]
    async fn restoring_makes_the_posts_publishable_again_and_does_not_take_back_the_default() {
        let harness = Harness::new().await;
        // Move the default off the fixture's first workspace so it can be archived at all.
        assert_eq!(
            harness
                .post_empty(&format!(
                    "/api/v1/workspaces/{}/default",
                    harness.bare_workspace
                ))
                .await
                .status,
            200
        );
        assert_eq!(
            harness
                .post_empty(&format!("/api/v1/workspaces/{}/archive", harness.workspace))
                .await
                .status,
            200
        );

        let restored = harness
            .post_empty(&format!("/api/v1/workspaces/{}/restore", harness.workspace))
            .await;
        assert_eq!(restored.status, 200);
        let data = restored.data();
        assert!(data["archivedAt"].is_null());
        assert_eq!(
            data["isDefault"],
            serde_json::json!(false),
            "restoring must not repoint every unqualified request back at this brand"
        );
        assert_eq!(
            listed(&harness).await[&harness.bare_workspace.to_string()]["isDefault"],
            serde_json::json!(true),
            "the default the team chose while this was away stands"
        );
        // The withheld post is publishable again, on the slot it kept.
        assert!(
            harness
                .store
                .post_rows()
                .iter()
                .any(|row| row.workspace_id == harness.workspace
                    && row.status == looptake_core::PostStatus::Scheduled),
            "the calendar comes back because nothing was ever cancelled"
        );
    }

    /// A `scheduled` post in `harness.workspace` whose slot is `offset` from now.
    ///
    /// Seeded directly, because the API refuses a `scheduledTime` in the past.
    fn seed_scheduled(harness: &Harness, offset: chrono::Duration) -> looptake_core::PostId {
        let now = harness.clock.now();
        // The sign is part of the id, so posts on either side of now get different ids.
        let id = looptake_core::PostId::from_uuid(uuid::Uuid::from_u128(
            if offset < chrono::Duration::zero() {
                0x5E_ED00
            } else {
                0x5E_ED80
            } + u128::from(offset.num_hours().unsigned_abs()),
        ));
        harness.store.put_post(
            looptake_db::posts::Post {
                id,
                workspace_id: harness.workspace,
                content_id: Some(harness.content),
                status: looptake_core::PostStatus::Scheduled,
                render_status: looptake_core::RenderStatus::Ready,
                schedule_kind: looptake_db::ScheduleKind::Scheduled,
                scheduled_time: Some(now + offset),
                timezone: "UTC".to_owned(),
                caption: "Withheld by an archive".to_owned(),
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
                published_at: None,
                last_error: None,
                created_at: now,
                updated_at: now,
            },
            Vec::new(),
        );
        id
    }

    #[tokio::test]
    async fn restoring_re_queues_the_slots_that_passed_and_leaves_the_ones_ahead_alone() {
        // A withheld publish is a job that ran and was skipped, so the queue holds nothing for it.
        // Clearing `archived_at` alone would leave rows that never publish.
        let harness = Harness::new().await;
        let missed = seed_scheduled(&harness, -chrono::Duration::hours(3));
        let ahead = seed_scheduled(&harness, chrono::Duration::hours(3));

        // The default has to move before the fixture's own workspace can be archived at all.
        assert_eq!(
            harness
                .post_empty(&format!(
                    "/api/v1/workspaces/{}/default",
                    harness.bare_workspace
                ))
                .await
                .status,
            200
        );
        assert_eq!(
            harness
                .post_empty(&format!("/api/v1/workspaces/{}/archive", harness.workspace))
                .await
                .status,
            200
        );

        let before = harness.store.queued_jobs().len();
        assert_eq!(
            harness
                .post_empty(&format!("/api/v1/workspaces/{}/restore", harness.workspace))
                .await
                .status,
            200
        );

        let queued: Vec<_> = harness
            .store
            .queued_jobs()
            .into_iter()
            .skip(before)
            .filter(|(_, job)| job.kind == crate::jobs::POST_PUBLISH)
            .map(|(_, job)| job.payload["postId"].clone())
            .collect();
        assert!(
            queued.contains(&serde_json::json!(missed)),
            "the slot that passed while the brand was archived was not put back on the queue: \
             {queued:?}"
        );
        assert!(
            !queued.contains(&serde_json::json!(ahead)),
            "a slot still ahead already holds the job the API queued for it, and `0019`'s dedupe \
             index is not modelled by this store — queueing a second one here is a double publish \
             everywhere that index does not exist: {queued:?}"
        );
    }

    #[tokio::test]
    async fn restoring_into_a_full_team_is_a_usage_limit_and_not_a_conflict() {
        // Archiving frees a slot, so restoring needs one back.
        let harness = Harness::new().await;
        hold(&harness, cap() - 1);
        assert_eq!(
            harness
                .post_empty(&format!(
                    "/api/v1/workspaces/{}/archive",
                    harness.bare_workspace
                ))
                .await
                .status,
            200
        );
        // The freed slot is real: two more fit where one did.
        for name in ["Third", "Fourth"] {
            let created = harness
                .post("/api/v1/workspaces", serde_json::json!({ "name": name }))
                .await;
            assert_eq!(created.status, 201, "archiving did not free the slot");
        }
        let refused = harness
            .post_empty(&format!(
                "/api/v1/workspaces/{}/restore",
                harness.bare_workspace
            ))
            .await;
        assert_eq!(refused.status, 429);
        assert_eq!(
            refused.error_type().as_deref(),
            Some("quota_exceeded"),
            "the remedy is archiving another, not a different request"
        );
    }

    #[tokio::test]
    async fn a_failed_set_default_leaves_the_old_default_standing() {
        // `CLEAR_DEFAULT` runs before `SET_DEFAULT`, so a miss must roll back, not commit and
        // answer 404 with the team left without a default.
        let harness = Harness::new().await;
        let before = harness
            .state
            .store
            .default_workspace(harness.team)
            .await
            .expect("the store answers")
            .map(|row| row.id);
        assert_eq!(before, Some(harness.workspace));

        // Another tenant's id: real, and not this team's.
        let refused = harness
            .state
            .store
            .set_default_workspace(harness.team, harness.other_workspace)
            .await;
        assert!(refused.is_err(), "another team's workspace is not settable");

        let after = harness
            .state
            .store
            .default_workspace(harness.team)
            .await
            .expect("the store answers")
            .map(|row| row.id);
        assert_eq!(
            after, before,
            "a refused set_default must not clear the default it did not replace"
        );
    }

    #[tokio::test]
    async fn an_archived_workspace_cannot_be_made_the_default() {
        let harness = Harness::new().await;
        assert_eq!(
            harness
                .post_empty(&format!(
                    "/api/v1/workspaces/{}/archive",
                    harness.bare_workspace
                ))
                .await
                .status,
            200
        );
        let refused = harness
            .post_empty(&format!(
                "/api/v1/workspaces/{}/default",
                harness.bare_workspace
            ))
            .await;
        assert_eq!(refused.status, 409, "a default nothing can publish to");
        // And the old default is untouched by the refusal.
        assert_eq!(
            listed(&harness).await[&harness.workspace.to_string()]["isDefault"],
            serde_json::json!(true)
        );
    }

    #[tokio::test]
    async fn a_pinned_key_may_archive_and_restore_its_own_workspace_but_never_set_the_default() {
        // The default is team-wide, so a pinned key must not redirect the team's unqualified
        // traffic.
        let harness = Harness::new().await;
        let key = harness.mint_key_pinned_to(
            &[
                looptake_core::Scope::WorkspacesRead,
                looptake_core::Scope::WorkspacesWrite,
            ],
            harness.bare_workspace,
        );

        // It can read its own, archived or not.
        let archived = harness
            .post_as(
                &key,
                &format!("/api/v1/workspaces/{}/archive", harness.bare_workspace),
                serde_json::json!({}),
            )
            .await;
        assert_eq!(archived.status, 200);
        let read = harness
            .get_as(
                &key,
                &format!("/api/v1/workspaces/{}", harness.bare_workspace),
            )
            .await;
        assert_eq!(read.status, 200);
        assert!(read.data()["archivedAt"].is_string());
        // And the listing it gets is its own row, still — the id a restore needs.
        let listing = harness.get_as(&key, "/api/v1/workspaces").await;
        assert_eq!(listing.data().as_array().map(Vec::len), Some(1));

        let restored = harness
            .post_as(
                &key,
                &format!("/api/v1/workspaces/{}/restore", harness.bare_workspace),
                serde_json::json!({}),
            )
            .await;
        assert_eq!(restored.status, 200);

        // But not the team-wide setting, even for the workspace it is pinned to.
        let refused = harness
            .post_as(
                &key,
                &format!("/api/v1/workspaces/{}/default", harness.bare_workspace),
                serde_json::json!({}),
            )
            .await;
        assert_eq!(refused.status, 403);
        assert_eq!(refused.error_type().as_deref(), Some("forbidden_scope"));
        assert!(
            refused.body()["error"]["message"]
                .as_str()
                .unwrap_or_default()
                .contains("pinned"),
            "the message must say what is refusing, not blame a role the key does not have"
        );
        assert_eq!(
            listed(&harness).await[&harness.workspace.to_string()]["isDefault"],
            serde_json::json!(true),
            "and the refusal changed nothing"
        );
    }

    #[tokio::test]
    async fn an_archived_workspace_refuses_new_work_and_still_lets_the_customer_stop_things() {
        // The request-time guard, and its carve-outs: a guard that blocks stopping things traps
        // the customer.
        let harness = Harness::new().await;
        assert_eq!(
            harness
                .post_empty(&format!(
                    "/api/v1/workspaces/{}/archive",
                    harness.bare_workspace
                ))
                .await
                .status,
            200
        );

        let created = harness
            .post(
                "/api/v1/automations",
                serde_json::json!({ "name": "Into the archive", "workspaceId": harness.bare_workspace }),
            )
            .await;
        assert_eq!(
            created.status, 409,
            "an archived brand takes no new cadences"
        );

        // The fixture's automation is in the default workspace, so archive that one too; it is
        // the last active one by then.
        assert_eq!(
            harness
                .post_empty(&format!("/api/v1/workspaces/{}/archive", harness.workspace))
                .await
                .status,
            200
        );
        let launch = harness
            .post_empty(&format!(
                "/api/v1/automations/{}/launch",
                harness.automation
            ))
            .await;
        assert_eq!(
            launch.status, 409,
            "launching would fill the calendar of a brand that was archived first"
        );

        // And the carve-outs. Generating reaches no audience and refusing it would strand the
        // automation in `generating`; cancelling is the one call that settles it.
        let generate = harness
            .post_empty(&format!(
                "/api/v1/automations/{}/generate",
                harness.automation
            ))
            .await;
        assert_eq!(
            generate.status, 202,
            "a suggestion nobody reads beats a run nothing can move"
        );
        let cancel = harness
            .post_empty(&format!(
                "/api/v1/automations/{}/cancel",
                harness.automation
            ))
            .await;
        assert_eq!(
            cancel.status, 200,
            "a guard that blocks stopping things traps the customer"
        );
    }
}
