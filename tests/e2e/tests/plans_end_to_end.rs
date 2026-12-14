//! A plan from the customer's side: Stripe's webhook puts the team on a plan, `GET /usage` shows a
//! share of the month and never an amount, a run is held against it, a used-up month refuses with
//! `402 usage_limit_reached`, and an unlimited model still runs.

use looptake_core::Clock as _;
use looptake_e2e::World;
use serde_json::json;

const UNLIMITED_IMAGE: &str = "black-forest-labs/flux-3-image-klein";
const METERED_VIDEO: &str = "bytedance/seedance-2.5";

fn subscription(world: &World, team: looptake_core::TeamId, key: &str) -> serde_json::Value {
    let now = world.clock.now().timestamp();
    json!({
        "id": "sub_e2e",
        "status": "active",
        "cancel_at_period_end": false,
        "customer": "cus_e2e",
        "start_date": now,
        "current_period_start": now,
        "current_period_end": now + 30 * 86_400,
        "metadata": { "product": "looptake", "team_id": team.to_string() },
        "items": { "data": [{ "quantity": 1, "price": { "lookup_key": key } }] },
    })
}

fn run(model: &str, tier: &str) -> serde_json::Value {
    let prompt = "A raccoon wipes a steam wand in a small cafe.";
    if model == UNLIMITED_IMAGE {
        json!({ "kind": "image", "prompt": prompt, "models": [model], "tier": tier })
    } else {
        json!({ "kind": "video", "prompt": prompt, "models": [model], "tier": tier, "seconds": 4 })
    }
}

#[tokio::test]
async fn a_subscription_sets_the_month_and_a_used_up_month_leaves_only_unlimited_models() {
    let world = World::new();
    let account = world.sign_up_empty("owner@plans.example").await;
    let refused_key = world
        .post_session(
            &account.session,
            "/api/session/api-keys",
            json!({ "password": World::PASSWORD, "name": "CI", "scopes": ["usage:read"] }),
        )
        .await;
    assert_eq!(
        refused_key.status,
        409,
        "API keys come with a paid plan: {}",
        refused_key.body()
    );

    // ── Stripe says the team pays for Plus ────────────────────────────────
    let object = subscription(&world, account.team, "looptake_plus_monthly");
    world
        .stripe
        .answer("/v1/subscriptions/", Ok(object.clone()));
    let delivered = world
        .post_stripe(json!({
            "id": "evt_e2e_1",
            "type": "customer.subscription.created",
            "data": { "object": object },
        }))
        .await;
    assert_eq!(delivered.status, 200, "{}", delivered.body());

    let key = world
        .mint_key(
            &account.session,
            &["usage:read", "generations:write", "generations:read"],
        )
        .await;
    let usage = world.get(&key, "/api/v1/usage").await;
    assert_eq!(usage.status, 200, "{}", usage.body());
    assert_eq!(usage.data()["plan"]["id"], "plus");
    assert_eq!(
        usage.data()["balance"],
        json!({ "used": 0, "total": 2_200, "left": 2_200 })
    );
    let text = usage.body().to_string();
    assert!(
        !text.contains("budget") && !text.contains("costUsd\":0"),
        "the cloud never publishes an amount: {text}"
    );

    // ── a metered run is held against the month ───────────────────────────
    let started = world
        .post(&key, "/api/v1/lab/runs", run(METERED_VIDEO, "480p"))
        .await;
    assert_eq!(started.status, 202, "{}", started.body());
    assert!(
        world.used(account.team) > 0,
        "the run holds part of the month"
    );

    // ── the month runs out ────────────────────────────────────────────────
    let allowance = {
        use looptake_api::store::UsageStore as _;
        world
            .store
            .subscription(account.team)
            .await
            .expect("a subscription")
            .allowance(looptake_core::BillingMode::Plans, world.clock.now())
    };
    let terms = looptake_db::usage::Terms::of(&allowance);
    world
        .store
        .set_used(account.team, &terms, allowance.budget().unwrap_or(0));
    let refused = world
        .post(&key, "/api/v1/lab/runs", run(METERED_VIDEO, "480p"))
        .await;
    assert_eq!(refused.status, 402, "{}", refused.body());
    assert_eq!(refused.error_type().as_deref(), Some("usage_limit_reached"));

    // ── an unlimited model still runs, in the relaxed lane ────────────────
    let relaxed = world
        .post(&key, "/api/v1/lab/runs", run(UNLIMITED_IMAGE, "1K"))
        .await;
    assert_eq!(relaxed.status, 202, "{}", relaxed.body());
    assert_eq!(relaxed.data()["items"][0]["lane"], "relaxed");

    let used_up = world.get(&key, "/api/v1/usage").await;
    assert_eq!(used_up.data()["balance"]["left"], json!(0));
}
