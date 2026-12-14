//! `POST /api/billing/webhook`: Stripe events, verified on the raw body, applied once per id.

use axum::body::Bytes;
use axum::extract::State;
use axum::http::HeaderMap;
use axum::response::Response;
use looptake_core::Clock as _;

use crate::billing::{Skip, map_event, subscription_of};
use crate::envelope::ok;
use crate::error::ApiError;
use crate::state::AppState;
use crate::store::Applied;

fn not_applied() -> Response {
    ok(serde_json::json!({ "received": true, "applied": false }))
}

/// Verify an event, read the subscription it is about from Stripe, and mirror it.
///
/// Event types this server does not act on, one-time Checkouts, the other product's objects and
/// subscriptions with no team answer 200, so Stripe stops retrying them. A Stripe outage on the
/// read answers 503, before anything is recorded, so Stripe sends the event again.
pub async fn webhook(
    State(state): State<AppState>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Response, ApiError> {
    let stripe = state.billing.stripe().ok_or(ApiError::Unavailable(
        "Billing is not configured on this server.",
    ))?;
    let signature = headers
        .get("stripe-signature")
        .and_then(|value| value.to_str().ok())
        .ok_or(ApiError::Invalid("Missing Stripe-Signature."))?;
    let now = state.clock.now();
    stripe
        .verify(&body, signature, now.timestamp())
        .map_err(|_| ApiError::Invalid("The Stripe signature is not valid."))?;
    let event: serde_json::Value =
        serde_json::from_slice(&body).map_err(|_| ApiError::Invalid("The body is not JSON."))?;

    let mapped = match map_event(&event) {
        Ok(mapped) => mapped,
        Err(Skip::Ignored | Skip::NoTeam | Skip::Foreign) => return Ok(not_applied()),
        Err(Skip::Malformed) => return Err(ApiError::Invalid("The body is not a Stripe event.")),
    };
    let object = stripe
        .subscription(&mapped.subscription_id)
        .await
        .map_err(|error| {
            tracing::warn!(%error, "could not read a subscription back from Stripe");
            ApiError::Unavailable("Stripe did not answer. Send the event again.")
        })?;
    let mirrored = match subscription_of(&object, now) {
        Ok(mirrored) => mirrored,
        Err(Skip::Malformed) => {
            return Err(ApiError::Invalid(
                "Stripe sent a subscription with no period.",
            ));
        }
        Err(_) => return Ok(not_applied()),
    };
    let Some(team) = mirrored.team.or(mapped.team) else {
        return Ok(not_applied());
    };
    let customer = mapped.customer.as_deref().or(mirrored.customer.as_deref());
    let applied = match state
        .store
        .apply_subscription_event(
            team,
            &mapped.id,
            &mapped.event_type,
            customer,
            &mirrored.subscription,
        )
        .await
    {
        Ok(applied) => applied,
        // A team that no longer exists cannot be billed; do not make Stripe retry.
        Err(looptake_db::DbError::NotFound) => Applied::Duplicate,
        Err(other) => return Err(other.into()),
    };
    Ok(ok(serde_json::json!({
        "received": true,
        "applied": applied != Applied::Duplicate,
    })))
}

#[cfg(test)]
mod tests {
    use looptake_core::{Clock as _, PlanId, SubscriptionStatus};
    use serde_json::json;

    use crate::testing::Harness;

    fn event(id: &str, kind: &str, object: &serde_json::Value) -> String {
        json!({ "id": id, "type": kind, "data": { "object": object } }).to_string()
    }

    fn subscription(
        harness: &Harness,
        status: &str,
        key: &str,
        quantity: u64,
    ) -> serde_json::Value {
        let now = harness.clock.now().timestamp();
        json!({
            "id": "sub_live",
            "status": status,
            "cancel_at_period_end": false,
            "customer": "cus_live",
            "start_date": now,
            "current_period_start": now,
            "current_period_end": now + 30 * 86_400,
            "metadata": { "product": "looptake", "team_id": harness.team.to_string() },
            "items": { "data": [{ "quantity": quantity, "price": { "lookup_key": key } }] },
        })
    }

    async fn deliver(
        harness: &Harness,
        id: &str,
        kind: &str,
        object: serde_json::Value,
    ) -> crate::testing::Reply {
        harness
            .stripe
            .answer("/v1/subscriptions/", Ok(object.clone()));
        harness.post_stripe(&event(id, kind, &object), None).await
    }

    #[tokio::test]
    async fn a_subscription_event_mirrors_the_plan_once_per_event_id() {
        let harness = Harness::new().await;
        let object = subscription(&harness, "active", "looptake_scale_monthly", 6);
        let reply = deliver(
            &harness,
            "evt_1",
            "customer.subscription.created",
            object.clone(),
        )
        .await;
        assert_eq!(reply.status, 200, "{}", reply.text());
        assert_eq!(reply.data()["applied"], true);
        let allowance = harness.allowance().await;
        assert_eq!(allowance.plan(), Some(PlanId::Scale));
        assert_eq!(allowance.seats(), Some(6));
        assert_eq!(allowance.parallel_jobs(), Some(24));

        let again = deliver(&harness, "evt_1", "customer.subscription.created", object).await;
        assert_eq!(
            again.data()["applied"],
            false,
            "a redelivery writes nothing"
        );
    }

    #[tokio::test]
    async fn a_failed_invoice_keeps_the_plan_through_the_grace_and_a_deletion_ends_it() {
        let harness = Harness::new().await;
        deliver(
            &harness,
            "evt_1",
            "customer.subscription.created",
            subscription(&harness, "active", "looptake_plus_monthly", 1),
        )
        .await;
        let invoice = json!({ "id": "in_1", "customer": "cus_live", "parent": { "subscription_details": {
            "subscription": "sub_live", "metadata": { "product": "looptake", "team_id": harness.team.to_string() } } } });
        harness.stripe.answer(
            "/v1/subscriptions/",
            Ok(subscription(
                &harness,
                "past_due",
                "looptake_plus_monthly",
                1,
            )),
        );
        let reply = harness
            .post_stripe(&event("evt_2", "invoice.payment_failed", &invoice), None)
            .await;
        assert_eq!(reply.status, 200, "{}", reply.text());
        let loaded = harness.store.subscription_of(harness.team);
        assert!(matches!(
            loaded.map(|s| s.status),
            Some(SubscriptionStatus::PastDue { .. })
        ));
        assert_eq!(
            harness.allowance().await.plan(),
            Some(PlanId::Plus),
            "inside the grace"
        );

        deliver(
            &harness,
            "evt_3",
            "customer.subscription.deleted",
            subscription(&harness, "canceled", "looptake_plus_monthly", 1),
        )
        .await;
        assert_eq!(harness.allowance().await.plan(), Some(PlanId::Free));
    }

    #[tokio::test]
    async fn a_one_time_checkout_and_the_other_products_prices_are_acknowledged_untouched() {
        let harness = Harness::new().await;
        let payment = json!({ "id": "cs_1", "mode": "payment" });
        let reply = harness
            .post_stripe(
                &event("evt_1", "checkout.session.completed", &payment),
                None,
            )
            .await;
        assert_eq!(reply.data()["applied"], false);
        let foreign = deliver(
            &harness,
            "evt_2",
            "customer.subscription.updated",
            subscription(&harness, "active", "other_pro_monthly", 1),
        )
        .await;
        assert_eq!(foreign.data()["applied"], false);
        assert_eq!(
            harness.allowance().await.plan(),
            Some(PlanId::Ultra),
            "unchanged"
        );
    }

    #[tokio::test]
    async fn a_bad_signature_is_refused() {
        let harness = Harness::new().await;
        let reply = harness
            .post_stripe(
                &event("evt_1", "invoice.paid", &json!({})),
                Some("t=1,v1=00".to_owned()),
            )
            .await;
        assert_eq!(reply.status, 400);
    }
}
