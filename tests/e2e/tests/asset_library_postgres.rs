//! The asset library against a real Postgres, under the application role: Lab outputs joining the
//! library, the liked mark, and the filters of `GET /assets`.
//!
//! Skipped unless `LOOPTAKE_TEST_DATABASE_URL` names a database the test may own.

use std::sync::Arc;

use looptake_api::store::{
    AssetEdit, AssetFilter, CatalogStore as _, IdentityStore as _, LabItemReservation,
    LabReservation, LabStore as _,
};
use looptake_core::{
    AssetId, FixedClock, JobId, LabKind, SeededEntropy, TeamId, UsageKind, UserId, WorkspaceId,
};
use looptake_db::lab::{ITEM_REF_KIND, NewLabItem, NewLabRun, PURPOSE_RUN, Settlement};
use looptake_db::{AssetKind, AssetSource, Db, Page, PoolConfig};

const ENV_URL: &str = "LOOPTAKE_TEST_DATABASE_URL";
const APP_ROLE: &str = "looptake_assets_test_app";
const APP_PASSWORD: &str = "assets-test-app";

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

fn one_item_run(entropy: &SeededEntropy, workspace: WorkspaceId) -> LabReservation {
    let run_id = looptake_core::uuid_v4(entropy);
    let id = looptake_core::uuid_v4(entropy);
    LabReservation {
        run: NewLabRun {
            id: run_id,
            workspace_id: workspace,
            kind: LabKind::Image,
            prompt: "  A fox   skateboards\nthrough a night market. ".to_owned(),
            draft: false,
            purpose: PURPOSE_RUN,
            source_item_id: None,
            params: serde_json::json!({ "count": 3 }),
        },
        items: vec![LabItemReservation {
            item: NewLabItem {
                id,
                run_id,
                model: "black-forest-labs/flux-2-pro".to_owned(),
                tier: "1k".to_owned(),
                seed: None,
                quote_micros: 100,
                reserved_micros: 100,
                lane: looptake_core::Lane::Metered,
                params: serde_json::json!({}),
            },
            reservation: looptake_api::store::Reservation {
                entry_id: looptake_core::uuid_v4(entropy),
                kind: UsageKind::Lab,
                lane: looptake_core::Lane::Metered,
                micros: 100,
                ref_id: id,
                ref_kind: ITEM_REF_KIND,
                terms: looptake_e2e::plan_terms(looptake_core::PlanId::Ultra),
            },
            job: looptake_api::jobs::lab_item(JobId::generate(entropy), workspace, id),
        }],
        queue_limit: 100,
    }
}

fn upload(id: AssetId, workspace: WorkspaceId, name: &str) -> looptake_db::assets::NewAsset {
    looptake_db::assets::NewAsset {
        id,
        workspace_id: workspace,
        kind: AssetKind::Image,
        category: Some("Product".to_owned()),
        name: name.to_owned(),
        url: format!("https://cdn.looptake.test/{id}.png"),
        url_expires_at: None,
        storage_key: None,
        bytes: Some(1_024),
        width: None,
        height: None,
        duration_ms: None,
        checksum: None,
        turbo_enabled: false,
        source: AssetSource::Upload,
    }
}

#[tokio::test]
async fn lab_outputs_join_the_library_once_and_the_filters_hold_under_row_level_security() {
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
    let clock = Arc::new(FixedClock::new(at("2026-10-29T09:00:00Z")));
    let entropy =
        SeededEntropy::for_tests(u64::try_from(uuid::Uuid::new_v4().as_u128() >> 64).unwrap_or(9));
    let store = looptake_api::store::PgStore::new(db.clone(), clock as _);

    let tag = looptake_core::uuid_v4(&entropy).simple().to_string()[..8].to_owned();
    let workspace = WorkspaceId::generate(&entropy);
    let team = TeamId::generate(&entropy);
    store
        .create_tenant(looptake_api::store::NewTenant {
            user: looptake_db::users::NewUser {
                id: UserId::generate(&entropy),
                email: format!("assets-{tag}@assets.test"),
                password_hash: "x".to_owned(),
                display_name: None,
            },
            team_id: team,
            team_name: format!("assets {tag}"),
            team_slug: format!("assets-{tag}"),
            membership_id: looptake_core::uuid_v4(&entropy),
            workspace: Some(looptake_db::workspaces::NewWorkspace {
                id: workspace,
                name: "Assets".to_owned(),
                slug: format!("assets-{tag}"),
                website_url: None,
                timezone: "UTC".to_owned(),
                is_default: true,
            }),
        })
        .await
        .expect("tenant");

    // The worker settles an item with three outputs. One has no URL and is not a file.
    let run = store
        .start_lab_run(team, one_item_run(&entropy, workspace))
        .await
        .expect("a run");
    let item = run.items[0].id;
    let settle = |outputs: serde_json::Value| Settlement {
        outputs,
        provider_usd: Some(0.05),
        cost_micros: 58,
        at: at("2026-10-29T09:02:00Z"),
        transcript: None,
    };
    let mut scope = db.scope(team).await.expect("scope");
    looptake_db::lab::finish_item(
        &mut scope,
        item,
        &settle(serde_json::json!([
            { "url": "https://cdn.looptake.test/a.png", "kind": "image", "width": 1024, "height": 1536 },
            { "kind": "image" },
            { "url": "https://cdn.looptake.test/b.mp4", "kind": "video", "seconds": 5 },
        ])),
    )
    .await
    .expect("finish")
    .expect("the item was open");
    scope.commit().await.expect("commit");

    let lab = AssetFilter {
        source: Some(AssetSource::Lab),
        ..AssetFilter::default()
    };
    let page = store
        .assets(team, workspace, lab.clone(), Page::first())
        .await
        .expect("the library");
    assert_eq!(page.total, 2, "one asset per output with a URL");
    let image = page
        .items
        .iter()
        .find(|row| row.kind == AssetKind::Image)
        .expect("the image");
    assert_eq!(image.name, "A fox skateboards through a night market.");
    assert_eq!((image.width, image.height), (Some(1024), Some(1536)));
    assert_eq!(image.lab_item_id, Some(item));
    assert_eq!(image.storage_key, None, "the object stays the Lab item's");
    assert_eq!(image.created_at, at("2026-10-29T09:02:00Z"));
    let video = page
        .items
        .iter()
        .find(|row| row.kind == AssetKind::Video)
        .expect("the video");
    assert_eq!(video.duration_ms, Some(5_000));

    // Liked, then filtered on.
    let liked = store
        .update_asset(
            team,
            image.id,
            &AssetEdit {
                liked: Some(true),
                ..AssetEdit::default()
            },
        )
        .await
        .expect("liked");
    assert!(liked.liked);
    let only_liked = AssetFilter {
        liked: Some(true),
        ..AssetFilter::default()
    };
    let page = store
        .assets(team, workspace, only_liked, Page::first())
        .await
        .expect("liked ones");
    assert_eq!(page.total, 1);

    // A deleted Lab asset stays deleted when the item is written again (a refund mark).
    store.delete_asset(team, video.id).await.expect("delete");
    let mut scope = db.scope(team).await.expect("scope");
    looptake_db::lab::mark_refunded(&mut scope, item, at("2026-10-29T09:03:00Z"))
        .await
        .expect("refund mark");
    scope.commit().await.expect("commit");
    let page = store
        .assets(team, workspace, lab, Page::first())
        .await
        .expect("the library");
    assert_eq!(page.total, 1);

    // Uploads, the search and the date bounds.
    store
        .create_asset(
            team,
            upload(AssetId::generate(&entropy), workspace, "50%_off banner.png"),
        )
        .await
        .expect("an upload");
    store
        .create_asset(
            team,
            upload(AssetId::generate(&entropy), workspace, "500 offers.png"),
        )
        .await
        .expect("an upload");
    let search = |words: &str| AssetFilter {
        search: Some(words.to_owned()),
        ..AssetFilter::default()
    };
    let found = store
        .assets(team, workspace, search("0%_OFF"), Page::first())
        .await
        .expect("search");
    assert_eq!(
        found.total, 1,
        "the wildcards are the customer's characters"
    );
    let found = store
        .assets(team, workspace, search("product"), Page::first())
        .await
        .expect("search");
    assert_eq!(found.total, 2, "the category is searched too");
    let uploads = AssetFilter {
        source: Some(AssetSource::Upload),
        from: Some(at("2026-10-29T09:02:30Z")),
        ..AssetFilter::default()
    };
    let page = store
        .assets(team, workspace, uploads, Page::first())
        .await
        .expect("uploads");
    // `created_at` is the database's own `now()`, later than the fixed clock.
    assert_eq!(page.total, 2);
    let before = AssetFilter {
        to: Some(at("2026-10-29T09:02:30Z")),
        ..AssetFilter::default()
    };
    let page = store
        .assets(team, workspace, before, Page::first())
        .await
        .expect("older ones");
    assert_eq!(
        page.total, 1,
        "the Lab image, stamped when its item finished"
    );
}
