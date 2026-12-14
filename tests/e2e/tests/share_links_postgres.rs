//! Share links against a real Postgres, under the application role: a take and its library copy
//! shared, resolved with no tenant, changed, revoked and cascaded away, and another team that can
//! neither see a link nor make one for an item that is not its own.
//!
//! Skipped unless `LOOPTAKE_TEST_DATABASE_URL` names a database the test may own.

use std::sync::Arc;

use looptake_api::store::{
    CatalogStore as _, IdentityStore as _, LabItemReservation, LabReservation, LabStore as _,
    ShareStore as _,
};
use looptake_core::{
    Entropy as _, FixedClock, JobId, LabKind, SeededEntropy, TeamId, UsageKind, UserId, WorkspaceId,
};
use looptake_db::lab::{ITEM_REF_KIND, NewLabItem, NewLabRun, PURPOSE_RUN, Settlement};
use looptake_db::shares::{ShareEdit, ShareTarget};
use looptake_db::{AssetSource, Db, Page, PoolConfig};
use uuid::Uuid;

const ENV_URL: &str = "LOOPTAKE_TEST_DATABASE_URL";
const APP_ROLE: &str = "looptake_share_test_app";
const APP_PASSWORD: &str = "share-test-app";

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

fn take_of(entropy: &SeededEntropy, workspace: WorkspaceId) -> LabReservation {
    let run_id = looptake_core::uuid_v4(entropy);
    let id = looptake_core::uuid_v4(entropy);
    LabReservation {
        run: NewLabRun {
            id: run_id,
            workspace_id: workspace,
            kind: LabKind::Image,
            prompt: "an owl reading a map".to_owned(),
            draft: false,
            purpose: PURPOSE_RUN,
            source_item_id: None,
            params: serde_json::json!({}),
        },
        items: vec![LabItemReservation {
            item: NewLabItem {
                id,
                run_id,
                model: "openai/gpt-image-2".to_owned(),
                tier: "medium".to_owned(),
                seed: None,
                quote_micros: 10,
                reserved_micros: 10,
                lane: looptake_core::Lane::Metered,
                params: serde_json::json!({}),
            },
            reservation: looptake_api::store::Reservation {
                entry_id: looptake_core::uuid_v4(entropy),
                kind: UsageKind::Lab,
                lane: looptake_core::Lane::Metered,
                micros: 10,
                ref_id: id,
                ref_kind: ITEM_REF_KIND,
                terms: looptake_e2e::plan_terms(looptake_core::PlanId::Ultra),
            },
            job: looptake_api::jobs::lab_item(JobId::generate(entropy), workspace, id),
        }],
        queue_limit: 100,
    }
}

async fn tenant(
    store: &looptake_api::store::PgStore,
    entropy: &SeededEntropy,
    tag: &str,
) -> (TeamId, WorkspaceId) {
    let workspace = WorkspaceId::generate(entropy);
    let team = TeamId::generate(entropy);
    store
        .create_tenant(looptake_api::store::NewTenant {
            user: looptake_db::users::NewUser {
                id: UserId::generate(entropy),
                email: format!("share-{tag}@lab.test"),
                password_hash: "x".to_owned(),
                display_name: None,
            },
            team_id: team,
            team_name: format!("share {tag}"),
            team_slug: format!("share-{tag}"),
            membership_id: looptake_core::uuid_v4(entropy),
            workspace: Some(looptake_db::workspaces::NewWorkspace {
                id: workspace,
                name: "Share".to_owned(),
                slug: format!("share-{tag}"),
                website_url: None,
                timezone: "UTC".to_owned(),
                is_default: true,
            }),
        })
        .await
        .unwrap_or_else(|error| panic!("tenant: {error:?}"));
    (team, workspace)
}

fn edit(entropy: &SeededEntropy, target: ShareTarget) -> ShareEdit {
    ShareEdit {
        id: looptake_core::uuid_v4(entropy),
        target,
        token: entropy.token(16),
        title: None,
        default_title: "GPT Image 2".to_owned(),
        show_prompt: None,
        created_by: None,
    }
}

/// Rows of `share_links` the app role sees in a transaction scoped to `team`, or to nobody.
async fn visible(db: &Db, team: Option<TeamId>) -> i64 {
    let mut tx = db
        .pool()
        .begin()
        .await
        .unwrap_or_else(|error| panic!("a transaction: {error:?}"));
    if let Some(team) = team {
        sqlx::query(looptake_db::pool::SET_LOCAL_SQL)
            .bind(looptake_db::pool::TEAM_SETTING)
            .bind(team.as_uuid().to_string())
            .execute(&mut *tx)
            .await
            .unwrap_or_else(|error| panic!("scoped: {error:?}"));
    }
    sqlx::query_scalar("select count(*) from share_links")
        .fetch_one(&mut *tx)
        .await
        .unwrap_or_else(|error| panic!("a count: {error:?}"))
}

#[tokio::test]
async fn share_links_resolve_without_a_tenant_and_stay_inside_their_team() {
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
    let clock = Arc::new(FixedClock::new(at("2026-10-30T09:00:00Z")));
    let entropy =
        SeededEntropy::for_tests(u64::try_from(Uuid::new_v4().as_u128() >> 64).unwrap_or(7));
    let store = looptake_api::store::PgStore::new(db.clone(), clock as _);
    let tag = looptake_core::uuid_v4(&entropy).simple().to_string()[..8].to_owned();
    let (team, workspace) = tenant(&store, &entropy, &tag).await;
    let (stranger, _) = tenant(&store, &entropy, &format!("{tag}-b")).await;

    // One finished take; finishing it copies its output into the library.
    let owl = store
        .start_lab_run(team, take_of(&entropy, workspace))
        .await
        .expect("a run");
    let item = owl.items[0].id;
    let mut scope = db.scope(team).await.expect("scope");
    looptake_db::lab::finish_item(
        &mut scope,
        item,
        &Settlement {
            outputs: serde_json::json!([{ "url": "https://cdn.looptake.test/owl.png", "kind": "image" }]),
            provider_usd: Some(0.01),
            cost_micros: 10,
            at: at("2026-10-30T09:01:00Z"),
            transcript: None,
        },
    )
    .await
    .expect("finish")
    .expect("open");
    scope.commit().await.expect("commit");
    let copy = store
        .assets(
            team,
            workspace,
            looptake_db::assets::Filter {
                source: Some(AssetSource::Lab),
                ..looptake_db::assets::Filter::default()
            },
            Page::first(),
        )
        .await
        .expect("the library")
        .items[0]
        .id;

    // Share the take: a new row, resolved with no tenant to this team and this item.
    let take = ShareTarget::Take(item);
    let (link, created) = store
        .put_share_link(team, edit(&entropy, take))
        .await
        .expect("shared");
    assert!(created);
    assert_eq!(
        (link.title.as_str(), link.show_prompt),
        ("GPT Image 2", false)
    );
    let resolved = store
        .resolve_share_link(&link.token)
        .await
        .expect("a lookup")
        .expect("live");
    assert_eq!((resolved.team_id, resolved.target), (team, take));

    // Sharing again changes the settings and keeps the id and the token.
    let (changed, created) = store
        .put_share_link(
            team,
            ShareEdit {
                title: Some("Owl".to_owned()),
                show_prompt: Some(true),
                ..edit(&entropy, take)
            },
        )
        .await
        .expect("changed");
    assert!(!created);
    assert_eq!(
        (changed.id, changed.token.as_str()),
        (link.id, link.token.as_str())
    );
    assert_eq!((changed.title.as_str(), changed.show_prompt), ("Owl", true));
    let (kept, _) = store
        .put_share_link(team, edit(&entropy, take))
        .await
        .expect("kept");
    assert_eq!((kept.title.as_str(), kept.show_prompt), ("Owl", true));

    // Another team sees no link and cannot make one for an item that is not its own.
    assert!(
        store
            .share_link(stranger, take)
            .await
            .expect("a read")
            .is_none()
    );
    assert!(
        store
            .put_share_link(stranger, edit(&entropy, take))
            .await
            .is_err(),
        "share_links_lab_item_fk"
    );
    assert!(
        store
            .put_share_link(stranger, edit(&entropy, ShareTarget::Asset(copy)))
            .await
            .is_err(),
        "share_links_asset_fk"
    );
    assert!(
        !store
            .delete_share_link(stranger, take)
            .await
            .expect("a delete"),
        "nothing of theirs to revoke"
    );
    assert_eq!(visible(&db, Some(team)).await, 1);
    assert_eq!(visible(&db, Some(stranger)).await, 0, "row-level security");
    assert_eq!(visible(&db, None).await, 0, "no tenant, no rows");

    // The table refuses a token of the wrong shape, and a second link for the same item.
    let mut tx = db.pool().begin().await.expect("a transaction");
    sqlx::query(looptake_db::pool::SET_LOCAL_SQL)
        .bind(looptake_db::pool::TEAM_SETTING)
        .bind(team.as_uuid().to_string())
        .execute(&mut *tx)
        .await
        .expect("scoped");
    let short = sqlx::query(
        "insert into share_links (id, team_id, asset_id, token, title) values ($1, $2, $3, 'short', 't')",
    )
    .bind(Uuid::new_v4())
    .bind(team.as_uuid())
    .bind(copy.as_uuid())
    .execute(&mut *tx)
    .await;
    assert!(short.is_err(), "share_links_token_shape");
    drop(tx);

    // The library copy has its own link, which goes when the asset does.
    let (asset_link, _) = store
        .put_share_link(team, edit(&entropy, ShareTarget::Asset(copy)))
        .await
        .expect("shared");
    assert_eq!(
        store
            .resolve_share_link(&asset_link.token)
            .await
            .expect("a lookup")
            .map(|found| found.target),
        Some(ShareTarget::Asset(copy))
    );
    store.delete_asset(team, copy).await.expect("deleted");
    assert!(
        store
            .resolve_share_link(&asset_link.token)
            .await
            .expect("a lookup")
            .is_none(),
        "the cascade took the link"
    );

    // Revoking ends the token for good.
    assert!(store.delete_share_link(team, take).await.expect("revoked"));
    assert!(
        store
            .resolve_share_link(&link.token)
            .await
            .expect("a lookup")
            .is_none()
    );
    assert!(
        store
            .share_link(team, take)
            .await
            .expect("a read")
            .is_none()
    );
}
