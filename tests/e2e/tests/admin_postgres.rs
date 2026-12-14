//! The platform admin store against a real Postgres, under the application role.
//!
//! Skipped unless `LOOPTAKE_TEST_DATABASE_URL` names a database the test may own (a superuser
//! URL). It migrates, creates a login role in `looptake_app`, and drives `PgStore` as that role, so
//! the row-level security the admin paths rely on is the real one.

use std::sync::Arc;

use looptake_api::store::{AdminStore as _, IdentityStore as _, InsightStore as _, PgStore};
use looptake_core::{Clock as _, FixedClock, JobId, SeededEntropy, TeamId, UserId};
use looptake_db::admin::{JobFilter, NewAction};
use looptake_db::{Db, PoolConfig};

const ENV_URL: &str = "LOOPTAKE_TEST_DATABASE_URL";
const APP_ROLE: &str = "looptake_r2_test_app";
const APP_PASSWORD: &str = "r2-test-app";

fn action(entropy: &SeededEntropy, actor: UserId, team: Option<TeamId>, name: &str) -> NewAction {
    NewAction {
        id: looptake_core::uuid_v4(entropy),
        actor_user_id: Some(actor),
        actor_key_id: None,
        action: name.to_owned(),
        target_type: "test".to_owned(),
        target_id: name.to_owned(),
        team_id: team,
        reason: "postgres test".to_owned(),
        metadata: serde_json::json!({}),
    }
}

/// The owner URL with the app role's credentials swapped in.
fn app_url(owner: &str) -> String {
    let (_, rest) = owner.split_once("://").unwrap_or(("postgres", owner));
    let host = rest.split_once('@').map_or(rest, |(_, host)| host);
    format!("postgres://{APP_ROLE}:{APP_PASSWORD}@{host}")
}

#[tokio::test]
async fn the_admin_store_works_under_row_level_security() {
    let Ok(owner_url) = std::env::var(ENV_URL) else {
        eprintln!("{ENV_URL} is not set; skipping");
        return;
    };

    let owner = Db::connect_unchecked(&PoolConfig::new(&owner_url))
        .await
        .expect("owner connects");
    owner.migrate().await.expect("migrations apply");
    sqlx::query(sqlx::AssertSqlSafe(format!(
        "do $$ begin
            if not exists (select 1 from pg_roles where rolname = '{APP_ROLE}') then
                create role {APP_ROLE} login password '{APP_PASSWORD}' in role looptake_app;
            end if;
         end $$"
    )))
    .execute(owner.pool())
    .await
    .expect("app role");

    let db = Db::connect(&PoolConfig::new(app_url(&owner_url)))
        .await
        .expect("the app role connects and is subject to RLS");
    let clock = Arc::new(FixedClock::new(
        chrono::DateTime::parse_from_rfc3339("2026-10-14T09:00:00Z")
            .expect("instant")
            .with_timezone(&chrono::Utc),
    ));
    let entropy =
        SeededEntropy::for_tests(u64::try_from(uuid::Uuid::new_v4().as_u128() >> 64).unwrap_or(7));
    let store = PgStore::new(db, clock.clone() as _);

    // Two tenants: the admin's and a customer's.
    let mut tenants = Vec::new();
    for label in ["ops", "customer"] {
        let user = UserId::generate(&entropy);
        let team = TeamId::generate(&entropy);
        let tag = looptake_core::uuid_v4(&entropy).simple().to_string()[..8].to_owned();
        let tenant = store
            .create_tenant(looptake_api::store::NewTenant {
                user: looptake_db::users::NewUser {
                    id: user,
                    email: format!("{label}-{tag}@r2.test"),
                    password_hash: "x".to_owned(),
                    display_name: None,
                },
                team_id: team,
                team_name: format!("{label} {tag}"),
                team_slug: format!("{label}-{tag}"),
                membership_id: looptake_core::uuid_v4(&entropy),
                workspace: None,
            })
            .await
            .expect("tenant");
        tenants.push(tenant);
    }
    let admin = tenants[0].user.id;
    let customer = &tenants[1];

    assert!(store.set_platform_admin(admin, true).await.expect("grant"));
    assert!(
        !store
            .set_platform_admin(admin, true)
            .await
            .expect("idempotent")
    );
    let reread = store.find_user(admin).await.expect("read").expect("user");
    assert!(reread.is_platform_admin);

    // Cross-tenant reads see both teams.
    let overview = store
        .admin_overview(clock.now() - chrono::Duration::days(1))
        .await
        .expect("overview");
    assert!(overview.teams_total >= 2);
    assert!(overview.users_admins >= 1);
    let teams = store
        .admin_teams(Some(&customer.team.slug), 10)
        .await
        .expect("teams");
    assert_eq!(teams.len(), 1);
    assert_eq!(teams[0].members, 1);
    let found = store
        .admin_users(Some(&customer.user.email), 10)
        .await
        .expect("users");
    assert_eq!(found[0].id, customer.user.id);
    let wildcard = store.admin_users(Some("%"), 10).await.expect("users");
    assert!(wildcard.is_empty(), "a % is a literal, not a wildcard");
    assert_eq!(
        store
            .admin_user_teams(customer.user.id)
            .await
            .expect("teams")[0]
            .team_id,
        customer.team.id
    );
    assert_eq!(
        store
            .admin_team_members(customer.team.id)
            .await
            .expect("members")[0]
            .user_id,
        customer.user.id
    );

    // The plan. Sign-up leaves a tenant on Free, with no usage and no subscription row.
    let before = store
        .admin_team(customer.team.id)
        .await
        .expect("team")
        .expect("exists");
    assert_eq!(before.plan, None, "a new tenant has a plan nobody gave it");
    assert_eq!(before.usage_micros, 0);
    assert!(
        store
            .admin_team_usage(customer.team.id, 5)
            .await
            .expect("usage")
            .is_empty(),
        "sign-up wrote a usage row"
    );

    // A grant and its removal, each with its audit row.
    store
        .admin_set_plan(
            customer.team.id,
            Some(&looptake_db::subscriptions::Grant {
                plan: looptake_core::PlanId::Enterprise,
                seats: 40,
                until: clock.now() + chrono::Duration::days(365),
                budget_override: Some(2_000_000_000),
                parallel_jobs_override: Some(100),
                note: "Contract 12".to_owned(),
            }),
            &action(&entropy, admin, Some(customer.team.id), "team.plan.set"),
        )
        .await
        .expect("grant");
    let granted = store
        .admin_team(customer.team.id)
        .await
        .expect("team")
        .expect("exists");
    assert_eq!(granted.plan.as_deref(), Some("enterprise"));
    store
        .admin_set_plan(
            customer.team.id,
            None,
            &action(&entropy, admin, Some(customer.team.id), "team.plan.remove"),
        )
        .await
        .expect("removal");
    let after = store
        .admin_team(customer.team.id)
        .await
        .expect("team")
        .expect("exists");
    assert_eq!(
        after.plan, None,
        "the grant is gone and the team is on Free"
    );

    // Users: disable, revoke sessions, enable.
    assert!(
        store
            .admin_set_disabled(
                customer.user.id,
                Some(clock.now()),
                &action(&entropy, admin, None, "disable"),
            )
            .await
            .expect("disable")
    );
    let disabled = store
        .find_user(customer.user.id)
        .await
        .expect("read")
        .expect("user");
    assert!(!disabled.is_active());
    store
        .admin_revoke_sessions(
            customer.user.id,
            clock.now(),
            &action(&entropy, admin, None, "revoke"),
        )
        .await
        .expect("revoke");
    assert!(
        store
            .admin_set_disabled(
                customer.user.id,
                None,
                &action(&entropy, admin, None, "enable")
            )
            .await
            .expect("enable")
    );

    // Jobs: a pending one is cancelled, then retried once dead.
    let job = JobId::generate(&entropy);
    store
        .enqueue(
            customer.team.id,
            looptake_db::jobs::NewJob {
                id: job,
                workspace_id: None,
                kind: "test.noop".to_owned(),
                payload: serde_json::json!({}),
                run_at: Some(clock.now() + chrono::Duration::days(365)),
                priority: None,
                max_attempts: None,
                dedupe_key: None,
            },
        )
        .await
        .expect("enqueue");
    let listed = store
        .admin_jobs(&JobFilter {
            kind: Some("test.noop".to_owned()),
            team: Some(customer.team.id),
            limit: 10,
            ..JobFilter::default()
        })
        .await
        .expect("jobs");
    assert_eq!(listed[0].id, job);
    assert!(
        !store
            .admin_retry_job(job, &action(&entropy, admin, None, "retry-early"))
            .await
            .expect("retry")
    );
    assert!(
        store
            .admin_cancel_job(job, "test", &action(&entropy, admin, None, "cancel"))
            .await
            .expect("cancel")
    );
    let dead = store.admin_job(job).await.expect("job").expect("exists");
    assert_eq!(dead.status, looptake_db::enums::JobStatus::Dead);
    assert!(
        store
            .admin_retry_job(job, &action(&entropy, admin, None, "retry"))
            .await
            .expect("retry")
    );
    let again = store.admin_job(job).await.expect("job").expect("exists");
    assert_eq!(again.status, looptake_db::enums::JobStatus::Pending);
    // Leave nothing runnable behind.
    store
        .admin_cancel_job(job, "cleanup", &action(&entropy, admin, None, "cleanup"))
        .await
        .expect("cleanup");

    // Flags and the two audit reads.
    let flag = store
        .admin_set_flag(
            "r2-test",
            &serde_json::json!({ "on": true }),
            Some(admin),
            &action(&entropy, admin, None, "flag"),
        )
        .await
        .expect("flag");
    assert_eq!(flag.value["on"], true);
    assert!(
        store
            .admin_flags()
            .await
            .expect("flags")
            .iter()
            .any(|row| row.key == "r2-test")
    );
    // The database may hold earlier runs, so read only this admin's rows.
    let actions: Vec<_> = store
        .admin_actions(200)
        .await
        .expect("actions")
        .into_iter()
        .filter(|row| row.actor_user_id == Some(admin))
        .collect();
    for name in [
        "team.plan.set",
        "team.plan.remove",
        "disable",
        "cancel",
        "retry",
        "flag",
    ] {
        assert!(
            actions.iter().any(|row| row.action == name),
            "no audit row for {name}"
        );
    }
    store.admin_audit(None, None, 10).await.expect("team audit");

    // Outside the platform scope the app role still sees nothing it should not.
    let hidden: i64 = sqlx::query_scalar("select count(*) from platform_audit")
        .fetch_one(store.db().pool())
        .await
        .expect("count");
    assert_eq!(
        hidden, 0,
        "platform_audit leaked outside the platform scope"
    );
}
