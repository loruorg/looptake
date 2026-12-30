//! Billing: Stripe subscriptions through Checkout and the Customer Portal, plans paid for a fixed
//! time in crypto ([`Crypto`]), and the check of both webhooks.
//!
//! The client is `looptake_providers::stripe`. Checkout sells a plan's price, found by its
//! `lookup_key` (`looptake_<plan>_<interval>`, made by `scripts/stripe-plans.mjs`); the Customer
//! Portal changes the card, the plan, the seats and cancels. The webhook is verified here; for
//! every subscription event it reads the subscription from Stripe and mirrors it
//! ([`subscription_of`]), so an event that arrives late or twice cannot roll a plan back. A crypto
//! payment gives its order's plan once. The two webhooks are the only places a plan changes.

use std::sync::Arc;

use chrono::{DateTime, Utc};
use hmac::{KeyInit as _, Mac as _};
use looptake_core::plan::parse_lookup_key;
use looptake_core::{
    BillingMode, Interval, PlanId, Purchase, Source, Subscription, SubscriptionStatus, TeamId,
};
pub use looptake_providers::stripe::{
    FakeStripe, PRODUCT_TAG, StripeApi, StripeCall, StripeError, StripeHttp, pair,
};
pub use looptake_providers::turmite::{
    FakeTurmite, NewInvoice, Outcome, Settled, TurmiteApi, TurmiteError, TurmiteHttp,
};
use serde_json::Value;
use uuid::Uuid;

/// How old a signed webhook may be, in seconds. Stripe's own default.
pub const SIGNATURE_TOLERANCE_SECS: i64 = 300;

/// How this deployment bills, decided once at startup: Stripe keys present, or not.
///
/// [`Billing::Off`] is a self-hosted instance: no plans, no limits, usage recorded for the team's
/// own view. Nothing else switches billing on or off.
#[derive(Clone)]
pub enum Billing {
    Off,
    Stripe(Stripe),
}

impl std::fmt::Debug for Billing {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Off => "Billing::Off",
            Self::Stripe(_) => "Billing::Stripe",
        })
    }
}

impl Billing {
    /// The mode every limit check reads.
    #[must_use]
    pub const fn mode(&self) -> BillingMode {
        match self {
            Self::Off => BillingMode::Off,
            Self::Stripe(_) => BillingMode::Plans,
        }
    }

    /// The Stripe client, when billing is on.
    #[must_use]
    pub const fn stripe(&self) -> Option<&Stripe> {
        match self {
            Self::Off => None,
            Self::Stripe(stripe) => Some(stripe),
        }
    }

    /// Crypto payments, when billing is on and a payment server is configured.
    #[must_use]
    pub fn crypto(&self) -> Option<&Crypto> {
        self.stripe()?.crypto.as_ref()
    }
}

/// Crypto payments, configured. Each one buys a fixed time of a plan: nobody can be charged again.
#[derive(Clone)]
pub struct Crypto {
    pub api: Arc<dyn TurmiteApi>,
    ipn_secret: Arc<String>,
}

impl std::fmt::Debug for Crypto {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Crypto").finish_non_exhaustive()
    }
}

impl Crypto {
    pub fn new(api: Arc<dyn TurmiteApi>, ipn_secret: String) -> Self {
        Self {
            api,
            ipn_secret: Arc::new(ipn_secret),
        }
    }

    /// Verify the `x-turmite-timestamp` and `x-turmite-signature` headers against the raw body.
    /// The scheme is Stripe's v1, with the timestamp in a header of its own.
    pub fn verify(
        &self,
        payload: &[u8],
        timestamp: &str,
        signature: &str,
        now: i64,
    ) -> Result<(), SignatureError> {
        let timestamp: i64 = timestamp.parse().map_err(|_| SignatureError::Malformed)?;
        verify_signature(
            payload,
            &format!("t={timestamp},{signature}"),
            self.ipn_secret.as_bytes(),
            now,
        )
    }
}

/// The order id an invoice carries: the webhook has no session, so the id names the team too.
#[must_use]
pub fn order_reference(team: TeamId, order: Uuid) -> String {
    format!("{team}.{order}")
}

/// The team and the order of an [`order_reference`].
#[must_use]
pub fn parse_order_reference(reference: &str) -> Option<(TeamId, Uuid)> {
    let (team, order) = reference.split_once('.')?;
    Some((TeamId::from_uuid(team.parse().ok()?), order.parse().ok()?))
}

/// What a purchase is called on the payment page and in mail: "Looptake Team, 3 seats, 12 months".
#[must_use]
pub fn describe(purchase: Purchase) -> String {
    let seats = if purchase.plan.plan().is_per_seat() {
        format!(", {} seats", purchase.seats)
    } else {
        String::new()
    };
    let time = match purchase.interval {
        Interval::Monthly => "1 month",
        Interval::Yearly => "12 months",
    };
    format!("Looptake {}{seats}, {time}", purchase.plan.plan().name)
}

/// Stripe, configured.
#[derive(Clone)]
pub struct Stripe {
    pub api: Arc<dyn StripeApi>,
    webhook_secret: Arc<String>,
    crypto: Option<Crypto>,
}

impl std::fmt::Debug for Stripe {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Stripe").finish_non_exhaustive()
    }
}

impl Stripe {
    pub fn new(api: Arc<dyn StripeApi>, webhook_secret: String) -> Self {
        Self {
            api,
            webhook_secret: Arc::new(webhook_secret),
            crypto: None,
        }
    }

    /// The same billing, with the plans also sold for crypto.
    #[must_use]
    pub fn with_crypto(mut self, crypto: Option<Crypto>) -> Self {
        self.crypto = crypto;
        self
    }

    /// Verify a `Stripe-Signature` header against the raw body.
    pub fn verify(&self, payload: &[u8], header: &str, now: i64) -> Result<(), SignatureError> {
        verify_signature(payload, header, self.webhook_secret.as_bytes(), now)
    }

    /// The active price with this `lookup_key`.
    pub async fn price_id(&self, lookup_key: &str) -> Result<String, StripeError> {
        let prices = self
            .api
            .get(
                "/v1/prices",
                &[pair("lookup_keys[]", lookup_key), pair("active", "true")],
            )
            .await?;
        prices["data"][0]["id"]
            .as_str()
            .map(str::to_owned)
            .ok_or_else(|| StripeError::Failed(format!("no active price `{lookup_key}`")))
    }

    /// A Checkout Session for a subscription, and its URL.
    pub async fn checkout(&self, request: &Checkout<'_>) -> Result<String, StripeError> {
        let price = self
            .price_id(&request.plan.plan().lookup_key(request.interval))
            .await?;
        let session = self
            .api
            .post(
                "/v1/checkout/sessions",
                &checkout_form(request, &price),
                None,
            )
            .await?;
        url_of(&session)
    }

    /// A Customer Portal session for `customer`, and its URL.
    pub async fn portal(&self, customer: &str, return_url: &str) -> Result<String, StripeError> {
        let session = self
            .api
            .post(
                "/v1/billing_portal/sessions",
                &[pair("customer", customer), pair("return_url", return_url)],
                None,
            )
            .await?;
        url_of(&session)
    }

    /// The subscription as Stripe has it now.
    pub async fn subscription(&self, id: &str) -> Result<Value, StripeError> {
        self.api
            .get(
                &format!("/v1/subscriptions/{id}"),
                &[pair("expand[]", "items.data.price")],
            )
            .await
    }

    /// The customer's invoices, newest first.
    pub async fn invoices(&self, customer: &str, limit: u32) -> Result<Vec<Invoice>, StripeError> {
        let list = self
            .api
            .get(
                "/v1/invoices",
                &[
                    pair("customer", customer),
                    pair("limit", &limit.to_string()),
                ],
            )
            .await?;
        Ok(list["data"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Invoice::of)
            .collect())
    }
}

/// What a Checkout Session sells.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Checkout<'a> {
    pub team: TeamId,
    pub plan: PlanId,
    pub interval: Interval,
    /// Validated against the plan's seat range by the caller.
    pub seats: u32,
    /// The team's Stripe customer, once it has one. Without it, Checkout makes one.
    pub customer: Option<&'a str>,
    pub email: Option<&'a str>,
    pub success_url: &'a str,
    pub cancel_url: &'a str,
}

/// The Checkout Session form: subscription mode, the plan's price, seats as the quantity,
/// promotion codes allowed, and the team on the session and the subscription.
#[must_use]
pub fn checkout_form(request: &Checkout<'_>, price: &str) -> Vec<(String, String)> {
    let team = request.team.to_string();
    let mut form = vec![
        pair("mode", "subscription"),
        pair("line_items[0][price]", price),
        pair("line_items[0][quantity]", &request.seats.to_string()),
        pair("allow_promotion_codes", "true"),
        pair("client_reference_id", &team),
        pair("success_url", request.success_url),
        pair("cancel_url", request.cancel_url),
        pair("metadata[product]", PRODUCT_TAG),
        pair("metadata[team_id]", &team),
        pair("subscription_data[metadata][product]", PRODUCT_TAG),
        pair("subscription_data[metadata][team_id]", &team),
    ];
    match (request.customer, request.email) {
        (Some(customer), _) => form.push(pair("customer", customer)),
        (None, Some(email)) => form.push(pair("customer_email", email)),
        (None, None) => {}
    }
    form
}

fn url_of(session: &Value) -> Result<String, StripeError> {
    session["url"]
        .as_str()
        .map(str::to_owned)
        .ok_or_else(|| StripeError::Failed("Stripe returned no session URL".to_owned()))
}

/// One Stripe invoice, for the billing history.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Invoice {
    pub id: String,
    pub number: Option<String>,
    pub status: String,
    pub amount_paid_cents: i64,
    pub amount_due_cents: i64,
    pub currency: String,
    pub created_at: Option<DateTime<Utc>>,
    pub hosted_url: Option<String>,
    pub pdf_url: Option<String>,
}

impl Invoice {
    fn of(object: &Value) -> Option<Self> {
        Some(Self {
            id: object["id"].as_str()?.to_owned(),
            number: object["number"].as_str().map(str::to_owned),
            status: object["status"].as_str().unwrap_or("open").to_owned(),
            amount_paid_cents: object["amount_paid"].as_i64().unwrap_or(0),
            amount_due_cents: object["amount_due"].as_i64().unwrap_or(0),
            currency: object["currency"].as_str().unwrap_or("usd").to_owned(),
            created_at: object["created"].as_i64().and_then(instant),
            hosted_url: object["hosted_invoice_url"].as_str().map(str::to_owned),
            pdf_url: object["invoice_pdf"].as_str().map(str::to_owned),
        })
    }
}

fn instant(seconds: i64) -> Option<DateTime<Utc>> {
    DateTime::from_timestamp(seconds, 0)
}

// ── signatures ───────────────────────────────────────────────────────────────

/// Why a webhook signature was refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum SignatureError {
    #[error("the Stripe-Signature header is malformed")]
    Malformed,
    #[error("the signature timestamp is outside the tolerance")]
    Stale,
    #[error("no v1 signature matches")]
    Mismatch,
}

/// Stripe's v1 scheme: HMAC-SHA256 of `"{t}.{payload}"` with the endpoint secret, hex encoded.
pub fn verify_signature(
    payload: &[u8],
    header: &str,
    secret: &[u8],
    now: i64,
) -> Result<(), SignatureError> {
    let mut timestamp: Option<i64> = None;
    let mut candidates: Vec<&str> = Vec::new();
    for part in header.split(',') {
        let Some((key, value)) = part.trim().split_once('=') else {
            continue;
        };
        match key {
            "t" => timestamp = value.parse().ok(),
            "v1" => candidates.push(value),
            _ => {}
        }
    }
    let timestamp = timestamp.ok_or(SignatureError::Malformed)?;
    if candidates.is_empty() {
        return Err(SignatureError::Malformed);
    }
    if (now - timestamp).abs() > SIGNATURE_TOLERANCE_SECS {
        return Err(SignatureError::Stale);
    }
    let expected = sign(payload, timestamp, secret);
    let matched = candidates.iter().any(|candidate| {
        subtle::ConstantTimeEq::ct_eq(candidate.as_bytes(), expected.as_bytes()).into()
    });
    if matched {
        Ok(())
    } else {
        Err(SignatureError::Mismatch)
    }
}

/// The hex v1 signature for a payload at `timestamp`. Public so tests can sign fixtures.
#[must_use]
pub fn sign(payload: &[u8], timestamp: i64, secret: &[u8]) -> String {
    use std::fmt::Write as _;

    let Ok(mut mac) = hmac::Hmac::<sha2::Sha256>::new_from_slice(secret) else {
        return String::new();
    };
    mac.update(timestamp.to_string().as_bytes());
    mac.update(b".");
    mac.update(payload);
    let digest = mac.finalize().into_bytes();
    let mut out = String::with_capacity(digest.len() * 2);
    for byte in digest {
        let _ = write!(out, "{byte:02x}");
    }
    out
}

// ── event mapping ────────────────────────────────────────────────────────────

/// The event types the webhook applies. The endpoint must be subscribed to each.
pub const EVENTS: [&str; 6] = [
    "checkout.session.completed",
    "customer.subscription.created",
    "customer.subscription.updated",
    "customer.subscription.deleted",
    "invoice.paid",
    "invoice.payment_failed",
];

/// A verified event, mapped: which subscription to read back from Stripe.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MappedEvent {
    pub id: String,
    pub event_type: String,
    pub subscription_id: String,
    /// The Stripe customer, to remember on the team.
    pub customer: Option<String>,
    /// The team, when the event names it. The subscription's own metadata decides otherwise.
    pub team: Option<TeamId>,
}

/// Why an event was not mapped.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Skip {
    /// A type this server does not act on, or a one-time Checkout.
    Ignored,
    /// The other product's object.
    Foreign,
    /// No team could be found.
    NoTeam,
    /// Not a Stripe event, or a field Stripe always sends is missing.
    Malformed,
}

/// Map one event to the subscription it is about.
pub fn map_event(event: &Value) -> Result<MappedEvent, Skip> {
    let id = event["id"].as_str().ok_or(Skip::Malformed)?.to_owned();
    let event_type = event["type"].as_str().ok_or(Skip::Malformed)?.to_owned();
    if !EVENTS.contains(&event_type.as_str()) {
        return Err(Skip::Ignored);
    }
    let object = &event["data"]["object"];
    let (subscription_id, metadata) = match event_type.as_str() {
        "checkout.session.completed" => {
            if object["mode"].as_str() != Some("subscription") {
                return Err(Skip::Ignored);
            }
            (id_of(&object["subscription"]), &object["metadata"])
        }
        "invoice.paid" | "invoice.payment_failed" => {
            let parent = &object["parent"]["subscription_details"];
            let details = if parent.is_object() {
                parent
            } else {
                &object["subscription_details"]
            };
            let subscription =
                id_of(&details["subscription"]).or_else(|| id_of(&object["subscription"]));
            (subscription, &details["metadata"])
        }
        _ => (
            object["id"].as_str().map(str::to_owned),
            &object["metadata"],
        ),
    };
    if metadata["product"]
        .as_str()
        .is_some_and(|tag| tag != PRODUCT_TAG)
    {
        return Err(Skip::Foreign);
    }
    let Some(subscription_id) = subscription_id else {
        return Err(Skip::Ignored);
    };
    Ok(MappedEvent {
        id,
        event_type,
        subscription_id,
        customer: id_of(&object["customer"]),
        team: team_of(metadata).or_else(|| team_of_reference(object)),
    })
}

/// An id that may arrive bare or expanded.
fn id_of(value: &Value) -> Option<String> {
    value
        .as_str()
        .or_else(|| value["id"].as_str())
        .map(str::to_owned)
}

fn team_of(metadata: &Value) -> Option<TeamId> {
    metadata["team_id"]
        .as_str()
        .and_then(|raw| raw.parse::<Uuid>().ok())
        .map(TeamId::from_uuid)
}

fn team_of_reference(object: &Value) -> Option<TeamId> {
    object["client_reference_id"]
        .as_str()
        .and_then(|raw| raw.parse::<Uuid>().ok())
        .map(TeamId::from_uuid)
}

/// A subscription as Stripe has it, and the team it belongs to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Mirrored {
    pub team: Option<TeamId>,
    pub customer: Option<String>,
    pub subscription: Subscription,
}

/// The plan a Stripe subscription object gives, read from its first item's price `lookup_key`.
///
/// `now` dates a first failed payment; the store keeps the earliest date. Periods are read from the
/// subscription or, in newer API versions, from its item.
///
/// # Errors
///
/// [`Skip::Foreign`] for a price that is not a Looptake plan; [`Skip::Ignored`] for a
/// subscription not paid for yet (`incomplete`); [`Skip::Malformed`] for missing fields.
pub fn subscription_of(object: &Value, now: DateTime<Utc>) -> Result<Mirrored, Skip> {
    let id = object["id"].as_str().ok_or(Skip::Malformed)?;
    let item = &object["items"]["data"][0];
    let (plan, interval) = item["price"]["lookup_key"]
        .as_str()
        .and_then(parse_lookup_key)
        .ok_or(Skip::Foreign)?;
    let seats = item["quantity"]
        .as_u64()
        .and_then(|quantity| u32::try_from(quantity).ok())
        .unwrap_or(1)
        .max(1);
    let status = match object["status"].as_str().ok_or(Skip::Malformed)? {
        "active" | "trialing" if object["cancel_at_period_end"].as_bool() == Some(true) => {
            SubscriptionStatus::Canceling
        }
        "active" | "trialing" => SubscriptionStatus::Active,
        "past_due" | "unpaid" => SubscriptionStatus::PastDue { since: now },
        "canceled" | "incomplete_expired" => SubscriptionStatus::Canceled,
        _ => return Err(Skip::Ignored),
    };
    let period = |field: &str| {
        object[field]
            .as_i64()
            .or_else(|| item[field].as_i64())
            .and_then(instant)
            .ok_or(Skip::Malformed)
    };
    let period_start = period("current_period_start")?;
    let period_end = period("current_period_end")?;
    let started_at = object["start_date"]
        .as_i64()
        .and_then(instant)
        .unwrap_or(period_start);
    Ok(Mirrored {
        team: team_of(&object["metadata"]),
        customer: id_of(&object["customer"]),
        subscription: Subscription {
            plan,
            interval,
            seats,
            status,
            source: Source::Stripe {
                subscription_id: id.to_owned(),
            },
            started_at,
            period_start,
            period_end: if period_end > period_start {
                period_end
            } else {
                period_start + chrono::TimeDelta::days(1)
            },
            budget_override: None,
            parallel_jobs_override: None,
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const SECRET: &[u8] = b"whsec_test";
    const NOW: i64 = 1_790_000_000;
    const TEAM: &str = "0192aaaa-0000-7000-8000-000000000001";

    fn header(payload: &[u8], at: i64) -> String {
        format!("t={at},v1={}", sign(payload, at, SECRET))
    }

    #[test]
    fn a_valid_signature_verifies_and_a_stale_or_wrong_one_does_not() {
        let body = br#"{"id":"evt_1"}"#;
        assert_eq!(
            verify_signature(body, &header(body, NOW), SECRET, NOW),
            Ok(())
        );
        assert_eq!(
            verify_signature(body, &header(body, NOW - 301), SECRET, NOW),
            Err(SignatureError::Stale)
        );
        assert_eq!(
            verify_signature(b"{}", &header(body, NOW), SECRET, NOW),
            Err(SignatureError::Mismatch)
        );
        assert_eq!(
            verify_signature(body, "v1=abc", SECRET, NOW),
            Err(SignatureError::Malformed)
        );
    }

    #[test]
    fn a_crypto_webhook_is_signed_over_its_time_and_its_body() {
        let crypto = Crypto::new(Arc::new(FakeTurmite::new()), "ipn_test".to_owned());
        let signature = format!("v1={}", sign(b"{}", NOW, b"ipn_test"));
        let at = NOW.to_string();
        assert_eq!(crypto.verify(b"{}", &at, &signature, NOW + 300), Ok(()));
        assert_eq!(
            crypto.verify(b"{}", &at, &signature, NOW + 301),
            Err(SignatureError::Stale)
        );
        assert_eq!(
            crypto.verify(b"{ }", &at, &signature, NOW),
            Err(SignatureError::Mismatch)
        );
        assert_eq!(
            crypto.verify(b"{}", &(NOW + 1).to_string(), &signature, NOW),
            Err(SignatureError::Mismatch)
        );
        for (at, signature) in [("", signature.as_str()), (at.as_str(), ""), ("1,v1=0", "")] {
            assert_eq!(
                crypto.verify(b"{}", at, signature, NOW),
                Err(SignatureError::Malformed)
            );
        }
    }

    #[test]
    fn an_order_reference_names_its_team_and_order() {
        let team: TeamId = TEAM.parse().expect("a team id");
        let order = Uuid::from_u128(7);
        assert_eq!(
            parse_order_reference(&order_reference(team, order)),
            Some((team, order))
        );
        for bad in ["", "x.y", TEAM, "order-1"] {
            assert_eq!(parse_order_reference(bad), None, "{bad}");
        }
    }

    fn now() -> DateTime<Utc> {
        instant(NOW).expect("an instant")
    }

    /// A subscription object the way Stripe sends it.
    fn subscription(status: &str, key: &str, quantity: u64) -> Value {
        json!({
            "id": "sub_1",
            "object": "subscription",
            "status": status,
            "cancel_at_period_end": false,
            "customer": "cus_1",
            "start_date": NOW - 86_400 * 40,
            "current_period_start": NOW - 86_400 * 10,
            "current_period_end": NOW + 86_400 * 20,
            "metadata": { "product": "looptake", "team_id": TEAM },
            "items": { "data": [{ "quantity": quantity, "price": { "id": "price_1", "lookup_key": key } }] },
        })
    }

    #[test]
    fn an_active_subscription_mirrors_plan_interval_seats_and_period() {
        let mirrored = subscription_of(&subscription("active", "looptake_team_yearly", 4), now())
            .expect("ours");
        assert_eq!(mirrored.team, Some(TEAM.parse().expect("a team id")));
        assert_eq!(mirrored.customer.as_deref(), Some("cus_1"));
        let sub = mirrored.subscription;
        assert_eq!(
            (sub.plan, sub.interval, sub.seats),
            (PlanId::Team, Interval::Yearly, 4)
        );
        assert_eq!(sub.status, SubscriptionStatus::Active);
        assert_eq!(sub.stripe_id(), Some("sub_1"));
        assert_eq!(
            sub.period_start,
            instant(NOW - 86_400 * 10).expect("an instant")
        );
        assert_eq!(
            sub.started_at,
            instant(NOW - 86_400 * 40).expect("an instant")
        );
    }

    #[test]
    fn stripe_statuses_map_to_the_four_states() {
        let mut canceling = subscription("active", "looptake_plus_monthly", 1);
        canceling["cancel_at_period_end"] = json!(true);
        let status = |object: &Value| subscription_of(object, now()).map(|m| m.subscription.status);
        assert_eq!(status(&canceling), Ok(SubscriptionStatus::Canceling));
        assert_eq!(
            status(&subscription("past_due", "looptake_plus_monthly", 1)),
            Ok(SubscriptionStatus::PastDue { since: now() })
        );
        assert_eq!(
            status(&subscription("unpaid", "looptake_plus_monthly", 1)),
            Ok(SubscriptionStatus::PastDue { since: now() })
        );
        assert_eq!(
            status(&subscription("canceled", "looptake_plus_monthly", 1)),
            Ok(SubscriptionStatus::Canceled)
        );
        assert_eq!(
            status(&subscription("incomplete", "looptake_plus_monthly", 1)),
            Err(Skip::Ignored),
            "not paid yet"
        );
    }

    #[test]
    fn a_price_that_is_not_a_plan_is_foreign() {
        assert_eq!(
            subscription_of(&subscription("active", "other_pro_monthly", 1), now()),
            Err(Skip::Foreign)
        );
        assert_eq!(
            subscription_of(
                &subscription("active", "looptake_enterprise_monthly", 1),
                now()
            ),
            Err(Skip::Foreign),
            "Enterprise is never sold through Checkout"
        );
    }

    #[test]
    fn newer_api_versions_carry_the_period_on_the_item() {
        let mut object = subscription("active", "looptake_ultra_monthly", 1);
        let start = object["current_period_start"].take();
        let end = object["current_period_end"].take();
        object["items"]["data"][0]["current_period_start"] = start;
        object["items"]["data"][0]["current_period_end"] = end;
        let sub = subscription_of(&object, now()).expect("ours").subscription;
        assert_eq!(
            sub.period_end,
            instant(NOW + 86_400 * 20).expect("an instant")
        );
    }

    #[expect(
        clippy::needless_pass_by_value,
        reason = "every caller builds the object in place"
    )]
    fn event(kind: &str, object: Value) -> Value {
        json!({ "id": "evt_1", "type": kind, "data": { "object": object } })
    }

    #[test]
    fn every_event_type_names_the_subscription_to_read_back() {
        let checkout = event(
            "checkout.session.completed",
            json!({ "mode": "subscription", "subscription": "sub_1", "customer": "cus_1",
                    "client_reference_id": TEAM, "metadata": { "product": "looptake" } }),
        );
        let mapped = map_event(&checkout).expect("mapped");
        assert_eq!(mapped.subscription_id, "sub_1");
        assert_eq!(mapped.customer.as_deref(), Some("cus_1"));
        assert_eq!(mapped.team, Some(TEAM.parse().expect("a team id")));

        for kind in [
            "customer.subscription.created",
            "customer.subscription.updated",
            "customer.subscription.deleted",
        ] {
            let mapped = map_event(&event(
                kind,
                subscription("active", "looptake_plus_monthly", 1),
            ))
            .expect("mapped");
            assert_eq!(mapped.subscription_id, "sub_1", "{kind}");
        }

        for kind in ["invoice.paid", "invoice.payment_failed"] {
            let invoice = json!({ "id": "in_1", "customer": "cus_1", "parent": { "subscription_details": {
                "subscription": "sub_1", "metadata": { "product": "looptake", "team_id": TEAM } } } });
            assert_eq!(
                map_event(&event(kind, invoice))
                    .expect("mapped")
                    .subscription_id,
                "sub_1"
            );
            let legacy = json!({ "id": "in_1", "subscription": "sub_2",
                                 "subscription_details": { "metadata": { "team_id": TEAM } } });
            assert_eq!(
                map_event(&event(kind, legacy))
                    .expect("mapped")
                    .subscription_id,
                "sub_2"
            );
        }
    }

    #[test]
    fn other_events_one_time_checkouts_and_the_other_products_objects_are_skipped() {
        assert_eq!(
            map_event(&event("charge.refunded", json!({}))),
            Err(Skip::Ignored)
        );
        assert_eq!(
            map_event(&event(
                "checkout.session.completed",
                json!({ "mode": "payment" })
            )),
            Err(Skip::Ignored)
        );
        let mut foreign = subscription("active", "other_monthly", 1);
        foreign["metadata"]["product"] = json!("other");
        assert_eq!(
            map_event(&event("customer.subscription.updated", foreign)),
            Err(Skip::Foreign)
        );
        assert_eq!(
            map_event(&json!({ "type": "invoice.paid" })),
            Err(Skip::Malformed)
        );
    }

    #[test]
    fn checkout_sells_the_plan_price_with_seats_and_promotion_codes() {
        let team: TeamId = TEAM.parse().expect("a team id");
        let form = checkout_form(
            &Checkout {
                team,
                plan: PlanId::Scale,
                interval: Interval::Monthly,
                seats: 7,
                customer: None,
                email: Some("owner@northwind.example"),
                success_url: "https://looptake.com/app/settings/billing?done=1",
                cancel_url: "https://looptake.com/app/settings/billing",
            },
            "price_scale",
        );
        let value = |key: &str| {
            form.iter()
                .find(|(name, _)| name == key)
                .map(|(_, value)| value.as_str())
        };
        assert_eq!(value("mode"), Some("subscription"));
        assert_eq!(value("line_items[0][price]"), Some("price_scale"));
        assert_eq!(value("line_items[0][quantity]"), Some("7"));
        assert_eq!(value("allow_promotion_codes"), Some("true"));
        assert_eq!(value("subscription_data[metadata][team_id]"), Some(TEAM));
        assert_eq!(value("customer_email"), Some("owner@northwind.example"));
        assert_eq!(
            value("automatic_tax[enabled]"),
            None,
            "automatic tax stays off"
        );
    }

    #[tokio::test]
    async fn checkout_looks_the_price_up_by_its_lookup_key() {
        let fake = Arc::new(FakeStripe::new());
        let stripe = Stripe::new(fake.clone(), "whsec".to_owned());
        let url = stripe
            .checkout(&Checkout {
                team: TEAM.parse().expect("a team id"),
                plan: PlanId::Plus,
                interval: Interval::Yearly,
                seats: 1,
                customer: Some("cus_1"),
                email: None,
                success_url: "https://looptake.com/ok",
                cancel_url: "https://looptake.com/no",
            })
            .await
            .expect("a session");
        assert!(url.starts_with("https://stripe.test/v1/checkout/sessions"));
        let calls = fake.calls();
        assert_eq!(
            calls[0].param("lookup_keys[]"),
            Some("looptake_plus_yearly")
        );
        assert_eq!(
            calls[1].param("line_items[0][price]"),
            Some("price_looptake_plus_yearly")
        );
        assert_eq!(calls[1].param("customer"), Some("cus_1"));
    }
}
