//! `POST /videos/bulk` and `GET /videos/bulk/{id}`: up to 100 prompts from a CSV or JSON rows.
//!
//! Every row is checked first and a bad row creates nothing; the answer names every bad row.
//! A row with `schedule_at` and `accounts` is posted when its video is ready.

use std::collections::BTreeMap;

use axum::extract::{FromRequest, Multipart, Request, State};
use axum::http::HeaderMap;
use axum::response::Response;
use chrono::{DateTime, NaiveDateTime, Utc};
use looptake_agent::VideoLength;
use looptake_core::{Format, UsageKind};
use looptake_db::creations::{CreationSchedule, KIND_PROMPT, NewCreation, ScheduleTarget};
use serde_json::{Value, json};

use crate::envelope::{accepted, ok};
use crate::error::{ApiError, RowRejection};
use crate::extract::{Auth, Id, Paid, Scoped};
use crate::idempotency::{Claim, claim, enveloped};
use crate::routes::common;
use crate::routes::v1::videos;
use crate::state::AppState;

pub const MAX_BULK_ROWS: usize = 100;
const MAX_BULK_BYTES: usize = 512 * 1024;

/// The request, however it arrived.
#[derive(Debug, Default, serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Bulk {
    pub csv: Option<String>,
    pub rows: Option<Vec<BTreeMap<String, Value>>>,
    pub workspace_id: Option<looptake_core::WorkspaceId>,
    /// The zone a `schedule_at` without an offset is read in. Default UTC.
    pub timezone: Option<String>,
    /// Check the rows and create nothing.
    pub validate_only: Option<bool>,
    /// B-roll cutaways for each row with a voice that names none itself. Batch-wide because the
    /// web form sets it once for a whole CSV.
    pub broll: Option<u8>,
}

/// One row, as text, keyed by a normalised column name.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RawRow {
    pub line: usize,
    pub cells: BTreeMap<&'static str, String>,
}

/// A row that passed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BulkRow {
    pub line: usize,
    pub prompt: String,
    pub length: VideoLength,
    pub format: Option<Format>,
    pub voice: Option<String>,
    pub language: Option<String>,
    pub schedule_at: Option<DateTime<Utc>>,
    pub accounts: Vec<String>,
    pub made_for_kids: Option<bool>,
    /// The row's own `broll`; `None` leaves it to the batch's.
    pub broll: Option<u8>,
}

impl BulkRow {
    /// The cutaways this row's video asks for: its own count, else the batch's when it has a
    /// voice. A batch default skips a row without one rather than failing it, so one CSV can mix
    /// voiced and silent rows.
    #[must_use]
    pub fn cutaways(&self, batch: u8) -> u8 {
        self.broll
            .unwrap_or(if self.voice.is_some() { batch } else { 0 })
    }
}

/// The column a header names, in any common spelling.
fn column(name: &str) -> Option<&'static str> {
    let key: String = name
        .trim()
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .collect::<String>()
        .to_ascii_lowercase();
    Some(match key.as_str() {
        "prompt" => "prompt",
        "length" => "length",
        "format" => "format",
        "scheduleat" | "scheduledtime" | "scheduledat" | "schedule" => "schedule_at",
        "accounts" | "account" => "accounts",
        "voice" => "voice",
        "language" => "language",
        "madeforkids" => "made_for_kids",
        "broll" => "broll",
        _ => return None,
    })
}

fn row_error(line: usize, reason: impl Into<String>) -> RowRejection {
    RowRejection {
        line,
        reason: reason.into(),
    }
}

/// Read a CSV into rows. The header must name `prompt`.
///
/// # Errors
///
/// The rows that cannot be read, or one rejection for the file.
pub fn rows_from_csv(text: &str) -> Result<Vec<RawRow>, Vec<RowRejection>> {
    let records = crate::csv::read(text, MAX_BULK_ROWS + 1).map_err(|error| {
        if error.reason == crate::csv::TOO_MANY_RECORDS {
            vec![row_error(error.line, "more than 100 rows; split the file")]
        } else {
            vec![row_error(error.line, error.reason)]
        }
    })?;
    let Some(header) = records.first() else {
        return Err(vec![row_error(1, "the file is empty")]);
    };
    let mut names = Vec::with_capacity(header.fields.len());
    for field in &header.fields {
        match column(field) {
            Some(name) => names.push(name),
            None if field.trim().is_empty() => names.push(""),
            None => {
                return Err(vec![row_error(
                    header.line,
                    format!(
                        "unknown column `{}`; use prompt, length, format, schedule_at, accounts, voice, language, made_for_kids, broll",
                        field.trim().chars().take(40).collect::<String>()
                    ),
                )]);
            }
        }
    }
    if !names.contains(&"prompt") {
        return Err(vec![row_error(
            header.line,
            "the header needs a `prompt` column",
        )]);
    }
    Ok(records[1..]
        .iter()
        .filter(|record| record.fields.iter().any(|f| !f.trim().is_empty()))
        .map(|record| RawRow {
            line: record.line,
            cells: names
                .iter()
                .zip(&record.fields)
                .filter(|(name, _)| !name.is_empty())
                .map(|(name, value)| (*name, value.trim().to_owned()))
                .collect(),
        })
        .collect())
}

/// JSON rows into the same shape. Arrays (accounts) are joined with spaces.
#[must_use]
pub fn rows_from_json(rows: &[BTreeMap<String, Value>]) -> Vec<RawRow> {
    rows.iter()
        .enumerate()
        .map(|(index, row)| RawRow {
            line: index + 1,
            cells: row
                .iter()
                .filter_map(|(key, value)| {
                    let text = match value {
                        Value::Null => return None,
                        Value::String(s) => s.trim().to_owned(),
                        Value::Array(items) => items
                            .iter()
                            .map(|v| v.as_str().map_or_else(|| v.to_string(), ToOwned::to_owned))
                            .collect::<Vec<_>>()
                            .join(" "),
                        other => other.to_string(),
                    };
                    Some((column(key).unwrap_or("unknown"), text))
                })
                .collect(),
        })
        .collect()
}

fn parse_time(raw: &str, zone: chrono_tz::Tz) -> Option<DateTime<Utc>> {
    if let Ok(at) = DateTime::parse_from_rfc3339(raw) {
        return Some(at.with_timezone(&Utc));
    }
    [
        "%Y-%m-%d %H:%M",
        "%Y-%m-%dT%H:%M",
        "%Y-%m-%d %H:%M:%S",
        "%Y-%m-%dT%H:%M:%S",
    ]
    .iter()
    .find_map(|pattern| NaiveDateTime::parse_from_str(raw, pattern).ok())
    .and_then(|naive| naive.and_local_timezone(zone).earliest())
    .map(|at| at.with_timezone(&Utc))
}

/// Check one row. Every problem in it is reported, joined.
///
/// # Errors
///
/// The row's problems.
pub fn validate_row(
    raw: &RawRow,
    zone: chrono_tz::Tz,
    now: DateTime<Utc>,
) -> Result<BulkRow, RowRejection> {
    let mut problems: Vec<String> = Vec::new();
    let cell = |name: &str| {
        raw.cells
            .get(name)
            .map(String::as_str)
            .filter(|v| !v.is_empty())
    };
    if raw.cells.contains_key("unknown") {
        problems.push("a field this endpoint does not know".to_owned());
    }
    let prompt = cell("prompt").unwrap_or_default().to_owned();
    if prompt.is_empty() {
        problems.push("`prompt` is empty".to_owned());
    } else if prompt.chars().count() > looptake_agent::MAX_PROMPT_CHARS {
        problems.push("`prompt` is over 600 characters".to_owned());
    }
    let length = match cell("length") {
        None => VideoLength::S30,
        Some(raw) => VideoLength::parse(raw).unwrap_or_else(|| {
            problems.push("`length` must be 15s, 30s or 60s".to_owned());
            VideoLength::S30
        }),
    };
    let format = videos::prompt_format(cell("format")).unwrap_or_else(|_| {
        problems.push("`format` must be auto or a deck format".to_owned());
        None
    });
    let voice = videos::voice(cell("voice")).unwrap_or_else(|_| {
        problems.push("`voice` is not a valid voice id".to_owned());
        None
    });
    let language = common::language(cell("language")).unwrap_or_else(|_| {
        problems.push("`language` is not supported".to_owned());
        None
    });
    let schedule_at = cell("schedule_at").and_then(|raw| {
        let at = parse_time(raw, zone);
        match at {
            None => problems
                .push("`schedule_at` must be ISO 8601, like 2026-11-02T09:00:00Z".to_owned()),
            Some(at) if at <= now => problems.push("`schedule_at` is in the past".to_owned()),
            Some(_) => {}
        }
        at
    });
    let accounts: Vec<String> = cell("accounts").map_or_default(|raw| {
        raw.split([' ', ',', ';', '|'])
            .map(str::trim)
            .filter(|t| !t.is_empty())
            .map(str::to_ascii_lowercase)
            .collect()
    });
    if schedule_at.is_some() == accounts.is_empty() {
        problems.push("`schedule_at` and `accounts` go together".to_owned());
    }
    let made_for_kids = match cell("made_for_kids")
        .map(str::to_ascii_lowercase)
        .as_deref()
    {
        None => None,
        Some("true" | "yes" | "1") => Some(true),
        Some("false" | "no" | "0") => Some(false),
        Some(_) => {
            problems.push("`made_for_kids` must be true or false".to_owned());
            None
        }
    };
    let broll = cell("broll").and_then(|raw| {
        // The same check and words as `POST /videos`, as a row problem.
        let checked = raw
            .parse::<u8>()
            .map_err(|_| videos::BROLL_RANGE)
            .and_then(|wanted| videos::broll(Some(wanted), voice.is_some()));
        checked
            .map_err(|reason| problems.push(reason.trim_end_matches('.').to_owned()))
            .ok()
    });
    if problems.is_empty() {
        Ok(BulkRow {
            line: raw.line,
            prompt,
            length,
            format,
            voice,
            language,
            schedule_at,
            accounts,
            made_for_kids,
            broll,
        })
    } else {
        Err(row_error(raw.line, problems.join("; ")))
    }
}

/// Resolve a row's account tokens: an account id, a network name (`tiktok`) for every connected
/// `ViceVox` account on it, or `vicevox` for every connected account. Each account's network must
/// take the row's length and frame.
fn resolve_targets(
    row: &BulkRow,
    connected: &[looptake_db::accounts::SocialAccount],
) -> Result<Vec<ScheduleTarget>, String> {
    let mut targets: Vec<ScheduleTarget> = Vec::new();
    for token in &row.accounts {
        let matched: Vec<&looptake_db::accounts::SocialAccount> = connected
            .iter()
            .filter(|a| {
                token == common::VICEVOX
                    || a.vicevox_platform == *token
                    || a.id.to_string() == *token
            })
            .collect();
        if matched.is_empty() {
            return Err(format!(
                "no connected account matches `{}`",
                token.chars().take(40).collect::<String>()
            ));
        }
        for account in matched {
            // The video's length and frame are known now, so a network that refuses them refuses
            // the row before anything is spent.
            let limits = looptake_core::NetworkLimits::of(&account.vicevox_platform);
            limits
                .validate_duration(row.length.seconds())
                .and_then(|()| {
                    row.format.map_or(Ok(()), |format| {
                        limits.validate_ratio(format.default_ratio())
                    })
                })
                .map_err(|violation| violation.to_string())?;
            if !targets.iter().any(|t| t.account_id == account.id) {
                targets.push(ScheduleTarget {
                    account_id: account.id,
                });
            }
        }
    }
    Ok(targets)
}

async fn read_request(request: Request, state: &AppState) -> Result<Bulk, ApiError> {
    let kind = request
        .headers()
        .get(axum::http::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or_default()
        .to_ascii_lowercase();
    if kind.starts_with("multipart/form-data") {
        let mut form = Multipart::from_request(request, state)
            .await
            .map_err(|_| ApiError::Invalid("The multipart body could not be read."))?;
        let mut bulk = Bulk::default();
        while let Some(field) = form
            .next_field()
            .await
            .map_err(|_| ApiError::Invalid("The multipart body could not be read."))?
        {
            let name = field.name().unwrap_or_default().to_owned();
            let text = field
                .text()
                .await
                .map_err(|_| ApiError::Invalid("A multipart field is not UTF-8 text."))?;
            match name.as_str() {
                "file" | "csv" => bulk.csv = Some(text),
                "workspaceId" => {
                    bulk.workspace_id = Some(
                        text.trim()
                            .parse()
                            .map_err(|_| ApiError::Invalid("`workspaceId` is not an id."))?,
                    );
                }
                "timezone" => bulk.timezone = Some(text),
                "broll" => {
                    bulk.broll = Some(
                        text.trim()
                            .parse()
                            .map_err(|_| ApiError::Invalid(videos::BROLL_RANGE))?,
                    );
                }
                "validateOnly" => bulk.validate_only = Some(text.trim() == "true"),
                _ => return Err(ApiError::Invalid("Unknown multipart field; send `file`.")),
            }
        }
        return Ok(bulk);
    }
    let bytes = axum::body::Bytes::from_request(request, state)
        .await
        .map_err(|_| ApiError::Invalid("The body could not be read."))?;
    if bytes.len() > MAX_BULK_BYTES {
        return Err(ApiError::Invalid("The file is over 512 KB."));
    }
    if kind.starts_with("text/csv") {
        let text = String::from_utf8(bytes.to_vec())
            .map_err(|_| ApiError::Invalid("The CSV is not UTF-8."))?;
        return Ok(Bulk {
            csv: Some(text),
            ..Bulk::default()
        });
    }
    serde_json::from_slice(&bytes).map_err(|_| {
        ApiError::Invalid(
            "Send JSON `{ rows }` or `{ csv }`, a text/csv body, or a multipart `file`.",
        )
    })
}

pub async fn create(
    State(state): State<AppState>,
    auth: Paid<crate::extract::GenerationsWrite>,
    headers: HeaderMap,
    request: Request,
) -> Result<Response, ApiError> {
    let body = read_request(request, &state).await?;
    let fingerprint = serde_json::to_value(&body).unwrap_or(Value::Null);
    let receipt = match claim(&state, &auth, &headers, "POST /videos/bulk", &fingerprint).await? {
        Claim::Replay(response) => return Ok(response),
        Claim::Claimed(receipt) => Some(receipt),
        Claim::Absent => None,
    };
    let outcome = start(&state, &auth, body).await;
    match (&outcome, &receipt) {
        (Err(_), Some(receipt)) => receipt.release(&state, &auth).await,
        (Ok(value), Some(receipt)) => receipt.settle(&state, &auth, 202, &enveloped(value)).await,
        _ => {}
    }
    Ok(accepted(outcome?))
}

async fn start(state: &AppState, auth: &Auth, body: Bulk) -> Result<Value, ApiError> {
    let raws = match (&body.csv, &body.rows) {
        (Some(_), Some(_)) => return Err(ApiError::Invalid("Send `csv` or `rows`, not both.")),
        (None, None) => return Err(ApiError::Invalid("`csv` or `rows` is required.")),
        (Some(csv), None) => {
            if csv.len() > MAX_BULK_BYTES {
                return Err(ApiError::Invalid("The file is over 512 KB."));
            }
            rows_from_csv(csv).map_err(|rejected| ApiError::ImportRejected { rows: 0, rejected })?
        }
        (None, Some(rows)) => {
            if rows.len() > MAX_BULK_ROWS {
                return Err(ApiError::Invalid("At most 100 rows. Split the batch."));
            }
            rows_from_json(rows)
        }
    };
    if raws.is_empty() {
        return Err(ApiError::Invalid("There are no rows."));
    }
    // Only the range here: a batch count skips the rows without a voice instead of failing them.
    let batch_broll = videos::broll(body.broll, true).map_err(ApiError::Invalid)?;
    let zone = match body.timezone.as_deref() {
        Some(raw) => common::timezone(raw.trim())?,
        None => chrono_tz::UTC,
    };
    let now = state.clock.now();

    let workspace = common::workspace(state, auth, body.workspace_id).await?;
    common::accepts_new_work(&workspace)?;
    let connected: Vec<looptake_db::accounts::SocialAccount> = if raws
        .iter()
        .any(|r| r.cells.get("accounts").is_some_and(|a| !a.is_empty()))
    {
        state
            .store
            .accounts(
                auth.team,
                workspace.id,
                Some(looptake_core::AccountStatus::Connected),
            )
            .await?
    } else {
        Vec::new()
    };

    let mut rows = Vec::with_capacity(raws.len());
    let mut rejected = Vec::new();
    for raw in &raws {
        match validate_row(raw, zone, now) {
            Ok(row) => match resolve_targets(&row, &connected) {
                Ok(targets) => rows.push((row, targets)),
                Err(reason) => rejected.push(row_error(row.line, reason)),
            },
            Err(rejection) => rejected.push(rejection),
        }
    }
    if !rejected.is_empty() {
        return Err(ApiError::ImportRejected {
            rows: raws.len(),
            rejected,
        });
    }
    if body.validate_only.unwrap_or(false) {
        return Ok(json!({
            "valid": true,
            "total": rows.len(),
            "rows": rows.iter().map(|(row, targets)| json!({
                "line": row.line,
                "prompt": row.prompt,
                "length": row.length.as_str(),
                "format": row.format.map(Format::as_str),
                "scheduleAt": row.schedule_at,
                "accounts": targets.len(),
                "broll": row.cutaways(batch_broll),
            })).collect::<Vec<_>>(),
        }));
    }

    // Stills come with every row only when the team can cover all of them.
    let approval_required = common::initial_approval(&workspace, auth).is_some();
    let sandbox = !auth.reaches_platforms();
    let batch = looptake_core::uuid_v4(state.entropy.as_ref());
    let mut creations: Vec<NewCreation> = rows
        .iter()
        .map(|(row, targets)| {
            NewCreation {
                format: row.format.map(|f| f.as_str().to_owned()),
                language: row.language.clone().unwrap_or_else(|| "en".to_owned()),
                voice: row.voice.clone(),
                kind: KIND_PROMPT.to_owned(),
                source: Some(json!({ "line": row.line })),
                batch_id: Some(batch),
                schedule: row.schedule_at.map(|at| {
                    json!(CreationSchedule {
                        at,
                        timezone: zone.name().to_owned(),
                        targets: targets.clone(),
                        approval_required,
                        sandbox,
                        made_for_kids: row.made_for_kids,
                    })
                }),
                ..NewCreation::prompt(
                    looptake_core::uuid_v4(state.entropy.as_ref()),
                    workspace.id,
                    row.prompt.clone(),
                    i32::try_from(row.length.seconds()).unwrap_or(30),
                    1,
                )
            }
            .with_broll(row.cutaways(batch_broll))
        })
        .collect();
    let costs: Vec<i64> = creations
        .iter()
        .map(|c| {
            videos::micros_per_video(
                c.format.as_deref().and_then(|f| f.parse().ok()),
                VideoLength::from_seconds(c.length_s),
                c.voice.is_some(),
            ) + UsageKind::Broll.cost(u32::from(c.broll()))
        })
        .collect();
    let total: i64 = costs.iter().sum();
    let (_, terms) = common::terms(state, auth.team).await?;
    let reading = state.store.usage_reading(auth.team, &terms).await?;
    let media_allowed = total == 0 || reading.meter.fits(total);
    if !media_allowed && creations.iter().any(|c| c.voice.is_some()) {
        return Err(ApiError::over_budget(reading.period.end));
    }

    let ticket = common::consume(
        state,
        auth.team,
        looptake_db::quotas::QuotaMetric::Generations,
        u32::try_from(creations.len()).unwrap_or(u32::MAX),
        looptake_db::quotas::QuotaMetric::Generations.ceiling(&looptake_core::LIMITS),
        "The team's monthly generation limit has been reached.",
    )
    .await?;
    let reservations = creations
        .drain(..)
        .zip(costs)
        .map(|(mut creation, cost)| {
            creation.media_allowed = media_allowed;
            let micros = if media_allowed { cost } else { 0 };
            creation.reserved_micros = micros;
            let kind = if creation.format.as_deref() == Some(Format::WallOfText.as_str())
                || !media_allowed
            {
                UsageKind::TtsPer15s
            } else {
                UsageKind::Image
            };
            videos::reservation(state, creation, micros, kind, terms)
        })
        .collect();
    let created = common::settle(
        ticket,
        state,
        auth.team,
        state
            .store
            .start_creations(auth.team, reservations)
            .await
            .map_err(ApiError::from),
    )
    .await?;
    if total > 0 && media_allowed {
        common::notify_usage(state, auth.team, workspace.id).await;
    }
    Ok(progress(state, batch, &created))
}

/// `GET /videos/bulk/{id}`.
pub async fn fetch(
    State(state): State<AppState>,
    auth: Scoped<crate::extract::GenerationsRead>,
    Id(id): Id<uuid::Uuid>,
) -> Result<Response, ApiError> {
    let rows = state.store.creation_batch(auth.team, id).await?;
    if rows.is_empty() {
        return Err(ApiError::NotFound);
    }
    Ok(ok(progress(&state, id, &rows)))
}

/// A batch's counts and its rows.
#[must_use]
pub fn progress(
    state: &AppState,
    batch: uuid::Uuid,
    rows: &[looptake_db::creations::Creation],
) -> Value {
    let count = |status: &str| rows.iter().filter(|r| r.status == status).count();
    let total = rows.len();
    let sum: i64 = rows.iter().map(|r| i64::from(r.progress)).sum();
    let average = if total == 0 {
        0
    } else {
        sum / i64::try_from(total).unwrap_or(1)
    };
    let done = count("ready") + count("failed");
    json!({
        "batchId": batch,
        "total": total,
        "queued": count("queued"),
        "running": count("running"),
        "ready": count("ready"),
        "failed": count("failed"),
        "progress": average,
        "done": done == total,
        "statusUrl": state.api_url(&format!("/videos/bulk/{batch}")),
        "videos": rows.iter().map(|row| json!({
            "id": row.id,
            "line": row.source.as_ref().and_then(|s| s.get("line")).cloned(),
            "prompt": row.prompt,
            "status": row.status,
            "stage": row.stage,
            "progress": row.progress,
            "viralScore": row.viral_score,
            "outputs": row.outputs,
            "scheduleAt": row.schedule.as_ref().and_then(|s| s.get("at")).cloned(),
            "error": row.error,
        })).collect::<Vec<_>>(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::Harness;

    #[test]
    fn every_length_and_format_a_row_can_ask_for_fits_every_network() {
        // `resolve_targets` checks each account's network, so a new length or format that one
        // network refuses becomes a row error rather than a failed post.
        for network in looptake_core::ACCOUNT_NETWORKS {
            let limits = looptake_core::NetworkLimits::of(network);
            for length in [VideoLength::S15, VideoLength::S30, VideoLength::S60] {
                limits
                    .validate_duration(length.seconds())
                    .unwrap_or_else(|error| panic!("{network}: {error}"));
            }
            for format in looptake_agent::PROMPT_FORMATS {
                limits
                    .validate_ratio(format.default_ratio())
                    .unwrap_or_else(|error| panic!("{network}: {error}"));
            }
        }
    }

    fn now() -> DateTime<Utc> {
        DateTime::parse_from_rfc3339("2026-10-14T00:00:00Z")
            .map_or_default(|t| t.with_timezone(&Utc))
    }

    #[test]
    fn a_csv_with_any_header_spelling_reads() {
        let rows = rows_from_csv(
            "Prompt,Length,Schedule At,accounts\r\n\"Three tips, fast\",15s,2026-11-02 09:00,tiktok\r\n,,,\r\nSecond,,,\r\n",
        )
        .expect("rows");
        assert_eq!(rows.len(), 2, "blank rows are skipped");
        assert_eq!(rows[0].line, 2);
        assert_eq!(rows[0].cells["prompt"], "Three tips, fast");
        assert_eq!(rows[0].cells["schedule_at"], "2026-11-02 09:00");
        let row = validate_row(&rows[0], chrono_tz::Europe::Lisbon, now()).expect("valid");
        assert_eq!(row.length, VideoLength::S15);
        assert_eq!(row.accounts, vec!["tiktok"]);
        assert_eq!(
            row.schedule_at.map(|t| t.to_rfc3339()),
            Some("2026-11-02T09:00:00+00:00".to_owned()),
            "Lisbon is UTC in November"
        );
    }

    #[test]
    fn a_bad_header_names_the_column() {
        let error = rows_from_csv("prompt,colour\r\nx,red\r\n").expect_err("refused");
        assert!(error[0].reason.contains("unknown column `colour`"));
        let error = rows_from_csv("length\r\n15s\r\n").expect_err("refused");
        assert!(error[0].reason.contains("`prompt` column"));
    }

    #[test]
    fn every_problem_in_a_row_is_reported() {
        let raw = RawRow {
            line: 7,
            cells: BTreeMap::from([
                ("prompt", String::new()),
                ("length", "45s".to_owned()),
                ("format", "talkinghead".to_owned()),
                ("schedule_at", "2020-01-01T00:00:00Z".to_owned()),
                ("made_for_kids", "maybe".to_owned()),
            ]),
        };
        let error = validate_row(&raw, chrono_tz::UTC, now()).expect_err("refused");
        assert_eq!(error.line, 7);
        for needle in [
            "`prompt` is empty",
            "`length`",
            "`format`",
            "in the past",
            "go together",
            "`made_for_kids`",
        ] {
            assert!(error.reason.contains(needle), "{needle}: {}", error.reason);
        }
    }

    #[test]
    fn json_rows_take_arrays_for_accounts() {
        let rows = rows_from_json(&[BTreeMap::from([
            ("prompt".to_owned(), json!("Hi")),
            ("scheduleAt".to_owned(), json!("2026-12-01T10:00:00Z")),
            ("accounts".to_owned(), json!(["tiktok", "YouTube"])),
            ("madeForKids".to_owned(), json!(false)),
        ])]);
        let row = validate_row(&rows[0], chrono_tz::UTC, now()).expect("valid");
        assert_eq!(row.accounts, vec!["tiktok", "youtube"]);
        assert_eq!(row.made_for_kids, Some(false));
    }

    fn cells(pairs: &[(&'static str, &str)]) -> RawRow {
        RawRow {
            line: 3,
            cells: pairs
                .iter()
                .map(|(name, value)| (*name, (*value).to_owned()))
                .collect(),
        }
    }

    #[test]
    fn a_broll_cell_is_checked_with_the_words_post_videos_uses() {
        let header = rows_from_csv("prompt,voice,B-roll\r\nx,nova,1\r\n").expect("rows");
        assert_eq!(header[0].cells["broll"], "1", "any spelling of the column");
        for (row, reason) in [
            (
                cells(&[("prompt", "x"), ("voice", "nova"), ("broll", "3")]),
                "`broll` must be 0, 1 or 2",
            ),
            (
                cells(&[("prompt", "x"), ("voice", "nova"), ("broll", "two")]),
                "`broll` must be 0, 1 or 2",
            ),
            (
                cells(&[("prompt", "x"), ("broll", "1")]),
                "`broll` needs a `voice`: each cutaway plays under a spoken sentence",
            ),
        ] {
            let error = validate_row(&row, chrono_tz::UTC, now()).expect_err("refused");
            assert_eq!(error.reason, reason);
        }
    }

    #[test]
    fn a_rows_own_broll_wins_and_the_batch_default_needs_a_voice() {
        let valid = |pairs: &[(&'static str, &str)]| {
            validate_row(&cells(pairs), chrono_tz::UTC, now()).expect("valid")
        };
        assert_eq!(
            valid(&[("prompt", "x"), ("voice", "nova"), ("broll", "2")]).cutaways(1),
            2
        );
        assert_eq!(
            valid(&[("prompt", "x"), ("voice", "nova"), ("broll", "0")]).cutaways(2),
            0,
            "a row can turn the batch's off"
        );
        assert_eq!(valid(&[("prompt", "x"), ("voice", "nova")]).cutaways(2), 2);
        assert_eq!(
            valid(&[("prompt", "x")]).cutaways(2),
            0,
            "a silent row skips the batch's"
        );
    }

    #[tokio::test]
    async fn broll_is_held_per_video_from_the_row_or_the_batch() {
        let harness = Harness::new().await;
        let response = harness
            .post(
                "/api/v1/videos/bulk",
                json!({
                    "workspaceId": harness.bare_workspace,
                    "broll": 1,
                    "rows": [
                        {"prompt": "Cold brew in a jar", "length": "15s", "voice": "nova", "broll": 2},
                        {"prompt": "Three runner mistakes", "length": "15s", "voice": "nova"},
                        {"prompt": "A silent one", "length": "15s", "format": "walloftext"},
                    ],
                }),
            )
            .await;
        assert_eq!(response.status, 202, "{:?}", response.body());
        let cutaway = UsageKind::Broll.cost(1);
        let voiced = UsageKind::Image.cost(1)
            + UsageKind::Music.cost(1)
            + UsageKind::TtsPer15s.cost(UsageKind::tts_units_for_seconds(15));
        let ledger = harness.store.usage_rows();
        for (video, (cutaways, micros)) in response.data()["videos"]
            .as_array()
            .expect("videos")
            .iter()
            .zip([(2, voiced + 2 * cutaway), (1, voiced + cutaway), (0, 0)])
        {
            let id: uuid::Uuid = video["id"].as_str().expect("id").parse().expect("uuid");
            let (reserved, broll) = harness
                .store
                .with_creation(id, |row| (row.reserved_micros, row.broll()))
                .expect("the row");
            assert_eq!(broll, cutaways, "{video}");
            assert_eq!(reserved, micros, "{video}");
            let held: i64 = ledger
                .iter()
                .filter(|entry| entry.ref_id == Some(id))
                .map(|entry| entry.micros)
                .sum();
            assert_eq!(
                held,
                looptake_core::charge_micros(micros),
                "each video holds its own: {video}"
            );
        }
    }

    #[tokio::test]
    async fn a_bad_batch_broll_is_refused_and_validate_only_shows_each_rows() {
        let harness = Harness::new().await;
        let rows = json!([
            {"prompt": "Cold brew", "voice": "nova"},
            {"prompt": "No voice"},
        ]);
        let refused = harness
            .post(
                "/api/v1/videos/bulk",
                json!({ "workspaceId": harness.bare_workspace, "rows": rows, "broll": 3 }),
            )
            .await;
        assert_eq!(refused.status, 400, "{:?}", refused.body());
        assert_eq!(refused.message(), "`broll` must be 0, 1 or 2.");

        let checked = harness
            .post(
                "/api/v1/videos/bulk",
                json!({
                    "workspaceId": harness.bare_workspace,
                    "rows": rows,
                    "broll": 2,
                    "validateOnly": true,
                }),
            )
            .await;
        assert_eq!(checked.status, 202, "{:?}", checked.body());
        assert_eq!(checked.data()["rows"][0]["broll"], 2);
        assert_eq!(checked.data()["rows"][1]["broll"], 0);
    }

    #[tokio::test]
    async fn a_csv_makes_a_batch_with_progress() {
        let harness = Harness::new().await;
        let csv = "prompt,length,format\r\nCold brew in a jar,15s,walloftext\r\nThree runner mistakes,30s,walloftext\r\n";
        let response = harness
            .post(
                "/api/v1/videos/bulk",
                json!({ "workspaceId": harness.bare_workspace, "csv": csv }),
            )
            .await;
        assert_eq!(response.status, 202, "{:?}", response.body());
        let data = response.data();
        assert_eq!(data["total"], 2);
        assert_eq!(data["queued"], 2);
        assert_eq!(data["done"], false);
        let batch = data["batchId"].as_str().expect("batch").to_owned();
        let jobs = harness
            .store
            .queued_jobs()
            .into_iter()
            .filter(|(_, job)| job.kind == crate::jobs::VIDEO_CREATE)
            .count();
        assert_eq!(jobs, 2);

        let fetched = harness.get(&format!("/api/v1/videos/bulk/{batch}")).await;
        assert_eq!(fetched.status, 200);
        assert_eq!(
            fetched.data()["videos"][1]["prompt"],
            "Three runner mistakes"
        );
        let missing = harness
            .get("/api/v1/videos/bulk/0b8e7d64-4a0b-4d84-9a52-2b52a7b3c001")
            .await;
        assert_eq!(missing.status, 404);
    }

    #[tokio::test]
    async fn one_bad_row_creates_nothing_and_validate_only_creates_nothing() {
        let harness = Harness::new().await;
        let response = harness
            .post(
                "/api/v1/videos/bulk",
                json!({
                    "workspaceId": harness.bare_workspace,
                    "rows": [{"prompt": "Fine"}, {"prompt": "", "length": "9s"}],
                }),
            )
            .await;
        assert_eq!(response.status, 400, "{:?}", response.body());
        let text = response.body().to_string();
        assert!(text.contains("`prompt` is empty"), "{text}");
        let checked = harness
            .post(
                "/api/v1/videos/bulk",
                json!({
                    "workspaceId": harness.bare_workspace,
                    "rows": [{"prompt": "Fine"}],
                    "validateOnly": true,
                }),
            )
            .await;
        assert_eq!(checked.status, 202, "{:?}", checked.body());
        assert_eq!(checked.data()["valid"], true);
        let jobs = harness
            .store
            .queued_jobs()
            .into_iter()
            .filter(|(_, job)| job.kind == crate::jobs::VIDEO_CREATE)
            .count();
        assert_eq!(jobs, 0);
    }

    #[tokio::test]
    async fn an_unknown_account_is_a_row_error() {
        let harness = Harness::new().await;
        let response = harness
            .post(
                "/api/v1/videos/bulk",
                json!({
                    "workspaceId": harness.bare_workspace,
                    "rows": [{"prompt": "Hi", "scheduleAt": "2030-01-01T00:00:00Z", "accounts": "instagram"}],
                }),
            )
            .await;
        assert_eq!(response.status, 400, "{:?}", response.body());
        assert!(
            response
                .body()
                .to_string()
                .contains("no connected account matches")
        );
    }
}
