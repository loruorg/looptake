//! `POST /api/billing/crypto-webhook`: the payment server's events, verified on the raw body. A
//! finished payment gives its order's plan once, and a refund takes its time back.

use axum::body::Bytes;
use axum::extract::State;
use axum::http::HeaderMap;
use axum::response::Response;
use looptake_core::{Clock as _, JobId};
use looptake_db::orders::Payment;
use looptake_db::teams::members::Role;
use looptake_providers::email::templates;

use crate::billing::{Outcome, Settled, parse_order_reference};
use crate::envelope::ok;
use crate::error::ApiError;
use crate::state::AppState;

/// Verify an event and pay or refund the order it names.
///
/// Every verified event answers 200, or the server sends it again: a payment that is not final, an
/// order this instance does not know, and an order paid before change nothing.
pub async fn webhook(
    State(state): State<AppState>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Response, ApiError> {
    let crypto = state.billing.crypto().ok_or(ApiError::Unavailable(
        "Crypto payments are not configured on this server.",
    ))?;
    let header = |name: &str| {
        headers
            .get(name)
            .and_then(|value| value.to_str().ok())
            .unwrap_or_default()
    };
    let now = state.clock.now();
    crypto
        .verify(
            &body,
            header("x-turmite-timestamp"),
            header("x-turmite-signature"),
            now.timestamp(),
        )
        .map_err(|_| ApiError::Invalid("The webhook signature is not valid."))?;
    let event: serde_json::Value =
        serde_json::from_slice(&body).map_err(|_| ApiError::Invalid("The body is not JSON."))?;

    let settled = Settled::read(&event);
    let Some((paid, (team, order))) = settled
        .and_then(|paid| parse_order_reference(&paid.order_id).map(|reference| (paid, reference)))
    else {
        return Ok(answer(false));
    };
    let entropy = state.entropy.as_ref();
    let job_ids = std::array::from_fn(|_| JobId::generate(entropy));
    if paid.outcome == Outcome::Refunded {
        let left = state
            .store
            .refund_order(team, order, paid.amount_cents, now, job_ids)
            .await;
        return match left {
            Ok(left) => Ok(answer(left.is_some())),
            Err(looptake_db::DbError::NotFound) => Ok(answer(false)),
            Err(other) => Err(other.into()),
        };
    }
    let payment = match state
        .store
        .pay_order(team, order, paid.amount_cents, now, job_ids)
        .await
    {
        Ok(payment) => payment,
        // A deleted team has no order left.
        Err(looptake_db::DbError::NotFound) => Payment::Unknown,
        Err(other) => return Err(other.into()),
    };
    match &payment {
        Payment::Applied(plan) => {
            let url = crate::mail::link(&state, "/app/settings/billing");
            for (member, user) in state.store.members(team).await? {
                if let (Role::Owner, Some(user)) = (member.role, user) {
                    let mail = templates::plan_paid(
                        &user.email,
                        plan.plan.plan().name,
                        paid.amount_cents,
                        plan.period_end,
                        &url,
                    );
                    crate::mail::send(&state, &mail).await;
                }
            }
        }
        Payment::Held => {
            tracing::error!(%team, %order, "a crypto order was paid while Stripe bills the team: give the money back");
            for admin in &state.config.admin_emails {
                let mail = templates::payment_held(admin, &paid.order_id);
                crate::mail::send(&state, &mail).await;
            }
        }
        Payment::Unknown => {
            tracing::warn!(%team, %order, "a crypto payment names no order with its price");
        }
        Payment::Repeated => {}
    }
    Ok(answer(matches!(payment, Payment::Applied(_))))
}

fn answer(applied: bool) -> Response {
    ok(serde_json::json!({ "received": true, "applied": applied }))
}

#[cfg(test)]
mod tests {
    use looptake_core::{PlanId, Source};
    use serde_json::{Value, json};

    use crate::testing::Harness;

    /// Open an order through the billing screen and return what the invoice asked for.
    async fn order(harness: &Harness, body: Value) -> crate::billing::NewInvoice {
        let reply = harness
            .post_as_session(
                &harness.session,
                "/api/session/billing/checkout",
                body.clone(),
            )
            .await;
        assert_eq!(reply.status, 200, "{body}: {}", reply.text());
        assert!(
            reply.data()["url"]
                .as_str()
                .is_some_and(|url| url.starts_with("https://pay.test/"))
        );
        harness.turmite.invoices().pop().expect("an invoice")
    }

    fn event(order_id: &str, status: &str, cents: i64) -> String {
        json!({
            "payment_id": 1, "payment_status": status, "order_id": order_id,
            "price_amount": f64::from(i32::try_from(cents).expect("cents")) / 100.0,
            "price_currency": "usd",
        })
        .to_string()
    }

    #[tokio::test]
    async fn a_finished_payment_gives_the_plan_once_and_queues_its_mails() {
        let harness = Harness::new().await;
        harness.store.drop_subscription(harness.team);
        let invoice = order(
            &harness,
            json!({ "plan": "plus", "interval": "yearly", "method": "crypto" }),
        )
        .await;
        assert_eq!(invoice.amount_cents, 27_600);
        assert_eq!(invoice.description, "Looptake Plus, 12 months");
        assert_eq!(
            invoice.webhook_url,
            "https://looptake.test/api/billing/crypto-webhook"
        );
        assert_eq!(harness.allowance().await.plan(), Some(PlanId::Free));

        for (status, cents) in [
            ("confirming", 27_600),
            ("partially_paid", 27_600),
            ("finished", 100),
        ] {
            let reply = harness
                .post_crypto(&event(&invoice.order_id, status, cents), None)
                .await;
            assert_eq!(reply.status, 200, "{}", reply.text());
            assert_eq!(reply.data()["applied"], false, "{status} {cents}");
        }
        assert_eq!(harness.allowance().await.plan(), Some(PlanId::Free));

        let finished = event(&invoice.order_id, "finished", 27_600);
        let reply = harness.post_crypto(&finished, None).await;
        assert_eq!(reply.data()["applied"], true, "{}", reply.text());
        let plan = harness
            .store
            .subscription_of(harness.team)
            .expect("a subscription");
        assert_eq!(
            (plan.plan, plan.source.clone()),
            (PlanId::Plus, Source::Prepaid)
        );

        let again = harness.post_crypto(&finished, None).await;
        assert_eq!(again.data()["applied"], false, "a webhook that repeats");
        assert_eq!(
            harness.store.subscription_of(harness.team),
            Some(plan.clone())
        );

        let jobs: Vec<_> = harness
            .store
            .queued_jobs()
            .into_iter()
            .map(|(_, job)| job)
            .collect();
        let ending: Vec<_> = jobs
            .iter()
            .filter(|job| job.kind == crate::jobs::PLAN_ENDING)
            .map(|job| job.run_at)
            .collect();
        assert_eq!(
            ending,
            [7, 1].map(|days| Some(plan.period_end - chrono::TimeDelta::days(days)))
        );
        assert!(
            jobs.iter().any(|job| job.kind == crate::mail::EMAIL_SEND
                && job.payload["subject"] == "Your Looptake Plus plan is paid"),
            "the owner gets a receipt"
        );
    }

    #[tokio::test]
    async fn a_refund_ends_the_plan_once_and_leaves_the_history() {
        let harness = Harness::new().await;
        harness.store.drop_subscription(harness.team);
        let invoice = order(
            &harness,
            json!({ "plan": "plus", "interval": "monthly", "method": "crypto" }),
        )
        .await;
        let refunded = event(&invoice.order_id, "refunded", 2_900);
        let early = harness.post_crypto(&refunded, None).await;
        assert_eq!(early.data()["applied"], false, "nothing was paid yet");
        harness
            .post_crypto(&event(&invoice.order_id, "finished", 2_900), None)
            .await;
        assert_eq!(harness.allowance().await.plan(), Some(PlanId::Plus));

        let reply = harness.post_crypto(&refunded, None).await;
        assert_eq!(reply.data()["applied"], true, "{}", reply.text());
        assert_eq!(harness.allowance().await.plan(), Some(PlanId::Free));
        let again = harness.post_crypto(&refunded, None).await;
        assert_eq!(again.data()["applied"], false);
        let late = harness
            .post_crypto(&event(&invoice.order_id, "finished", 2_900), None)
            .await;
        assert_eq!(late.data()["applied"], false, "a refunded order stays so");
        let history = harness
            .get_as_session(&harness.session, "/api/session/billing/invoices")
            .await;
        assert!(
            history.data()["receipts"]
                .as_array()
                .is_some_and(|rows| rows.iter().all(|row| row["method"] != "crypto"))
        );
    }

    #[tokio::test]
    async fn the_usage_and_the_history_show_a_prepaid_plan() {
        let harness = Harness::new().await;
        harness.store.drop_subscription(harness.team);
        let invoice = order(
            &harness,
            json!({ "plan": "team", "interval": "monthly", "seats": 3, "method": "crypto" }),
        )
        .await;
        assert_eq!(invoice.description, "Looptake Team, 3 seats, 1 month");
        harness
            .post_crypto(&event(&invoice.order_id, "finished", 11_700), None)
            .await;
        let billing = harness
            .get_as_session(&harness.session, "/api/session/billing")
            .await;
        assert_eq!(billing.data()["crypto"], true);
        assert_eq!(billing.data()["plan"]["id"], "team");
        assert_eq!(billing.data()["plan"]["seats"], 3);
        assert_eq!(billing.data()["plan"]["managedByStripe"], false);
        assert!(billing.data()["plan"]["prepaidUntil"].is_string());
        let history = harness
            .get_as_session(&harness.session, "/api/session/billing/invoices")
            .await;
        assert_eq!(history.data()["receipts"][0]["method"], "crypto");
        assert_eq!(history.data()["receipts"][0]["amountCents"], 11_700);
    }

    #[tokio::test]
    async fn card_and_crypto_never_bill_one_team_at_the_same_time() {
        let harness = Harness::new().await;
        harness.store.drop_subscription(harness.team);
        let invoice = order(
            &harness,
            json!({ "plan": "plus", "interval": "monthly", "method": "crypto" }),
        )
        .await;
        let late = order(
            &harness,
            json!({ "plan": "ultra", "interval": "monthly", "method": "crypto" }),
        )
        .await;
        harness
            .post_crypto(&event(&invoice.order_id, "finished", 2_900), None)
            .await;
        let checkout = |method: &'static str| {
            harness.post_as_session(
                &harness.session,
                "/api/session/billing/checkout",
                json!({ "plan": "ultra", "interval": "monthly", "method": method }),
            )
        };
        assert_eq!(checkout("card").await.status, 409, "the plan is prepaid");
        assert_eq!(
            checkout("crypto").await.status,
            200,
            "more time or a change"
        );

        let mut stripe = harness
            .store
            .subscription_of(harness.team)
            .expect("a subscription");
        stripe.source = Source::Stripe {
            subscription_id: "sub_live".to_owned(),
        };
        harness.store.put_subscription(harness.team, stripe.clone());
        assert_eq!(checkout("crypto").await.status, 409, "a card pays");

        // An invoice from before the card is paid now: the plan stays and an admin hears about it.
        let reply = harness
            .post_crypto(&event(&late.order_id, "finished", 5_900), None)
            .await;
        assert_eq!(reply.status, 200);
        assert_eq!(reply.data()["applied"], false);
        assert_eq!(harness.store.subscription_of(harness.team), Some(stripe));
        assert!(harness.store.queued_jobs().iter().any(|(_, job)| {
            job.kind == crate::mail::EMAIL_SEND
                && job.payload["to"] == crate::testing::PLATFORM_ADMIN_EMAIL
        }));
    }

    #[tokio::test]
    async fn a_bad_signature_or_a_failed_invoice_changes_nothing() {
        let harness = Harness::new().await;
        harness.store.drop_subscription(harness.team);
        let invoice = order(
            &harness,
            json!({ "plan": "plus", "interval": "monthly", "method": "crypto" }),
        )
        .await;
        let refused = harness
            .post_crypto(
                &event(&invoice.order_id, "finished", 2_900),
                Some("v1=00".to_owned()),
            )
            .await;
        assert_eq!(refused.status, 400);
        assert_eq!(harness.allowance().await.plan(), Some(PlanId::Free));

        harness
            .turmite
            .fail("run `turmite project api-key 5` for key tm_x");
        let reply = harness
            .post_as_session(
                &harness.session,
                "/api/session/billing/checkout",
                json!({ "plan": "plus", "interval": "monthly", "method": "crypto" }),
            )
            .await;
        assert_eq!(reply.status, 503);
        assert!(!reply.text().contains("tm_x"), "{}", reply.text());
    }
}
