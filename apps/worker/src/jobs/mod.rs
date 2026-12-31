//! The job kinds, their payloads, and the dispatcher that routes one to the other.
//!
//! `job_queue.kind` is free text so a new kind needs no migration. [`dispatch`] turns an unknown
//! kind into a terminal failure (dead-letter, not silently `succeeded`); a payload parse failure is
//! terminal too. A payload's optional `release` block is read by the runtime, which queues a
//! [`release`] job when the job fails terminally. See [`ReleaseHint`].

pub mod analytics;
pub mod asset;
pub mod automation;
pub mod automation_sweep;
pub mod brand;
pub mod brand_refresh;
pub mod broll;
pub mod clip;
pub mod creation;
pub mod element_product;
pub mod email;
pub mod influencer;
pub mod lab_audio;
pub mod lab_chain;
pub mod lab_clip_tools;
pub mod lab_image_tools;
pub mod lab_item;
pub mod lab_lips;
pub mod lab_tools;
pub mod launch;
mod mark;
pub mod media;
pub mod period;
pub mod plan_ending;
pub mod production;
pub mod publish;
pub mod reconcile;
/// Checks that every self-re-enqueueing job can actually queue its successor. Test-only: it reads
/// the sibling modules off disk, so new jobs are covered automatically.
#[cfg(test)]
mod recurrence;
pub mod release;
pub mod render;
pub mod session;
pub mod studio;
pub mod trends;
pub mod webhook;

use serde::Deserialize;
use uuid::Uuid;

use crate::context::WorkerContext;
use crate::error::{WorkerError, WorkerResult};
use crate::ports::{Settlement, UsageSubject};
use looptake_db::jobs::Job;

/// What kind of work a job is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum JobKind {
    /// Turn a content row's deck into a video and upload it.
    Render,
    /// Publish a post to every account it selected.
    Publish,
    /// Refresh one team's post analytics from `ViceVox`.
    Analytics,
    /// Expand an automation's cadence into suggestions.
    Automation,
    /// Turn a reviewed automation's suggestions into scheduled posts.
    Launch,
    /// Move one team's launched automations to `completed` once their last day is over.
    AutomationSweep,
    /// Read a website and derive the workspace's brand context.
    Brand,
    /// Read a product page into a product element.
    ElementProduct,
    /// Re-read one team's brand contexts that have gone stale.
    BrandRefresh,
    /// Run a Studio format against the video provider.
    Studio,
    /// A prompt-first video.
    VideoCreate,
    /// One Lab item on its catalog model, settled at the provider's receipt.
    LabItem,
    /// Move a Lab plan on: start the steps whose inputs are ready, stop at a failure, post.
    LabChain,
    /// Move a production on: settle and start its takes, and do its active stage's work.
    ProductionAdvance,
    /// Render an AI presenter's preview clip.
    InfluencerPreview,
    /// Render a talking-head video.
    InfluencerVideo,
    /// Read a newly added asset's real size and dimensions.
    AssetProbe,
    /// Fetch the media a `videoUrl` post named into our own storage.
    MediaIngest,
    /// Refresh the trend library. Belongs to no tenant.
    Trends,
    /// Sign one event and post it to a customer's own endpoint.
    WebhookDeliver,
    /// Settle to zero the usage of work that terminally failed, and mark its row failed.
    Release,
    /// One team's period housekeeping: reconcile the meter, prune old quota counters.
    Period,
    /// Tell a team's owners that its prepaid plan ends soon.
    PlanEnding,
    /// Re-queue one team's scheduled posts that have come due with nothing publishing them.
    Reconcile,
    /// Delete session rows that expired or were revoked long enough ago. Belongs to no tenant.
    SessionSweep,
    EmailSend,
    EmailNotify,
}

impl JobKind {
    /// Every kind, so the dispatcher's coverage is walked rather than listed again.
    pub const ALL: [Self; 27] = [
        Self::Render,
        Self::Publish,
        Self::Analytics,
        Self::Automation,
        Self::Launch,
        Self::AutomationSweep,
        Self::Brand,
        Self::ElementProduct,
        Self::BrandRefresh,
        Self::Studio,
        Self::VideoCreate,
        Self::LabItem,
        Self::LabChain,
        Self::ProductionAdvance,
        Self::InfluencerPreview,
        Self::InfluencerVideo,
        Self::AssetProbe,
        Self::MediaIngest,
        Self::Trends,
        Self::WebhookDeliver,
        Self::Release,
        Self::Period,
        Self::PlanEnding,
        Self::Reconcile,
        Self::SessionSweep,
        Self::EmailSend,
        Self::EmailNotify,
    ];

    /// The string stored in `job_queue.kind`. Dotted `noun.verb`. A wire contract with every
    /// process that writes to this queue: renaming one strands every job already queued under the
    /// old name.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Render => "content.render",
            Self::Publish => "post.publish",
            Self::Analytics => "analytics.poll",
            Self::Automation => "automation.generate",
            Self::Launch => "automation.launch",
            Self::AutomationSweep => "automation.sweep",
            Self::Brand => "brand.analyze",
            Self::ElementProduct => "element.product",
            Self::BrandRefresh => "brand.refresh",
            Self::Studio => "studio.render",
            Self::VideoCreate => "video.create",
            Self::LabItem => "lab.item",
            Self::LabChain => "lab.chain",
            Self::ProductionAdvance => "production.advance",
            Self::InfluencerPreview => "influencer.preview",
            Self::InfluencerVideo => "influencer.video",
            Self::AssetProbe => "asset.probe",
            Self::MediaIngest => "media.ingest",
            Self::Trends => "trends.refresh",
            Self::WebhookDeliver => "webhook.deliver",
            Self::Release => "usage.release",
            Self::Period => "usage.period",
            Self::PlanEnding => "plan.ending",
            Self::Reconcile => "post.reconcile",
            Self::SessionSweep => "session.sweep",
            Self::EmailSend => "email.send",
            Self::EmailNotify => "email.notify",
        }
    }

    /// Parse a stored kind. `None` for anything this build does not know.
    #[must_use]
    pub fn parse(value: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|kind| kind.as_str() == value)
    }

    /// Whether this kind acts for a tenant. Tenantless kinds: the trend refresh (deployment-wide
    /// state), the session sweep (`sessions` has no tenant column) and email sends. Any other kind
    /// with a null `team_id` cannot be scoped.
    #[must_use]
    pub const fn needs_team(self) -> bool {
        !matches!(self, Self::Trends | Self::SessionSweep | Self::EmailSend)
    }
}

impl std::fmt::Display for JobKind {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

/// What a job's payload says to clean up if the job dies.
///
/// Lives on the payload so the runtime can act on it even when no consumer code runs (a reclaimed
/// job that exhausted its attempts). A job that reserved nothing carries one too: its row must
/// still stop saying `rendering`. See [`crate::jobs::release`].
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReleaseHint {
    /// What the usage is against, as [`UsageSubject::as_str`] spells it.
    pub kind: String,
    /// The object's id.
    pub ref_id: Uuid,
}

impl ReleaseHint {
    /// Read the `release` block off a payload, if it has one.
    ///
    /// A malformed block is `None` with a warning, so it does not replace the job's own failure
    /// message.
    #[must_use]
    pub fn from_payload(payload: &serde_json::Value) -> Option<Self> {
        let block = payload.get("release")?;
        match serde_json::from_value::<Self>(block.clone()) {
            Ok(hint) => Some(hint),
            Err(error) => {
                tracing::warn!(%error, "ignoring an unreadable release block on a failing job");
                None
            }
        }
    }

    /// The subject, if this build knows it.
    #[must_use]
    pub fn subject(&self) -> Option<UsageSubject> {
        UsageSubject::parse(&self.kind)
    }

    /// The settlement this hint asks for: the whole reservation back, with a fresh ledger id.
    #[must_use]
    pub fn request(&self, entry_id: Uuid, subject: UsageSubject, note: String) -> Settlement {
        Settlement {
            entry_id,
            total: 0,
            subject,
            ref_id: self.ref_id,
            note: Some(note),
        }
    }

    /// The dedupe key a release job is queued under: `release:<kind>:<ref id>`.
    ///
    /// Stops duplicate pending release jobs; the ledger's unique index is the real backstop.
    #[must_use]
    pub fn dedupe_key(&self) -> String {
        format!("release:{}:{}", self.kind, self.ref_id)
    }
}

/// Run one job.
///
/// Every kind except the tenantless ones must name a team; a missing one fails terminally here,
/// before any provider call.
///
/// # Errors
///
/// [`WorkerError`]. The runtime uses [`WorkerError::is_retriable`] and
/// [`WorkerError::completes_job`] (a reclaimed job finding its work done counts as success).
pub async fn dispatch(context: &WorkerContext, job: &Job) -> WorkerResult<serde_json::Value> {
    let Some(kind) = JobKind::parse(&job.kind) else {
        // Loud, not lossy: during a rolling deploy an old worker can receive a new kind.
        return Err(WorkerError::payload(format!(
            "unknown job kind `{}`; this worker cannot run it",
            job.kind
        )));
    };

    if kind.needs_team() && job.team_id.is_none() {
        return Err(WorkerError::payload(format!(
            "a `{kind}` job must name a team"
        )));
    }

    // A team's own provider keys run its jobs first: every provider call below sees them.
    let scoped = job.team_id.map(|team| context.for_team(team));
    let context = scoped.as_ref().unwrap_or(context);

    match kind {
        JobKind::Render => render::run(context, job).await,
        JobKind::Publish => publish::run(context, job).await,
        JobKind::Analytics => analytics::run(context, job).await,
        JobKind::Automation => automation::run(context, job).await,
        JobKind::Launch => launch::run(context, job).await,
        JobKind::AutomationSweep => automation_sweep::run(context, job).await,
        JobKind::Brand => brand::run(context, job).await,
        JobKind::ElementProduct => element_product::run(context, job).await,
        JobKind::BrandRefresh => brand_refresh::run(context, job).await,
        JobKind::Studio => studio::run(context, job).await,
        JobKind::VideoCreate => creation::run(context, job).await,
        JobKind::LabItem => lab_item::run(context, job).await,
        JobKind::LabChain => lab_chain::run(context, job).await,
        JobKind::ProductionAdvance => production::run(context, job).await,
        JobKind::InfluencerPreview => influencer::run_preview(context, job).await,
        JobKind::InfluencerVideo => influencer::run_video(context, job).await,
        JobKind::AssetProbe => asset::run(context, job).await,
        JobKind::MediaIngest => media::run(context, job).await,
        JobKind::Trends => trends::run(context, job).await,
        JobKind::WebhookDeliver => webhook::run(context, job).await,
        JobKind::Release => release::run(context, job).await,
        JobKind::Period => period::run(context, job).await,
        JobKind::PlanEnding => plan_ending::run(context, job).await,
        JobKind::Reconcile => reconcile::run(context, job).await,
        JobKind::SessionSweep => session::run(context, job).await,
        JobKind::EmailSend => email::run_send(context, job).await,
        JobKind::EmailNotify => email::run_notify(context, job).await,
    }
}

/// Parse a job payload into a consumer's own struct.
///
/// Every consumer's first line. The failure is terminal (see the module docs).
///
/// # Errors
///
/// [`WorkerError::Payload`].
pub fn payload<T: serde::de::DeserializeOwned>(job: &Job) -> WorkerResult<T> {
    serde_json::from_value(job.payload.clone())
        .map_err(|error| WorkerError::payload(format!("`{}`: {error}", job.kind)))
}

/// The team a job acts for, once [`dispatch`] has established there is one.
///
/// # Errors
///
/// [`WorkerError::Payload`]. Repeats the `dispatch` check so a consumer called directly by a test
/// cannot skip it.
pub fn team(job: &Job) -> WorkerResult<looptake_core::TeamId> {
    job.team_id
        .ok_or_else(|| WorkerError::payload(format!("a `{}` job must name a team", job.kind)))
}

/// Whether the team's period has nothing left. Never with billing off.
///
/// # Errors
///
/// A store that will not answer.
pub async fn used_up(context: &WorkerContext, team: looptake_core::TeamId) -> WorkerResult<bool> {
    Ok(context.usage.left(team, context.now()).await? == Some(0))
}

/// Skip a language-model step when the team's period is used up.
///
/// # Errors
///
/// [`WorkerError::Skipped`] naming `what`, so the run records why nothing happened. A store that
/// will not answer is its own error.
pub async fn require_usage(
    context: &WorkerContext,
    team: looptake_core::TeamId,
    what: &str,
) -> WorkerResult<()> {
    if used_up(context, team).await? {
        return Err(WorkerError::Skipped {
            reason: format!(
                "this month's usage is used up; upgrade, use your own keys or wait for the reset \
                 to {what}"
            ),
        });
    }
    Ok(())
}

/// Record a language-model feature that has run, at its receipt. No answered call records
/// nothing.
///
/// Returns the micro-USD recorded. A failure is logged, not returned: the provider has been paid,
/// and a retry would pay it again.
pub async fn record_language_model(
    context: &WorkerContext,
    team: looptake_core::TeamId,
    workspace: looptake_core::WorkspaceId,
    feature: &'static str,
    meter: &looptake_providers::Metered<'_>,
) -> i64 {
    if meter.calls() == 0 {
        return 0;
    }
    let receipt = meter.spent_usd();
    let micros = looptake_core::micros_for_usd(receipt);
    let usage = looptake_db::usage::NewUsage::new(
        context.uuid(),
        looptake_core::UsageKind::LanguageModel,
        looptake_core::Lane::Metered,
        micros,
        None,
        feature,
    );
    match context.usage.record(team, &usage).await {
        Ok(moved) => {
            if let Some(threshold) = moved.crossed {
                webhook::emit_usage_threshold(context, team, workspace, threshold, moved.meter)
                    .await;
            }
            moved.entry.micros
        }
        Err(error) => {
            tracing::warn!(%error, feature, micros, "could not record a language-model call");
            0
        }
    }
}

/// Mark the team's `ViceVox` connection for a reconnect when `ViceVox` refused its token, so the
/// Accounts screen asks for one and no other post tries the dead token.
///
/// Any other error changes nothing. A store failure is logged, not returned: the caller is already
/// handling the refusal.
pub(crate) async fn reconnect_if_refused(
    context: &WorkerContext,
    team: looptake_core::TeamId,
    credentials: &looptake_providers::AccountCredentials,
    error: &looptake_providers::ProviderError,
) {
    if !matches!(
        error,
        looptake_providers::ProviderError::Unauthorized { .. }
    ) {
        return;
    }
    match context.accounts.refused(team, &credentials.api_key).await {
        Ok(true) => {
            tracing::warn!(%team, "ViceVox refused the token; the connection needs a reconnect");
        }
        Ok(false) => {}
        Err(error) => tracing::warn!(%team, %error, "could not mark the ViceVox connection"),
    }
}

/// Lowercase hex of a digest: the stem of a content-addressed object key.
pub(crate) fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write as _;
    bytes
        .iter()
        .fold(String::with_capacity(bytes.len() * 2), |mut out, byte| {
            // Writing to a `String` cannot fail.
            let _ = write!(out, "{byte:02x}");
            out
        })
}

/// The shortest slot the grid uses, matching the floor [`crate::config::WorkerConfig`] clamps
/// intervals to. Repeated here because a `TimeDelta` can be zero or negative, which would make
/// every slot the same instant.
const MIN_SLOT_SECONDS: i64 = 60;

/// The first slot of an `interval`-wide grid that falls strictly after `after`: a recurring job's
/// next `run_at` and the slot in its dedupe key.
///
/// The dedupe key is unique over pending and running jobs, so a successor keyed like the running
/// job would be dropped silently. The result is in `(after, after + interval]`, so it never equals
/// the running job's own slot, even if the interval changes between runs.
///
/// The grid is offset per team (from the team id) to spread polls across the interval, because
/// provider rate limits are shared. `None` anchors on the epoch (deployment-wide jobs).
/// Two deliveries that straddle a slot boundary can queue two successors; they converge within one
/// interval because every producer computes the same slot.
pub(crate) fn next_slot(
    anchor: Option<looptake_core::TeamId>,
    interval: chrono::TimeDelta,
    after: chrono::DateTime<chrono::Utc>,
) -> chrono::DateTime<chrono::Utc> {
    let interval_seconds = interval.num_seconds().max(MIN_SLOT_SECONDS);
    let offset = slot_offset(anchor, interval_seconds);
    // `div_euclid`, not `/`: truncation towards zero would round pre-epoch instants up.
    let slots = after
        .timestamp()
        .saturating_sub(offset)
        .div_euclid(interval_seconds);
    let next = slots
        .saturating_add(1)
        .saturating_mul(interval_seconds)
        .saturating_add(offset);
    // Fall back to one interval out, never `after` itself, which would collide with the running
    // job's key. Reachable only past year 262143.
    chrono::DateTime::from_timestamp(next, 0)
        .unwrap_or_else(|| after.checked_add_signed(interval).unwrap_or(after))
}

/// Where this anchor's grid sits inside the interval, in seconds from the epoch-aligned grid.
///
/// The team id modulo the interval: deterministic and needs no stored state.
fn slot_offset(anchor: Option<looptake_core::TeamId>, interval_seconds: i64) -> i64 {
    let Some(team) = anchor else {
        return 0;
    };
    let modulus = u128::try_from(interval_seconds).unwrap_or(1).max(1);
    i64::try_from(team.as_uuid().as_u128() % modulus).unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_kind_has_a_distinct_stable_wire_string() {
        // A contract with `apps/api`, which enqueues by name.
        let mut seen = std::collections::BTreeSet::new();
        for kind in JobKind::ALL {
            assert!(seen.insert(kind.as_str()), "duplicate {kind}");
            assert_eq!(JobKind::parse(kind.as_str()), Some(kind));
            assert!(kind.as_str().contains('.'), "{kind} is not `noun.verb`");
        }
    }

    #[test]
    fn an_unknown_kind_is_refused_rather_than_ignored() {
        // An unrecognised kind must not be marked succeeded.
        assert_eq!(JobKind::parse("content.rendered"), None);
        assert_eq!(JobKind::parse(""), None);
    }

    #[test]
    fn the_kinds_that_belong_to_no_tenant_are_exactly_the_two_that_cannot_have_one() {
        // A named set, not a count, so a new tenantless kind cannot arrive silently.
        // `Trends` is deployment state; `sessions` has no tenant column; `EmailSend` keeps messages
        // (which may hold reset links) out of a team's job list.
        const TENANTLESS: &[JobKind] =
            &[JobKind::Trends, JobKind::SessionSweep, JobKind::EmailSend];
        for kind in JobKind::ALL {
            assert_eq!(
                kind.needs_team(),
                !TENANTLESS.contains(&kind),
                "{kind} disagrees about tenancy"
            );
        }
    }

    #[test]
    fn a_release_block_is_read_off_any_payload() {
        let payload = serde_json::json!({
            "contentId": "0192f5a7-c114-4d2e-9b3a-5f6011223344",
            "release": { "kind": "content", "refId": "0192f5a7-c114-4d2e-9b3a-5f6011223345" }
        });
        let hint = ReleaseHint::from_payload(&payload).expect("a release block");
        assert_eq!(hint.subject(), Some(UsageSubject::Content));
        assert_eq!(
            hint.dedupe_key(),
            "release:content:0192f5a7-c114-4d2e-9b3a-5f6011223345"
        );
    }

    #[test]
    fn an_unreadable_release_block_does_not_replace_the_jobs_own_failure() {
        let payload = serde_json::json!({ "release": { "kind": 3 } });
        assert_eq!(ReleaseHint::from_payload(&payload), None);
        assert_eq!(ReleaseHint::from_payload(&serde_json::json!({})), None);
    }

    /// An instant, or a panic naming the literal that is wrong.
    fn instant(rfc3339: &str) -> chrono::DateTime<chrono::Utc> {
        chrono::DateTime::parse_from_rfc3339(rfc3339).map_or_else(
            |error| panic!("`{rfc3339}` is not an instant: {error}"),
            |value| value.with_timezone(&chrono::Utc),
        )
    }

    /// A team whose id is a small integer, so its grid offset is readable in an assertion.
    fn team_of(n: u128) -> looptake_core::TeamId {
        looptake_core::TeamId::from_uuid(Uuid::from_u128(n))
    }

    #[test]
    fn an_unanchored_grid_is_the_interval_counted_from_the_epoch() {
        // Written out rather than derived: `now + interval` would also pass a function that ignored
        // the grid.
        let six = chrono::TimeDelta::hours(6);
        assert_eq!(
            next_slot(None, six, instant("2026-03-01T09:00:00Z")),
            instant("2026-03-01T12:00:00Z"),
            "the next six-hourly instant, not six hours from now"
        );
        assert_eq!(
            next_slot(None, six, instant("2026-03-01T11:59:59Z")),
            instant("2026-03-01T12:00:00Z")
        );
        assert_eq!(
            next_slot(None, six, instant("2026-03-01T18:00:00Z")),
            instant("2026-03-02T00:00:00Z"),
            "an instant exactly on a slot belongs to the next one, or a job would queue itself"
        );
    }

    #[test]
    fn the_grid_is_offset_by_the_teams_own_id() {
        // The offset is the team id modulo the interval: team 1 is one second past the epoch grid,
        // team 3,601 an hour and a second past.
        let six = chrono::TimeDelta::hours(6);
        assert_eq!(
            next_slot(Some(team_of(1)), six, instant("2026-03-01T09:00:00Z")),
            instant("2026-03-01T12:00:01Z")
        );
        assert_eq!(
            next_slot(Some(team_of(3_601)), six, instant("2026-03-01T09:00:00Z")),
            instant("2026-03-01T13:00:01Z")
        );
        assert_eq!(
            next_slot(Some(team_of(1)), six, instant("2026-03-01T12:00:01Z")),
            instant("2026-03-01T18:00:01Z"),
            "a team's own slot instant belongs to that team's next slot"
        );
    }

    #[test]
    fn a_slot_is_always_strictly_after_the_instant_it_is_computed_from() {
        // If the successor's slot were ever `<= now`, its key could equal the running job's and the
        // enqueue would drop it. Must hold for every interval, clamped or not.
        let starts = [
            "1970-01-01T00:00:00Z",
            "1969-12-31T23:59:59Z",
            "2026-03-01T09:00:00Z",
            "2026-08-14T00:00:00Z",
        ];
        let intervals = [
            chrono::TimeDelta::zero(),
            chrono::TimeDelta::seconds(-90),
            chrono::TimeDelta::minutes(1),
            chrono::TimeDelta::hours(6),
            chrono::TimeDelta::days(1),
            chrono::TimeDelta::days(400),
        ];
        for start in starts {
            for interval in intervals {
                for anchor in [None, Some(team_of(1)), Some(team_of(0x0f2c_9e11))] {
                    let now = instant(start);
                    let slot = next_slot(anchor, interval, now);
                    assert!(
                        slot > now,
                        "{anchor:?} on {interval} from {now} produced {slot}, which a running \
                         job's own key could equal"
                    );
                    assert!(
                        slot <= now + interval.max(chrono::TimeDelta::seconds(MIN_SLOT_SECONDS)),
                        "{anchor:?} on {interval} from {now} skipped past a whole slot"
                    );
                }
            }
        }
    }

    #[test]
    fn reconfiguring_the_interval_still_lands_after_the_grid_the_running_job_was_queued_on() {
        // The interval can change between runs; the successor must still land after the running
        // job's slot.
        let team = team_of(1);
        let old = chrono::TimeDelta::hours(6);
        let held = next_slot(Some(team), old, instant("2026-03-01T09:00:00Z"));

        for new in [
            chrono::TimeDelta::minutes(1),
            chrono::TimeDelta::hours(1),
            chrono::TimeDelta::hours(6),
            chrono::TimeDelta::days(1),
        ] {
            // The job queued for `held` is claimed at `held`, which is when its `run_at` arrives.
            let successor = next_slot(Some(team), new, held);
            assert!(
                successor > held,
                "an interval of {new} produced {successor} for a job holding {held}"
            );
        }
    }
}
