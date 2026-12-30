//! The mails about usage against a real Postgres, under the application role: a member's switches
//! are kept, and two such mails are at least three days apart.
//!
//! Skipped unless `LOOPTAKE_TEST_DATABASE_URL` names a database the test may own (a superuser URL).

use std::sync::Arc;

use looptake_api::store::{IdentityStore as _, PgStore};
use looptake_core::{FixedClock, SeededEntropy, TeamId, UserId};
use looptake_db::notifications::{self, Event, Preferences};
use looptake_db::{Db, PoolConfig};

const ENV_URL: &str = "LOOPTAKE_TEST_DATABASE_URL";
const APP_ROLE: &str = "looptake_mails_test_app";
const APP_PASSWORD: &str = "mails-test-app";

#[tokio::test]
async fn a_member_gets_one_usage_mail_in_three_days_and_keeps_the_switches() {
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
    let host = owner_url
        .rsplit_once('@')
        .map_or(owner_url.as_str(), |(_, host)| host);
    let url = format!("postgres://{APP_ROLE}:{APP_PASSWORD}@{host}");
    let db = Db::connect(&PoolConfig::new(url))
        .await
        .expect("the app role connects and is subject to RLS");

    let now: chrono::DateTime<chrono::Utc> = "2026-12-14T09:00:00Z".parse().expect("instant");
    let entropy =
        SeededEntropy::for_tests(u64::try_from(uuid::Uuid::new_v4().as_u128() >> 64).unwrap_or(7));
    let (team, user) = (TeamId::generate(&entropy), UserId::generate(&entropy));
    let tag = looptake_core::uuid_v4(&entropy).simple().to_string();
    PgStore::new(db.clone(), Arc::new(FixedClock::new(now)) as _)
        .create_tenant(looptake_api::store::NewTenant {
            user: looptake_db::users::NewUser {
                id: user,
                email: format!("{tag}@mails.test"),
                password_hash: "x".to_owned(),
                display_name: None,
            },
            team_id: team,
            team_name: tag.clone(),
            team_slug: tag,
            membership_id: looptake_core::uuid_v4(&entropy),
            workspace: None,
        })
        .await
        .expect("a tenant");

    let mut scope = db.scope(team).await.expect("a scope");
    assert!(!looptake_db::usage::any(&mut scope).await.expect("read"));
    for (days, sent) in [(0, true), (2, false), (3, true), (4, false)] {
        let at = now + chrono::TimeDelta::days(days);
        let claimed = notifications::claim_nudge(&mut scope, user, at).await;
        assert_eq!(claimed.expect("an answer"), sent, "day {days}");
    }
    assert_eq!(
        notifications::find(&mut scope, user).await.expect("read"),
        Preferences::default(),
        "a claim changes no switch"
    );
    let off = Preferences::default().without(Event::UsageHigh);
    notifications::save(&mut scope, user, off)
        .await
        .expect("saved");
    let members = notifications::recipients(&mut scope).await.expect("read");
    assert_eq!(members[0].preferences, off);
    assert!(!members[0].preferences.wants(Event::UsageHigh));
}
