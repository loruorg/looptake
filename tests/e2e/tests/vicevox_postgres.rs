//! `ViceVox` accounts and the visibility of a post against a real Postgres, under the application
//! role: only a `ViceVox` account or target fits the schema, the account keeps its network, a
//! reconnect keeps the same row (also after an expiry or a disconnect), the
//! publisher's claim sends only the visibility and destination the post holds now, and analytics
//! are per network.
//!
//! Skipped unless `LOOPTAKE_TEST_DATABASE_URL` names a database the test may own.

use std::sync::Arc;

use looptake_api::store::{CatalogStore as _, IdentityStore as _, ScheduleStore as _};
use looptake_core::{
    AccountId, CopyOverride, FixedClock, PostId, PostStatus, SeededEntropy, TeamId, UserId,
    Visibility, WorkspaceId,
};
use looptake_db::accounts::NewAccount;
use looptake_db::posts::{NewPost, NewPostTarget, PostEdit};
use looptake_db::{Db, OwnerType, PoolConfig, ScheduleKind};
use uuid::Uuid;

const ENV_URL: &str = "LOOPTAKE_TEST_DATABASE_URL";
const APP_ROLE: &str = "looptake_vicevox_test_app";
const APP_PASSWORD: &str = "vicevox-test-app";

fn app_url(owner: &str) -> String {
    let (_, rest) = owner.split_once("://").unwrap_or(("postgres", owner));
    let host = rest.split_once('@').map_or(rest, |(_, host)| host);
    format!("postgres://{APP_ROLE}:{APP_PASSWORD}@{host}")
}

fn at(raw: &str) -> chrono::DateTime<chrono::Utc> {
    chrono::DateTime::parse_from_rfc3339(raw)
        .unwrap_or_else(|error| panic!("{raw} is not an instant: {error}"))
        .with_timezone(&chrono::Utc)
}

fn account(
    entropy: &SeededEntropy,
    workspace: WorkspaceId,
    remote: &str,
    network: &str,
) -> NewAccount {
    NewAccount {
        id: AccountId::generate(entropy),
        workspace_id: workspace,
        vicevox_platform: network.to_owned(),
        remote_account_id: remote.to_owned(),
        handle: "northwind".to_owned(),
        display_name: None,
        avatar_url: None,
        owner_type: OwnerType::Brand,
        influencer_id: None,
        connected_at: at("2026-11-29T09:00:00Z"),
    }
}

fn copy(visibility: Visibility, destination: Option<&str>) -> CopyOverride {
    CopyOverride {
        visibility: Some(visibility),
        destination: destination.map(str::to_owned),
        ..CopyOverride::default()
    }
}

/// A tenant with one workspace, written through the application role.
struct Fixture {
    owner: Db,
    db: Db,
    store: looptake_api::store::PgStore,
    entropy: SeededEntropy,
    team: TeamId,
    workspace: WorkspaceId,
}

/// Orders the two tests' migrations and role creation, which race on one database.
static SETUP: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// The fixture, or `None` when `LOOPTAKE_TEST_DATABASE_URL` is not set.
async fn fixture() -> Option<Fixture> {
    let Ok(owner_url) = std::env::var(ENV_URL) else {
        eprintln!("{ENV_URL} is not set; skipping");
        return None;
    };
    let _setup = SETUP.lock().await;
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
    let clock = Arc::new(FixedClock::new(at("2026-11-29T09:00:00Z")));
    let entropy =
        SeededEntropy::for_tests(u64::try_from(Uuid::new_v4().as_u128() >> 64).unwrap_or(7));
    let store = looptake_api::store::PgStore::new(db.clone(), clock as _);
    let tag = looptake_core::uuid_v4(&entropy).simple().to_string()[..8].to_owned();
    let workspace = WorkspaceId::generate(&entropy);
    let team = TeamId::generate(&entropy);
    store
        .create_tenant(looptake_api::store::NewTenant {
            user: looptake_db::users::NewUser {
                id: UserId::generate(&entropy),
                email: format!("vicevox-{tag}@posts.test"),
                password_hash: "x".to_owned(),
                display_name: None,
            },
            team_id: team,
            team_name: format!("vicevox {tag}"),
            team_slug: format!("vicevox-{tag}"),
            membership_id: looptake_core::uuid_v4(&entropy),
            workspace: Some(looptake_db::workspaces::NewWorkspace {
                id: workspace,
                name: "ViceVox".to_owned(),
                slug: format!("vicevox-{tag}"),
                website_url: None,
                timezone: "UTC".to_owned(),
                is_default: true,
            }),
        })
        .await
        .unwrap_or_else(|error| panic!("tenant: {error:?}"));

    Some(Fixture {
        owner,
        db,
        store,
        entropy,
        team,
        workspace,
    })
}

#[tokio::test]
async fn a_vicevox_post_publishes_with_the_visibility_it_holds_at_the_claim() {
    let Some(Fixture {
        owner,
        db,
        store,
        entropy,
        team,
        workspace,
    }) = fixture().await
    else {
        return;
    };

    let remote = looptake_core::uuid_v4(&entropy).to_string();
    let first = store
        .connect_account(
            team,
            account(&entropy, workspace, &remote, "tiktok"),
            looptake_core::LIMITS.accounts,
        )
        .await
        .expect("connected");
    assert_eq!(first.vicevox_platform, "tiktok");
    let again = store
        .connect_account(
            team,
            account(&entropy, workspace, &remote, "tiktok"),
            looptake_core::LIMITS.accounts,
        )
        .await
        .expect("reconnected");
    assert_eq!(again.id, first.id, "a reconnect updates the same account");

    // `0117`: the schema holds no direct connection, and a `ViceVox` account names its network.
    // As the owner, so row-level security is not what refuses these.
    for (statement, constraint) in [
        (
            "update social_accounts set platform = 'tiktok' where id = $1",
            "social_accounts_platform_valid",
        ),
        (
            "update social_accounts set vicevox_platform = null where id = $1",
            "vicevox_platform",
        ),
    ] {
        let refused = sqlx::query(statement)
            .bind(first.id.as_uuid())
            .execute(owner.pool())
            .await
            .expect_err(statement);
        assert!(
            refused.to_string().contains(constraint),
            "{statement}: {refused}"
        );
    }

    let post = PostId::generate(&entropy);
    let target = looptake_core::uuid_v4(&entropy);
    let created = store
        .create_post(
            team,
            NewPost {
                id: post,
                workspace_id: workspace,
                content_id: None,
                schedule_kind: ScheduleKind::Scheduled,
                scheduled_time: Some(at("2026-11-29T10:00:00Z")),
                held: false,
                timezone: "UTC".to_owned(),
                caption: "A private check".to_owned(),
                hashtags: Vec::new(),
                owner_type: OwnerType::Brand,
                influencer_id: None,
                automation_id: None,
                idempotency_key: None,
                approval_status: None,
                declarations: looptake_core::Declarations::default(),
                targets: vec![NewPostTarget {
                    id: target,
                    account_id: first.id,
                    copy: copy(Visibility::Private, Some("r/test")),
                }],
            },
        )
        .await
        .expect("a scheduled post");
    assert_eq!(
        created.targets[0].copy,
        copy(Visibility::Private, Some("r/test"))
    );
    let status = created.targets[0].status;
    let refused = sqlx::query("update post_targets set platform = 'youtube' where id = $1")
        .bind(target)
        .execute(owner.pool())
        .await
        .expect_err("a direct target");
    assert!(
        refused.to_string().contains("post_targets_platform_valid"),
        "{refused}"
    );

    // Changed before the slot: the claim with the old words finds nothing to claim.
    let edited = copy(Visibility::Followers, None);
    let mut scope = db.scope(team).await.expect("scope");
    let after = looptake_db::posts::edit_post(
        &mut scope,
        post,
        &PostEdit {
            caption: None,
            hashtags: None,
            copy: Some(&edited),
            declarations: None,
        },
        at("2026-11-29T09:30:00Z"),
    )
    .await
    .expect("edited");
    scope.commit().await.expect("commit");
    assert_eq!(after.targets[0].copy, copy(Visibility::Followers, None));

    let due = at("2026-11-29T10:00:00Z");
    let mut scope = db.scope(team).await.expect("scope");
    looptake_db::posts::claim_target_for_publish(
        &mut scope,
        post,
        target,
        status,
        due,
        "A private check",
        &[],
        &copy(Visibility::Private, Some("r/test")),
    )
    .await
    .expect_err("the old visibility is not the post's any more");
    scope.rollback().await.expect("rollback");

    let mut scope = db.scope(team).await.expect("scope");
    let claimed = looptake_db::posts::claim_target_for_publish(
        &mut scope,
        post,
        target,
        status,
        due,
        "A private check",
        &[],
        &copy(Visibility::Followers, None),
    )
    .await
    .expect("claimed with the words it holds");
    scope.commit().await.expect("commit");
    assert_eq!(claimed.status, PostStatus::Publishing);
    assert_eq!(claimed.copy.visibility, Some(Visibility::Followers));
}

/// Publish `target` with these counts, as the worker settles and then reads it.
async fn posted(db: &Db, team: TeamId, post: PostId, target: Uuid, views: i64) {
    let due = at("2026-11-29T10:00:00Z");
    let mut scope = db.scope(team).await.expect("scope");
    let claimed = looptake_db::posts::claim_target_for_publish(
        &mut scope,
        post,
        target,
        PostStatus::Scheduled,
        due,
        "Numbers",
        &[],
        &CopyOverride::default(),
    )
    .await
    .expect("claimed");
    looptake_db::posts::set_target_status(
        &mut scope,
        target,
        claimed.status,
        PostStatus::Posted,
        Some("remote-post"),
        None,
        None,
        Some(due),
    )
    .await
    .expect("posted");
    looptake_db::posts::set_target_analytics(&mut scope, target, views, 1, 0, 0, 0, due)
        .await
        .expect("counted");
    scope.commit().await.expect("commit");
}

#[tokio::test]
async fn a_reconnect_keeps_the_row_and_analytics_are_per_network() {
    let Some(Fixture {
        db,
        store,
        entropy,
        team,
        workspace,
        ..
    }) = fixture().await
    else {
        return;
    };
    let remote = looptake_core::uuid_v4(&entropy).to_string();
    let tiktok = store
        .connect_account(
            team,
            account(&entropy, workspace, &remote, "tiktok"),
            looptake_core::LIMITS.accounts,
        )
        .await
        .expect("connected");
    let youtube = store
        .connect_account(
            team,
            account(
                &entropy,
                workspace,
                &looptake_core::uuid_v4(&entropy).to_string(),
                "youtube",
            ),
            looptake_core::LIMITS.accounts,
        )
        .await
        .expect("connected");

    let post = PostId::generate(&entropy);
    let targets = [
        looptake_core::uuid_v4(&entropy),
        looptake_core::uuid_v4(&entropy),
    ];
    store
        .create_post(
            team,
            NewPost {
                id: post,
                workspace_id: workspace,
                content_id: None,
                schedule_kind: ScheduleKind::Scheduled,
                scheduled_time: Some(at("2026-11-29T10:00:00Z")),
                held: false,
                timezone: "UTC".to_owned(),
                caption: "Numbers".to_owned(),
                hashtags: Vec::new(),
                owner_type: OwnerType::Brand,
                influencer_id: None,
                automation_id: None,
                idempotency_key: None,
                approval_status: None,
                declarations: looptake_core::Declarations::default(),
                targets: vec![
                    NewPostTarget {
                        id: targets[0],
                        account_id: tiktok.id,
                        copy: CopyOverride::default(),
                    },
                    NewPostTarget {
                        id: targets[1],
                        account_id: youtube.id,
                        copy: CopyOverride::default(),
                    },
                ],
            },
        )
        .await
        .expect("a post to both");
    posted(&db, team, post, targets[0], 300).await;
    posted(&db, team, post, targets[1], 40).await;

    // C: the breakdown, the filter and the rows name the account's network.
    let (from, to) = (at("2026-11-01T00:00:00Z"), at("2026-11-30T00:00:00Z"));
    let mut scope = db.scope(team).await.expect("scope");
    let by_network = looptake_db::analytics::by_platform(&mut scope, workspace, from, to)
        .await
        .expect("the breakdown");
    let youtube_only =
        looptake_db::analytics::overview(&mut scope, workspace, Some("youtube"), from, to)
            .await
            .expect("one network");
    let rows = looptake_db::analytics::posts(
        &mut scope,
        workspace,
        Some("tiktok"),
        None,
        None,
        looptake_db::analytics::PostSort::Views,
        looptake_db::analytics::SortOrder::Descending,
        looptake_db::Page::new(Some(1), Some(10)),
    )
    .await
    .expect("the rows");
    let stale = looptake_db::posts::stale_analytics(&mut scope, at("2026-12-31T00:00:00Z"), 100)
        .await
        .expect("the sweep");
    scope.commit().await.expect("commit");
    assert_eq!(
        by_network
            .iter()
            .map(|row| (row.network.as_str(), row.totals.views))
            .collect::<Vec<_>>(),
        [("tiktok", 300), ("youtube", 40)]
    );
    assert_eq!(youtube_only.views, 40);
    assert_eq!(rows.items.len(), 1);
    assert_eq!(rows.items[0].network, "tiktok");
    assert_eq!(stale.len(), 2, "both accounts are connected");

    // B: an expired account comes back on the same row, and its targets are read again.
    let mut scope = db.scope(team).await.expect("scope");
    looptake_db::accounts::set_status(
        &mut scope,
        tiktok.id,
        looptake_core::AccountStatus::Connected,
        looptake_core::AccountStatus::Expired,
        Some("ViceVox refused the key"),
    )
    .await
    .expect("expired");
    let stale = looptake_db::posts::stale_analytics(&mut scope, at("2026-12-31T00:00:00Z"), 100)
        .await
        .expect("the sweep");
    scope.commit().await.expect("commit");
    assert_eq!(
        stale.iter().map(|row| row.id).collect::<Vec<_>>(),
        [targets[1]],
        "C: the sweep skips the expired account"
    );

    for step in ["expired", "revoked"] {
        if step == "revoked" {
            store
                .revoke_account(team, tiktok.id)
                .await
                .expect("disconnected");
        }
        let again = store
            .connect_account(
                team,
                account(&entropy, workspace, &remote, "tiktok"),
                looptake_core::LIMITS.accounts,
            )
            .await
            .expect("reconnected");
        assert_eq!(again.id, tiktok.id, "the {step} row comes back");
        assert_eq!(again.status, looptake_core::AccountStatus::Connected);
        assert_eq!(again.last_error, None);
    }
    let listed = store
        .accounts(team, workspace, None)
        .await
        .expect("the accounts");
    assert_eq!(listed.len(), 2, "no second row for the reconnected account");
}
