//! Stripe over form-encoded HTTP. No SDK.
//!
//! The account is shared with another product, so every object Looptake creates carries
//! `metadata[product]` = [`PRODUCT_TAG`], and every Looptake price a `looptake_*` lookup key. The
//! API opens Checkout and the Customer Portal and reads the webhook; a plan changes only through
//! the webhook.

use std::collections::VecDeque;
use std::sync::Mutex;

use serde_json::Value;

/// Stripe's REST base.
pub const STRIPE_API_BASE: &str = "https://api.stripe.com";

/// `metadata.product` on every checkout session and payment Looptake creates.
///
/// The webhook acts only on objects that carry it (or a `looptake_*` price lookup key), and
/// acknowledges the other product's objects untouched.
pub const PRODUCT_TAG: &str = "looptake";

/// A failed call to Stripe.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum StripeError {
    /// Stripe refused the card (`card_error`). `code` is the decline code when Stripe gives one,
    /// else the error code.
    #[error("stripe: the card was refused ({code})")]
    Card { code: String },
    /// Anything else: the network, a timeout, a 5xx, or a request Stripe refused. The message is
    /// Stripe's own, never a key.
    #[error("stripe: {0}")]
    Failed(String),
}

/// The HTTP side of Stripe, behind a trait so tests can answer for it.
#[async_trait::async_trait]
pub trait StripeApi: Send + Sync + std::fmt::Debug {
    /// `POST {path}` with a form body. With an idempotency key, a retry gets the first answer
    /// and charges nothing twice.
    async fn post(
        &self,
        path: &str,
        form: &[(String, String)],
        idempotency_key: Option<&str>,
    ) -> Result<Value, StripeError>;
    /// `GET {path}` with a query string.
    async fn get(&self, path: &str, query: &[(String, String)]) -> Result<Value, StripeError>;
}

/// The real client.
pub struct StripeHttp {
    client: reqwest::Client,
    secret_key: String,
    base: String,
}

impl std::fmt::Debug for StripeHttp {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("StripeHttp")
            .field("base", &self.base)
            .finish_non_exhaustive()
    }
}

impl StripeHttp {
    /// A client for the secret key.
    ///
    /// # Errors
    ///
    /// [`StripeError::Failed`] when the HTTP client cannot be built.
    pub fn new(secret_key: String) -> Result<Self, StripeError> {
        let client = reqwest::Client::builder()
            .timeout(std::time::Duration::from_secs(20))
            .build()
            .map_err(|error| StripeError::Failed(error.to_string()))?;
        Ok(Self {
            client,
            secret_key,
            base: STRIPE_API_BASE.to_owned(),
        })
    }

    async fn send(&self, request: reqwest::RequestBuilder) -> Result<Value, StripeError> {
        let response = request
            .bearer_auth(&self.secret_key)
            .send()
            .await
            .map_err(|error| StripeError::Failed(error.without_url().to_string()))?;
        let status = response.status();
        let body: Value = response
            .json()
            .await
            .map_err(|error| StripeError::Failed(error.without_url().to_string()))?;
        if status.is_success() {
            Ok(body)
        } else {
            Err(error_of(status.as_u16(), &body))
        }
    }
}

/// Stripe's error body as a [`StripeError`].
fn error_of(status: u16, body: &Value) -> StripeError {
    let error = &body["error"];
    if error["type"].as_str() == Some("card_error") {
        let code = [&error["decline_code"], &error["code"]]
            .into_iter()
            .find_map(Value::as_str)
            .unwrap_or("card_declined");
        return StripeError::Card {
            code: code.to_owned(),
        };
    }
    let message = error["message"].as_str().unwrap_or("request failed");
    StripeError::Failed(format!("{status}: {message}"))
}

#[async_trait::async_trait]
impl StripeApi for StripeHttp {
    async fn post(
        &self,
        path: &str,
        form: &[(String, String)],
        idempotency_key: Option<&str>,
    ) -> Result<Value, StripeError> {
        let body = url::form_urlencoded::Serializer::new(String::new())
            .extend_pairs(form)
            .finish();
        let mut request = self
            .client
            .post(format!("{}{path}", self.base))
            .header("content-type", "application/x-www-form-urlencoded")
            .body(body);
        if let Some(key) = idempotency_key {
            request = request.header("idempotency-key", key);
        }
        self.send(request).await
    }

    async fn get(&self, path: &str, query: &[(String, String)]) -> Result<Value, StripeError> {
        let query = url::form_urlencoded::Serializer::new(String::new())
            .extend_pairs(query)
            .finish();
        let request = self.client.get(format!("{}{path}?{query}", self.base));
        self.send(request).await
    }
}

/// One form field.
#[must_use]
pub fn pair(key: &str, value: &str) -> (String, String) {
    (key.to_owned(), value.to_owned())
}

/// One call [`FakeStripe`] received.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StripeCall {
    pub method: &'static str,
    pub path: String,
    pub params: Vec<(String, String)>,
    pub idempotency_key: Option<String>,
}

impl StripeCall {
    /// One parameter's value.
    #[must_use]
    pub fn param(&self, key: &str) -> Option<&str> {
        self.params
            .iter()
            .find(|(name, _)| name == key)
            .map(|(_, value)| value.as_str())
    }
}

/// A scriptable [`StripeApi`] for tests. Records every call; answers from the script first, by
/// path prefix, then with a plausible success.
#[derive(Debug, Default)]
pub struct FakeStripe {
    calls: Mutex<Vec<StripeCall>>,
    script: Mutex<VecDeque<(String, Result<Value, StripeError>)>>,
}

impl FakeStripe {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Answer the next call whose path starts with `prefix` with `answer`.
    pub fn answer(&self, prefix: &str, answer: Result<Value, StripeError>) {
        self.script
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .push_back((prefix.to_owned(), answer));
    }

    /// Every call, in order.
    #[must_use]
    pub fn calls(&self) -> Vec<StripeCall> {
        self.calls
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }

    fn reply(&self, call: StripeCall) -> Result<Value, StripeError> {
        let scripted = {
            let mut script = self
                .script
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            script
                .iter()
                .position(|(prefix, _)| call.path.starts_with(prefix.as_str()))
                .and_then(|at| script.remove(at))
                .map(|(_, answer)| answer)
        };
        let answer = scripted.unwrap_or_else(|| Ok(default_answer(&call)));
        self.calls
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .push(call);
        answer
    }
}

/// What the fake says when nothing is scripted: the prices a lookup asked for, or a session with
/// a URL.
fn default_answer(call: &StripeCall) -> Value {
    let data: Vec<Value> = call
        .params
        .iter()
        .filter(|(key, _)| key == "lookup_keys[]")
        .map(|(_, key)| serde_json::json!({ "id": format!("price_{key}"), "lookup_key": key }))
        .collect();
    serde_json::json!({
        "id": "cs_test",
        "url": format!("https://stripe.test{}", call.path),
        "data": data,
    })
}

#[async_trait::async_trait]
impl StripeApi for FakeStripe {
    async fn post(
        &self,
        path: &str,
        form: &[(String, String)],
        idempotency_key: Option<&str>,
    ) -> Result<Value, StripeError> {
        self.reply(StripeCall {
            method: "POST",
            path: path.to_owned(),
            params: form.to_vec(),
            idempotency_key: idempotency_key.map(str::to_owned),
        })
    }

    async fn get(&self, path: &str, query: &[(String, String)]) -> Result<Value, StripeError> {
        self.reply(StripeCall {
            method: "GET",
            path: path.to_owned(),
            params: query.to_vec(),
            idempotency_key: None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn the_fake_records_calls_and_answers_from_its_script_first() {
        let fake = FakeStripe::new();
        fake.answer(
            "/v1/subscriptions/",
            Ok(serde_json::json!({ "id": "sub_1" })),
        );
        let scripted = fake
            .get("/v1/subscriptions/sub_1", &[])
            .await
            .expect("scripted");
        assert_eq!(scripted["id"], "sub_1");
        let prices = fake
            .get(
                "/v1/prices",
                &[pair("lookup_keys[]", "looptake_plus_monthly")],
            )
            .await
            .expect("default");
        assert_eq!(prices["data"][0]["id"], "price_looptake_plus_monthly");
        assert_eq!(fake.calls().len(), 2);
        assert_eq!(
            fake.calls()[1].param("lookup_keys[]"),
            Some("looptake_plus_monthly")
        );
    }
}
