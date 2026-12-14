//! Automations: a cadence, a set of accounts, and the batch of posts they produce.
//!
//! The cadence is one JSON column, checked by `Cadence::validate` on every write, so its invariant
//! (`times.len() == postsPerDay`, local-zone expansion) has one home. `selected_accounts` keeps the
//! request's own shape so a round trip is not a diff. `scheduled_through` records how far the cadence
//! was expanded, so `extend` does not depend on the last post still existing.

use chrono::{DateTime, NaiveDate, Utc};
use looptake_core::{AutomationId, AutomationStatus, Cadence, InfluencerId, WorkspaceId};

use crate::enums::OwnerType;
use crate::error::{DbError, Result};
use crate::page::{Page, Paginated};
use crate::pool::TeamScope;
use crate::row::RowExt as _;

/// An automation as stored.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Automation {
    /// The automation's id.
    pub id: AutomationId,
    /// The workspace.
    pub workspace_id: WorkspaceId,
    /// The customer's name for it. Unique per workspace while it is live.
    pub name: String,
    /// Where it is.
    pub status: AutomationStatus,
    /// The posting schedule.
    pub cadence: Cadence,
    /// `{"vicevox": ["accountId"]}`, in the request's own shape.
    pub selected_accounts: serde_json::Value,
    /// Free-form generator settings.
    pub settings: serde_json::Value,
    /// Brand or influencer.
    pub owner_type: OwnerType,
    /// The influencer, when there is one.
    pub influencer_id: Option<InfluencerId>,
    /// TikTok-specific options.
    pub tiktok_options: serde_json::Value,
    /// The declarations every post this automation schedules is created with.
    ///
    /// Stored here because the worker creates those posts later, with no request body to take them from.
    pub declarations: looptake_core::Declarations,
    /// How far the cadence has been expanded.
    pub scheduled_through: Option<NaiveDate>,
    /// When it started running.
    pub launched_at: Option<DateTime<Utc>>,
    /// When it was held, and `None` whenever it is not held.
    ///
    /// `0044`'s `automations_paused_at_matches_status` enforces this; [`resume`] shifts the calendar by
    /// `now - paused_at`.
    pub paused_at: Option<DateTime<Utc>>,
    /// When it ran out.
    pub completed_at: Option<DateTime<Utc>>,
    /// When it was stopped early.
    pub cancelled_at: Option<DateTime<Utc>>,
    /// When it was created.
    pub created_at: DateTime<Utc>,
    /// When it last changed.
    pub updated_at: DateTime<Utc>,
}

/// What a new automation needs.
#[derive(Debug, Clone)]
pub struct NewAutomation {
    /// The id the caller minted.
    pub id: AutomationId,
    /// The workspace.
    pub workspace_id: WorkspaceId,
    /// The name.
    pub name: String,
    /// The schedule.
    pub cadence: Cadence,
    /// The accounts, in request shape.
    pub selected_accounts: serde_json::Value,
    /// Generator settings.
    pub settings: serde_json::Value,
    /// Brand or influencer.
    pub owner_type: OwnerType,
    /// The influencer.
    pub influencer_id: Option<InfluencerId>,
    /// TikTok options.
    pub tiktok_options: serde_json::Value,
    /// The declarations every scheduled post inherits.
    pub declarations: looptake_core::Declarations,
}

/// The fields `PATCH /automations/{id}` may change.
///
/// Accepted only while the automation is `draft` (`where status = 'draft'`): a launched cadence
/// already has posts scheduled against it.
#[derive(Debug, Clone, Default)]
pub struct AutomationPatch {
    /// New name.
    pub name: Option<String>,
    /// New schedule.
    pub cadence: Option<Cadence>,
    /// New account selection.
    pub selected_accounts: Option<serde_json::Value>,
    /// New settings.
    pub settings: Option<serde_json::Value>,
    /// New TikTok options.
    pub tiktok_options: Option<serde_json::Value>,
    /// New declarations, replaced as a whole.
    ///
    /// Every field is written as sent, `null` included, so a declaration can be retracted.
    pub declarations: Option<looptake_core::Declarations>,
    /// New owner and influencer, written together.
    pub owner: Option<(OwnerType, Option<InfluencerId>)>,
}

/// The column list the statements below are checked against by a test.
#[cfg(test)]
const COLUMNS: &str = "\
id, workspace_id, name, status, cadence, selected_accounts, settings, owner_type, influencer_id,
tiktok_options, made_for_kids, branded_content, brand_organic,
ai_generated, contains_synthetic_media,
scheduled_through, launched_at, paused_at, completed_at, cancelled_at,
created_at, updated_at";

const INSERT_AUTOMATION: &str = "\
insert into automations (id, team_id, workspace_id, name, cadence, selected_accounts, settings,
                         owner_type, influencer_id, tiktok_options, made_for_kids,
                         branded_content, brand_organic, ai_generated, contains_synthetic_media)
values ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15)
returning id, workspace_id, name, status, cadence, selected_accounts, settings, owner_type,
          influencer_id, tiktok_options, made_for_kids, branded_content,
          brand_organic, ai_generated, contains_synthetic_media,
          scheduled_through, launched_at, paused_at, completed_at, cancelled_at,
          created_at, updated_at";

const SELECT_AUTOMATIONS: &str = "\
select id, workspace_id, name, status, cadence, selected_accounts, settings, owner_type,
       influencer_id, tiktok_options, made_for_kids, branded_content, brand_organic,
       ai_generated, contains_synthetic_media,
       scheduled_through, launched_at, paused_at, completed_at, cancelled_at, created_at,
       updated_at
  from automations
 where workspace_id = $1
   and ($2::text is null or status = $2)
 order by created_at desc, id desc
 limit $3 offset $4";

const COUNT_AUTOMATIONS: &str = "\
select count(*) from automations
 where workspace_id = $1
   and ($2::text is null or status = $2)";

const SELECT_AUTOMATION: &str = "\
select id, workspace_id, name, status, cadence, selected_accounts, settings, owner_type,
       influencer_id, tiktok_options, made_for_kids, branded_content, brand_organic,
       ai_generated, contains_synthetic_media,
       scheduled_through, launched_at, paused_at, completed_at, cancelled_at, created_at,
       updated_at
  from automations
 where id = $1";

// The declaration columns move together on `$7` ("the caller sent `declarations`"), with no
// `coalesce`: `null` is a value here, and retracting a declaration must be possible.
const UPDATE_AUTOMATION: &str = "\
update automations
   set name = coalesce($2, name),
       cadence = coalesce($3, cadence),
       selected_accounts = coalesce($4, selected_accounts),
       settings = coalesce($5, settings),
       tiktok_options = coalesce($6, tiktok_options),
       made_for_kids = case when $7 then $8 else made_for_kids end,
       branded_content = case when $7 then $9 else branded_content end,
       brand_organic = case when $7 then $10 else brand_organic end,
       ai_generated = case when $7 then $11 else ai_generated end,
       contains_synthetic_media = case when $7 then $12 else contains_synthetic_media end,
       owner_type = case when $13 then $14 else owner_type end,
       influencer_id = case when $13 then $15 else influencer_id end
 where id = $1 and status = 'draft'
returning id, workspace_id, name, status, cadence, selected_accounts, settings, owner_type,
          influencer_id, tiktok_options, made_for_kids, branded_content,
          brand_organic, ai_generated, contains_synthetic_media,
          scheduled_through, launched_at, paused_at, completed_at, cancelled_at,
          created_at, updated_at";

// Each transition stamps its own timestamp, via `case`, in one statement.
//
// `paused_at` is also cleared on leaving `paused`, as `0044`'s
// `automations_paused_at_matches_status` requires. The only such exit here is `paused -> cancelled`.
const SET_STATUS: &str = "\
update automations
   set status = $3,
       launched_at = case when $3 = 'launched' then coalesce($4, launched_at) else launched_at end,
       completed_at = case when $3 = 'completed' then coalesce($4, completed_at) else completed_at end,
       cancelled_at = case when $3 = 'cancelled' then coalesce($4, cancelled_at) else cancelled_at end,
       paused_at = case when $3 = 'paused' then $4 else null end
 where id = $1 and status = $2
returning id, workspace_id, name, status, cadence, selected_accounts, settings, owner_type,
          influencer_id, tiktok_options, made_for_kids, branded_content,
          brand_organic, ai_generated, contains_synthetic_media,
          scheduled_through, launched_at, paused_at, completed_at, cancelled_at,
          created_at, updated_at";

// `greatest` so two racing extends never walk the horizon backwards.
//
// `generating` is listed for the generate consumer, which records its horizon before the run reaches
// `review`. `POST /automations/{id}/extend` limits itself to `review`/`launched` in its handler.
const EXTEND_THROUGH: &str = "\
update automations set scheduled_through = greatest($2, coalesce(scheduled_through, $2))
 where id = $1 and status in ('generating', 'review', 'launched')
returning scheduled_through";

// Resume: `paused -> launched`, the hold's timestamp dropped, and the horizon walked forward by
// the days the hold lasted.
//
// `where status = 'paused'` is the compare-and-set for the whole resume: the post shift and queue
// re-arm run above it in the same transaction, so a racing second resume rolls back. Days are
// rounded up by the caller, because completing a run early is terminal. `null + n` stays `null`.
const RESUME: &str = "\
update automations
   set status = 'launched',
       paused_at = null,
       scheduled_through = scheduled_through + $2
 where id = $1 and status = 'paused'
returning id, workspace_id, name, status, cadence, selected_accounts, settings, owner_type,
          influencer_id, tiktok_options, made_for_kids, branded_content,
          brand_organic, ai_generated, contains_synthetic_media,
          scheduled_through, launched_at, paused_at, completed_at, cancelled_at,
          created_at, updated_at";

const SELECT_FINISHED: &str = "\
select id, workspace_id, name, status, cadence, selected_accounts, settings, owner_type,
       influencer_id, tiktok_options, made_for_kids, branded_content, brand_organic,
       ai_generated, contains_synthetic_media,
       scheduled_through, launched_at, paused_at, completed_at, cancelled_at, created_at,
       updated_at
  from automations
 where status = 'launched' and scheduled_through is not null and scheduled_through < $1
 order by scheduled_through, id
 limit $2";

const COUNT_SINCE: &str =
    "select count(*) from automations where workspace_id = $1 and created_at >= $2";

fn map(row: &sqlx::postgres::PgRow) -> Result<Automation> {
    Ok(Automation {
        id: row.id("id")?,
        workspace_id: row.id("workspace_id")?,
        name: row.col("name")?,
        status: row.wire("status")?,
        cadence: row.json::<Cadence>("cadence")?,
        selected_accounts: row.col("selected_accounts")?,
        settings: row.col("settings")?,
        owner_type: row.wire("owner_type")?,
        influencer_id: row.opt_id("influencer_id")?,
        tiktok_options: row.col("tiktok_options")?,
        declarations: looptake_core::Declarations {
            made_for_kids: row.col("made_for_kids")?,
            branded_content: row.col("branded_content")?,
            brand_organic: row.col("brand_organic")?,
            ai_generated: row.col("ai_generated")?,
            contains_synthetic_media: row.col("contains_synthetic_media")?,
        },
        scheduled_through: row.col("scheduled_through")?,
        launched_at: row.col("launched_at")?,
        paused_at: row.col("paused_at")?,
        completed_at: row.col("completed_at")?,
        cancelled_at: row.col("cancelled_at")?,
        created_at: row.col("created_at")?,
        updated_at: row.col("updated_at")?,
    })
}

/// Check a cadence and encode it for its column.
///
/// Validation always runs first: a bad cadence would otherwise surface only at launch.
fn encode_cadence(cadence: &Cadence) -> Result<serde_json::Value> {
    cadence.validate()?;
    serde_json::to_value(cadence).map_err(|err| DbError::decode("cadence", err))
}

/// Create an automation in `draft`.
///
/// A second live automation with the same name arrives as [`DbError::Conflict`] on
/// `automations_one_live_per_name`. The index is partial and case-insensitive, so a name can be
/// reused once the old automation is cancelled or completed.
pub async fn create(scope: &mut TeamScope<'_>, new: &NewAutomation) -> Result<Automation> {
    if new.owner_type.requires_influencer() && new.influencer_id.is_none() {
        return Err(DbError::InvalidRow {
            detail: "an influencer-owned automation must name its influencer".to_owned(),
        });
    }
    let cadence = encode_cadence(&new.cadence)?;

    let row = sqlx::query(INSERT_AUTOMATION)
        .bind(new.id.as_uuid())
        .bind(scope.team().as_uuid())
        .bind(new.workspace_id.as_uuid())
        .bind(&new.name)
        .bind(cadence)
        .bind(&new.selected_accounts)
        .bind(&new.settings)
        .bind(new.owner_type.as_str())
        .bind(new.influencer_id.map(InfluencerId::as_uuid))
        .bind(&new.tiktok_options)
        .bind(new.declarations.made_for_kids)
        .bind(new.declarations.branded_content)
        .bind(new.declarations.brand_organic)
        .bind(new.declarations.ai_generated)
        .bind(new.declarations.contains_synthetic_media)
        .fetch_one(scope.conn())
        .await?;
    map(&row)
}

/// A page of a workspace's automations, newest first.
pub async fn list(
    scope: &mut TeamScope<'_>,
    workspace_id: WorkspaceId,
    status: Option<AutomationStatus>,
    page: Page,
) -> Result<Paginated<Automation>> {
    let total: i64 = sqlx::query(COUNT_AUTOMATIONS)
        .bind(workspace_id.as_uuid())
        .bind(status.map(AutomationStatus::as_str))
        .fetch_one(scope.conn())
        .await?
        .col("count")?;

    let query = sqlx::query(SELECT_AUTOMATIONS)
        .bind(workspace_id.as_uuid())
        .bind(status.map(AutomationStatus::as_str));
    let rows = page.bind(query).fetch_all(scope.conn()).await?;

    Ok(Paginated::new(
        rows.iter().map(map).collect::<Result<Vec<_>>>()?,
        total,
        page,
    ))
}

/// One automation.
pub async fn fetch(scope: &mut TeamScope<'_>, id: AutomationId) -> Result<Automation> {
    let row = sqlx::query(SELECT_AUTOMATION)
        .bind(id.as_uuid())
        .fetch_one(scope.conn())
        .await?;
    map(&row)
}

/// Apply a patch, but only while the automation is still a draft.
///
/// [`DbError::NotFound`] when it is not, the same answer as a missing row.
pub async fn update(
    scope: &mut TeamScope<'_>,
    id: AutomationId,
    patch: &AutomationPatch,
) -> Result<Automation> {
    let cadence = patch.cadence.as_ref().map(encode_cadence).transpose()?;

    let row = sqlx::query(UPDATE_AUTOMATION)
        .bind(id.as_uuid())
        .bind(patch.name.as_deref())
        .bind(cadence)
        .bind(patch.selected_accounts.as_ref())
        .bind(patch.settings.as_ref())
        .bind(patch.tiktok_options.as_ref())
        .bind(patch.declarations.is_some())
        .bind(patch.declarations.and_then(|d| d.made_for_kids))
        .bind(patch.declarations.and_then(|d| d.branded_content))
        .bind(patch.declarations.and_then(|d| d.brand_organic))
        .bind(patch.declarations.and_then(|d| d.ai_generated))
        .bind(patch.declarations.and_then(|d| d.contains_synthetic_media))
        .bind(patch.owner.is_some())
        .bind(
            patch
                .owner
                .map_or(OwnerType::Brand, |(owner, _)| owner)
                .as_str(),
        )
        .bind(
            patch
                .owner
                .and_then(|(_, influencer)| influencer)
                .map(InfluencerId::as_uuid),
        )
        .fetch_optional(scope.conn())
        .await?
        .ok_or(DbError::NotFound)?;
    map(&row)
}

/// Move an automation between states, stamping the timestamp that belongs to the new one.
///
/// `AutomationStatus::transition_to` refuses moves the machine forbids, and `where status = $2`
/// refuses a move somebody else already made.
pub async fn set_status(
    scope: &mut TeamScope<'_>,
    id: AutomationId,
    from: AutomationStatus,
    to: AutomationStatus,
    at: DateTime<Utc>,
) -> Result<Automation> {
    from.transition_to(to)?;
    if from == AutomationStatus::Paused && to == AutomationStatus::Launched {
        // Resume is a status change and a calendar shift that must commit together; use [`resume`].
        return Err(DbError::InvalidRow {
            detail: "resuming a paused automation is `automations::resume`, which moves the \
                     calendar with the status"
                .to_owned(),
        });
    }
    let row = sqlx::query(SET_STATUS)
        .bind(id.as_uuid())
        .bind(from.as_str())
        .bind(to.as_str())
        .bind(at)
        .fetch_optional(scope.conn())
        .await?
        .ok_or(DbError::NotFound)?;
    map(&row)
}

/// Move the cadence horizon forward, never backward.
///
/// Returns the horizon actually stored. `greatest` keeps two racing extends from un-scheduling days.
pub async fn extend_through(
    scope: &mut TeamScope<'_>,
    id: AutomationId,
    through: NaiveDate,
) -> Result<NaiveDate> {
    let row = sqlx::query(EXTEND_THROUGH)
        .bind(id.as_uuid())
        .bind(through)
        .fetch_optional(scope.conn())
        .await?
        .ok_or(DbError::NotFound)?;
    row.col::<NaiveDate>("scheduled_through")
}

/// Give a held automation back, walking its horizon forward by the days it was held.
///
/// The last of the three writes a resume makes, after [`crate::posts::shift_for_automation`] and
/// [`crate::jobs::rearm_automation_publishers`] in one transaction. It is the compare-and-set: a
/// racing second resume matches no row and rolls back. `held_days` is rounded up, because
/// `completed` is terminal.
///
/// # Errors
///
/// [`DbError::NotFound`] when this id is not a paused automation of this team, including after a
/// lost race.
pub async fn resume(
    scope: &mut TeamScope<'_>,
    id: AutomationId,
    held_days: i32,
) -> Result<Automation> {
    // Ask the machine, as `set_status` does.
    AutomationStatus::Paused.transition_to(AutomationStatus::Launched)?;
    let row = sqlx::query(RESUME)
        .bind(id.as_uuid())
        .bind(held_days.max(0))
        .fetch_optional(scope.conn())
        .await?
        .ok_or(DbError::NotFound)?;
    map(&row)
}

/// Launched automations whose last day has passed, oldest first.
///
/// The sweep that moves them to `completed`. Scoped, because forced RLS hides rows from an unscoped
/// read; the fleet-wide sweep is one job per team.
pub async fn finished(
    scope: &mut TeamScope<'_>,
    today: NaiveDate,
    limit: i64,
) -> Result<Vec<Automation>> {
    let rows = sqlx::query(SELECT_FINISHED)
        .bind(today)
        .bind(limit.clamp(1, 1_000))
        .fetch_all(scope.conn())
        .await?;
    rows.iter().map(map).collect()
}

/// How many automations a workspace has created since `since`, for the monthly quota.
pub async fn count_since(
    scope: &mut TeamScope<'_>,
    workspace_id: WorkspaceId,
    since: DateTime<Utc>,
) -> Result<i64> {
    let row = sqlx::query(COUNT_SINCE)
        .bind(workspace_id.as_uuid())
        .bind(since)
        .fetch_one(scope.conn())
        .await?;
    row.col::<i64>("count")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Built from the wire form, so the test needs no `chrono-tz` dependency and the fixture is the
    /// same JSON the column holds.
    fn cadence() -> Cadence {
        serde_json::from_value(serde_json::json!({
            "postsPerDay": 2,
            "days": 7,
            "startDate": "2026-09-01",
            "times": ["09:00", "17:30"],
            "timezone": "America/New_York",
        }))
        .expect("the stored wire form deserialises")
    }

    #[test]
    fn a_cadence_whose_times_do_not_match_its_rate_never_reaches_the_column() {
        // A mismatch must fail at write time, not at launch.
        assert!(encode_cadence(&cadence()).is_ok());

        let mut broken = cadence();
        broken.posts_per_day = 3;
        let err = encode_cadence(&broken).expect_err("must reject");
        assert_eq!(
            err.api_error_type(),
            looptake_core::ApiErrorType::InvalidInput
        );
    }

    #[test]
    fn a_cadence_round_trips_through_its_column_keeping_its_zone() {
        // The zone must be stored, or posts shift by an hour at each DST change.
        let value = encode_cadence(&cadence()).expect("encodes");
        assert!(
            value.to_string().contains("postsPerDay"),
            "camelCase on the wire: {value}"
        );
        assert!(value.to_string().contains("America/New_York"), "{value}");
        let back: Cadence = serde_json::from_value(value).expect("decodes");
        assert_eq!(back, cadence());
    }

    #[test]
    fn a_patch_only_applies_to_a_draft() {
        // A launched cadence already has posts scheduled against it.
        assert!(
            UPDATE_AUTOMATION.contains("and status = 'draft'"),
            "{UPDATE_AUTOMATION}"
        );
    }

    #[test]
    fn a_launched_automation_cannot_go_back_to_review() {
        assert!(AutomationStatus::Review.can_transition_to(AutomationStatus::Launched));
        assert!(!AutomationStatus::Launched.can_transition_to(AutomationStatus::Review));
        assert!(AutomationStatus::Launched.can_transition_to(AutomationStatus::Cancelled));
        assert!(AutomationStatus::Completed.is_terminal());
        assert!(AutomationStatus::Cancelled.is_terminal());
    }

    #[test]
    fn each_lifecycle_timestamp_is_stamped_by_the_transition_that_earns_it() {
        // One statement for every transition, so none forgets its timestamp.
        for (state, column) in [
            ("launched", "launched_at"),
            ("completed", "completed_at"),
            ("cancelled", "cancelled_at"),
        ] {
            assert!(
                SET_STATUS.contains(&format!("when $3 = '{state}' then coalesce($4, {column})")),
                "{state} does not stamp {column}: {SET_STATUS}"
            );
        }
    }

    #[test]
    fn the_horizon_never_walks_backwards() {
        // Two racing extends must not un-schedule days.
        assert!(
            EXTEND_THROUGH.contains("greatest($2, coalesce(scheduled_through, $2))"),
            "{EXTEND_THROUGH}"
        );
        // Only these statuses move the horizon. `generating` is for the generate consumer; `draft` and the
        // terminal states get a 409 from the handler.
        assert!(
            EXTEND_THROUGH.contains("status in ('generating', 'review', 'launched')"),
            "{EXTEND_THROUGH}"
        );
        for forbidden in ["'draft'", "'cancelled'", "'completed'"] {
            assert!(
                !EXTEND_THROUGH.contains(forbidden),
                "{forbidden} can move the horizon: {EXTEND_THROUGH}"
            );
        }
    }

    #[test]
    fn the_live_name_uniqueness_is_partial_and_case_insensitive() {
        // A cancelled name must be reusable, and the match must ignore case.
        let migration = include_str!("../migrations/0015_automations.sql");
        assert!(migration.contains("on automations (workspace_id, lower(name))"));
        assert!(migration.contains("where status not in ('cancelled', 'completed')"));
    }

    #[test]
    fn the_completion_sweep_matches_its_partial_index() {
        let migration = include_str!("../migrations/0015_automations.sql");
        assert!(migration.contains(
            "automations_launched_idx on automations (scheduled_through) where status = 'launched'"
        ));
        assert!(
            SELECT_FINISHED.contains("status = 'launched'"),
            "{SELECT_FINISHED}"
        );
        assert!(
            SELECT_FINISHED.contains("scheduled_through < $1"),
            "{SELECT_FINISHED}"
        );
    }

    #[test]
    fn the_listing_takes_an_offset_so_its_order_has_to_be_total() {
        // Without the id tiebreak, rows created in one instant can repeat or vanish across a page
        // boundary. The in-memory store sorts by the same key.
        assert!(
            SELECT_AUTOMATIONS.contains("order by created_at desc, id desc"),
            "{SELECT_AUTOMATIONS}"
        );
        assert!(
            SELECT_AUTOMATIONS.contains("offset"),
            "{SELECT_AUTOMATIONS}"
        );
    }

    #[test]
    fn the_listing_and_the_count_share_their_filters() {
        for filter in ["workspace_id = $1", "($2::text is null or status = $2)"] {
            assert!(
                SELECT_AUTOMATIONS.contains(filter),
                "{filter} missing from the listing"
            );
            assert!(
                COUNT_AUTOMATIONS.contains(filter),
                "{filter} missing from the count"
            );
        }
    }

    #[test]
    fn an_owner_change_writes_the_owner_and_the_influencer_together() {
        // One guard for both columns, so an edit cannot leave an influencer owner with no
        // influencer, or a brand owner with the old one.
        for assignment in [
            "owner_type = case when $13 then $14 else owner_type end",
            "influencer_id = case when $13 then $15 else influencer_id end",
        ] {
            assert!(
                UPDATE_AUTOMATION.contains(assignment),
                "{UPDATE_AUTOMATION}"
            );
        }
    }

    /// This file, for the scans that read the chain a statement is run through.
    const THIS_FILE: &str = include_str!("automations.rs");

    #[test]
    fn the_automation_statements_bind_as_many_values_as_they_name() {
        // `UPDATE_AUTOMATION` guards several columns on one `$7`, so a new column needs a new bind.
        crate::bind_audit::assert_agree(THIS_FILE, "INSERT_AUTOMATION", INSERT_AUTOMATION);
        crate::bind_audit::assert_agree(THIS_FILE, "UPDATE_AUTOMATION", UPDATE_AUTOMATION);
        assert!(crate::bind_audit::placeholders(INSERT_AUTOMATION) >= 15);
        assert!(crate::bind_audit::placeholders(UPDATE_AUTOMATION) >= 12);
    }

    #[test]
    fn the_column_list_and_the_mapper_agree() {
        for column in COLUMNS.split(',').map(str::trim) {
            assert!(
                SELECT_AUTOMATION.contains(column),
                "`{column}` missing from the read"
            );
            assert!(
                INSERT_AUTOMATION.contains(column),
                "`{column}` missing from the insert"
            );
        }
    }

    #[test]
    fn no_statement_repeats_the_tenant_predicate() {
        for sql in [
            SELECT_AUTOMATIONS,
            SELECT_AUTOMATION,
            UPDATE_AUTOMATION,
            SET_STATUS,
        ] {
            assert!(
                !sql.contains("team_id"),
                "the policy filters, not the statement: {sql}"
            );
        }
        assert!(
            INSERT_AUTOMATION.contains("team_id"),
            "the insert must stamp it"
        );
    }
    #[test]
    fn the_hold_is_stamped_and_dropped_by_the_same_statement() {
        // `paused_at` must be cleared on leaving `paused`, as `0044`'s constraint requires.
        assert!(
            SET_STATUS.contains("paused_at = case when $3 = 'paused' then $4 else null end"),
            "{SET_STATUS}"
        );
        let migration = include_str!("../migrations/0044_automation_pause.sql");
        assert!(
            migration.contains("check ((status = 'paused') = (paused_at is not null))"),
            "the constraint the `else null` exists for is not in 0044"
        );
    }

    #[test]
    fn resuming_is_not_something_the_generic_status_write_can_do() {
        // The machine permits `paused -> launched`, but this statement must not perform it; see
        // `resume`.
        assert!(AutomationStatus::Paused.can_transition_to(AutomationStatus::Launched));
        assert!(
            RESUME.contains("where id = $1 and status = 'paused'"),
            "the resume's compare-and-set is what the whole transaction commits under: {RESUME}"
        );
        assert!(
            RESUME.contains("paused_at = null"),
            "a resumed run that keeps its hold timestamp violates 0044's constraint: {RESUME}"
        );
        assert!(
            RESUME.contains("scheduled_through = scheduled_through + $2"),
            "a resume that does not walk the horizon completes the run while its posts wait:              {RESUME}"
        );
        // No other exit from `paused` moves the horizon. Checked on the assignment, because `returning`
        // names the column.
        assert!(!SET_STATUS.contains("scheduled_through ="), "{SET_STATUS}");
    }

    #[test]
    fn the_completion_sweep_cannot_reach_a_held_run() {
        // `completed` is terminal, so a paused run must not be completed: the machine has no such edge, and
        // the sweep reads only `launched` rows.
        assert!(!AutomationStatus::Paused.can_transition_to(AutomationStatus::Completed));
        assert!(
            SELECT_FINISHED.contains("status = 'launched'"),
            "{SELECT_FINISHED}"
        );
        assert!(
            !SELECT_FINISHED.contains("'paused'"),
            "the sweep must not look at a held run: {SELECT_FINISHED}"
        );
    }

    #[test]
    fn the_status_check_lists_exactly_the_state_machines_states() {
        // The check constraint must list every `AutomationStatus` state. `0044` replaces `0015`'s
        // constraint, so the last one written is the one compared.
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("migrations");
        let mut files: Vec<_> = std::fs::read_dir(&dir)
            .expect("migrations/ must be readable")
            .map(|entry| entry.expect("a readable dir entry").path())
            .filter(|path| path.extension().is_some_and(|ext| ext == "sql"))
            .collect();
        files.sort();

        let mut listed: Option<Vec<String>> = None;
        for path in &files {
            let sql = std::fs::read_to_string(path).expect("a readable migration");
            let mut from = 0;
            while let Some(at) = sql[from..].find("automations_status_valid") {
                let rest = &sql[from + at..];
                let Some(open) = rest.find("status in (") else {
                    break;
                };
                let tail = &rest[open + "status in (".len()..];
                let close = tail.find(')').expect("a closed status list");
                listed = Some(
                    tail[..close]
                        .split(',')
                        .map(|word| word.trim().trim_matches('\'').to_owned())
                        .filter(|word| !word.is_empty())
                        .collect(),
                );
                from += at + open;
            }
        }

        let listed = listed.expect("some migration must constrain `automations.status`");
        let expected: Vec<String> = AutomationStatus::ALL
            .iter()
            .map(|state| state.as_str().to_owned())
            .collect();
        assert_eq!(
            listed, expected,
            "the column's check constraint and `AutomationStatus` list different states"
        );
    }
}
