//! Postgres: the schema, the migrations, and the repositories every other crate reads through.
//!
//! Tenancy is forced row-level security on `looptake.team_id`, set per transaction by
//! [`TeamScope`]; unscoped queries see zero rows. Repositories take a [`TeamScope`] or, before a
//! tenant exists, [`Unscoped`]. Queries are runtime-checked `sqlx::query` with binds, never
//! `query!`; dynamic SQL uses only `&'static str` fragments. Fleet-wide sweeps are per-team jobs.

pub mod accounts;
pub mod admin;
pub mod analytics;
pub mod api_keys;
pub mod approvals;
pub mod assets;
pub mod audit;
pub mod automations;
pub mod billing;
pub mod brand;
pub mod brand_kits;
pub mod branding;
pub mod comments;
pub mod content;
pub mod creations;
pub mod elements;
pub mod enums;
pub mod error;
pub mod generations;
pub mod idempotency;
pub mod ids;
pub mod influencers;
pub mod invitations;
pub mod jobs;
pub mod lab;
pub mod lab_chains;
pub mod notifications;
pub mod oauth;
pub mod orders;
pub mod page;
pub mod pool;
pub mod posts;
pub mod productions;
pub mod providers;
pub mod quotas;
pub mod reports;
mod row;
pub mod sessions;
pub mod shares;
pub mod subscriptions;
pub mod teams;
pub mod trends;
pub mod usage;
pub mod users;
pub mod vicevox;
pub mod webhooks;
pub mod workspaces;

pub use enums::{
    ActorType, AssetKind, AssetSource, BillingInterval, DeliveryStatus, InvoiceStatus, JobStatus,
    OwnerType, ScheduleKind, SubscriptionStatus,
};
pub use error::{DbError, Result};
pub use ids::{TypedId, generate, uuid_v7};
pub use page::{DEFAULT_PAGE_SIZE, MAX_PAGE_SIZE, Page, Paginated};
pub use pool::{
    Db, LoginRole, PlatformScope, PoolConfig, ScopeStatement, TeamScope, TenantScope, Unscoped,
};

/// Every migration, embedded, so a binary carries the schema it was compiled against.
///
/// `sqlx::migrate!` needs no database at compile time, unlike `query!`.
pub static MIGRATOR: sqlx::migrate::Migrator = sqlx::migrate!("./migrations");

/// The role every process must connect as.
///
/// Not the schema owner or a superuser: both bypass RLS on the tables that are not `force`d
/// (`0024_rls_completeness.sql`), silently. [`Db::connect`] refuses any other role.
pub const APP_ROLE: &str = "looptake_app";

/// The role the worker connects as: [`APP_ROLE`] plus the job-queue functions and trend writes.
pub const WORKER_ROLE: &str = "looptake_worker";

#[cfg(test)]
pub(crate) mod bind_audit {
    //! Does a statement bind as many values as it names?
    //!
    //! No Postgres runs in tests, so a missing `.bind` would only fail at run time. This covers
    //! only statements whose whole bind chain is at the call site (not those finished by
    //! `Page::bind`), and does not check bind order.

    /// The highest `$N` in a statement, having checked that every number below it is used.
    ///
    /// Also fails on gaps, which Postgres refuses.
    pub(crate) fn placeholders(sql: &str) -> usize {
        let mut used = std::collections::BTreeSet::new();
        let bytes = sql.as_bytes();
        let mut index = 0;
        while index < bytes.len() {
            if bytes[index] == b'$' {
                let start = index + 1;
                let mut end = start;
                while end < bytes.len() && bytes[end].is_ascii_digit() {
                    end += 1;
                }
                if end > start {
                    used.insert(sql[start..end].parse::<usize>().expect("digits"));
                }
                index = end.max(start);
            } else {
                index += 1;
            }
        }
        let highest = used.iter().copied().max().unwrap_or(0);
        assert!(highest > 0, "a statement with no placeholders: {sql}");
        let expected: std::collections::BTreeSet<usize> = (1..=highest).collect();
        assert_eq!(
            used, expected,
            "the placeholders in this statement are not 1..={highest} with no gaps: {sql}"
        );
        highest
    }

    /// How many values the chain that runs `query_name` binds.
    ///
    /// Anchored on `sqlx::query(NAME)` so a renamed statement fails loudly. The chain ends at the
    /// first `.fetch` or `.execute`.
    pub(crate) fn binds(source: &str, query_name: &str) -> usize {
        let anchor = format!("sqlx::query({query_name})");
        let sites = source.matches(anchor.as_str()).count();
        assert_eq!(
            sites, 1,
            "`{anchor}` appears {sites} times; this reader takes the one chain that follows it"
        );
        let from = source.find(anchor.as_str()).expect("counted above") + anchor.len();
        let rest = &source[from..];
        let end = [".fetch", ".execute("]
            .into_iter()
            .filter_map(|terminator| rest.find(terminator))
            .min()
            .unwrap_or_else(|| panic!("the chain after `{anchor}` never fetches or executes"));
        rest[..end].matches(".bind(").count()
    }

    /// One statement's two halves, compared.
    pub(crate) fn assert_agree(source: &str, query_name: &str, sql: &str) {
        let named = placeholders(sql);
        let bound = binds(source, query_name);
        assert_eq!(
            bound, named,
            "`{query_name}` names {named} placeholders and its caller binds {bound}. Postgres \
             refuses the whole statement, on the first row, with an error naming neither the \
             column that moved nor this file."
        );
    }
}

#[cfg(test)]
mod schema_tests {
    //! The migrations' CHECK constraints must match the domain enums. Parsed from the `.sql`
    //! text so this runs without a database.

    use std::collections::BTreeMap;

    use looptake_core::{ApprovalStatus, Format, Platform};

    const M0002_TEAMS: &str = include_str!("../migrations/0002_teams.sql");
    const M0012_GENERATIONS: &str = include_str!("../migrations/0012_generations.sql");
    const M0013_CONTENT: &str = include_str!("../migrations/0013_content.sql");
    const M0032_APPROVAL: &str = include_str!("../migrations/0032_post_approval.sql");

    /// Pull the quoted values out of the first `check (<column> in (...))` for `column`.
    ///
    /// Deliberately naive: it only has to handle the shapes written in `migrations/`.
    fn check_list(sql: &str, column: &str) -> Vec<String> {
        let needle = format!("{column} in (");
        let start = sql
            .find(&needle)
            .unwrap_or_else(|| panic!("no `{needle}` in migration"));
        let rest = &sql[start + needle.len()..];
        let end = rest.find(')').expect("unterminated check list");
        rest[..end]
            .split(',')
            .map(|piece| piece.trim().trim_matches('\'').to_owned())
            .filter(|piece| !piece.is_empty())
            .collect()
    }

    #[test]
    fn the_format_check_lists_exactly_the_eighteen_formats() {
        // A new `Format` without a migration would fail at the INSERT.
        let expected: Vec<String> = Format::ALL
            .iter()
            .map(|f| (*f).as_str().to_owned())
            .collect();
        for (migration, name) in [
            (M0012_GENERATIONS, "generations"),
            (M0013_CONTENT, "content"),
        ] {
            let listed = check_list(migration, "format");
            assert_eq!(listed, expected, "{name}.format drifted from Format::ALL");
        }
    }

    #[test]
    fn accounts_and_targets_can_only_be_vicevox() {
        let migration = include_str!("../migrations/0117_vicevox_only.sql");
        let checks: Vec<_> = migration
            .lines()
            .filter(|line| line.contains("check (platform in"))
            .map(|line| check_list(line, "platform"))
            .collect();
        let only = vec![Platform::ViceVox.as_str().to_owned()];
        assert_eq!(checks, vec![only.clone(), only]);
    }

    #[test]
    fn no_key_sealed_before_vicevox_only_survives_it() {
        // The vault's authenticated data changed, so no sealed key opens: every account and target
        // goes, and each post that has not finished is cancelled.
        let migration = include_str!("../migrations/0117_vicevox_only.sql");
        assert!(migration.contains("delete from post_targets;\n"));
        assert!(migration.contains("delete from social_accounts;\n"));
        let cancelled = check_list(migration, "status");
        let unfinished: Vec<String> = looptake_core::PostStatus::ALL
            .iter()
            .filter(|status| !status.is_poll_terminal())
            .map(|status| status.as_str().to_owned())
            .collect();
        assert_eq!(cancelled, unfinished);
    }

    #[test]
    fn the_worker_may_prune_the_trend_library() {
        // `trends::prune` deletes as the worker role; without the grant the daily refresh dies.
        assert!(crate::trends::PRUNE_TRENDS.starts_with("delete from trends"));
        let grant = include_str!("../migrations/0092_trends_prune_grant.sql");
        assert!(grant.contains("grant delete on trends to looptake_worker"));
    }

    #[test]
    fn the_approval_check_lists_exactly_the_three_approval_states() {
        let expected: Vec<String> = ApprovalStatus::ALL
            .iter()
            .map(|s| (*s).as_str().to_owned())
            .collect();
        assert_eq!(check_list(M0032_APPROVAL, "approval_status"), expected);
    }

    #[test]
    fn the_approval_column_is_nullable_and_nothing_backfills_it() {
        // A default or backfill would freeze every scheduled post behind an unrequested review.
        assert!(
            M0032_APPROVAL.contains("alter table posts add column approval_status text\n"),
            "approval_status must be added with no default"
        );
        assert!(
            !M0032_APPROVAL.contains("update posts set approval_status"),
            "0032 must not backfill an approval state onto posts that never needed one"
        );
        assert!(
            M0032_APPROVAL.contains("add column approval_required boolean not null default false"),
            "the workspace switch must default off"
        );
    }

    #[test]
    fn the_consent_checks_list_exactly_the_vocabularies_the_domain_has() {
        // An unparseable consent value would break the render gate.
        use looptake_core::{ArtefactKind, ConsentAction, ConsentStatus, SubjectKind};

        const M0030: &str = include_str!("../migrations/0030_influencer_consent.sql");

        assert_eq!(
            check_list(M0030, "consent_status"),
            ConsentStatus::ALL
                .iter()
                .map(|status| (*status).as_str().to_owned())
                .collect::<Vec<_>>()
        );
        assert_eq!(
            check_list(M0030, "action"),
            ConsentAction::ALL
                .iter()
                .map(|action| (*action).as_str().to_owned())
                .collect::<Vec<_>>()
        );
        assert_eq!(
            check_list(M0030, "subject_kind"),
            SubjectKind::ALL
                .iter()
                .map(|kind| (*kind).as_str().to_owned())
                .collect::<Vec<_>>()
        );
        assert_eq!(
            check_list(M0030, "artefact_kind"),
            ArtefactKind::ALL
                .iter()
                .map(|kind| (*kind).as_str().to_owned())
                .collect::<Vec<_>>()
        );
    }

    #[test]
    fn a_session_with_no_tenant_sees_no_consent_records() {
        // Consent records name private individuals; the table must have a tenant policy.
        const M0030: &str = include_str!("../migrations/0030_influencer_consent.sql");
        assert!(
            M0030.contains("select looptake_enable_tenant_rls('influencer_consents')"),
            "the consent history has no row-level-security policy"
        );
        assert!(
            M0030.contains("select looptake_assert_rls_complete()"),
            "0030 does not re-assert policy completeness"
        );
        // `0025` sets no default privileges; this table is granted insert and select only.
        assert!(
            M0030.contains("grant select, insert on influencer_consents to looptake_app"),
            "the consent history is not append-only by grant"
        );
    }

    #[test]
    fn the_usage_ledger_is_append_only_and_the_credit_archive_is_read_only() {
        let m0130 = include_str!("../migrations/0130_plans_and_usage.sql");
        assert!(m0130.contains("grant select, insert on usage_ledger to looptake_app"));
        assert!(m0130.contains("revoke insert, update, delete on credit_ledger from looptake_app"));
        assert!(m0130.contains(&format!(
            "create unique index {}",
            crate::usage::SETTLE_INDEX
        )));
    }

    #[test]
    fn no_migration_hands_the_application_a_way_to_edit_the_ledger() {
        // `credit_ledger` and `audit_log` are append-only by grant, not by trigger.
        let roles = include_str!("../migrations/0025_app_roles.sql");
        assert!(
            roles.contains("v_append_only constant text[] := array['credit_ledger', 'audit_log']"),
            "the append-only grant list changed shape; re-read 0025 before touching this"
        );
        assert!(
            !roles.contains("grant select, insert, update, delete on credit_ledger"),
            "the ledger must never be granted UPDATE"
        );
    }

    /// The migration this rule was written for.
    ///
    /// `0025` revoked EXECUTE from PUBLIC only on functions that existed then; later functions
    /// must revoke it themselves.
    const BLANKET_REVOKE_MIGRATION: u32 = 25;

    /// Every function a migration creates, by name.
    ///
    /// Naive, like [`check_list`]: handles `create [or replace] function looptake_x(`.
    fn functions_created(sql: &str) -> Vec<String> {
        let mut found = Vec::new();
        for piece in sql.split("create ") {
            let body = piece
                .strip_prefix("or replace function ")
                .or_else(|| piece.strip_prefix("function "));
            let Some(body) = body else { continue };
            let name: String = body
                .chars()
                .take_while(|c| c.is_alphanumeric() || *c == '_')
                .collect();
            if name.starts_with("looptake_") {
                found.push(name);
            }
        }
        found.sort_unstable();
        found.dedup();
        found
    }

    /// Tables that ship without a tenant policy **on purpose**, and why.
    ///
    /// Identity-plane tables read before any tenant exists. Matches `0024`'s `v_unscoped` minus
    /// `_sqlx_migrations`, checked by [`the_unscoped_allow_list_matches_the_one_in_the_sql`].
    const UNSCOPED_TABLES: &[&str] = &[
        "users",
        "sessions",
        "trends",
        "user_recovery_codes",
        "oauth_clients",
        "oauth_requests",
    ];

    /// Tables with a tenant policy the **owner** is exempt from, because a `security definer`
    /// function has to read them before any tenant is known.
    ///
    /// Matches `v_unforced` in the latest `looptake_assert_rls_complete`, checked by
    /// [`the_unscoped_allow_list_matches_the_one_in_the_sql`].
    const UNFORCED_TABLES: &[&str] = &[
        "job_queue",
        "api_keys",
        "attribution_links",
        "approval_batches",
        "analytics_reports",
        "oauth_grants",
        "oauth_codes",
        "oauth_tokens",
        "share_links",
    ];

    /// Tables with a tenant policy written by hand instead of by `looptake_enable_tenant_rls`.
    ///
    /// `teams` keys on `id`, not `team_id` (`0002`). `feature_flags` and `platform_audit` (0060)
    /// are platform-scope tables. `vicevox_oauth_clients` (0120) is the instance's own OAuth
    /// client, which every team's connection uses.
    const HAND_POLICIED_TABLES: &[&str] = &[
        "teams",
        "feature_flags",
        "platform_audit",
        "vicevox_oauth_clients",
        // 0160: the instance's rows in a platform scope, a team's rows in its own scope.
        "provider_connections",
        "model_routes",
        "custom_models",
        "model_defaults",
    ];

    /// Every `create table <name>` in a migration, in file order.
    ///
    /// Naive: handles `create table <name> (` at the start of a line.
    fn tables_created(sql: &str) -> Vec<String> {
        sql.lines()
            .filter_map(|line| line.strip_prefix("create table "))
            .map(|rest| {
                rest.chars()
                    .take_while(|c| c.is_alphanumeric() || *c == '_')
                    .collect()
            })
            .filter(|name: &String| !name.is_empty())
            .collect()
    }

    /// Every table handed to `looptake_enable_tenant_rls` anywhere in a migration.
    fn tables_policied(sql: &str) -> Vec<String> {
        sql.split("looptake_enable_tenant_rls('")
            .skip(1)
            .map(|rest| rest.chars().take_while(|c| *c != '\'').collect())
            .collect()
    }

    /// Every migration on disk, as `(filename, source)`, sorted by name.
    ///
    /// Read from disk, so a new migration cannot be left off a list.
    fn migration_sources() -> Vec<(String, String)> {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("migrations");
        let mut entries: Vec<_> = std::fs::read_dir(&dir)
            .expect("migrations/ must be readable")
            .map(|entry| entry.expect("a readable dir entry").path())
            .filter(|path| path.extension().is_some_and(|ext| ext == "sql"))
            .collect();
        entries.sort();
        entries
            .iter()
            .map(|path| {
                (
                    path.file_name()
                        .and_then(|value| value.to_str())
                        .expect("a utf-8 migration name")
                        .to_owned(),
                    std::fs::read_to_string(path).expect("a readable migration"),
                )
            })
            .collect()
    }

    /// The entries of a `v_name constant text[] := array['a', 'b'];` declaration, in file order.
    ///
    /// Naive. A substring check would not do: the table names also appear outside the array.
    fn declared_array(sql: &str, name: &str) -> Vec<String> {
        let marker = format!("{name} constant text[] := array[");
        let Some(start) = sql.find(&marker).map(|at| at + marker.len()) else {
            return Vec::new();
        };
        let tail = &sql[start..];
        let Some(end) = tail.find(']') else {
            return Vec::new();
        };
        tail[..end]
            .split(',')
            .map(|entry| entry.trim().trim_matches('\'').trim().to_owned())
            .filter(|entry| !entry.is_empty())
            .collect()
    }

    #[test]
    fn the_array_reader_can_be_made_to_fail() {
        // A name present in the file but absent from the array must not be read.
        let sql = "    v_unforced constant text[] := array['job_queue', 'api_keys',\n\
                   \x20                                   'attribution_links'];\n\
                   select looptake_enable_tenant_rls('analytics_reports', false);\n";
        assert_eq!(
            declared_array(sql, "v_unforced"),
            vec![
                "job_queue".to_owned(),
                "api_keys".to_owned(),
                "attribution_links".to_owned()
            ]
        );
        assert!(
            sql.contains("'analytics_reports'"),
            "the fixture has to contain the name the array omits, or it proves nothing"
        );
        assert!(!declared_array(sql, "v_unforced").contains(&"analytics_reports".to_owned()));
        // A declaration that is not there reads as empty rather than as anything.
        assert!(declared_array(sql, "v_nonexistent").is_empty());
    }

    /// Every migration's version prefix is claimed by exactly one file.
    ///
    /// sqlx has no duplicate detection: two files with one version make `PgPool::migrate()` fail
    /// (primary-key violation on a fresh database, `VersionMismatch` later), so nothing starts.
    #[test]
    fn no_two_migrations_claim_the_same_version() {
        let sources = migration_sources();
        // A floor, so a scan that stops matching fails loudly.
        assert!(
            sources.len() >= 40,
            "the migration sweep found only {} files, which is fewer than this schema has — the \
             scan is broken, not the schema",
            sources.len()
        );

        let mut by_version: BTreeMap<u32, Vec<String>> = BTreeMap::new();
        for (name, _) in &sources {
            let version: u32 = name[..4]
                .parse()
                .unwrap_or_else(|_| panic!("`{name}` does not begin with a four-digit version"));
            by_version.entry(version).or_default().push(name.clone());
        }

        let collisions: Vec<String> = by_version
            .iter()
            .filter(|(_, files)| files.len() > 1)
            .map(|(version, files)| format!("{version:04}: {}", files.join(", ")))
            .collect();

        assert!(
            collisions.is_empty(),
            "two migrations claim one version, so `PgPool::migrate()` fails and one of them never \
             applies:\n  {}",
            collisions.join("\n  ")
        );
    }

    /// The reader in the test above must parse version prefixes, not names.
    #[test]
    fn the_version_reader_can_be_made_to_fail() {
        let planted = [
            ("0042_own_memberships.sql".to_owned(), String::new()),
            ("0042_reschedule_job.sql".to_owned(), String::new()),
            ("0043_something_else.sql".to_owned(), String::new()),
        ];
        let mut by_version: BTreeMap<u32, Vec<String>> = BTreeMap::new();
        for (name, _) in &planted {
            by_version
                .entry(name[..4].parse().expect("a numbered migration"))
                .or_default()
                .push(name.clone());
        }
        let collisions: Vec<_> = by_version
            .values()
            .filter(|files| files.len() > 1)
            .collect();
        assert_eq!(
            collisions.len(),
            1,
            "the reader must see the collision the real directory no longer has"
        );
        assert_eq!(collisions[0].len(), 2);
    }

    #[test]
    fn every_table_a_migration_creates_has_a_tenant_policy_or_is_on_the_allow_list() {
        // `looptake_assert_rls_complete()` only runs against a real database, and tests have none.
        // A table without a policy is readable by every tenant, so check every table here.
        let sources = migration_sources();

        let mut policied: Vec<String> = Vec::new();
        for (_, sql) in &sources {
            policied.extend(tables_policied(sql));
        }

        let mut created: Vec<(String, String)> = Vec::new();
        for (name, sql) in &sources {
            for table in tables_created(sql) {
                created.push((table, name.clone()));
            }
        }

        // The scanners still match.
        assert!(
            created.len() >= 30,
            "only {} tables found across {} migrations; `tables_created` stopped matching",
            created.len(),
            sources.len()
        );
        assert!(
            policied.len() >= 26,
            "only {} tenant policies found; `tables_policied` stopped matching",
            policied.len()
        );

        for (table, created_by) in &created {
            let allowed = UNSCOPED_TABLES.contains(&table.as_str())
                || HAND_POLICIED_TABLES.contains(&table.as_str());
            assert!(
                allowed || policied.contains(table),
                "{created_by} creates `{table}` and no migration gives it a tenant policy; call \
                 `select looptake_enable_tenant_rls('{table}');` in that migration, or — if it is \
                 genuinely reachable without a tenant — add it to `UNSCOPED_TABLES` here *and* to \
                 `v_unscoped` in 0024, with the reason written down"
            );
        }
    }

    #[test]
    fn the_table_scanner_can_be_made_to_fail() {
        // Includes a `create table` with no policy call.
        let unpolicied = "create table secret_notes (\n    id uuid primary key\n);\n";
        assert_eq!(tables_created(unpolicied), vec!["secret_notes".to_owned()]);
        assert!(tables_policied(unpolicied).is_empty());

        let policied = "create table good_table (\n    team_id uuid\n);\n\
                        select looptake_enable_tenant_rls('good_table');\n";
        assert_eq!(tables_created(policied), vec!["good_table".to_owned()]);
        assert_eq!(tables_policied(policied), vec!["good_table".to_owned()]);

        // The unforced form passes a second argument; the name must still be found.
        let unforced = "select looptake_enable_tenant_rls('approval_batches', false);\n";
        assert_eq!(
            tables_policied(unforced),
            vec!["approval_batches".to_owned()]
        );

        // Things that are not a table creation: an `alter`, an indented mention, a comment.
        let noise = "alter table posts add column sandbox boolean;\n\
                     --   create table in_a_comment (\n\
                     \x20   create table indented_is_not_ours (\n";
        assert!(
            tables_created(noise).is_empty(),
            "{:?}",
            tables_created(noise)
        );
    }

    #[test]
    fn the_unscoped_allow_list_matches_the_one_in_the_sql() {
        // Compare against the last migration that re-declares `looptake_assert_rls_complete`,
        // found by scan rather than by name.
        let (latest_name, latest) = migration_sources()
            .into_iter()
            .rfind(|(_, sql)| sql.contains("function looptake_assert_rls_complete()"))
            .expect("some migration declares looptake_assert_rls_complete");

        let quoted: Vec<String> = UNSCOPED_TABLES
            .iter()
            .map(|table| format!("'{table}'"))
            .collect();
        // No migration creates `_sqlx_migrations`, so ours omits it.
        assert!(
            latest.contains(&format!(
                "v_unscoped constant text[] := array[{}, '_sqlx_migrations']",
                quoted.join(", ")
            )),
            "`UNSCOPED_TABLES` and `v_unscoped` in {latest_name} disagree"
        );

        // `v_unforced` tables are readable cross-tenant by the owner, silently. The array is
        // parsed, since the names also appear elsewhere in the file.
        let unforced_sql = declared_array(&latest, "v_unforced");
        assert_eq!(
            unforced_sql,
            UNFORCED_TABLES
                .iter()
                .map(|table| (*table).to_owned())
                .collect::<Vec<_>>(),
            "`UNFORCED_TABLES` and `v_unforced` in {latest_name} disagree"
        );

        // Each entry must have a `looptake_enable_tenant_rls(<table>, false)` call.
        for table in UNFORCED_TABLES {
            let unforced_call = migration_sources().iter().any(|(_, sql)| {
                sql.contains(&format!("looptake_enable_tenant_rls('{table}', false)"))
            });
            assert!(
                unforced_call,
                "{table} is on `UNFORCED_TABLES` and no migration calls \
                 `looptake_enable_tenant_rls('{table}', false)`"
            );
        }
        // The hand-policied table really has its policy.
        assert!(M0002_TEAMS.contains("create policy teams_tenant_isolation on teams"));
        assert!(M0002_TEAMS.contains("alter table teams force row level security"));
    }

    #[test]
    fn every_function_created_after_the_blanket_revoke_takes_execute_back_from_public() {
        // Postgres grants EXECUTE to PUBLIC by default, so a `security definer` function could be
        // callable by every role. Checked over all migrations, since applied ones cannot be edited:
        // no `looptake_` function may stay executable by PUBLIC.
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("migrations");

        let mut entries: Vec<_> = std::fs::read_dir(&dir)
            .expect("migrations/ must be readable")
            .map(|entry| entry.expect("a readable dir entry").path())
            .filter(|path| path.extension().is_some_and(|ext| ext == "sql"))
            .collect();
        entries.sort();

        let sources: Vec<(String, String)> = entries
            .iter()
            .map(|path| {
                let name = path
                    .file_name()
                    .and_then(|value| value.to_str())
                    .expect("a utf-8 migration name")
                    .to_owned();
                (
                    name,
                    std::fs::read_to_string(path).expect("a readable migration"),
                )
            })
            .collect();

        // Functions created after `0025`, with the migration that created each.
        let mut owing: BTreeMap<String, String> = BTreeMap::new();
        for (name, sql) in &sources {
            let number: u32 = name[..4].parse().expect("a numbered migration");
            if number <= BLANKET_REVOKE_MIGRATION {
                continue;
            }
            for function in functions_created(sql) {
                owing.entry(function).or_insert_with(|| name.clone());
            }
        }
        assert!(
            owing.len() >= 4,
            "only {} functions found after 0025; the scanner stopped matching",
            owing.len()
        );

        for (function, created_by) in &owing {
            let revoked = sources.iter().any(|(_, sql)| {
                sql.contains(&format!("revoke all on function {function}"))
                    || sql.contains(&format!("revoke execute on function {function}"))
            });
            assert!(
                revoked,
                "{created_by} creates `{function}` and no migration takes EXECUTE back from \
                 PUBLIC; write `revoke all on function {function}(<args>) from public;` beside the \
                 create, then grant it to the role that calls it — see 0025, 0026 and 0033"
            );
        }
    }
}

#[cfg(test)]
mod total_order_tests {
    //! A `limit` over a non-unique sort key lets the database choose which rows it drops, so
    //! pages can repeat or skip rows. This asserts, in both directions, the set of limited reads in
    //! `crates/db` without an `id` tiebreak, keyed by `file::CONST` (names repeat across files).
    //!
    //! Covers only SQL written as `const … : &str` in `crates/db`. Skips whole-line `//` comments,
    //! not block comments. Judges only the last `order by` key, so `order by id, created_at` would
    //! wrongly count as untotal.

    use std::collections::BTreeSet;

    /// Every limited read in `crates/db` whose last sort key is not unique, as `file::CONST`.
    ///
    /// To fix one, add an `, id` tiebreak, move its memory double to match, and delete its row.
    /// `created_at` defaults to the transaction timestamp, so rows from one transaction always tie.
    /// The two live rows take no `offset`, so they have no second page to disagree with the first.
    const WITHOUT_TOTAL_ORDER: &[(&str, &str)] = &[
        // Unreachable. Rows matching one checksum hold identical bytes, so any winner is fine.
        ("assets.rs", "SELECT_BY_CHECKSUM"),
        // Unreachable. Every pool row was offered by the customer, and there is no `offset`.
        ("assets.rs", "SELECT_TURBO_POOL"),
        // Unreachable. Rows with one hash rendered identical output.
        ("content.rs", "SELECT_BY_HASH"),
        // Live. The limit is a backstop, not a page size, and `GET /calendar` takes no `offset`.
        // Ties on `scheduled_time` are common; revisit this row first.
        ("posts.rs", "SELECT_CALENDAR"),
        // Live. `$2` is a small fixed count of recent deliveries with no `offset`.
        ("webhooks.rs", "SELECT_DELIVERIES"),
    ];

    /// The subset that also takes an `offset`, which is the half a customer can see.
    ///
    /// Kept empty on purpose: a new `limit`/`offset` read over a non-unique key fails naming
    /// itself, and the fix is the tiebreak, not a row here.
    const PAGINATED_WITHOUT_TOTAL_ORDER: &[(&str, &str)] = &[];

    /// The rows on [`WITHOUT_TOTAL_ORDER`] left because nothing reaches them, as
    /// `(file.rs, CONST, the symbol that runs it)`.
    ///
    /// A row here says "this statement's `limit` is under-specified and no code path can observe
    /// it today". The third element names the symbol to search for before wiring it.
    const UNREACHABLE_TODAY: &[(&str, &str, &str)] = &[
        (
            "assets.rs",
            "SELECT_BY_CHECKSUM",
            "db::assets::find_by_checksum",
        ),
        ("assets.rs", "SELECT_TURBO_POOL", "db::assets::turbo_pool"),
        ("content.rs", "SELECT_BY_HASH", "db::content::find_by_hash"),
    ];

    /// A `const NAME: &str = "…";` found in one source file, as `(name, body)`.
    ///
    /// Line-oriented and naive. Skips `//` lines and reads from the opening quote to the first
    /// `";` (no literal here contains an escaped `"`). The assignment must be a bare `=` literal,
    /// or `include_str!("path")` would swallow the statements after it.
    fn string_consts(source: &str) -> Vec<(String, String)> {
        let mut out = Vec::new();
        let mut lines = source.lines();
        while let Some(line) = lines.next() {
            let trimmed = line.trim_start();
            if trimmed.starts_with("//") {
                continue;
            }
            let Some(rest) = trimmed.strip_prefix("const ") else {
                continue;
            };
            let Some((name, tail)) = rest.split_once(':') else {
                continue;
            };
            let Some((_, opened)) = tail.split_once("&str") else {
                continue;
            };
            let Some((assignment, mut current)) = opened.split_once('"') else {
                continue;
            };
            // Anything but a bare `=` is a macro or call, not a literal.
            if assignment.trim() != "=" {
                continue;
            }
            let mut body = String::new();
            let mut owned;
            loop {
                if let Some(end) = current.find("\";") {
                    body.push_str(&current[..end]);
                    break;
                }
                body.push_str(current);
                body.push('\n');
                match lines.next() {
                    Some(next) => {
                        owned = next.to_owned();
                        current = &owned;
                    }
                    None => break,
                }
            }
            out.push((name.trim().to_owned(), body));
        }
        out
    }

    /// The `order by` clause of a statement, lowercased, or `None` if it has none.
    fn order_by(body: &str) -> Option<String> {
        body.lines().map(str::trim).find_map(|line| {
            line.to_lowercase()
                .strip_prefix("order by ")
                .map(str::to_owned)
        })
    }

    /// Does the last sort key decide every tie?
    ///
    /// Only the last key can; `id` is the only unique column in this schema.
    fn is_total(clause: &str) -> bool {
        let last = clause.rsplit(',').next().unwrap_or(clause).trim();
        let stripped = last
            .strip_suffix(" nulls last")
            .or_else(|| last.strip_suffix(" nulls first"))
            .unwrap_or(last);
        matches!(stripped.trim(), "id" | "id asc" | "id desc")
    }

    /// Every limited read in `crates/db`, as `(file, const, has_total_order, paginated)`.
    ///
    /// Read from disk, so a new file cannot be left off a list.
    fn limited_reads() -> Vec<(String, String, bool, bool)> {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut stack = vec![root];
        let mut found = Vec::new();
        while let Some(dir) = stack.pop() {
            for entry in std::fs::read_dir(&dir).expect("crates/db/src must be readable") {
                let path = entry.expect("a readable dir entry").path();
                if path.is_dir() {
                    stack.push(path);
                    continue;
                }
                if path.extension().is_none_or(|ext| ext != "rs") {
                    continue;
                }
                let name = path
                    .file_name()
                    .and_then(|value| value.to_str())
                    .expect("a utf-8 source name")
                    .to_owned();
                let source = std::fs::read_to_string(&path).expect("a readable source");
                for (constant, body) in string_consts(&source) {
                    let lower = body.to_lowercase();
                    if !lower.contains("limit ") {
                        continue;
                    }
                    let total = order_by(&body).is_some_and(|clause| is_total(&clause));
                    found.push((name.clone(), constant, total, lower.contains("offset ")));
                }
            }
        }
        found.sort();
        found
    }

    /// `file::CONST` for every limited read the predicate selects.
    fn selected(predicate: impl Fn(bool, bool) -> bool) -> BTreeSet<String> {
        limited_reads()
            .into_iter()
            .filter(|(_, _, total, paginated)| predicate(*total, *paginated))
            .map(|(file, constant, _, _)| format!("{file}::{constant}"))
            .collect()
    }

    /// The listed rows as `file::CONST`.
    fn listed(rows: &[(&str, &str)]) -> BTreeSet<String> {
        rows.iter()
            .map(|(file, constant)| format!("{file}::{constant}"))
            .collect()
    }

    #[test]
    fn the_reader_still_finds_the_statements_it_is_measuring() {
        // A floor, so a reader that stops matching fails loudly instead of passing vacuously.
        let reads = limited_reads();
        assert!(
            reads.len() >= 25,
            "only {} limited reads found in crates/db; the reader has stopped matching and every \
             assertion below it is now vacuous",
            reads.len()
        );
    }

    #[test]
    fn the_limited_reads_with_no_total_order_are_exactly_the_ones_on_the_list() {
        let found = selected(|total, _| !total);
        let expected = listed(WITHOUT_TOTAL_ORDER);

        let fixed: Vec<_> = expected.difference(&found).cloned().collect();
        assert!(
            fixed.is_empty(),
            "{fixed:?} now order by a unique last key. That is the fix — delete each from \
             WITHOUT_TOTAL_ORDER (and from PAGINATED_WITHOUT_TOTAL_ORDER if listed there). This \
             list is kept in both directions on purpose, so a repair cannot leave a stale row \
             behind the way a number in a document does"
        );

        let regressed: Vec<_> = found.difference(&expected).cloned().collect();
        assert!(
            regressed.is_empty(),
            "{regressed:?} take a `limit` and order by a key that does not decide ties, so the \
             rows dropped at the boundary are chosen by nothing. Add `, id` to the `order by` and \
             move the memory double with it — a double that sorts by id and a statement that does \
             not is the divergence, not the fix"
        );
    }

    #[test]
    fn the_paginated_half_is_named_separately_because_it_is_the_half_a_customer_sees() {
        let found = selected(|total, paginated| !total && paginated);
        assert_eq!(
            found,
            listed(PAGINATED_WITHOUT_TOTAL_ORDER),
            "the paginated subset moved. These are the reads where the defect is visible rather \
             than merely present: `limit`/`offset` over a non-unique key means page 2 can repeat a \
             row from page 1 and silently drop another"
        );
        assert!(
            listed(PAGINATED_WITHOUT_TOTAL_ORDER).is_subset(&listed(WITHOUT_TOTAL_ORDER)),
            "every paginated row must also be on the main list, or the two lists can disagree \
             about the same statement"
        );
    }

    #[test]
    fn the_rows_left_because_nothing_calls_them_are_on_the_list() {
        let listed = listed(WITHOUT_TOTAL_ORDER);
        for (file, constant, _symbol) in UNREACHABLE_TODAY {
            assert!(
                listed.contains(&format!("{file}::{constant}")),
                "{file}::{constant} is filed here as unreachable and is not on \
                 WITHOUT_TOTAL_ORDER, so the two lists disagree about the same statement"
            );
        }
    }

    #[test]
    fn the_reader_can_be_made_to_fail() {
        // Fixtures include a commented-out constant and a tiebreak that is not the last key.
        let source = concat!(
            "const A: &str = \"\\\nselect 1\n order by created_at desc\n limit $1\";\n",
            "const B: &str = \"\\\nselect 1\n order by created_at desc, id desc\n limit $1\";\n",
            "// const C: &str = \"\\\nselect 1\n order by created_at\n limit $1\";\n",
            "const D: &str = \"\\\nselect 1\n order by created_at desc\n limit $1 offset $2\";\n",
            "const E: &str = \"looptake_app\";\n",
            // Read as a literal, `F` would run to `G`'s `";` and swallow `G`.
            "const F: &str = include_str!(\"../elsewhere.sql\");\n",
            "const G: &str = \"\\\nselect 1\n order by created_at desc\n limit $1\";\n",
        );
        let consts = string_consts(source);
        let names: Vec<&str> = consts.iter().map(|(name, _)| name.as_str()).collect();
        assert!(
            !names.contains(&"C"),
            "a `const` inside a comment is not a `const`: {names:?}"
        );
        assert!(
            !names.contains(&"F"),
            "an `include_str!` is not a SQL literal, and reading it as one blanks every statement \
             between it and the next `\";` in the file: {names:?}"
        );
        assert!(
            names.contains(&"G"),
            "and the statement after it has to survive, which is the half a reader that simply \
             skipped the line would still get wrong: {names:?}"
        );

        let limited: Vec<(&str, bool, bool)> = consts
            .iter()
            .filter(|(_, body)| body.to_lowercase().contains("limit "))
            .map(|(name, body)| {
                let lower = body.to_lowercase();
                (
                    name.as_str(),
                    order_by(body).is_some_and(|clause| is_total(&clause)),
                    lower.contains("offset "),
                )
            })
            .collect();
        assert_eq!(
            limited,
            vec![
                ("A", false, false),
                ("B", true, false),
                ("D", false, true),
                ("G", false, false)
            ],
            "the reader disagrees with hand-written fixtures, so it cannot be trusted about the \
             real ones"
        );

        // The judgement itself, at its documented boundary.
        assert!(is_total("scheduled_time nulls last, id"));
        assert!(is_total(
            "coalesce(scheduled_time, created_at) desc, id desc"
        ));
        assert!(!is_total("issued_at desc nulls last, created_at desc"));
        assert!(!is_total("created_at desc"));
    }
}
