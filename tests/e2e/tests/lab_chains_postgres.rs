//! Lab plans against a real Postgres, under the application role: the API writes a plan and its
//! first `lab.chain` job, and the worker starts each step on the last one's output, holds its
//! share of the month, stops at a failure and makes the post step's post.
//!
//! Skipped unless `LOOPTAKE_TEST_DATABASE_URL` names a database the test may own.

use std::sync::Arc;

use looptake_api::store::{IdentityStore as _, LabStore as _};
use looptake_core::chain::{
    ChainStatus, Output, PostTarget, PostTemplate, RunTemplate, Slot, Step, StepState, Work,
};
use looptake_core::{
    AccountId, FixedClock, JobId, LabKind, Platform, SeededEntropy, TeamId, UserId, WorkspaceId,
};
use looptake_db::lab::Settlement;
use looptake_db::lab_chains::NewLabChain;
use looptake_db::{Db, PoolConfig};
use looptake_worker::ports::ChainStore as _;
use serde_json::json;
use uuid::Uuid;

const ENV_URL: &str = "LOOPTAKE_TEST_DATABASE_URL";
const APP_ROLE: &str = "looptake_chain_test_app";
const APP_PASSWORD: &str = "chain-test-app";

fn app_url(owner: &str) -> String {
    let (_, rest) = owner.split_once("://").unwrap_or(("postgres", owner));
    let host = rest.split_once('@').map_or(rest, |(_, host)| host);
    format!("postgres://{APP_ROLE}:{APP_PASSWORD}@{host}")
}

fn run_step(kind: LabKind, from: &[usize], slots: &[Slot], reserved: i64) -> Step {
    Step {
        title: kind.as_str().to_owned(),
        from: from.to_vec(),
        slots: slots.to_vec(),
        output: Output::Video,
        seconds: Some(5),
        estimate_usd: 0.1,
        work: Work::Run(RunTemplate {
            kind,
            prompt: "An orange bottle on a hot bench.".to_owned(),
            draft: true,
            params: json!({ "seconds": 5 }),
            model: "bytedance/seedance-2.5".to_owned(),
            tier: "480p".to_owned(),
            seed: Some(7),
            item_params: json!({}),
            quote_micros: reserved * 2 / 3,
            reserved_micros: reserved,
        }),
        state: StepState::Waiting,
        run_id: None,
        item_id: None,
        post_id: None,
        result: None,
        error: None,
    }
}

fn post_step(account: AccountId, at: chrono::DateTime<chrono::Utc>) -> Step {
    Step {
        output: Output::Post,
        seconds: None,
        estimate_usd: 0.0,
        work: Work::Post(PostTemplate {
            targets: vec![PostTarget {
                account_id: account,
                platform: Platform::ViceVox,
                handle: "@bottles".to_owned(),
                vicevox_platform: Some("tiktok".to_owned()),
            }],
            at,
            timezone: "UTC".to_owned(),
            caption: "Cold water, hot bench.".to_owned(),
            hashtags: vec!["#water".to_owned()],
            declarations: looptake_core::Declarations::default(),
            approval: true,
            sandbox: true,
        }),
        ..run_step(LabKind::Video, &[2], &[Slot::Post], 0)
    }
}

/// What the team's meter counts as used this period, in micro-USD.
async fn used(db: &Db, team: TeamId, terms: &looptake_db::usage::Terms) -> i64 {
    let mut scope = db.scope(team).await.expect("scope");
    let reading = looptake_db::usage::reading(&mut scope, terms)
        .await
        .expect("a reading");
    scope.commit().await.expect("commit");
    reading.meter.used
}

#[tokio::test]
async fn a_plan_runs_step_by_step_holds_as_it_goes_and_posts_under_row_level_security() {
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
    let now = chrono::DateTime::parse_from_rfc3339("2026-10-30T09:00:00Z")
        .expect("instant")
        .with_timezone(&chrono::Utc);
    let clock = Arc::new(FixedClock::new(now));
    let entropy =
        SeededEntropy::for_tests(u64::try_from(Uuid::new_v4().as_u128() >> 64).unwrap_or(9));
    let api = looptake_api::store::PgStore::new(db.clone(), clock.clone() as _);
    let key = [9_u8; 32];
    let worker = looptake_worker::PgStore::new(
        db.clone(),
        Arc::new(looptake_api::testing::vicevox_connector(
            looptake_api::testing::UNREACHABLE_VICEVOX,
            &key,
            clock.clone() as _,
            Arc::new(SeededEntropy::for_tests(1)) as _,
        )),
        looptake_providers::Sealer::new(&key),
        clock.clone() as _,
    );

    let mut tenants = Vec::new();
    for label in ["mine", "theirs"] {
        let tag = looptake_core::uuid_v4(&entropy).simple().to_string()[..8].to_owned();
        let team = TeamId::generate(&entropy);
        let workspace = WorkspaceId::generate(&entropy);
        api.create_tenant(looptake_api::store::NewTenant {
            user: looptake_db::users::NewUser {
                id: UserId::generate(&entropy),
                email: format!("{label}-{tag}@chain.test"),
                password_hash: "x".to_owned(),
                display_name: None,
            },
            team_id: team,
            team_name: format!("{label} {tag}"),
            team_slug: format!("{label}-{tag}"),
            membership_id: looptake_core::uuid_v4(&entropy),
            workspace: Some(looptake_db::workspaces::NewWorkspace {
                id: workspace,
                name: "Lab".to_owned(),
                slug: format!("chain-{tag}"),
                website_url: None,
                timezone: "UTC".to_owned(),
                is_default: true,
            }),
        })
        .await
        .expect("tenant");
        tenants.push((team, workspace));
    }
    let ((team, workspace), (other, _)) = (tenants[0], tenants[1]);
    // Starter: its month holds the plan below and not the one that is too big.
    let terms = looptake_e2e::grant_plan(&db, team, looptake_core::PlanId::Starter, now).await;
    let account = {
        let mut scope = db.scope(team).await.expect("scope");
        let row = looptake_db::accounts::connect(
            &mut scope,
            &looptake_db::accounts::NewAccount {
                id: AccountId::generate(&entropy),
                workspace_id: workspace,
                vicevox_platform: "tiktok".to_owned(),
                remote_account_id: "tt-bottles".to_owned(),
                handle: "@bottles".to_owned(),
                display_name: None,
                avatar_url: None,
                owner_type: looptake_db::OwnerType::Brand,
                influencer_id: None,
                // Never opened: the chain only schedules the post.
                connected_at: now,
            },
            looptake_core::Quota::Unlimited,
        )
        .await
        .expect("an account");
        scope.commit().await.expect("commit");
        row.id
    };

    // Run: the plan and its first job, nothing held.
    let id = looptake_core::uuid_v4(&entropy);
    let chain = api
        .start_lab_chain(
            team,
            NewLabChain {
                id,
                workspace_id: workspace,
                title: "Bottle ad".to_owned(),
                sources: json!([]),
                steps: vec![
                    run_step(LabKind::Video, &[], &[], 600_000),
                    run_step(LabKind::Caption, &[1], &[Slot::SourceVideo], 300_000),
                    post_step(account, now + chrono::TimeDelta::hours(6)),
                ],
            },
            looptake_api::jobs::lab_chain(JobId::generate(&entropy), workspace, id),
        )
        .await
        .expect("a plan");
    assert_eq!(chain.status, ChainStatus::Running);
    assert!(
        api.lab_chain(other, id).await.is_err(),
        "another team cannot read it"
    );
    assert_eq!(
        api.lab_chains(team, workspace, 5)
            .await
            .expect("list")
            .len(),
        1
    );
    assert_eq!(used(&db, team, &terms).await, 0);

    // The first look starts the video and holds its share.
    let mint = || looptake_core::uuid_v4(&entropy);
    let chain = worker
        .advance_lab_chain(team, id, now, &mint)
        .await
        .expect("first look");
    assert_eq!(chain.steps[0].state, StepState::Running);
    assert_eq!(
        used(&db, team, &terms).await,
        looptake_core::usage::charge_micros(600_000)
    );
    let video = chain.steps[0].item_id.expect("an item");
    assert!(
        worker
            .advance_lab_chain(other, id, now, &mint)
            .await
            .is_err(),
        "another team cannot move it"
    );

    // The video finishes; the next look hands its output to the captions.
    let mut scope = db.scope(team).await.expect("scope");
    looptake_db::lab::finish_item(
        &mut scope,
        video,
        &Settlement {
            outputs: json!([{ "url": "https://cdn.looptake.com/a.mp4", "kind": "video", "seconds": 5.2 }]),
            provider_usd: Some(0.4),
            cost_micros: 460,
            at: now,
            transcript: None,
        },
    )
    .await
    .expect("finished");
    scope.commit().await.expect("commit");
    let chain = worker
        .advance_lab_chain(team, id, now, &mint)
        .await
        .expect("second look");
    assert_eq!(chain.steps[0].state, StepState::Succeeded);
    assert_eq!(chain.steps[1].state, StepState::Running);
    let caption = chain.steps[1].item_id.expect("the caption item");
    let mut scope = db.scope(team).await.expect("scope");
    let captioned = looptake_db::lab::item(&mut scope, caption)
        .await
        .expect("item");
    let run = looptake_db::lab::run(&mut scope, captioned.run_id)
        .await
        .expect("run")
        .run;
    assert_eq!(
        run.params["sourceVideoUrl"],
        "https://cdn.looptake.com/a.mp4"
    );
    assert_eq!(run.params["seconds"], 6);
    looptake_db::lab::finish_item(
        &mut scope,
        caption,
        &Settlement {
            outputs: json!([{ "url": "https://cdn.looptake.com/b.mp4", "kind": "video", "seconds": 5.2 }]),
            provider_usd: Some(0.01),
            cost_micros: 12,
            at: now,
            transcript: None,
        },
    )
    .await
    .expect("finished");
    scope.commit().await.expect("commit");

    // The last look makes the post: scheduled, waiting for approval, its video still to fetch.
    let chain = worker
        .advance_lab_chain(team, id, now, &mint)
        .await
        .expect("third look");
    assert_eq!(chain.status, ChainStatus::Succeeded);
    let post = chain.post_id.expect("a post");
    let mut scope = db.scope(team).await.expect("scope");
    let made = looptake_db::posts::fetch(&mut scope, looptake_core::PostId::from_uuid(post))
        .await
        .expect("the post");
    scope.commit().await.expect("commit");
    assert_eq!(made.post.caption, "Cold water, hot bench.");
    assert_eq!(
        made.post.approval_status,
        Some(looptake_core::ApprovalStatus::Pending)
    );
    assert_eq!(
        made.post.scheduled_time,
        Some(now + chrono::TimeDelta::hours(6))
    );
    assert_eq!(made.targets.len(), 1);
    assert_eq!(made.targets[0].account_id, account);

    // A plan the month cannot hold fails at its first step, with nothing held or written.
    let broke = looptake_core::uuid_v4(&entropy);
    api.start_lab_chain(
        team,
        NewLabChain {
            id: broke,
            workspace_id: workspace,
            title: "Too big".to_owned(),
            sources: json!([]),
            steps: vec![run_step(LabKind::Video, &[], &[], 10_000_000)],
        },
        looptake_api::jobs::lab_chain(JobId::generate(&entropy), workspace, broke),
    )
    .await
    .expect("a plan");
    let before = used(&db, team, &terms).await;
    let chain = worker
        .advance_lab_chain(team, broke, now, &mint)
        .await
        .expect("a look");
    assert_eq!(chain.status, ChainStatus::Failed);
    assert_eq!(chain.failed_step, Some(1));
    assert!(chain.finished_at.is_some());
    assert_eq!(used(&db, team, &terms).await, before);
}
