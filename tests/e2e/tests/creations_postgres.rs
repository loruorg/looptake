//! Remix, clip, edit and bulk creations against a real Postgres, under the application role.
//!
//! Skipped unless `LOOPTAKE_TEST_DATABASE_URL` names a database the test may own.

use std::sync::Arc;

use looptake_api::store::{
    ContentStore as _, CreationReservation, IdentityStore as _, Reservation,
};
use looptake_core::{FixedClock, JobId, SeededEntropy, TeamId, UsageKind, UserId, WorkspaceId};
use looptake_db::creations::{KIND_CLIP, KIND_EDIT, KIND_PROMPT, NewCreation};
use looptake_db::{Db, PoolConfig};

const ENV_URL: &str = "LOOPTAKE_TEST_DATABASE_URL";
const APP_ROLE: &str = "looptake_r5_test_app";
const APP_PASSWORD: &str = "r5-test-app";

fn app_url(owner: &str) -> String {
    let (_, rest) = owner.split_once("://").unwrap_or(("postgres", owner));
    let host = rest.split_once('@').map_or(rest, |(_, host)| host);
    format!("postgres://{APP_ROLE}:{APP_PASSWORD}@{host}")
}

fn reservation(
    entropy: &SeededEntropy,
    creation: NewCreation,
    micros: i64,
    kind: UsageKind,
) -> CreationReservation {
    let id = creation.id;
    let workspace = creation.workspace_id;
    CreationReservation {
        reservation: (micros > 0).then(|| Reservation {
            entry_id: looptake_core::uuid_v4(entropy),
            kind,
            lane: looptake_core::Lane::Metered,
            micros,
            ref_id: id,
            ref_kind: looptake_api::jobs::RELEASE_CREATION,
            terms: looptake_e2e::plan_terms(looptake_core::PlanId::Ultra),
        }),
        creation,
        job: looptake_api::jobs::video_create(JobId::generate(entropy), workspace, id),
    }
}

#[tokio::test]
async fn clips_and_batches_round_trip_under_row_level_security() {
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
        chrono::DateTime::parse_from_rfc3339("2026-10-14T09:00:00Z")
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
                email: format!("r5-{tag}@r5.test"),
                password_hash: "x".to_owned(),
                display_name: None,
            },
            team_id: team,
            team_name: format!("r5 {tag}"),
            team_slug: format!("r5-{tag}"),
            membership_id: looptake_core::uuid_v4(&entropy),
            workspace: Some(looptake_db::workspaces::NewWorkspace {
                id: workspace,
                name: "R5".to_owned(),
                slug: format!("r5-{tag}"),
                website_url: None,
                timezone: "UTC".to_owned(),
                is_default: true,
            }),
        })
        .await
        .expect("tenant");

    // A clip run: ten clips, its own first stage, charged per minute.
    let mut clip = NewCreation::prompt(
        looptake_core::uuid_v4(&entropy),
        workspace,
        "Clips from talk.mp4".to_owned(),
        60,
        10,
    );
    clip.kind = KIND_CLIP.to_owned();
    clip.source = Some(serde_json::json!({ "mediaUrl": "https://cdn.example.com/talk.mp4" }));
    clip.reserved_micros = 2;
    let row = store
        .start_creation(team, reservation(&entropy, clip, 2, UsageKind::ClipMinute))
        .await
        .expect("a clip run with a clip_minute spend");
    assert_eq!(row.kind, "clip");
    assert_eq!(row.stage, "ingest");
    assert_eq!(row.count, 10);

    // A scene edit starts at visuals.
    let mut edit = NewCreation::prompt(
        looptake_core::uuid_v4(&entropy),
        workspace,
        "Clips from talk.mp4".to_owned(),
        30,
        1,
    );
    edit.kind = KIND_EDIT.to_owned();
    edit.source = Some(serde_json::json!({ "scenes": ["Hook", "Line"] }));
    let row = store
        .start_creation(team, reservation(&entropy, edit, 0, UsageKind::Image))
        .await
        .expect("an edit row");
    assert_eq!(row.kind, "edit");
    assert_eq!(row.stage, "visuals");

    // A prompt row may not ask for ten.
    let too_many = NewCreation::prompt(
        looptake_core::uuid_v4(&entropy),
        workspace,
        "x".to_owned(),
        30,
        10,
    );
    assert!(
        store
            .start_creation(team, reservation(&entropy, too_many, 0, UsageKind::Image))
            .await
            .is_err(),
        "the count check holds for prompt rows"
    );

    // A batch comes back in file order, whatever the ids.
    let batch = looptake_core::uuid_v4(&entropy);
    let rows: Vec<CreationReservation> = [5_usize, 2, 9]
        .iter()
        .map(|line| {
            let mut new = NewCreation::prompt(
                looptake_core::uuid_v4(&entropy),
                workspace,
                format!("Row on line {line}"),
                15,
                1,
            );
            new.kind = KIND_PROMPT.to_owned();
            new.batch_id = Some(batch);
            new.source = Some(serde_json::json!({ "line": line }));
            reservation(&entropy, new, 0, UsageKind::Image)
        })
        .collect();
    store.start_creations(team, rows).await.expect("batch");
    let read = store.creation_batch(team, batch).await.expect("read");
    let prompts: Vec<&str> = read.iter().map(|r| r.prompt.as_str()).collect();
    assert_eq!(
        prompts,
        vec!["Row on line 2", "Row on line 5", "Row on line 9"]
    );
}
