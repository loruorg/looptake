//! Lab runs, the parallel-job slots, a dub's per-language items, a face swap's consent, a
//! caption's transcript and a re-sync's noted frame against a real Postgres, under the
//! application role.
//!
//! Skipped unless `LOOPTAKE_TEST_DATABASE_URL` names a database the test may own.

use std::sync::Arc;

use looptake_api::store::{IdentityStore as _, LabItemReservation, LabReservation, LabStore as _};
use looptake_core::{
    FixedClock, JobId, LabKind, SeededEntropy, TeamId, UsageKind, UserId, WorkspaceId,
};
use looptake_db::lab::{ITEM_REF_KIND, ItemClaim, ItemStatus, NewLabItem, NewLabRun, PURPOSE_RUN};
use looptake_db::{Db, PoolConfig};

const ENV_URL: &str = "LOOPTAKE_TEST_DATABASE_URL";
const APP_ROLE: &str = "looptake_lab_test_app";
const APP_PASSWORD: &str = "lab-test-app";

fn app_url(owner: &str) -> String {
    let (_, rest) = owner.split_once("://").unwrap_or(("postgres", owner));
    let host = rest.split_once('@').map_or(rest, |(_, host)| host);
    format!("postgres://{APP_ROLE}:{APP_PASSWORD}@{host}")
}

/// Three jobs at once and one seat: the slots this test's claims are checked against.
const THREE_SLOTS: looptake_db::lab::Slots = looptake_db::lab::Slots {
    parallel: Some(3),
    seats: 1,
};

fn run_of(entropy: &SeededEntropy, workspace: WorkspaceId, models: &[&str]) -> LabReservation {
    let run_id = looptake_core::uuid_v4(entropy);
    LabReservation {
        run: NewLabRun {
            id: run_id,
            workspace_id: workspace,
            kind: LabKind::Video,
            prompt: "A fox skateboards through a night market.".to_owned(),
            draft: true,
            purpose: PURPOSE_RUN,
            source_item_id: None,
            params: serde_json::json!({ "seconds": 4 }),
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
                        seed: Some(7),
                        quote_micros: 100,
                        reserved_micros: 150,
                        lane: looptake_core::Lane::Metered,
                        params: serde_json::json!({}),
                    },
                    reservation: looptake_api::store::Reservation {
                        entry_id: looptake_core::uuid_v4(entropy),
                        kind: UsageKind::Lab,
                        lane: looptake_core::Lane::Metered,
                        micros: 150,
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

#[tokio::test]
async fn a_team_queues_past_its_slots_and_starts_items_in_order_under_row_level_security() {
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
    let clock = Arc::new(FixedClock::new(
        chrono::DateTime::parse_from_rfc3339("2026-10-29T09:00:00Z")
            .expect("instant")
            .with_timezone(&chrono::Utc),
    ));
    let entropy =
        SeededEntropy::for_tests(u64::try_from(uuid::Uuid::new_v4().as_u128() >> 64).unwrap_or(5));
    let store = looptake_api::store::PgStore::new(db, clock as _);

    let tag = looptake_core::uuid_v4(&entropy).simple().to_string()[..8].to_owned();
    let workspace = WorkspaceId::generate(&entropy);
    let team = TeamId::generate(&entropy);
    store
        .create_tenant(looptake_api::store::NewTenant {
            user: looptake_db::users::NewUser {
                id: UserId::generate(&entropy),
                email: format!("lab-{tag}@lab.test"),
                password_hash: "x".to_owned(),
                display_name: None,
            },
            team_id: team,
            team_name: format!("lab {tag}"),
            team_slug: format!("lab-{tag}"),
            membership_id: looptake_core::uuid_v4(&entropy),
            workspace: Some(looptake_db::workspaces::NewWorkspace {
                id: workspace,
                name: "Lab".to_owned(),
                slug: format!("lab-{tag}"),
                website_url: None,
                timezone: "UTC".to_owned(),
                is_default: true,
            }),
        })
        .await
        .expect("tenant");

    // Claimed against three slots. The four-model run is accepted whole: past the slots is a
    // queue, not a refusal.
    let run = store
        .start_lab_run(
            team,
            run_of(
                &entropy,
                workspace,
                &[
                    "bytedance/seedance-2.5",
                    "bytedance/seedance-2.0",
                    "bytedance/seedance-2.0-fast",
                    "bytedance/seedance-2.0-mini",
                ],
            ),
        )
        .await
        .expect("past the parallel limit is a queue, not a refusal");
    assert!(
        run.items
            .iter()
            .all(|item| item.status == ItemStatus::Queued)
    );
    let mut ids: Vec<_> = run
        .items
        .iter()
        .map(|item| (item.created_at, item.id))
        .collect();
    ids.sort();
    let ids: Vec<_> = ids.into_iter().map(|(_, id)| id).collect();

    // The fourth cannot jump the third, and the three slots hold the first three.
    assert_eq!(
        store
            .claim_lab_item(team, ids[3], THREE_SLOTS)
            .await
            .expect("claim"),
        ItemClaim::Waiting,
        "an older item is still waiting"
    );
    for id in &ids[..3] {
        let claim = store
            .claim_lab_item(team, *id, THREE_SLOTS)
            .await
            .expect("claim");
        assert!(matches!(claim, ItemClaim::Started(_)), "{claim:?}");
    }
    assert_eq!(
        store
            .claim_lab_item(team, ids[3], THREE_SLOTS)
            .await
            .expect("claim"),
        ItemClaim::Waiting,
        "every slot is taken"
    );
    // A running item resumes its own slot.
    assert!(matches!(
        store
            .claim_lab_item(team, ids[0], THREE_SLOTS)
            .await
            .expect("claim"),
        ItemClaim::Started(_)
    ));

    // The first fails, as the worker records it; its slot goes to the fourth.
    let db = Db::connect(&PoolConfig::new(app_url(&owner_url)))
        .await
        .expect("a second connection");
    let mut scope = db.scope(team).await.expect("scope");
    looptake_db::lab::fail_item(
        &mut scope,
        ids[0],
        "content policy",
        chrono::DateTime::parse_from_rfc3339("2026-10-29T09:01:00Z")
            .expect("instant")
            .with_timezone(&chrono::Utc),
    )
    .await
    .expect("failed");
    scope.commit().await.expect("commit");
    let claim = store
        .claim_lab_item(team, ids[3], THREE_SLOTS)
        .await
        .expect("claim");
    assert!(
        matches!(claim, ItemClaim::Started(_)),
        "a freed slot: {claim:?}"
    );
    assert_eq!(store.active_lab_items(team).await.expect("count"), 3);

    // A dub: its own run kind, and each item keeps the language it speaks.
    let mut dub = run_of(
        &entropy,
        workspace,
        &["fish-audio/s2.1-pro", "fish-audio/s2.1-pro"],
    );
    dub.run.kind = LabKind::Dub;
    dub.run.params = serde_json::json!({ "seconds": 30, "languages": ["es-ES", "ja"] });
    for (item, language) in dub.items.iter_mut().zip(["es-ES", "ja"]) {
        item.item.tier = "*".to_owned();
        item.item.params = serde_json::json!({ "language": language, "clone": true });
    }
    let started = store.start_lab_run(team, dub).await.expect("a dub");
    let read = store
        .lab_run(team, started.run.id)
        .await
        .expect("read back");
    assert_eq!(read.run.kind, LabKind::Dub);
    let mut languages: Vec<String> = read
        .items
        .iter()
        .map(|item| {
            assert_eq!(item.params["clone"], true);
            item.params["language"]
                .as_str()
                .unwrap_or_default()
                .to_owned()
        })
        .collect();
    languages.sort();
    assert_eq!(languages, ["es-ES", "ja"]);

    // A face swap without the caller's consent is refused by the table itself.
    let mut swap = run_of(&entropy, workspace, &["alibaba/wan-3.0"]);
    swap.run.kind = LabKind::Faceswap;
    swap.run.params =
        serde_json::json!({ "seconds": 8, "references": ["https://cdn.looptake.com/f.jpg"] });
    assert!(
        store.start_lab_run(team, swap).await.is_err(),
        "no consent, no face swap"
    );
    let mut swap = run_of(&entropy, workspace, &["alibaba/wan-3.0"]);
    swap.run.kind = LabKind::Faceswap;
    swap.run.params = serde_json::json!({
        "seconds": 8,
        "consent": { "text": looptake_core::lab::FACESWAP_CONSENT, "acceptedAt": "2026-10-29T09:00:00Z" }
    });
    let swapped = store.start_lab_run(team, swap).await.expect("consented");
    assert_eq!(swapped.run.kind, LabKind::Faceswap);

    // A caption item keeps what it heard when it settles.
    let mut caption = run_of(&entropy, workspace, &["openai/whisper-large-v3-turbo"]);
    caption.run.kind = LabKind::Caption;
    caption.run.params = serde_json::json!({ "seconds": 30 });
    for item in &mut caption.items {
        item.item.tier = "*".to_owned();
        item.item.quote_micros = 1;
        item.item.reserved_micros = 1;
        item.reservation.micros = 1;
    }
    let captioned = store
        .start_lab_run(team, caption)
        .await
        .expect("a caption run");
    let item = captioned.items[0].id;
    let transcript = serde_json::json!({
        "language": "en",
        "lines": [{ "start": 0.2, "end": 1.2, "text": "Hello there." }]
    });
    let mut scope = db.scope(team).await.expect("scope");
    let settled = looptake_db::lab::finish_item(
        &mut scope,
        item,
        &looptake_db::lab::Settlement {
            outputs: serde_json::json!([{ "url": "https://cdn.looptake.com/c.mp4", "kind": "video" }]),
            provider_usd: Some(0.0004),
            cost_micros: 1,
            at: chrono::DateTime::parse_from_rfc3339("2026-10-29T09:02:00Z")
                .expect("instant")
                .with_timezone(&chrono::Utc),
            transcript: Some(transcript.clone()),
        },
    )
    .await
    .expect("settled");
    scope.commit().await.expect("commit");
    assert_eq!(
        settled.and_then(|row| row.transcript),
        Some(transcript.clone())
    );
    let read = store
        .lab_run(team, captioned.run.id)
        .await
        .expect("read back");
    assert_eq!(read.items[0].transcript, Some(transcript));
    assert!(read.items[0].transcript.is_some());
    assert!(
        started.items.iter().all(|item| item.transcript.is_none()),
        "no other item has one"
    );

    // A clip tool run holds nothing and settles at nothing; an image tool is an ordinary run.
    let mut trim = run_of(
        &entropy,
        workspace,
        &[looptake_core::clip_tools::CLIP_TOOL_MODEL],
    );
    trim.run.kind = LabKind::Trim;
    trim.run.params = serde_json::json!({
        "seconds": 30,
        "edit": { "tool": "trim", "start_ms": 1000, "end_ms": 4000 }
    });
    for item in &mut trim.items {
        item.item.tier = "*".to_owned();
        item.item.seed = None;
        item.item.quote_micros = 0;
        item.item.reserved_micros = 0;
        item.reservation.micros = 0;
    }
    let trimmed = store.start_lab_run(team, trim).await.expect("a free run");
    let mut scope = db.scope(team).await.expect("scope");
    let settled = looptake_db::lab::finish_item(
        &mut scope,
        trimmed.items[0].id,
        &looptake_db::lab::Settlement {
            outputs: serde_json::json!([{ "url": "https://cdn.looptake.com/t.mp4", "kind": "video", "seconds": 3 }]),
            provider_usd: Some(0.0),
            cost_micros: 0,
            at: chrono::DateTime::parse_from_rfc3339("2026-10-29T09:03:00Z")
                .expect("instant")
                .with_timezone(&chrono::Utc),
            transcript: None,
        },
    )
    .await
    .expect("settled");
    scope.commit().await.expect("commit");
    assert_eq!(settled.map(|row| row.status), Some(ItemStatus::Succeeded));
    let read = store
        .lab_run(team, trimmed.run.id)
        .await
        .expect("read back");
    assert_eq!(read.run.kind, LabKind::Trim);
    assert_eq!(read.items[0].cost_micros, Some(0));
    let mut cutout = run_of(&entropy, workspace, &["openai/gpt-5-image-mini"]);
    cutout.run.kind = LabKind::Cutout;
    cutout.run.params = serde_json::json!({ "sourceImageUrl": "https://cdn.looptake.com/p.png" });
    let cut = store.start_lab_run(team, cutout).await.expect("a cutout");
    assert_eq!(cut.run.kind, LabKind::Cutout);

    // A re-sync: its own run kind. What it made before its model job is noted on the item, and
    // nothing is noted once the job is submitted.
    let mut resync = run_of(&entropy, workspace, &["heygen/avatar-iv"]);
    resync.run.kind = LabKind::Resync;
    resync.run.params = serde_json::json!({
        "seconds": 8, "sourceVideoUrl": "https://cdn.looptake.com/t.mp4", "script": "Hi there."
    });
    for item in &mut resync.items {
        item.item.tier = "720p".to_owned();
        item.item.quote_micros = 1;
        item.item.reserved_micros = 1;
        item.reservation.micros = 1;
    }
    let resynced = store.start_lab_run(team, resync).await.expect("a re-sync");
    let item = resynced.items[0].id;
    // Every older item ends, so the re-sync's turn comes.
    let older = ids[1..]
        .iter()
        .copied()
        .chain(started.items.iter().map(|item| item.id))
        .chain(swapped.items.iter().map(|item| item.id))
        .chain(cut.items.iter().map(|item| item.id));
    let at = chrono::DateTime::parse_from_rfc3339("2026-10-29T09:03:00Z")
        .expect("instant")
        .with_timezone(&chrono::Utc);
    let mut scope = db.scope(team).await.expect("scope");
    for id in older {
        looptake_db::lab::fail_item(&mut scope, id, "freed for the re-sync", at)
            .await
            .expect("failed");
    }
    scope.commit().await.expect("commit");
    let claim = store
        .claim_lab_item(team, item, THREE_SLOTS)
        .await
        .expect("claim");
    assert!(matches!(claim, ItemClaim::Started(_)), "{claim:?}");
    let frame =
        serde_json::json!({ "frameSeconds": 2.5, "frameUrl": "https://cdn.looptake.com/f.jpg" });
    let mut scope = db.scope(team).await.expect("scope");
    looptake_db::lab::note_item(&mut scope, item, &frame)
        .await
        .expect("noted");
    looptake_db::lab::record_submission(&mut scope, item, "gen-vid-1")
        .await
        .expect("submitted");
    looptake_db::lab::note_item(&mut scope, item, &serde_json::json!({ "frameSeconds": 7 }))
        .await
        .expect("a late note is a no-op");
    scope.commit().await.expect("commit");
    let read = store
        .lab_run(team, resynced.run.id)
        .await
        .expect("read back");
    assert_eq!(read.run.kind, LabKind::Resync);
    assert_eq!(read.items[0].params, frame);
    assert_eq!(read.items[0].provider_job_id.as_deref(), Some("gen-vid-1"));
}
