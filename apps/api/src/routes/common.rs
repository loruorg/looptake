//! What every route module needs: the shared query shapes, workspace resolution, quota checks and
//! the row-to-JSON views.
//!
//! Views use `serde_json::json!` rather than derived structs, so a schema change cannot silently
//! change the published response shape.

use looptake_core::{Format, Platform, Quota, TeamId, WorkspaceId};
use looptake_db::quotas::QuotaMetric;

use crate::error::ApiError;
use crate::extract::Auth;
use crate::state::AppState;

/// `page` and `limit`, as every listing takes them.
#[derive(Debug, Clone, Copy, Default, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PageQuery {
    pub page: Option<u32>,
    pub limit: Option<u32>,
}

impl PageQuery {
    /// Clamped by `looptake-db`, which owns the bounds: 1-based pages, 1..=100 rows.
    #[must_use]
    pub fn page(self) -> looptake_db::Page {
        looptake_db::Page::new(self.page, self.limit)
    }
}

/// Resolve which workspace a request acts on.
///
/// The order is the published one: the `workspaceId` parameter, then the key's own pin, then the
/// team's default workspace. A named workspace that belongs to another tenant is a `404`, because
/// any other answer confirms the id is real.
///
/// With no default (for example, after archiving it) the answer is `invalid_input` naming
/// `workspaceId`, not `404`: the request named nothing that could be missing. A team with no
/// workspaces gets the same answer.
///
/// # Errors
///
/// [`ApiError::NotFound`] when the id names another tenant's workspace or when a pinned key names
/// a different one. [`ApiError::Invalid`] when nothing was named and the team has no default.
pub async fn workspace(
    state: &AppState,
    auth: &Auth,
    requested: Option<WorkspaceId>,
) -> Result<looptake_db::workspaces::Workspace, ApiError> {
    match auth.resolve_workspace(requested)? {
        Some(id) => Ok(state.store.workspace(auth.team, id).await?),
        // A member limited to some workspaces gets the default when it is theirs, else their first.
        None if auth.workspaces.is_some() => {
            let assigned = auth.workspaces.as_deref().unwrap_or_default();
            let default = state.store.default_workspace(auth.team).await?;
            if let Some(row) = default.filter(|row| assigned.contains(&row.id)) {
                return Ok(row);
            }
            let first = assigned.first().copied().ok_or(ApiError::NotFound)?;
            Ok(state.store.workspace(auth.team, first).await?)
        }
        None => state
            .store
            .default_workspace(auth.team)
            .await?
            .ok_or(ApiError::Invalid(
                "This team has no default workspace, so `workspaceId` is required. Name one, or \
                 set a default with POST /workspaces/{id}/default.",
            )),
    }
}

/// Refuse an archived workspace the work it can no longer do.
///
/// A request-time pre-flight; the worker's publish and launch guards are the real lock. Refusing
/// here stops the customer paying for work that would be withheld later.
///
/// Called by everything that schedules work or spends money in a named workspace: `POST /posts`,
/// `POST /content/{format}`, `POST /influencers`, `POST /influencers/{id}/videos`,
/// `POST /automations` and `POST /automations/{id}/launch`.
///
/// Not called by reads, by anything that stops work (cancel, delete, archive, restore), by consent
/// records, or by free preparation such as generate, analyze and assets.
///
/// # Errors
///
/// [`ApiError::Conflict`] naming the way back: the credential is fine and the state is reversible.
pub fn accepts_new_work(workspace: &looptake_db::workspaces::Workspace) -> Result<(), ApiError> {
    if workspace.is_active() {
        return Ok(());
    }
    tracing::info!(
        workspace = %workspace.id,
        "refused new work in an archived workspace"
    );
    Err(ApiError::Conflict(
        "This workspace is archived, so no new work can be scheduled in it. Posts already in its \
         calendar are withheld rather than cancelled and will publish if it is restored. Restore \
         it with POST /workspaces/{id}/restore.",
    ))
}

/// The only key `selectedAccounts` and `perPlatform` take: every account is a `ViceVox` account.
pub const VICEVOX: &str = "vicevox";

/// The refusal for a `selectedAccounts` key other than [`VICEVOX`].
pub const SELECTED_ACCOUNTS_VICEVOX_ONLY: &str = "`selectedAccounts` takes only the `vicevox` key. \
     Connect the account through ViceVox in Accounts, then select it under `vicevox`.";

/// The refusal for a `perPlatform` key other than [`VICEVOX`].
pub const PER_PLATFORM_VICEVOX_ONLY: &str = "`perPlatform` takes only the `vicevox` key. Connect \
     the account through ViceVox in Accounts, then write its words under `vicevox`.";

/// The `vicevox` entry of a `selectedAccounts` or `perPlatform` map, refusing any other key.
///
/// # Errors
///
/// [`ApiError::Invalid`] with `refusal` when the map has a key other than [`VICEVOX`].
pub fn vicevox_entry<'a, V>(
    map: &'a std::collections::BTreeMap<String, V>,
    refusal: &'static str,
) -> Result<Option<&'a V>, ApiError> {
    if map.keys().any(|key| key != VICEVOX) {
        return Err(ApiError::Invalid(refusal));
    }
    Ok(map.get(VICEVOX))
}

/// Check an automation's `selectedAccounts`: `{"vicevox": [account ids]}`.
///
/// Stored as sent, because the worker reads the same JSON when it schedules each post.
///
/// # Errors
///
/// [`ApiError::Invalid`] for another shape or another key.
pub fn selected_accounts_json(value: &serde_json::Value) -> Result<(), ApiError> {
    let map: std::collections::BTreeMap<String, Vec<looptake_core::AccountId>> =
        serde_json::from_value(value.clone()).map_err(|_| {
            ApiError::Invalid("`selectedAccounts` must map `vicevox` to a list of account ids.")
        })?;
    vicevox_entry(&map, SELECTED_ACCOUNTS_VICEVOX_ONLY).map(|_| ())
}

/// The first day of the current billing period.
///
/// The calendar month, not the subscription anniversary, so quotas reset predictably.
#[must_use]
pub fn period_start(clock: &dyn looptake_core::Clock) -> chrono::NaiveDate {
    use chrono::Datelike as _;
    let today = clock.now().date_naive();
    chrono::NaiveDate::from_ymd_opt(today.year(), today.month(), 1).unwrap_or(today)
}

/// Units of a monthly quota that have been taken and not yet earned.
///
/// The quota is taken before the usage is reserved, so a later failure (such as a 402) must give
/// the units back. [`consume`] returns this ticket; `#[must_use]` makes sure it is settled.
#[must_use = "a quota ticket must be settled: `common::settle(ticket, …, outcome)` gives the units \
              back when the work failed and keeps them when it did not"]
#[derive(Debug)]
pub struct QuotaTicket {
    metric: QuotaMetric,
    wanted: u32,
    /// The period the units came from, stored so a request across a month boundary returns them
    /// to the right counter.
    period: chrono::NaiveDate,
}

impl QuotaTicket {
    /// Give the units back.
    ///
    /// Best effort: a failure here must not replace the caller's error with a 500. It is logged.
    pub async fn release(self, state: &AppState, team: TeamId) {
        if let Err(error) = state
            .store
            .release_quota(team, self.period, self.metric, self.wanted)
            .await
        {
            tracing::warn!(
                %error,
                metric = self.metric.as_str(),
                wanted = self.wanted,
                "could not return a plan quota after the work it was taken for failed"
            );
        }
    }

    /// Keep them: the work they were taken for happened.
    pub const fn keep(self) {}
}

/// Take `wanted` units of a monthly quota, or refuse with `429 quota_exceeded`.
///
/// This is an abuse limit refusing (clears next month), distinct from the plan's usage refusing
/// (`402`). The [`QuotaTicket`] it returns must be settled — see the type.
pub async fn consume(
    state: &AppState,
    team: TeamId,
    metric: QuotaMetric,
    wanted: u32,
    limit: Quota,
    exhausted: &'static str,
) -> Result<QuotaTicket, ApiError> {
    let period = period_start(state.clock.as_ref());
    match state
        .store
        .consume_quota(team, period, metric, wanted, limit)
        .await
    {
        Ok(_) => Ok(QuotaTicket {
            metric,
            wanted,
            period,
        }),
        Err(looptake_db::DbError::QuotaExhausted { .. }) => Err(ApiError::QuotaLimit(exhausted)),
        Err(error) => Err(error.into()),
    }
}

/// Take the one unit of usage quota that saving a piece of `format` costs, or refuse with `429`.
///
/// Turbo posts and content pieces are separate pools; the format picks exactly one. The unit is
/// taken at accept, never at generate (generating is unlimited). Metric, ceiling and message are
/// chosen together here so a call site cannot mismatch them.
///
/// The [`QuotaTicket`] it returns must be settled — see the type.
pub async fn consume_saved_post(
    state: &AppState,
    team: TeamId,
    format: Format,
    limits: &looptake_core::Limits,
) -> Result<QuotaTicket, ApiError> {
    let (metric, exhausted) = if format.is_turbo() {
        (
            QuotaMetric::TurboPosts,
            "The team's monthly Turbo post limit has been reached.",
        )
    } else {
        (
            QuotaMetric::ContentPieces,
            "The team's monthly content limit has been reached.",
        )
    };
    // The ceiling comes from the metric, the same pairing `GET /me` shows as `usage`.
    consume(state, team, metric, 1, metric.ceiling(limits), exhausted).await
}

/// Keep the units if `outcome` succeeded, give them back if it did not.
///
/// Written once so every metered endpoint handles the error arm the same way.
pub async fn settle<T>(
    ticket: QuotaTicket,
    state: &AppState,
    team: TeamId,
    outcome: Result<T, ApiError>,
) -> Result<T, ApiError> {
    match outcome {
        Ok(value) => {
            ticket.keep();
            Ok(value)
        }
        Err(error) => {
            ticket.release(state, team).await;
            Err(error)
        }
    }
}

/// What the team may use now: its plan's limits, or none with billing off.
///
/// # Errors
///
/// The store's.
pub async fn allowance(
    state: &AppState,
    team: TeamId,
) -> Result<looptake_core::Allowance, ApiError> {
    let loaded = state.store.subscription(team).await?;
    Ok(loaded.allowance(state.billing.mode(), state.clock.now()))
}

/// The meter's terms for the team now, with the allowance they came from.
///
/// # Errors
///
/// The store's.
pub async fn terms(
    state: &AppState,
    team: TeamId,
) -> Result<(looptake_core::Allowance, looptake_db::usage::Terms), ApiError> {
    let allowance = allowance(state, team).await?;
    let terms = looptake_db::usage::Terms::of(&allowance);
    Ok((allowance, terms))
}

/// Refuse a language-model feature before it runs when the period's budget is used up: `402`.
///
/// The receipt is known only after the call, so the check is "anything left"; the call is then
/// recorded at its receipt by [`record_language_model`].
///
/// # Errors
///
/// [`ApiError::UsageLimit`] when nothing is left; the store's.
pub async fn require_usage(state: &AppState, team: TeamId) -> Result<(), ApiError> {
    let (_, terms) = terms(state, team).await?;
    let reading = state.store.usage_reading(team, &terms).await?;
    if reading.meter.left() == Some(0) {
        return Err(ApiError::over_budget(reading.period.end));
    }
    Ok(())
}

/// Record a language-model feature that has run, at its receipt. `calls` is how many model calls
/// answered; none records nothing.
///
/// Returns the micro-USD recorded. Failures are logged, not returned: the provider has been paid,
/// and an error would invite a retry that pays it twice.
pub async fn record_language_model(
    state: &AppState,
    team: TeamId,
    feature: &'static str,
    receipt_usd: f64,
    calls: u32,
) -> i64 {
    if calls == 0 {
        return 0;
    }
    let micros = looptake_core::micros_for_usd(receipt_usd);
    let usage = looptake_db::usage::NewUsage::new(
        looptake_core::uuid_v4(state.entropy.as_ref()),
        looptake_core::UsageKind::LanguageModel,
        looptake_core::Lane::Metered,
        micros,
        None,
        feature,
    );
    let recorded = match terms(state, team).await {
        Ok((_, terms)) => state.store.record_usage(team, &terms, &usage).await,
        Err(error) => {
            tracing::warn!(%error, feature, "could not read the allowance for a language-model call");
            return 0;
        }
    };
    match recorded {
        Ok(moved) => moved.entry.micros,
        Err(error) => {
            tracing::warn!(%error, feature, micros, "could not record a language-model call");
            0
        }
    }
}

/// Send `usage.threshold` when the team's period has reached 80% or 100% of its budget and the
/// webhook has not gone out for that threshold yet. Call after anything that reserves usage.
///
/// Failures are logged, not returned: the reservation already stands.
pub async fn notify_usage(state: &AppState, team: TeamId, workspace: WorkspaceId) {
    let Ok((allowance, terms)) = terms(state, team).await else {
        tracing::warn!("could not read the allowance after a reservation; no usage.threshold");
        return;
    };
    let claimed = match state.store.claim_usage_threshold(team, &terms).await {
        Ok(claimed) => claimed,
        Err(error) => {
            tracing::warn!(%error, "could not claim a usage threshold");
            return;
        }
    };
    let Some((threshold, meter)) = claimed else {
        return;
    };
    let job = crate::jobs::webhook_deliver(
        looptake_core::JobId::generate(state.entropy.as_ref()),
        workspace,
        crate::jobs::USAGE_THRESHOLD_EVENT,
        &team.as_uuid(),
        &crate::routes::view::threshold_payload(&allowance, threshold, meter),
    );
    if let Err(error) = state.store.enqueue(team, job).await {
        tracing::warn!(%error, "could not queue usage.threshold; the reservation still stands");
    }
    if let Some(credits) = meter.credits() {
        let data = serde_json::json!({
            "used": credits.used, "total": credits.total, "path": "/app/settings/billing",
        });
        crate::mail::notify(
            state,
            team,
            looptake_db::notifications::Event::UsageHigh,
            None,
            data,
        )
        .await;
    }
}

/// Refuse to turn a suggestion the brand-safety gate withheld into content, before anything is
/// spent on it.
///
/// A pre-flight. The real gate is in [`looptake_db::generations::accept`], which every path runs.
/// This one refuses before any row, usage or render is spent, and logs the finding's `origin`,
/// which the database error does not carry.
///
/// # Errors
///
/// [`ApiError::Withheld`] carrying the rule that fired.
pub fn accepted_or_withheld(
    generation: &looptake_db::generations::Generation,
) -> Result<(), ApiError> {
    match generation
        .withholding()
        .map(|finding| (finding.rule, finding.origin))
    {
        Some((rule, origin)) => {
            // The origin shows how many blocks come from the model half of the gate.
            tracing::info!(
                generation = %generation.id,
                rule = %rule,
                origin = %origin,
                "accept refused by brand-safety review"
            );
            Err(ApiError::Withheld(rule))
        }
        None => Ok(()),
    }
}

/// The approval state a post created by this caller, in this workspace, starts in.
///
/// The only place this is decided, for `POST /posts` and automation launches. The workspace switch
/// or a contributor seat requires approval; no role can turn the workspace switch off. An API key
/// has no role, so only the workspace switch applies to it.
#[must_use]
pub fn initial_approval(
    workspace: &looptake_db::workspaces::Workspace,
    auth: &Auth,
) -> Option<looptake_core::ApprovalStatus> {
    let by_workspace = workspace.approval_required;
    let by_seat = auth
        .role
        .is_some_and(looptake_db::teams::members::Role::always_needs_approval);
    if by_workspace || by_seat {
        Some(looptake_core::ApprovalStatus::Pending)
    } else {
        // `None`, not `Some(Approved)`: no review happened.
        None
    }
}

/// Fetch an influencer and refuse it if its subject's consent has been withdrawn or refused.
///
/// Called by every path that would use the plan on a likeness. It stops new renders only;
/// published posts are left for the customer to decide on.
///
/// # Errors
///
/// [`ApiError::NotFound`] when the influencer is another tenant's or does not exist.
/// [`ApiError::Conflict`] when consent is withdrawn or refused; a fresh attestation reverses it.
pub async fn consented_influencer(
    state: &AppState,
    auth: &Auth,
    id: looptake_core::InfluencerId,
) -> Result<looptake_db::influencers::Influencer, ApiError> {
    let influencer = state.store.influencer(auth.team, id).await?;
    if looptake_core::consent::permits_new_render(influencer.consent_status) {
        return Ok(influencer);
    }
    tracing::info!(
        influencer = %influencer.id,
        status = ?influencer.consent_status,
        "render refused: consent to use this likeness is not in force"
    );
    Err(ApiError::Conflict(
        "Consent to use this likeness has been withdrawn or refused, so no new media may be \
         generated from it. Media already published is unaffected. Record a fresh attestation \
         through POST /influencers/{id}/consent to use it again.",
    ))
}

/// The same check for a request that names an influencer optionally.
///
/// # Errors
///
/// As [`consented_influencer`].
pub async fn consent_permits_render(
    state: &AppState,
    auth: &Auth,
    id: Option<looptake_core::InfluencerId>,
) -> Result<(), ApiError> {
    match id {
        Some(id) => consented_influencer(state, auth, id).await.map(|_| ()),
        None => Ok(()),
    }
}

/// Who is acting, as the audit log and the consent record want it recorded.
///
/// The label is copied onto the row now, because the user can later change or be deleted. A failed
/// label read gives `None`; the id is still exact.
pub async fn actor(
    state: &AppState,
    auth: &Auth,
) -> (looptake_db::ActorType, Option<uuid::Uuid>, Option<String>) {
    if let Some(user) = auth.user {
        let label = state
            .store
            .find_user(user)
            .await
            .ok()
            .flatten()
            .map(|row| row.email);
        return (looptake_db::ActorType::User, Some(user.as_uuid()), label);
    }
    if let Some(key) = auth.key {
        // The key's public id, as `GET /me` shows it.
        let label = state
            .store
            .list_api_keys(auth.team)
            .await
            .ok()
            .and_then(|keys| {
                keys.into_iter()
                    .find(|row| row.id == key)
                    .map(|row| row.public_id)
            });
        return (looptake_db::ActorType::ApiKey, Some(key.as_uuid()), label);
    }
    // Unreachable: every resolved `Auth` has a user or a key. `System` rather than a panic.
    (looptake_db::ActorType::System, None, None)
}

/// Parse a network (`tiktok`, `instagram` or `youtube`) from a trends query value.
///
/// # Errors
///
/// [`ApiError::Invalid`] naming the accepted set.
pub fn network(value: Option<&str>) -> Result<Option<Platform>, ApiError> {
    value
        .map(|raw| {
            raw.parse::<Platform>()
                .ok()
                .filter(|platform| Platform::NETWORKS.contains(platform))
                .ok_or(ApiError::Invalid(
                    "`platform` must be tiktok, instagram or youtube.",
                ))
        })
        .transpose()
}

/// Parse an account network (`tiktok`, `reddit`) from a `platform` filter or tool argument.
///
/// # Errors
///
/// [`ApiError::Invalid`] naming the accepted set.
pub fn account_network(value: Option<&str>) -> Result<Option<&'static str>, ApiError> {
    value
        .map(|raw| {
            looptake_core::ACCOUNT_NETWORKS
                .into_iter()
                .find(|network| *network == raw)
                .ok_or(ApiError::Invalid(NETWORK_REFUSAL))
        })
        .transpose()
}

/// The refusal for a network that no `ViceVox` account has.
pub const NETWORK_REFUSAL: &str = "`platform` must be tiktok, instagram, youtube, facebook, \
     linkedin, pinterest, reddit, x, threads, bluesky, mastodon or discord.";

/// Parse a format from a body or query value.
pub fn format(value: Option<&str>) -> Result<Option<Format>, ApiError> {
    value
        .map(|raw| {
            raw.parse::<Format>()
                .map_err(|_| ApiError::Invalid("`format` is not one of the eighteen formats."))
        })
        .transpose()
}

/// Parse an RFC 3339 instant.
pub fn instant(
    value: &str,
    field: &'static str,
) -> Result<chrono::DateTime<chrono::Utc>, ApiError> {
    chrono::DateTime::parse_from_rfc3339(value)
        .map(|parsed| parsed.with_timezone(&chrono::Utc))
        .map_err(|_| match field {
            "from" => ApiError::Invalid("`from` must be an ISO 8601 instant."),
            "to" => ApiError::Invalid("`to` must be an ISO 8601 instant."),
            _ => ApiError::Invalid("A date field must be an ISO 8601 instant."),
        })
}

/// Parse an ISO date (`2026-09-01`).
pub fn day(value: &str, field: &'static str) -> Result<chrono::NaiveDate, ApiError> {
    value.parse::<chrono::NaiveDate>().map_err(|_| match field {
        "from" => ApiError::Invalid("`from` must be an ISO date, for example 2026-09-01."),
        "to" => ApiError::Invalid("`to` must be an ISO date, for example 2026-09-30."),
        _ => ApiError::Invalid("A date field must be an ISO date."),
    })
}

/// Validate an IANA timezone name.
///
/// Against `chrono-tz`'s table, not a pattern: "Europe/Lisboa" looks right but is not a zone.
pub fn timezone(value: &str) -> Result<chrono_tz::Tz, ApiError> {
    value.parse::<chrono_tz::Tz>().map_err(|_| {
        ApiError::Invalid("`timezone` must be an IANA zone, for example Europe/Lisbon.")
    })
}

/// A URL a customer supplied, checked for the two things that are always wrong.
///
/// A scheme other than `http(s)`, and a missing host. Not SSRF protection: that is
/// `looptake_providers::site::UrlGuard`, in the worker that fetches.
pub fn web_url(value: &str, field: &'static str) -> Result<String, ApiError> {
    let parsed = url::Url::parse(value.trim()).map_err(|_| invalid_url(field))?;
    if !matches!(parsed.scheme(), "http" | "https") {
        return Err(invalid_url(field));
    }
    if parsed.host_str().is_none_or(str::is_empty) {
        return Err(invalid_url(field));
    }
    Ok(parsed.to_string())
}

fn invalid_url(field: &'static str) -> ApiError {
    match field {
        "url" => ApiError::Invalid("`url` must be an absolute http or https URL."),
        "websiteUrl" => ApiError::Invalid("`websiteUrl` must be an absolute http or https URL."),
        "imageUrl" => ApiError::Invalid("`imageUrl` must be an absolute http or https URL."),
        "videoUrl" => ApiError::Invalid("`videoUrl` must be an absolute http or https URL."),
        _ => ApiError::Invalid("That URL must be absolute, with an http or https scheme."),
    }
}

/// A URL-safe slug derived from a name.
///
/// Deterministic and lossy; uniqueness is per team. An empty result falls back to `workspace`.
/// Unicode alphanumerics are kept, so non-ASCII names survive.
#[must_use]
pub fn slugify(name: &str) -> String {
    let mut out = String::with_capacity(name.len());
    let mut hyphen = false;
    for character in name.trim().chars() {
        if character.is_alphanumeric() {
            out.extend(character.to_lowercase());
            hyphen = false;
        } else if !hyphen && !out.is_empty() {
            out.push('-');
            hyphen = true;
        }
    }
    let trimmed = out.trim_end_matches('-').to_owned();
    if trimmed.is_empty() {
        "workspace".to_owned()
    } else {
        trimmed.chars().take(48).collect()
    }
}

/// A non-empty, length-bounded string field.
///
/// The bound keeps rows, captions and log lines bounded.
pub fn required_text(
    value: Option<&str>,
    max: usize,
    empty: &'static str,
    too_long: &'static str,
) -> Result<String, ApiError> {
    let text = value.unwrap_or_default().trim();
    if text.is_empty() {
        return Err(ApiError::Invalid(empty));
    }
    if text.chars().count() > max {
        return Err(ApiError::Invalid(too_long));
    }
    Ok(text.to_owned())
}

/// Parse a BCP 47 tag against the languages this product claims.
///
/// Validated before anything is charged, so a bad tag does not produce a paid video in a fallback
/// language.
///
/// # Errors
///
/// [`ApiError::Invalid`] naming the field, with a separate message for a tag that needs a region.
pub fn language(value: Option<&str>) -> Result<Option<String>, ApiError> {
    let Some(raw) = value.map(str::trim).filter(|value| !value.is_empty()) else {
        return Ok(None);
    };
    match looptake_core::Language::parse(raw) {
        // Normalised to the canonical spelling (`pt_br` and `PT-BR` become `pt-BR`).
        Some(language) => Ok(Some(language.tag.to_owned())),
        None if looptake_core::Language::nearest(raw).is_some() => Err(ApiError::Invalid(
            "`language` needs a region for this language, for example `pt-BR` rather than `pt`.",
        )),
        None => Err(ApiError::Invalid(
            "`language` is not a language this API generates. See the language list in the reference.",
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_account_network_is_one_vicevox_posts_video_to() {
        for network in looptake_core::ACCOUNT_NETWORKS {
            assert_eq!(account_network(Some(network)), Ok(Some(network)));
            assert!(NETWORK_REFUSAL.contains(network), "{network}");
        }
        assert_eq!(account_network(None), Ok(None));
        for refused in ["vicevox", "myspace", ""] {
            assert_eq!(
                account_network(Some(refused)),
                Err(ApiError::Invalid(NETWORK_REFUSAL))
            );
        }
    }

    #[test]
    fn a_slug_survives_punctuation_and_never_comes_out_empty() {
        assert_eq!(slugify("Northwind Labs"), "northwind-labs");
        assert_eq!(slugify("  Ünïcode  &  Symbols!!  "), "ünïcode-symbols");
        assert_eq!(slugify("!!!"), "workspace");
        assert_eq!(slugify(""), "workspace");
        assert!(!slugify(&"x".repeat(200)).is_empty());
        assert!(slugify(&"x".repeat(200)).chars().count() <= 48);
    }

    #[test]
    fn only_web_urls_are_accepted() {
        assert!(web_url("https://looptake.com/x", "url").is_ok());
        assert!(web_url("http://localhost:4321", "url").is_ok());
        for hostile in [
            "javascript:alert(1)",
            "data:text/html,<script>",
            "file:///etc/passwd",
            "not a url",
            "",
        ] {
            assert!(web_url(hostile, "url").is_err(), "{hostile} was accepted");
        }
    }

    #[test]
    fn a_timezone_is_checked_against_the_real_table() {
        assert!(timezone("Europe/Lisbon").is_ok());
        assert!(timezone("UTC").is_ok());
        // Plausible and wrong.
        assert!(timezone("Europe/Lisboa").is_err());
        assert!(timezone("GMT+1").is_err());
    }

    #[test]
    fn the_period_starts_on_the_first_of_the_month() {
        let clock = looptake_core::FixedClock::parse("2026-08-12T09:00:00Z").expect("instant");
        assert_eq!(
            period_start(&clock),
            chrono::NaiveDate::from_ymd_opt(2026, 8, 1).expect("date")
        );
    }

    #[test]
    fn a_page_is_clamped_by_the_database_crates_bounds() {
        let page = PageQuery {
            page: Some(0),
            limit: Some(5_000),
        }
        .page();
        assert_eq!(page.number(), 1);
        assert_eq!(page.limit(), looptake_db::MAX_PAGE_SIZE);
    }
}
