//! The Lab's history against a real Postgres, under the application role: liked and downloaded
//! takes, a liked take's library copy, every filter of `GET /lab/runs`, a cursor that holds while
//! runs start, and another team that can neither mark nor see a take.
//!
//! Skipped unless `LOOPTAKE_TEST_DATABASE_URL` names a database the test may own.

use std::sync::Arc;

use looptake_api::store::{
    CatalogStore as _, IdentityStore as _, LabItemReservation, LabReservation, LabStore as _,
};
use looptake_core::{
    FixedClock, JobId, LabKind, SeededEntropy, TeamId, UsageKind, UserId, WorkspaceId,
};
use looptake_db::lab::{
    ITEM_REF_KIND, ItemMarks, NewLabItem, NewLabRun, PURPOSE_RUN, RunFilter, RunQuery, Settlement,
};
use looptake_db::{AssetSource, Db, Page, PoolConfig};
use uuid::Uuid;

const ENV_URL: &str = "LOOPTAKE_TEST_DATABASE_URL";
const APP_ROLE: &str = "looptake_history_test_app";
const APP_PASSWORD: &str = "history-test-app";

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

fn run_of(
    entropy: &SeededEntropy,
    workspace: WorkspaceId,
    kind: LabKind,
    prompt: &str,
    models: &[&str],
) -> LabReservation {
    let run_id = looptake_core::uuid_v4(entropy);
    LabReservation {
        run: NewLabRun {
            id: run_id,
            workspace_id: workspace,
            kind,
            prompt: prompt.to_owned(),
            draft: false,
            purpose: PURPOSE_RUN,
            source_item_id: None,
            params: serde_json::json!({}),
        },
        items: models
            .iter()
            .map(|model| {
                let id = looptake_core::uuid_v4(entropy);
                LabItemReservation {
                    item: NewLabItem {
                        id,
                        run_id,
                        model: (*model).to_owned(),
                        tier: "480p".to_owned(),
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
                }
            })
            .collect(),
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
                email: format!("history-{tag}@lab.test"),
                password_hash: "x".to_owned(),
                display_name: None,
            },
            team_id: team,
            team_name: format!("history {tag}"),
            team_slug: format!("history-{tag}"),
            membership_id: looptake_core::uuid_v4(entropy),
            workspace: Some(looptake_db::workspaces::NewWorkspace {
                id: workspace,
                name: "History".to_owned(),
                slug: format!("history-{tag}"),
                website_url: None,
                timezone: "UTC".to_owned(),
                is_default: true,
            }),
        })
        .await
        .unwrap_or_else(|error| panic!("tenant: {error:?}"));
    (team, workspace)
}

#[tokio::test]
async fn history_filters_pages_and_marks_takes_under_row_level_security() {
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
        SeededEntropy::for_tests(u64::try_from(Uuid::new_v4().as_u128() >> 64).unwrap_or(5));
    let store = looptake_api::store::PgStore::new(db.clone(), clock as _);
    let tag = looptake_core::uuid_v4(&entropy).simple().to_string()[..8].to_owned();
    let (team, workspace) = tenant(&store, &entropy, &tag).await;
    let (stranger, theirs) = tenant(&store, &entropy, &format!("{tag}-b")).await;

    // Four runs, each in its own transaction, so `created_at` orders them.
    let start = |kind, prompt: &str, models: &[&str]| {
        let reservation = run_of(&entropy, workspace, kind, prompt, models);
        let store = &store;
        async move { store.start_lab_run(team, reservation).await.expect("a run") }
    };
    let fox = start(
        LabKind::Video,
        "A fox on a SKATEBOARD",
        &["bytedance/seedance-2.5", "kling/kling-3"],
    )
    .await;
    let owl = start(LabKind::Image, "an owl at 50%_off", &["openai/gpt-image-2"]).await;
    let rain = start(LabKind::Video, "rain on glass", &["kling/kling-3"]).await;
    let queued = start(LabKind::Video, "still waiting", &["kling/kling-3"]).await;

    let mut scope = db.scope(team).await.expect("scope");
    for (item, url) in [
        (fox.items[0].id, "https://cdn.looptake.test/fox.mp4"),
        (owl.items[0].id, "https://cdn.looptake.test/owl.png"),
    ] {
        looptake_db::lab::finish_item(
            &mut scope,
            item,
            &Settlement {
                outputs: serde_json::json!([{ "url": url, "kind": if url.contains("owl") { "image" } else { "video" } }]),
                provider_usd: Some(0.01),
                cost_micros: 10,
                at: at("2026-10-30T09:01:00Z"),
                transcript: None,
            },
        )
        .await
        .expect("finish")
        .expect("open");
    }
    for item in [fox.items[1].id, rain.items[0].id] {
        looptake_db::lab::fail_item(&mut scope, item, "policy", at("2026-10-30T09:01:00Z"))
            .await
            .expect("fail");
    }
    scope.commit().await.expect("commit");

    // A queued take cannot be marked; the table refuses it too.
    let none = store
        .mark_lab_item(
            team,
            queued.items[0].id,
            ItemMarks {
                liked: Some(true),
                downloaded_at: None,
            },
        )
        .await
        .expect("a statement");
    assert!(none.is_none(), "only a succeeded take is marked");
    let mut tx = db.pool().begin().await.expect("a transaction");
    sqlx::query(looptake_db::pool::SET_LOCAL_SQL)
        .bind(looptake_db::pool::TEAM_SETTING)
        .bind(team.as_uuid().to_string())
        .execute(&mut *tx)
        .await
        .expect("scoped");
    let refused = sqlx::query("update lab_items set liked = true where id = $1")
        .bind(queued.items[0].id)
        .execute(&mut *tx)
        .await;
    assert!(refused.is_err(), "lab_items_marked_when_succeeded");
    drop(tx);

    // Liking the fox likes its library copy; recording the owl's download stamps it.
    let liked = store
        .mark_lab_item(
            team,
            fox.items[0].id,
            ItemMarks {
                liked: Some(true),
                downloaded_at: None,
            },
        )
        .await
        .expect("mark")
        .expect("succeeded");
    assert!(liked.liked && liked.downloaded_at.is_none());
    let downloaded_at = at("2026-10-30T09:05:00Z");
    let downloaded = store
        .mark_lab_item(
            team,
            owl.items[0].id,
            ItemMarks {
                liked: None,
                downloaded_at: Some(downloaded_at),
            },
        )
        .await
        .expect("mark")
        .expect("succeeded");
    assert_eq!(downloaded.downloaded_at, Some(downloaded_at));
    assert!(!downloaded.liked);
    let liked_assets = store
        .assets(
            team,
            workspace,
            looptake_db::assets::Filter {
                source: Some(AssetSource::Lab),
                liked: Some(true),
                ..looptake_db::assets::Filter::default()
            },
            Page::first(),
        )
        .await
        .expect("the library");
    assert_eq!(liked_assets.total, 1);
    assert_eq!(liked_assets.items[0].lab_item_id, Some(fox.items[0].id));

    // Unliking the copy unlikes the take.
    store
        .update_asset(
            team,
            liked_assets.items[0].id,
            &looptake_api::store::AssetEdit {
                liked: Some(false),
                ..looptake_api::store::AssetEdit::default()
            },
        )
        .await
        .expect("unliked");
    let read = store.lab_run(team, fox.run.id).await.expect("read back");
    assert!(read.items.iter().all(|item| !item.liked));
    store
        .mark_lab_item(
            team,
            fox.items[0].id,
            ItemMarks {
                liked: Some(true),
                downloaded_at: None,
            },
        )
        .await
        .expect("mark")
        .expect("succeeded");

    // Every filter, on the server.
    let listed = |filter: RunFilter| {
        let store = &store;
        async move {
            let page = store
                .lab_runs(
                    team,
                    workspace,
                    RunQuery {
                        filter,
                        ..RunQuery::default()
                    },
                )
                .await
                .expect("a listing");
            assert_eq!(
                page.runs.total,
                i64::try_from(page.runs.items.len()).expect("small"),
                "the total counts the filtered runs"
            );
            page.runs
                .items
                .iter()
                .map(|row| row.run.id)
                .collect::<Vec<_>>()
        }
    };
    let (fox, owl, rain, queued) = (fox.run.id, owl.run.id, rain.run.id, queued.run.id);
    assert_eq!(listed(RunFilter::default()).await, [queued, rain, owl, fox]);
    assert_eq!(
        listed(RunFilter {
            kinds: vec![LabKind::Image],
            ..RunFilter::default()
        })
        .await,
        [owl]
    );
    assert_eq!(
        listed(RunFilter {
            model: Some("kling/kling-3".to_owned()),
            ..RunFilter::default()
        })
        .await,
        [queued, rain, fox]
    );
    assert_eq!(
        listed(RunFilter {
            failed: Some(false),
            ..RunFilter::default()
        })
        .await,
        [queued, owl, fox]
    );
    assert_eq!(
        listed(RunFilter {
            failed: Some(true),
            ..RunFilter::default()
        })
        .await,
        [rain]
    );
    assert_eq!(
        listed(RunFilter {
            liked: Some(true),
            ..RunFilter::default()
        })
        .await,
        [fox]
    );
    assert_eq!(
        listed(RunFilter {
            downloaded: Some(true),
            ..RunFilter::default()
        })
        .await,
        [owl]
    );
    assert_eq!(
        listed(RunFilter {
            liked: Some(false),
            downloaded: Some(false),
            ..RunFilter::default()
        })
        .await,
        [queued, rain]
    );
    let words = |said: &str| RunFilter {
        search: Some(said.to_owned()),
        ..RunFilter::default()
    };
    assert_eq!(listed(words("skateboard")).await, [fox]);
    assert_eq!(listed(words("50%_off")).await, [owl]);
    assert!(
        listed(words("5_%")).await.is_empty(),
        "wildcards are literal"
    );
    let stamps: Vec<chrono::DateTime<chrono::Utc>> = store
        .lab_runs(team, workspace, RunQuery::default())
        .await
        .expect("a listing")
        .runs
        .items
        .iter()
        .map(|row| row.run.created_at)
        .collect();
    let window = RunFilter {
        from: Some(stamps[2]),
        to: Some(stamps[0]),
        ..RunFilter::default()
    };
    assert_eq!(
        listed(window).await,
        [rain, owl],
        "from is inclusive and to exclusive"
    );

    // A cursor holds while a run starts between two pages; an offset would repeat `owl`.
    let first = store
        .lab_runs(
            team,
            workspace,
            RunQuery {
                page: Page::new(None, Some(2)),
                ..RunQuery::default()
            },
        )
        .await
        .expect("page one");
    assert_eq!(
        first
            .runs
            .items
            .iter()
            .map(|row| row.run.id)
            .collect::<Vec<_>>(),
        [queued, rain]
    );
    let newer = start(LabKind::Video, "newer", &["kling/kling-3"])
        .await
        .run
        .id;
    let second = store
        .lab_runs(
            team,
            workspace,
            RunQuery {
                after: first.next,
                page: Page::new(None, Some(2)),
                ..RunQuery::default()
            },
        )
        .await
        .expect("page two");
    assert_eq!(
        second
            .runs
            .items
            .iter()
            .map(|row| row.run.id)
            .collect::<Vec<_>>(),
        [owl, fox]
    );
    assert_eq!(second.runs.total, 5, "the new run is counted");
    assert_eq!(second.next, None);
    assert_eq!(listed(RunFilter::default()).await[0], newer);

    // Another team sees none of it and marks nothing.
    let foreign = store
        .lab_runs(stranger, workspace, RunQuery::default())
        .await
        .expect("an empty listing");
    assert_eq!(foreign.runs.total, 0);
    let read = store.lab_run(team, owl).await.expect("read back");
    let owl_item = read.items[0].id;
    let none = store
        .mark_lab_item(
            stranger,
            owl_item,
            ItemMarks {
                liked: Some(true),
                downloaded_at: None,
            },
        )
        .await
        .expect("a statement");
    assert!(none.is_none());
    let read = store.lab_run(team, owl).await.expect("read back");
    assert!(!read.items[0].liked, "the other team's like wrote nothing");
    assert!(store.lab_item(stranger, owl_item).await.is_err());
    assert_eq!(
        store
            .lab_runs(stranger, theirs, RunQuery::default())
            .await
            .expect("their own")
            .runs
            .total,
        0
    );
}
