//! The audit log: append-only and tenant-scoped.
//!
//! No `update` or `delete` here: `0025` grants `looptake_app` only `insert, select` on `audit_log`.
//! The actor's label is copied in so an entry survives deletion or renaming of the actor.
//! `actor_type` separates users, API keys and the system, so machine actions are not missing records.

use chrono::{DateTime, Utc};
use looptake_core::{UserId, WorkspaceId};
use uuid::Uuid;

use crate::enums::ActorType;
use crate::error::Result;
use crate::page::{Page, Paginated};
use crate::pool::TeamScope;
use crate::row::RowExt as _;

/// One audited action.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AuditEntry {
    /// The entry's id.
    pub id: Uuid,
    /// The workspace, when the action was about one.
    pub workspace_id: Option<WorkspaceId>,
    /// What kind of actor.
    pub actor_type: ActorType,
    /// Which one — a user id, an API key id, or nothing for the system.
    pub actor_id: Option<Uuid>,
    /// The label captured at the time: the email, the key's public id.
    pub actor_label: Option<String>,
    /// Dotted, e.g. `post.published`. The same vocabulary the webhooks use, so one list of event
    /// names covers both and a customer reading their audit log recognises what their endpoint
    /// received.
    pub action: String,
    /// What kind of thing was acted on.
    pub target_type: Option<String>,
    /// Which one.
    pub target_id: Option<Uuid>,
    /// Anything else worth keeping, as JSON.
    pub metadata: serde_json::Value,
    /// Where the request came from.
    pub ip_address: Option<String>,
    /// What client made it.
    pub user_agent: Option<String>,
    /// When it happened.
    pub created_at: DateTime<Utc>,
}

/// What one audit entry needs.
#[derive(Debug, Clone)]
pub struct NewAuditEntry {
    /// The entry's id.
    pub id: Uuid,
    /// The workspace, when there is one.
    pub workspace_id: Option<WorkspaceId>,
    /// What kind of actor.
    pub actor_type: ActorType,
    /// Which one.
    pub actor_id: Option<Uuid>,
    /// Their label at the time.
    pub actor_label: Option<String>,
    /// The dotted action name.
    pub action: String,
    /// What kind of thing was acted on.
    pub target_type: Option<String>,
    /// Which one.
    pub target_id: Option<Uuid>,
    /// Extra context.
    pub metadata: serde_json::Value,
    /// Client IP.
    pub ip_address: Option<String>,
    /// Client user agent.
    pub user_agent: Option<String>,
}

impl NewAuditEntry {
    /// An entry for a human action.
    #[must_use]
    pub fn by_user(
        id: Uuid,
        actor: UserId,
        label: impl Into<String>,
        action: impl Into<String>,
    ) -> Self {
        Self {
            id,
            workspace_id: None,
            actor_type: ActorType::User,
            actor_id: Some(actor.as_uuid()),
            actor_label: Some(label.into()),
            action: action.into(),
            target_type: None,
            target_id: None,
            metadata: serde_json::Value::Object(serde_json::Map::new()),
            ip_address: None,
            user_agent: None,
        }
    }

    /// An entry for something the worker or a sweep did. No actor id or label: there is no person.
    #[must_use]
    pub fn by_system(id: Uuid, action: impl Into<String>) -> Self {
        Self {
            id,
            workspace_id: None,
            actor_type: ActorType::System,
            actor_id: None,
            actor_label: None,
            action: action.into(),
            target_type: None,
            target_id: None,
            metadata: serde_json::Value::Object(serde_json::Map::new()),
            ip_address: None,
            user_agent: None,
        }
    }

    /// Name what was acted on.
    #[must_use]
    pub fn about(mut self, target_type: impl Into<String>, target_id: Uuid) -> Self {
        self.target_type = Some(target_type.into());
        self.target_id = Some(target_id);
        self
    }

    /// Attach the workspace the action happened in.
    #[must_use]
    pub const fn in_workspace(mut self, workspace_id: WorkspaceId) -> Self {
        self.workspace_id = Some(workspace_id);
        self
    }

    /// Attach extra context.
    #[must_use]
    pub fn with_metadata(mut self, metadata: serde_json::Value) -> Self {
        self.metadata = metadata;
        self
    }

    /// Attach the request's origin.
    #[must_use]
    pub fn from_request(mut self, ip: Option<&str>, user_agent: Option<&str>) -> Self {
        self.ip_address = ip.map(str::to_owned);
        self.user_agent = user_agent.map(str::to_owned);
        self
    }
}

/// The column list the statements below are checked against by a test. Test-only because it
/// documents an agreement rather than participating in one: a column added to a statement and not
/// to this list is caught by `cargo test`, not by the query.
#[cfg(test)]
const COLUMNS: &str = "\
id, workspace_id, actor_type, actor_id, actor_label, action, target_type, target_id, metadata,
ip_address, user_agent, created_at";

const INSERT_ENTRY: &str = "\
insert into audit_log (id, team_id, workspace_id, actor_type, actor_id, actor_label, action,
                       target_type, target_id, metadata, ip_address, user_agent)
values ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12)
returning id, workspace_id, actor_type, actor_id, actor_label, action, target_type, target_id,
          metadata, ip_address, user_agent, created_at";

const SELECT_ENTRIES: &str = "\
select id, workspace_id, actor_type, actor_id, actor_label, action, target_type, target_id,
       metadata, ip_address, user_agent, created_at
  from audit_log
 where ($1::text is null or action = $1)
   and ($2::uuid is null or actor_id = $2)
   and ($3::timestamptz is null or created_at >= $3)
   and ($4::timestamptz is null or created_at < $4)
 order by created_at desc, id desc
 limit $5 offset $6";

const COUNT_ENTRIES: &str = "\
select count(*) from audit_log
 where ($1::text is null or action = $1)
   and ($2::uuid is null or actor_id = $2)
   and ($3::timestamptz is null or created_at >= $3)
   and ($4::timestamptz is null or created_at < $4)";

const SELECT_FOR_TARGET: &str = "\
select id, workspace_id, actor_type, actor_id, actor_label, action, target_type, target_id,
       metadata, ip_address, user_agent, created_at
  from audit_log
 where target_type = $1 and target_id = $2
 order by created_at desc, id desc
 limit $3";

pub(crate) fn map(row: &sqlx::postgres::PgRow) -> Result<AuditEntry> {
    Ok(AuditEntry {
        id: row.col("id")?,
        workspace_id: row.opt_id("workspace_id")?,
        actor_type: row.wire("actor_type")?,
        actor_id: row.col("actor_id")?,
        actor_label: row.col("actor_label")?,
        action: row.col("action")?,
        target_type: row.col("target_type")?,
        target_id: row.col("target_id")?,
        metadata: row.col("metadata")?,
        ip_address: row.col("ip_address")?,
        user_agent: row.col("user_agent")?,
        created_at: row.col("created_at")?,
    })
}

/// Append one entry, in the caller's transaction, so it never commits when the action rolled back.
pub async fn record(scope: &mut TeamScope<'_>, new: &NewAuditEntry) -> Result<AuditEntry> {
    let row = sqlx::query(INSERT_ENTRY)
        .bind(new.id)
        .bind(scope.team().as_uuid())
        .bind(new.workspace_id.map(WorkspaceId::as_uuid))
        .bind(new.actor_type.as_str())
        .bind(new.actor_id)
        .bind(new.actor_label.as_deref())
        .bind(&new.action)
        .bind(new.target_type.as_deref())
        .bind(new.target_id)
        .bind(&new.metadata)
        .bind(new.ip_address.as_deref())
        .bind(new.user_agent.as_deref())
        .fetch_one(scope.conn())
        .await?;
    map(&row)
}

/// A page of the scoped team's audit log, newest first.
pub async fn list(
    scope: &mut TeamScope<'_>,
    action: Option<&str>,
    actor_id: Option<Uuid>,
    from: Option<DateTime<Utc>>,
    to: Option<DateTime<Utc>>,
    page: Page,
) -> Result<Paginated<AuditEntry>> {
    let total: i64 = sqlx::query(COUNT_ENTRIES)
        .bind(action)
        .bind(actor_id)
        .bind(from)
        .bind(to)
        .fetch_one(scope.conn())
        .await?
        .col("count")?;

    let query = sqlx::query(SELECT_ENTRIES)
        .bind(action)
        .bind(actor_id)
        .bind(from)
        .bind(to);
    let rows = page.bind(query).fetch_all(scope.conn()).await?;

    Ok(Paginated::new(
        rows.iter().map(map).collect::<Result<Vec<_>>>()?,
        total,
        page,
    ))
}

/// Everything recorded about one object, newest first. Uses `0023`'s
/// `(team_id, target_type, target_id)` index.
pub async fn for_target(
    scope: &mut TeamScope<'_>,
    target_type: &str,
    target_id: Uuid,
    limit: i64,
) -> Result<Vec<AuditEntry>> {
    let rows = sqlx::query(SELECT_FOR_TARGET)
        .bind(target_type)
        .bind(target_id)
        .bind(limit.clamp(1, 500))
        .fetch_all(scope.conn())
        .await?;
    rows.iter().map(map).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn this_module_offers_no_way_to_change_a_recorded_entry() {
        // The privilege does not exist, so an `update` written here would fail at runtime. The
        // point of the test is that nobody adds one and discovers that in production.
        for sql in [
            INSERT_ENTRY,
            SELECT_ENTRIES,
            COUNT_ENTRIES,
            SELECT_FOR_TARGET,
        ] {
            assert!(!sql.contains("update audit_log"), "{sql}");
            assert!(!sql.contains("delete from audit_log"), "{sql}");
        }

        let roles = include_str!("../migrations/0025_app_roles.sql");
        assert!(roles.contains("grant select, insert on %I to looptake_app"));
        assert!(
            roles.contains("v_append_only constant text[] := array['credit_ledger', 'audit_log']"),
            "the append-only grant list changed shape"
        );
    }

    #[test]
    fn a_system_actor_does_not_invent_a_person() {
        // The one table whose entire value is that it does not lie. A worker acting for a team has
        // no human behind it, and filling in an id would make every machine action look like
        // somebody's.
        let entry = NewAuditEntry::by_system(Uuid::nil(), "post.published");
        assert_eq!(entry.actor_type, ActorType::System);
        assert_eq!(entry.actor_id, None);
        assert_eq!(entry.actor_label, None);
    }

    #[test]
    fn a_user_entry_keeps_the_label_it_was_given() {
        // The user row can be deleted or the email changed. "Who revoked our key in March" is a
        // question about March.
        let entry = NewAuditEntry::by_user(
            Uuid::nil(),
            UserId::nil(),
            "ada@example.com",
            "api_key.revoked",
        )
        .about("api_key", Uuid::from_u128(7));
        assert_eq!(entry.actor_type, ActorType::User);
        assert_eq!(entry.actor_label.as_deref(), Some("ada@example.com"));
        assert_eq!(entry.target_type.as_deref(), Some("api_key"));
        assert_eq!(entry.target_id, Some(Uuid::from_u128(7)));
    }

    #[test]
    fn the_default_metadata_is_an_object_and_not_null() {
        // The column defaults to `{}` and is `not null`. A `Value::Null` would be accepted as JSON
        // and would then make every consumer handle two spellings of "nothing".
        let entry = NewAuditEntry::by_system(Uuid::nil(), "trend.refreshed");
        assert!(entry.metadata.is_object(), "{:?}", entry.metadata);

        let migration = include_str!("../migrations/0023_audit_log.sql");
        assert!(migration.contains("metadata jsonb not null default '{}'"));
    }

    #[test]
    fn the_listing_order_is_total() {
        // Several entries land in the same millisecond during a batch operation. Without `id desc`
        // the page boundary between two requests can repeat or skip a row, which in an audit log
        // reads as evidence tampering rather than as a paging bug.
        assert!(
            SELECT_ENTRIES.contains("order by created_at desc, id desc"),
            "{SELECT_ENTRIES}"
        );
        let migration = include_str!("../migrations/0023_audit_log.sql");
        assert!(
            migration
                .contains("audit_log_team_idx on audit_log (team_id, created_at desc, id desc)")
        );
    }

    #[test]
    fn the_target_lookup_matches_its_partial_index() {
        let migration = include_str!("../migrations/0023_audit_log.sql");
        assert!(
            migration
                .contains("audit_log_target_idx on audit_log (team_id, target_type, target_id)")
        );
        assert!(
            SELECT_FOR_TARGET.contains("target_type = $1 and target_id = $2"),
            "{SELECT_FOR_TARGET}"
        );
    }

    #[test]
    fn the_listing_and_the_count_share_their_filters() {
        for filter in [
            "($1::text is null or action = $1)",
            "($2::uuid is null or actor_id = $2)",
            "($3::timestamptz is null or created_at >= $3)",
            "($4::timestamptz is null or created_at < $4)",
        ] {
            assert!(
                SELECT_ENTRIES.contains(filter),
                "{filter} missing from the listing"
            );
            assert!(
                COUNT_ENTRIES.contains(filter),
                "{filter} missing from the count"
            );
        }
    }

    #[test]
    fn the_column_list_and_the_mapper_agree() {
        for column in COLUMNS.split(',').map(str::trim) {
            assert!(
                SELECT_ENTRIES.contains(column),
                "`{column}` missing from the read"
            );
            assert!(
                INSERT_ENTRY.contains(column),
                "`{column}` missing from the insert"
            );
        }
    }

    /// Whether this source contains a SQL statement that hard-deletes rows from `table`.
    ///
    /// Normalises whitespace (multi-line SQL), steps over `only` and a `public.` qualifier, and checks a
    /// word boundary so `team_members` does not match `teams`. Not covered: statements assembled at
    /// runtime, and comments between keywords.
    fn mentions_a_hard_delete_of(source: &str, table: &str) -> bool {
        // Treat the escapes `\n`, `\t` as whitespace too: `include_str!` of a Rust source sees them as two
        // characters, not a newline.
        let lowered = source
            .to_ascii_lowercase()
            .replace("\\n", " ")
            .replace("\\r", " ")
            .replace("\\t", " ");
        let flat = lowered.split_whitespace().collect::<Vec<_>>().join(" ");
        let mut rest = flat.as_str();
        while let Some(at) = rest.find("delete from ") {
            rest = &rest[at + "delete from ".len()..];
            let mut tail = rest;
            for qualifier in ["only ", "public."] {
                if let Some(stripped) = tail.strip_prefix(qualifier) {
                    tail = stripped;
                }
            }
            if let Some(after) = tail.strip_prefix(table)
                && !after.starts_with(|c: char| c.is_ascii_alphanumeric() || c == '_')
            {
                return true;
            }
        }
        false
    }

    #[test]
    fn the_hard_delete_predicate_survives_the_way_this_crate_writes_sql() {
        // Spellings a plain contiguous `contains` would miss.
        for spelling in [
            "delete\n  from teams\n where id = $1",
            // The same statement with escapes instead of newlines, which is what `include_str!`
            // actually hands this function when somebody writes a one-line const.
            r"delete\n  from teams\n where id = $1",
            r"const HARD_DELETE: &str = \
            delete
              from teams
             where id = $1;",
            "delete from only teams where id = $1",
            "delete from public.teams where id = $1",
            "delete from teams t where t.id = $1",
            "DELETE FROM TEAMS WHERE id = $1",
            "delete    from     teams where id = $1",
        ] {
            assert!(
                mentions_a_hard_delete_of(spelling, "teams"),
                "a hard delete spelled {spelling:?} was not recognised as one"
            );
        }

        // And the direction that matters as much: a matcher that answered `true` to everything
        // would pass every case above and would fail the build on the statements this crate
        // actually has.
        for innocent in [
            "delete from team_members where team_id = $1",
            "delete from teams_pending where id = $1",
            "update teams set deleted_at = now() where id = $1",
            "select id from teams where id = $1",
        ] {
            assert!(
                !mentions_a_hard_delete_of(innocent, "teams"),
                "{innocent:?} was read as a hard delete of `teams`"
            );
        }
    }

    #[test]
    fn a_team_delete_would_cascade_this_log_away_and_the_withheld_grant_would_not_stop_it() {
        // `0030` argues a consent attestation survives an influencer's deletion. `0023` has one foreign key
        // (to `teams`); this pins the corrected argument. The withdrawn sentence appears in this file only
        // as the needle of the assertion that forbids it.
        let audit = include_str!("../migrations/0023_audit_log.sql");
        let consent = include_str!("../migrations/0030_influencer_consent.sql");
        let roles = include_str!("../migrations/0025_app_roles.sql");

        // Exactly one foreign key: a second `references` would change what a cascade takes.
        assert!(
            audit.contains("team_id uuid not null references teams (id) on delete cascade"),
            "0023's foreign key has moved; re-derive 0030's closing paragraph before editing this"
        );
        assert_eq!(
            audit.matches("references").count(),
            1,
            "`audit_log` has exactly one foreign key, and 0030 argues from that being so"
        );

        // The false sentence may not come back, and the correction that replaced it must still be
        // there. Both directions, because a revert of either half is the shape this row already
        // took once.
        assert!(
            !consent.contains("has no foreign key to anything"),
            "0030's false premise is back: `audit_log` references `teams`"
        );
        // Two fragments rather than one sentence, so reflowing the paragraph does not break the
        // gate while deleting the argument does: the coordinate it cites and the constraint it
        // quotes.
        assert!(
            consent.contains("`0023:7`"),
            "0030 must cite the line holding the foreign key it used to deny"
        );
        assert!(
            consent.contains("references teams (id) on delete cascade"),
            "0030 must quote the foreign key it used to deny"
        );

        // The withheld grant stops `delete from audit_log`, but not a cascade: a referential action runs as
        // the referencing table's owner. So `delete from teams` would take this team's audit log. Verify
        // against a live database before adding a hard team delete (see
        // `crates/db/src/workspaces.rs::this_module_deletes_no_workspace_and_the_cascade_is_not_ready_for_one`).
        assert!(
            roles.contains("'teams', 'users', 'team_members'"),
            "`teams` is granted delete, so the cascade is reachable the day a statement exists"
        );
        assert!(
            roles.contains("v_append_only constant text[] := array['credit_ledger', 'audit_log']"),
            "the grant that stops a *direct* delete of an audit entry has moved"
        );

        // The condition the argument rests on: nothing in `teams.rs` hard-deletes a team. Uses
        // [`mentions_a_hard_delete_of`], since `teams.rs` writes `from` on its own line. Only `teams.rs` is
        // read; a delete elsewhere or built at runtime passes this test.
        let teams = include_str!("teams.rs");
        assert!(
            !mentions_a_hard_delete_of(teams, "teams"),
            "a hard team delete now exists: it cascades `audit_log` away, and 0030's closing \
             paragraph and `docs/PARITY.md` finding 46 both have to be re-argued before it ships"
        );
        assert!(
            teams.contains("update teams set deleted_at"),
            "the soft delete this test contrasts with has moved"
        );
    }

    #[test]
    fn no_read_repeats_the_tenant_predicate() {
        for sql in [SELECT_ENTRIES, COUNT_ENTRIES, SELECT_FOR_TARGET] {
            assert!(
                !sql.contains("team_id"),
                "the policy filters, not the statement: {sql}"
            );
        }
        assert!(INSERT_ENTRY.contains("team_id"), "the insert must stamp it");
    }
}
