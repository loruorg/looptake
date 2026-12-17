//! The usage meter against a real Postgres, under the application role: parallel reservations
//! never pass the budget, a settlement happens once per job, and a threshold is claimed once.
//!
//! Skipped unless `LOOPTAKE_TEST_DATABASE_URL` names a database the test may own.

use std::sync::Arc;

use looptake_api::store::IdentityStore as _;
use looptake_core::{
    CoreError, FixedClock, Lane, PlanId, SeededEntropy, TeamId, UsageKind, UserId,
};
use looptake_db::usage::{NewUsage, Settled};
use looptake_db::{Db, DbError, PoolConfig};

const ENV_URL: &str = "LOOPTAKE_TEST_DATABASE_URL";
const APP_ROLE: &str = "looptake_usage_test_app";
const APP_PASSWORD: &str = "usage-test-app";

/// A quote whose charge is a tenth of the Starter budget, so exactly ten holds fit.
const HOLD: i64 = 587_000;

fn app_url(owner: &str) -> String {
    let (_, rest) = owner.split_once("://").unwrap_or(("postgres", owner));
    let host = rest.split_once('@').map_or(rest, |(_, host)| host);
    format!("postgres://{APP_ROLE}:{APP_PASSWORD}@{host}")
}

#[tokio::test]
async fn parallel_holds_stop_at_the_budget_and_a_job_settles_once() {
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
        .expect("the app role connects");
    let now = looptake_core::Clock::now(&looptake_core::SystemClock);
    let clock = Arc::new(FixedClock::new(now));
    let entropy =
        SeededEntropy::for_tests(u64::try_from(uuid::Uuid::new_v4().as_u128() >> 64).unwrap_or(9));
    let store = looptake_api::store::PgStore::new(db.clone(), clock as _);

    let tag = looptake_core::uuid_v4(&entropy).simple().to_string()[..8].to_owned();
    let team = TeamId::generate(&entropy);
    store
        .create_tenant(looptake_api::store::NewTenant {
            user: looptake_db::users::NewUser {
                id: UserId::generate(&entropy),
                email: format!("usage-{tag}@usage.test"),
                password_hash: "x".to_owned(),
                display_name: None,
            },
            team_id: team,
            team_name: format!("usage {tag}"),
            team_slug: format!("usage-{tag}"),
            membership_id: looptake_core::uuid_v4(&entropy),
            workspace: None,
        })
        .await
        .expect("tenant");
    let terms = looptake_e2e::grant_plan(&db, team, PlanId::Starter, now).await;
    let budget = terms.budget.expect("Starter has a budget");
    assert_eq!(budget, 6_200_000);
    assert_eq!(looptake_core::charge_micros(HOLD) * 10, budget);

    // ── twenty holds at once: exactly ten fit ────────────────────────────
    let refs: Vec<uuid::Uuid> = (0..20).map(|_| looptake_core::uuid_v4(&entropy)).collect();
    let holds: Vec<_> = refs
        .iter()
        .map(|&reference| {
            let db = db.clone();
            let entry = looptake_core::uuid_v4(&entropy);
            tokio::spawn(async move {
                let mut scope = db.scope(team).await.expect("scope");
                let held = looptake_db::usage::reserve(
                    &mut scope,
                    &terms,
                    &NewUsage::new(
                        entry,
                        UsageKind::Lab,
                        Lane::Metered,
                        HOLD,
                        Some(reference),
                        "lab_item",
                    ),
                    now,
                )
                .await;
                if held.is_ok() {
                    scope.commit().await.expect("commit");
                }
                held.map(|_| reference)
            })
        })
        .collect();
    let mut held = Vec::new();
    let mut refused = 0;
    // Every task was spawned above, so they race; this only collects them.
    for hold in holds {
        match hold.await.expect("the task") {
            Ok(reference) => held.push(reference),
            Err(DbError::Core(CoreError::Usage(_))) => refused += 1,
            Err(other) => panic!("a hold failed for another reason: {other}"),
        }
    }
    assert_eq!(
        held.len(),
        10,
        "the row lock lets exactly the budget through"
    );
    assert_eq!(refused, 10);

    let mut scope = db.scope(team).await.expect("scope");
    let reading = looptake_db::usage::reading(&mut scope, &terms)
        .await
        .expect("a reading");
    assert_eq!(reading.meter.used, budget);

    // ── one settlement per job ────────────────────────────────────────────
    let settled = looptake_db::usage::settle(
        &mut scope,
        &terms,
        looptake_core::uuid_v4(&entropy),
        held[0],
        "lab_item",
        400_000,
        Some("the receipt"),
        now,
    )
    .await
    .expect("a settlement");
    let released = looptake_core::charge_micros(HOLD) - looptake_core::charge_micros(400_000);
    assert_eq!(settled.released(), released);
    let again = looptake_db::usage::settle(
        &mut scope,
        &terms,
        looptake_core::uuid_v4(&entropy),
        held[0],
        "lab_item",
        0,
        None,
        now,
    )
    .await
    .expect("a retried settlement");
    assert!(
        matches!(again, Settled::AlreadySettled(_)),
        "a retried worker settles nothing: {again:?}"
    );
    let reading = looptake_db::usage::reading(&mut scope, &terms)
        .await
        .expect("a reading");
    assert_eq!(reading.meter.used, budget - released);

    // ── the 80% threshold is claimed once ─────────────────────────────────
    let first = looptake_db::usage::claim_threshold(&mut scope, &terms)
        .await
        .expect("a claim");
    assert_eq!(first.map(|(threshold, _)| threshold), Some(80));
    let second = looptake_db::usage::claim_threshold(&mut scope, &terms)
        .await
        .expect("a claim");
    assert_eq!(second, None, "a threshold is sent once per period");
    scope.commit().await.expect("commit");
}
