//! Turmite: one crypto payment for one order. No SDK.
//!
//! The API opens an invoice for an order and sends the customer to its page. The payment server
//! posts a signed webhook when the payment is final; nothing else marks an order paid.

use std::sync::Mutex;

use serde_json::{Value, json};
use uuid::Uuid;

/// A failed call to the payment server. The message can name keys and commands of the server, so it
/// is for the log only.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("turmite: {0}")]
pub struct TurmiteError(pub String);

/// What an invoice asks for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewInvoice {
    /// Comes back in the webhook as it is.
    pub order_id: String,
    pub amount_cents: i64,
    /// What the customer buys, on the payment page.
    pub description: String,
    pub webhook_url: String,
    pub success_url: String,
    pub cancel_url: String,
}

/// The HTTP side, behind a trait so tests can answer for it.
#[async_trait::async_trait]
pub trait TurmiteApi: Send + Sync + std::fmt::Debug {
    /// Open an invoice and return the address of its payment page.
    async fn invoice(&self, invoice: &NewInvoice) -> Result<String, TurmiteError>;
}

/// The real client.
pub struct TurmiteHttp {
    client: reqwest::Client,
    base: String,
    api_key: String,
}

impl std::fmt::Debug for TurmiteHttp {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TurmiteHttp")
            .field("base", &self.base)
            .finish_non_exhaustive()
    }
}

impl TurmiteHttp {
    /// A client for the project of `api_key` on the server at `base`.
    ///
    /// # Errors
    ///
    /// [`TurmiteError`] when the HTTP client cannot be built.
    pub fn new(base: &str, api_key: String) -> Result<Self, TurmiteError> {
        let client = reqwest::Client::builder()
            .timeout(std::time::Duration::from_secs(20))
            .build()
            .map_err(|error| TurmiteError(error.to_string()))?;
        Ok(Self {
            client,
            base: base.trim_end_matches('/').to_owned(),
            api_key,
        })
    }
}

/// Whole cents as the decimal amount the API takes.
fn amount(cents: i64) -> Value {
    #[expect(
        clippy::cast_precision_loss,
        reason = "a plan costs far less than 2^53 cents"
    )]
    let amount = cents as f64 / 100.0;
    json!(amount)
}

#[async_trait::async_trait]
impl TurmiteApi for TurmiteHttp {
    async fn invoice(&self, invoice: &NewInvoice) -> Result<String, TurmiteError> {
        let failed = |error: reqwest::Error| TurmiteError(error.without_url().to_string());
        let response = self
            .client
            .post(format!("{}/v1/invoice", self.base))
            .header("x-api-key", &self.api_key)
            .json(&json!({
                "price_amount": amount(invoice.amount_cents),
                "price_currency": "usd",
                "order_id": invoice.order_id,
                "order_description": invoice.description,
                "ipn_callback_url": invoice.webhook_url,
                "success_url": invoice.success_url,
                "cancel_url": invoice.cancel_url,
            }))
            .send()
            .await
            .map_err(failed)?;
        let status = response.status();
        let body: Value = response.json().await.map_err(failed)?;
        if !status.is_success() {
            let message = body["message"].as_str().unwrap_or("request failed");
            return Err(TurmiteError(format!("{}: {message}", status.as_u16())));
        }
        body["invoice_url"]
            .as_str()
            .map(str::to_owned)
            .ok_or_else(|| TurmiteError("the answer has no invoice_url".to_owned()))
    }
}

/// What the server reports about an order's payment.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    /// The whole price is in, with its confirmations.
    Finished,
    /// The operator gave the money back.
    Refunded,
}

/// A payment that came to an end.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Settled {
    pub order_id: String,
    pub amount_cents: i64,
    pub outcome: Outcome,
}

impl Settled {
    /// Read a verified webhook body. `None` for every other state of a payment: a part of the
    /// price, or a payment without its confirmations.
    #[must_use]
    pub fn read(event: &Value) -> Option<Self> {
        let outcome = match event["payment_status"].as_str()? {
            "finished" => Outcome::Finished,
            "refunded" => Outcome::Refunded,
            _ => return None,
        };
        if event["price_currency"] != "usd" {
            return None;
        }
        let price = &event["price_amount"];
        let price = price
            .as_f64()
            .or_else(|| price.as_str().and_then(|text| text.parse().ok()))?;
        #[expect(
            clippy::cast_possible_truncation,
            reason = "prices are whole cents, so the rounding only undoes the float"
        )]
        let amount_cents = (price * 100.0).round() as i64;
        Some(Self {
            order_id: event["order_id"].as_str()?.to_owned(),
            amount_cents,
            outcome,
        })
    }
}

/// A [`TurmiteApi`] for tests. Records every invoice and answers with a page address, or fails.
#[derive(Debug, Default)]
pub struct FakeTurmite {
    invoices: Mutex<Vec<NewInvoice>>,
    error: Mutex<Option<TurmiteError>>,
}

impl FakeTurmite {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Every invoice opened, oldest first.
    #[must_use]
    pub fn invoices(&self) -> Vec<NewInvoice> {
        self.invoices
            .lock()
            .map_or_else(|_| Vec::new(), |rows| rows.clone())
    }

    /// Fail the next call.
    pub fn fail(&self, message: &str) {
        if let Ok(mut error) = self.error.lock() {
            *error = Some(TurmiteError(message.to_owned()));
        }
    }
}

#[async_trait::async_trait]
impl TurmiteApi for FakeTurmite {
    async fn invoice(&self, invoice: &NewInvoice) -> Result<String, TurmiteError> {
        if let Some(error) = self.error.lock().ok().and_then(|mut error| error.take()) {
            return Err(error);
        }
        if let Ok(mut rows) = self.invoices.lock() {
            rows.push(invoice.clone());
        }
        Ok(format!("https://pay.test/i/{}", Uuid::nil().simple()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use wiremock::matchers::{body_partial_json, header, method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    fn new_invoice() -> NewInvoice {
        NewInvoice {
            order_id: "order-1".to_owned(),
            amount_cents: 27_600,
            description: "Looptake Plus, 12 months".to_owned(),
            webhook_url: "https://looptake.test/api/billing/crypto-webhook".to_owned(),
            success_url: "https://looptake.test/ok".to_owned(),
            cancel_url: "https://looptake.test/no".to_owned(),
        }
    }

    #[tokio::test]
    async fn an_invoice_names_the_order_the_price_and_the_webhook() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/v1/invoice"))
            .and(header("x-api-key", "tm_key"))
            .and(body_partial_json(json!({
                "price_amount": 276.0,
                "price_currency": "usd",
                "order_id": "order-1",
                "ipn_callback_url": "https://looptake.test/api/billing/crypto-webhook",
            })))
            .respond_with(
                ResponseTemplate::new(201)
                    .set_body_json(json!({ "invoice_url": "https://pay.test/i/abc" })),
            )
            .mount(&server)
            .await;
        let client =
            TurmiteHttp::new(&format!("{}/", server.uri()), "tm_key".to_owned()).expect("a client");
        assert_eq!(
            client.invoice(&new_invoice()).await,
            Ok("https://pay.test/i/abc".to_owned())
        );
    }

    #[tokio::test]
    async fn a_refusal_carries_the_servers_message() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .respond_with(
                ResponseTemplate::new(400).set_body_json(json!({ "message": "no wallet" })),
            )
            .mount(&server)
            .await;
        let client = TurmiteHttp::new(&server.uri(), "tm_key".to_owned()).expect("a client");
        assert_eq!(
            client.invoice(&new_invoice()).await,
            Err(TurmiteError("400: no wallet".to_owned()))
        );
        assert!(!format!("{client:?}").contains("tm_key"));
    }

    #[test]
    fn only_a_finished_or_refunded_payment_in_dollars_settles_an_order() {
        let body = |status: &str, amount: Value, currency: &str| {
            json!({ "payment_status": status, "price_amount": amount, "price_currency": currency,
                    "order_id": "order-1" })
        };
        let settled = |amount_cents, outcome| {
            Some(Settled {
                order_id: "order-1".to_owned(),
                amount_cents,
                outcome,
            })
        };
        assert_eq!(
            Settled::read(&body("finished", json!(29), "usd")),
            settled(2_900, Outcome::Finished)
        );
        assert_eq!(
            Settled::read(&body("finished", json!("478.8"), "usd")),
            settled(47_880, Outcome::Finished)
        );
        assert_eq!(
            Settled::read(&body("refunded", json!(29), "usd")),
            settled(2_900, Outcome::Refunded)
        );
        for status in [
            "waiting",
            "confirming",
            "confirmed",
            "partially_paid",
            "expired",
        ] {
            assert_eq!(
                Settled::read(&body(status, json!(29), "usd")),
                None,
                "{status}"
            );
        }
        assert_eq!(Settled::read(&body("finished", json!(29), "eur")), None);
    }
}
