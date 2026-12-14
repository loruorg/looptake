//! `GET /usage` and `GET /billing/invoices`: the plan, the period's usage and the bills.
//!
//! In the cloud the meter is credits: used, total and left. With billing off (a self-hosted
//! instance) there is no plan, and the period's provider cost is shown in USD.

use axum::extract::State;
use axum::response::Response;
use looptake_core::usage::{
    RELAXED_DAILY_IMAGES_PER_SEAT, RELAXED_DAILY_VIDEOS_PER_SEAT, RELAXED_SPACING_MINUTES,
    relaxed_slots,
};
use looptake_core::{Allowance, Catalog, Lane, QuoteInput, REFERENCE_JOBS, TeamId};
use serde_json::{Value, json};

use crate::envelope::ok;
use crate::error::ApiError;
use crate::extract::Scoped;
use crate::routes::{common, view};
use crate::state::AppState;

/// The team's most used models this period that get their own "about N more" line.
const TOP_MODELS: usize = 3;

/// Invoices listed.
const INVOICES: u32 = 24;

/// `GET /usage`.
pub async fn show(
    State(state): State<AppState>,
    auth: Scoped<crate::extract::UsageRead>,
) -> Result<Response, ApiError> {
    Ok(ok(usage(&state, auth.team).await?))
}

/// `GET /billing/invoices`.
pub async fn invoices(
    State(state): State<AppState>,
    auth: Scoped<crate::extract::UsageRead>,
) -> Result<Response, ApiError> {
    Ok(ok(bills(&state, auth.team).await?))
}

/// The usage document `GET /usage` and the billing screen share.
pub(crate) async fn usage(state: &AppState, team: TeamId) -> Result<Value, ApiError> {
    let (allowance, terms) = common::terms(state, team).await?;
    let reading = state.store.usage_reading(team, &terms).await?;
    let (_, by_model) = state
        .store
        .usage_breakdown(team, reading.period.start)
        .await?;
    let mut out = view::usage_summary(&allowance, &reading);
    out["relaxed"] = relaxed(&allowance);
    out["estimates"] = Value::Array(estimates(&reading.meter, &by_model));
    Ok(out)
}

/// The relaxed queue: which models are unlimited, and its fair-use rule.
fn relaxed(allowance: &Allowance) -> Value {
    let Allowance::Plan(entitlement) = allowance else {
        return Value::Null;
    };
    let offers = entitlement.plan.plan().unlimited;
    if offers.is_empty() {
        return Value::Null;
    }
    json!({
        "models": offers,
        "slots": relaxed_slots(entitlement.seats),
        "dailyCeiling": {
            "images": RELAXED_DAILY_IMAGES_PER_SEAT.saturating_mul(entitlement.seats),
            "videos": RELAXED_DAILY_VIDEOS_PER_SEAT.saturating_mul(entitlement.seats),
        },
        "spacingMinutes": RELAXED_SPACING_MINUTES,
    })
}

/// "About N more" for the reference jobs and the team's most used models, at default settings.
fn estimates(meter: &looptake_core::Meter, by_model: &[looptake_db::usage::Group]) -> Vec<Value> {
    let catalog = Catalog::get();
    let references = REFERENCE_JOBS.iter().filter_map(|job| {
        let model = catalog.model(job.model)?;
        let cost = looptake_core::quote_micros(
            model,
            &QuoteInput {
                tier: Some(job.tier.to_owned()),
                seconds: job.seconds,
                ..QuoteInput::default()
            },
        );
        Some((job.label.to_owned(), job.model, cost))
    });
    let used = by_model
        .iter()
        .filter_map(|group| catalog.model(group.id.as_deref()?))
        .filter(|model| !REFERENCE_JOBS.iter().any(|job| job.model == model.id))
        .take(TOP_MODELS)
        .map(|model| {
            let cost = looptake_core::quote_micros(model, &QuoteInput::default());
            (model.name.clone(), model.id.as_str(), cost)
        });
    references
        .chain(used)
        .map(|(label, model, cost)| {
            let estimate = meter.estimate(cost, Lane::Metered);
            json!({
                "label": label,
                "model": model,
                "credits": estimate.credits,
                "moreLikeThis": estimate.more_like_this,
                "costUsd": estimate.cost_usd,
            })
        })
        .collect()
}

/// Stripe's invoices for the team, and its receipts from before plans.
pub(crate) async fn bills(state: &AppState, team: TeamId) -> Result<Value, ApiError> {
    let invoices = match (
        state.billing.stripe(),
        state.store.billing_customer(team).await?,
    ) {
        (Some(stripe), Some(customer)) => {
            stripe
                .invoices(&customer, INVOICES)
                .await
                .map_err(|error| {
                    tracing::warn!(%error, "could not list Stripe invoices");
                    ApiError::Unavailable("Stripe did not answer. Try again in a minute.")
                })?
        }
        _ => Vec::new(),
    };
    let receipts = state
        .store
        .receipts(team, looptake_db::Page::of(50))
        .await?;
    Ok(json!({
        "invoices": invoices,
        "receipts": receipts.items.iter().map(|row| json!({
            "id": row.id,
            "amountCents": row.amount_cents,
            "currency": row.currency,
            "method": row.method,
            "receiptUrl": row.receipt_url,
            "createdAt": view::stamp(row.created_at),
        })).collect::<Vec<_>>(),
    }))
}

#[cfg(test)]
mod tests {
    use crate::testing::Harness;

    #[tokio::test]
    async fn usage_shows_credits_and_never_an_amount_in_the_cloud() {
        let harness = Harness::new().await;
        let key = harness.mint_key(&[looptake_core::Scope::UsageRead]);
        let reply = harness.get_as(&key, "/api/v1/usage").await;
        assert_eq!(reply.status, 200, "{}", reply.text());
        let data = &reply.data();
        assert_eq!(data["billing"], "plans");
        assert_eq!(data["plan"]["id"], "ultra");
        assert_eq!(
            data["balance"],
            serde_json::json!({ "used": 0, "total": 5_000, "left": 5_000 })
        );
        assert!(data["costUsd"].is_null());
        assert_eq!(data["parallelJobs"], 8);
        assert!(
            data["relaxed"]["models"]
                .as_array()
                .is_some_and(|m| m.len() == 7)
        );
        let first = &data["estimates"][0];
        assert_eq!(first["model"], "bytedance/seedance-2.0");
        assert_eq!(first["credits"], 152);
        assert!(first["moreLikeThis"].as_i64().is_some_and(|n| n > 0));
        assert!(first["costUsd"].is_null());
        assert!(
            !reply.text().contains("budget\":"),
            "no budget figure: {}",
            reply.text()
        );
    }

    #[tokio::test]
    async fn billing_off_has_no_plan_and_shows_provider_cost() {
        let harness = Harness::new().await.with_billing_off();
        let key = harness.mint_key(&[looptake_core::Scope::UsageRead]);
        let data = harness.get_as(&key, "/api/v1/usage").await.data();
        assert_eq!(data["billing"], "off");
        assert!(data["plan"].is_null());
        assert!(data["balance"].is_null());
        assert_eq!(data["costUsd"], 0.0);
        assert!(data["parallelJobs"].is_null());
        assert!(
            data["estimates"][0]["costUsd"]
                .as_f64()
                .is_some_and(|usd| usd > 0.0)
        );
    }

    #[tokio::test]
    async fn usage_needs_its_scope() {
        let harness = Harness::new().await;
        let key = harness.mint_key(&[looptake_core::Scope::PostsRead]);
        assert_eq!(harness.get_as(&key, "/api/v1/usage").await.status, 403);
    }
}
