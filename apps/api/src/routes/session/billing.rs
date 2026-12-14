//! `/api/session/billing`: the plan and its usage, Checkout, the Customer Portal, the invoices and,
//! with billing off, the spend caps.
//!
//! Session-only: billing is an owner's act in the app, not something an API key does. Without
//! Stripe (billing off) Checkout and the Portal answer `503`, and the read shows provider cost.
//! A plan changes only through the webhook, never here.

use axum::extract::State;
use axum::response::Response;
use looptake_core::{Interval, PLANS, PlanId, Pricing, WorkspaceId};
use looptake_db::teams::members::Role;

use crate::billing::{Checkout, Stripe};
use crate::envelope::ok;
use crate::error::ApiError;
use crate::extract::{Body, SessionAuth};
use crate::routes::{common, view};
use crate::state::AppState;

const NOT_CONFIGURED: &str = "Billing is off on this server: there are no plans to buy.";

fn stripe(state: &AppState) -> Result<&Stripe, ApiError> {
    state
        .billing
        .stripe()
        .ok_or(ApiError::Unavailable(NOT_CONFIGURED))
}

fn stripe_failed(error: &crate::billing::StripeError) -> ApiError {
    tracing::warn!(%error, "stripe call failed");
    ApiError::Unavailable("Stripe did not answer. Try again in a minute.")
}

fn return_url(state: &AppState, outcome: &str) -> String {
    format!(
        "{}/app/settings/billing?checkout={outcome}",
        state.config.public_url
    )
}

/// The plans Checkout sells, for the upgrade choices. Prices only; budgets are never shown.
fn plans_json() -> serde_json::Value {
    serde_json::Value::Array(
        PLANS
            .iter()
            .map(|plan| {
                let (min_seats, max_seats) = plan.seat_range();
                serde_json::json!({
                    "id": plan.id.as_str(),
                    "name": plan.name,
                    "sold": plan.is_sold(),
                    "perSeat": plan.is_per_seat(),
                    "monthlyCents": plan.invoice_cents(Interval::Monthly),
                    "yearlyCents": plan.invoice_cents(Interval::Yearly).map(|cents| cents / 12),
                    "minSeats": min_seats,
                    "maxSeats": max_seats,
                    "popular": plan.popular,
                    "features": plan.features,
                    "unlimited": plan.unlimited,
                    "contactSales": matches!(plan.pricing, Pricing::Custom),
                })
            })
            .collect(),
    )
}

/// `GET /billing`.
pub async fn show(State(state): State<AppState>, auth: SessionAuth) -> Result<Response, ApiError> {
    let mut out = crate::routes::v1::usage::usage(&state, auth.team).await?;
    let members = state.store.members(auth.team).await?;
    let customer = state.store.billing_customer(auth.team).await?;
    out["configured"] = serde_json::json!(state.billing.stripe().is_some());
    out["hasCustomer"] = serde_json::json!(customer.is_some());
    out["seatsUsed"] = serde_json::json!(members.len());
    out["plans"] = if state.billing.stripe().is_some() {
        plans_json()
    } else {
        serde_json::Value::Null
    };
    Ok(ok(out))
}

/// `POST /billing/checkout` `{plan, interval, seats?}`.
#[derive(Debug, serde::Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CheckoutBody {
    pub plan: String,
    pub interval: String,
    /// Business plans only; the plan's minimum when left out.
    pub seats: Option<u32>,
}

/// `POST /billing/checkout`: a Checkout Session for a plan, and its URL.
///
/// A team with a live Stripe subscription changes it in the Portal instead: `409`.
pub async fn checkout(
    State(state): State<AppState>,
    auth: SessionAuth,
    Body(body): Body<CheckoutBody>,
) -> Result<Response, ApiError> {
    auth.require_role(Role::Admin)?;
    let stripe = stripe(&state)?;
    let plan: PlanId = body
        .plan
        .parse()
        .ok()
        .filter(|plan: &PlanId| plan.plan().is_sold())
        .ok_or(ApiError::Invalid(
            "`plan` must be starter, plus, ultra, team or scale.",
        ))?;
    let interval: Interval = body
        .interval
        .parse()
        .map_err(|_| ApiError::Invalid("`interval` must be monthly or yearly."))?;
    let seats = body.seats.unwrap_or_else(|| plan.plan().seat_range().0);
    if !plan.plan().allows_seats(seats) {
        return Err(ApiError::Invalid(
            "`seats` is outside what this plan sells: Team takes 2 to 20, Scale 5 to 50, the others 1.",
        ));
    }
    let loaded = state.store.subscription(auth.team).await?;
    if loaded.subscription.as_ref().is_some_and(|sub| {
        sub.stripe_id().is_some() && sub.status != looptake_core::SubscriptionStatus::Canceled
    }) {
        return Err(ApiError::Conflict(
            "The team already has a subscription. Change it in the billing portal.",
        ));
    }
    let customer = state.store.billing_customer(auth.team).await?;
    let email = match auth.user {
        Some(user) => state.store.find_user(user).await?.map(|user| user.email),
        None => None,
    };
    let success = return_url(&state, "success");
    let cancel = return_url(&state, "cancelled");
    let url = stripe
        .checkout(&Checkout {
            team: auth.team,
            plan,
            interval,
            seats,
            customer: customer.as_deref(),
            email: email.as_deref(),
            success_url: &success,
            cancel_url: &cancel,
        })
        .await
        .map_err(|error| stripe_failed(&error))?;
    Ok(ok(serde_json::json!({ "url": url })))
}

/// `POST /billing/portal`: a Customer Portal session (card, plan, seats, cancel, invoices).
pub async fn portal(
    State(state): State<AppState>,
    auth: SessionAuth,
) -> Result<Response, ApiError> {
    auth.require_role(Role::Admin)?;
    let stripe = stripe(&state)?;
    let customer = state
        .store
        .billing_customer(auth.team)
        .await?
        .ok_or(ApiError::Conflict(
            "The team has no billing account yet. Choose a plan first.",
        ))?;
    let url = stripe
        .portal(&customer, &return_url(&state, "portal"))
        .await
        .map_err(|error| stripe_failed(&error))?;
    Ok(ok(serde_json::json!({ "url": url })))
}

/// `GET /billing/invoices`.
pub async fn invoices(
    State(state): State<AppState>,
    auth: SessionAuth,
) -> Result<Response, ApiError> {
    Ok(ok(crate::routes::v1::usage::bills(&state, auth.team).await?))
}

/// `POST /billing/estimate` `{items: [{model, tier, seconds?, count?, usd}]}`.
#[derive(Debug, serde::Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct EstimateBody {
    pub items: Vec<EstimateItem>,
}

/// One job of a run: its model and settings, which decide the lane, and the run bar's price.
#[derive(Debug, serde::Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct EstimateItem {
    pub model: String,
    pub tier: String,
    pub seconds: Option<u32>,
    pub count: Option<u32>,
    pub usd: f64,
}

/// The most items one estimate takes: a run's models times its languages.
const MAX_ESTIMATE_ITEMS: usize = 64;
/// The most one item may be priced at, in USD.
const MAX_ESTIMATE_USD: f64 = 10_000.0;

/// `POST /billing/estimate`: what a run the app priced would take of the month, before it runs.
///
/// The app prices a run from the catalog as the settings change; this turns that price into
/// credits and the period's balance. Items on an unlimited model take no credits. With billing
/// off it answers the provider cost.
pub async fn estimate(
    State(state): State<AppState>,
    auth: SessionAuth,
    Body(body): Body<EstimateBody>,
) -> Result<Response, ApiError> {
    if body.items.len() > MAX_ESTIMATE_ITEMS {
        return Err(ApiError::Invalid("`items` holds at most 64 jobs."));
    }
    let (allowance, terms) = common::terms(&state, auth.team).await?;
    let reading = state.store.usage_reading(auth.team, &terms).await?;
    let mut counted = 0_i64;
    let mut relaxed = 0_usize;
    for item in &body.items {
        if !(item.usd.is_finite() && (0.0..=MAX_ESTIMATE_USD).contains(&item.usd)) {
            return Err(ApiError::Invalid("`usd` must be from 0 to 10000."));
        }
        let lane = allowance.lane(
            &looptake_core::UsageJob {
                model: &item.model,
                tier: &item.tier,
                seconds: item.seconds,
                count: item.count.unwrap_or(1),
            },
            false,
        );
        if lane.counts() {
            counted = counted.saturating_add(looptake_core::micros_for_usd(item.usd));
        } else {
            relaxed += 1;
        }
    }
    let estimate = reading
        .meter
        .estimate(counted, looptake_core::Lane::Metered);
    Ok(ok(serde_json::json!({
        "balance": reading.meter.credits(),
        "credits": estimate.credits,
        "moreLikeThis": estimate.more_like_this,
        "costUsd": estimate.cost_usd,
        "relaxedItems": relaxed,
    })))
}

/// Spend caps exist with billing off only: in the cloud the plan's budget is the cap.
fn require_billing_off(state: &AppState) -> Result<(), ApiError> {
    if state.billing.stripe().is_some() {
        return Err(ApiError::NotFound);
    }
    Ok(())
}

async fn caps_json(state: &AppState, auth: &SessionAuth) -> Result<serde_json::Value, ApiError> {
    let team = auth.team;
    let allowance = common::allowance(state, team).await?;
    let caps = state
        .store
        .spend_caps(team, allowance.period().start)
        .await?;
    Ok(serde_json::json!({
        "canEdit": auth.require_role(Role::Admin).is_ok(),
        "periodStart": view::stamp(allowance.period().start),
        "periodEnd": view::stamp(allowance.period().end),
        "caps": caps.iter().map(|cap| serde_json::json!({
            "workspaceId": cap.workspace_id,
            "name": cap.name,
            "capUsd": cap.cap_micros.map(looptake_core::usd_of),
            "spentUsd": looptake_core::usd_of(cap.spent_micros),
        })).collect::<Vec<_>>(),
    }))
}

/// `GET /billing/caps`: the team cap and one per workspace, with this month's provider cost.
pub async fn caps(State(state): State<AppState>, auth: SessionAuth) -> Result<Response, ApiError> {
    require_billing_off(&state)?;
    Ok(ok(caps_json(&state, &auth).await?))
}

/// `PATCH /billing/caps` `{workspaceId?, capUsd}`. `capUsd: null` removes the cap.
#[derive(Debug, serde::Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CapBody {
    #[serde(default)]
    pub workspace_id: Option<WorkspaceId>,
    pub cap_usd: Option<f64>,
}

/// The most a cap may be, in USD.
const MAX_CAP_USD: f64 = 1_000_000.0;

pub async fn save_cap(
    State(state): State<AppState>,
    auth: SessionAuth,
    Body(body): Body<CapBody>,
) -> Result<Response, ApiError> {
    require_billing_off(&state)?;
    auth.require_role(Role::Admin)?;
    let micros = match body.cap_usd {
        None => None,
        Some(usd) if usd.is_finite() && (0.0..=MAX_CAP_USD).contains(&usd) => {
            Some(looptake_core::micros_for_usd(usd))
        }
        Some(_) => {
            return Err(ApiError::Invalid(
                "`capUsd` must be from 0 to 1000000 US dollars, or null.",
            ));
        }
    };
    state
        .store
        .save_spend_cap(auth.team, body.workspace_id, micros)
        .await?;
    Ok(ok(caps_json(&state, &auth).await?))
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use crate::testing::Harness;

    #[tokio::test]
    async fn the_billing_screen_shows_the_plan_and_the_plans_to_buy() {
        let harness = Harness::new().await;
        let reply = harness
            .get_as_session(&harness.session, "/api/session/billing")
            .await;
        assert_eq!(reply.status, 200, "{}", reply.text());
        let data = reply.data();
        assert_eq!(data["plan"]["id"], "ultra");
        assert_eq!(data["configured"], true);
        assert_eq!(data["plans"][2]["id"], "plus");
        assert_eq!(data["plans"][2]["popular"], true);
        assert!(!reply.text().contains("budget"), "{}", reply.text());
    }

    #[tokio::test]
    async fn checkout_sells_a_plan_and_refuses_what_is_not_sold() {
        let harness = Harness::new().await;
        let reply = harness
            .post_as_session(
                &harness.session,
                "/api/session/billing/checkout",
                json!({ "plan": "team", "interval": "yearly", "seats": 3 }),
            )
            .await;
        assert_eq!(reply.status, 200, "{}", reply.text());
        assert!(
            reply.data()["url"]
                .as_str()
                .is_some_and(|url| url.starts_with("https://"))
        );
        for body in [
            json!({ "plan": "enterprise", "interval": "monthly" }),
            json!({ "plan": "free", "interval": "monthly" }),
            json!({ "plan": "team", "interval": "monthly", "seats": 1 }),
            json!({ "plan": "plus", "interval": "weekly" }),
        ] {
            let refused = harness
                .post_as_session(
                    &harness.session,
                    "/api/session/billing/checkout",
                    body.clone(),
                )
                .await;
            assert_eq!(refused.status, 400, "{body}: {}", refused.text());
        }
    }

    #[tokio::test]
    async fn an_estimate_is_a_share_and_unlimited_models_count_for_nothing() {
        let harness = Harness::new().await;
        let reply = harness
            .post_as_session(
                &harness.session,
                "/api/session/billing/estimate",
                json!({ "items": [
                    { "model": "bytedance/seedance-2.5", "tier": "480p", "seconds": 5, "usd": 0.5 },
                    { "model": "black-forest-labs/flux-3-image-klein", "tier": "1K", "usd": 0.02 },
                ] }),
            )
            .await;
        assert_eq!(reply.status, 200, "{}", reply.text());
        // $0.50 of provider cost is 50 of Ultra's 5,000 credits.
        assert_eq!(reply.data()["credits"], json!(50));
        assert_eq!(reply.data()["balance"]["total"], json!(5_000));
        assert_eq!(reply.data()["moreLikeThis"], json!(100));
        assert_eq!(reply.data()["relaxedItems"], json!(1));
        assert!(reply.data()["costUsd"].is_null());

        let bad = harness
            .post_as_session(
                &harness.session,
                "/api/session/billing/estimate",
                json!({ "items": [{ "model": "x", "tier": "1K", "usd": -1 }] }),
            )
            .await;
        assert_eq!(bad.status, 400);
    }

    #[tokio::test]
    async fn spend_caps_exist_with_billing_off_only() {
        let cloud = Harness::new().await;
        assert_eq!(
            cloud
                .get_as_session(&cloud.session, "/api/session/billing/caps")
                .await
                .status,
            404
        );
        let off = Harness::new().await.with_billing_off();
        let saved = off
            .patch_as_session(
                &off.session,
                "/api/session/billing/caps",
                json!({ "capUsd": 25.5 }),
            )
            .await;
        assert_eq!(saved.status, 200, "{}", saved.text());
        assert_eq!(saved.data()["caps"][0]["capUsd"], 25.5);
        let checkout = off
            .post_as_session(
                &off.session,
                "/api/session/billing/checkout",
                json!({ "plan": "plus", "interval": "monthly" }),
            )
            .await;
        assert_eq!(checkout.status, 503, "no plans to buy with billing off");
    }
}
