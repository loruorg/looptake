use super::*;
use looptake_core::SeededEntropy;
use serde_json::json;
use wiremock::matchers::{body_json, body_string_contains, header, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

const REDIRECT: &str = "https://looptake.example/api/session/vicevox/oauth/callback";

pub(crate) fn metadata(issuer: &str) -> serde_json::Value {
    json!({
        "issuer": issuer,
        "authorization_endpoint": "https://vicevox.example/oauth/authorize",
        "token_endpoint": format!("{issuer}/oauth/token"),
        "registration_endpoint": format!("{issuer}/oauth/register"),
        "revocation_endpoint": format!("{issuer}/oauth/revoke"),
        "code_challenge_methods_supported": ["S256"],
        "authorization_response_iss_parameter_supported": true,
    })
}

pub(crate) async fn server() -> MockServer {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/.well-known/oauth-authorization-server"))
        .respond_with(ResponseTemplate::new(200).set_body_json(metadata(&server.uri())))
        .mount(&server)
        .await;
    server
}

pub(crate) fn token_answer(access: &str, refresh: &str) -> serde_json::Value {
    json!({
        "access_token": access, "token_type": "Bearer", "expires_in": 3600,
        "refresh_token": refresh,
        "scope": "content_read content_write content_publish",
    })
}

fn secret() -> ApiKey {
    ApiKey::new("btcs1_secret").expect("secret")
}

fn auth(secret: &ApiKey) -> ClientAuth<'_> {
    ClientAuth {
        client_id: "btc1_client",
        secret: Some(secret),
    }
}

#[tokio::test]
async fn registers_one_confidential_client_with_one_redirect_uri() {
    let server = server().await;
    Mock::given(method("POST"))
        .and(path("/oauth/register"))
        .and(body_json(json!({
            "client_name": "Looptake",
            "redirect_uris": [REDIRECT],
            "grant_types": ["authorization_code", "refresh_token"],
            "response_types": ["code"],
            "token_endpoint_auth_method": "client_secret_basic",
            "client_uri": "https://looptake.example",
        })))
        .respond_with(ResponseTemplate::new(201).set_body_json(json!({
            "client_id": "btc1_client", "client_secret": "btcs1_secret",
            "client_secret_expires_at": 0, "redirect_uris": [REDIRECT],
        })))
        .expect(1)
        .mount(&server)
        .await;
    let oauth = OAuth::at(&server.uri()).expect("client");
    let registration = oauth
        .register(REDIRECT, Some("https://looptake.example"))
        .await
        .expect("registers");
    assert_eq!(registration.client_id, "btc1_client");
    assert_eq!(
        registration.client_secret.as_ref().map(ApiKey::expose),
        Some("btcs1_secret")
    );
    assert!(!format!("{registration:?}").contains("btcs1_secret"));
}

#[tokio::test]
async fn a_refused_redirect_uri_says_why() {
    let server = server().await;
    Mock::given(method("POST"))
        .and(path("/oauth/register"))
        .respond_with(ResponseTemplate::new(400).set_body_json(json!({
            "error": "invalid_redirect_uri",
            "error_description": "A redirect URI must use https.",
        })))
        .mount(&server)
        .await;
    let error = OAuth::at(&server.uri())
        .expect("client")
        .register("http://192.168.1.4/cb", None)
        .await
        .expect_err("refused");
    assert!(
        matches!(
            &error,
            ProviderError::Rejected { status: 400, code: Some(code), message, .. }
                if code == "invalid_redirect_uri" && message.contains("https")
        ),
        "{error:?}"
    );
}

#[tokio::test]
async fn the_consent_address_carries_state_scopes_and_an_s256_challenge() {
    let server = server().await;
    let oauth = OAuth::at(&server.uri()).expect("client");
    let entropy = SeededEntropy::for_tests(7);
    let started = oauth
        .authorize(
            "btc1_client",
            REDIRECT,
            &looptake_core::VICEVOX_SCOPES,
            &entropy,
        )
        .await
        .expect("starts");
    let url = url::Url::parse(&started.url).expect("url");
    assert_eq!(url.host_str(), Some("vicevox.example"));
    let query: std::collections::HashMap<_, _> = url.query_pairs().into_owned().collect();
    assert_eq!(query["response_type"], "code");
    assert_eq!(query["client_id"], "btc1_client");
    assert_eq!(query["redirect_uri"], REDIRECT);
    assert_eq!(query["scope"], "content_read content_write content_publish");
    assert_eq!(query["state"], started.state);
    assert_eq!(query["code_challenge_method"], "S256");
    let challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(started.verifier.expose().as_bytes()));
    assert_eq!(query["code_challenge"], challenge);
    assert_eq!(started.state.len(), 43);
    assert_eq!(started.verifier.expose().len(), 43);
    assert!(!started.url.contains(started.verifier.expose()));
}

#[tokio::test]
async fn a_code_is_exchanged_with_the_verifier_and_basic_client_credentials() {
    let server = server().await;
    let basic = format!("Basic {}", STANDARD.encode("btc1_client:btcs1_secret"));
    Mock::given(method("POST"))
        .and(path("/oauth/token"))
        .and(header("authorization", basic.as_str()))
        .and(header("content-type", "application/x-www-form-urlencoded"))
        .and(body_string_contains("grant_type=authorization_code"))
        .and(body_string_contains("code=the-code"))
        .and(body_string_contains("code_verifier=the-verifier"))
        .and(body_string_contains(
            "redirect_uri=https%3A%2F%2Flooptake.example%2Fapi%2Fsession%2Fvicevox%2Foauth%2Fcallback",
        ))
        .respond_with(ResponseTemplate::new(200).set_body_json(token_answer("btk1_a", "btr1_a")))
        .expect(1)
        .mount(&server)
        .await;
    let secret = secret();
    let tokens = OAuth::at(&server.uri())
        .expect("client")
        .exchange(
            auth(&secret),
            "the-code",
            &ApiKey::new("the-verifier").expect("verifier"),
            REDIRECT,
        )
        .await
        .expect("exchanges");
    assert_eq!(tokens.access.expose(), "btk1_a");
    assert_eq!(tokens.refresh.expose(), "btr1_a");
    assert_eq!(tokens.expires_in, Duration::from_secs(3600));
    assert_eq!(tokens.scopes.len(), 3);
    assert!(!format!("{tokens:?}").contains("btk1_a"));
}

#[tokio::test]
async fn a_revoked_grant_is_unauthorized_and_a_server_error_is_retriable() {
    let server = server().await;
    Mock::given(method("POST"))
        .and(path("/oauth/token"))
        .and(body_string_contains("refresh_token=btr1_old"))
        .respond_with(ResponseTemplate::new(400).set_body_json(json!({
            "error": "invalid_grant", "error_description": "The grant is revoked.",
        })))
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/oauth/token"))
        .and(body_string_contains("refresh_token=btr1_busy"))
        .respond_with(ResponseTemplate::new(503))
        .mount(&server)
        .await;
    let oauth = OAuth::at(&server.uri()).expect("client");
    let secret = secret();
    let revoked = oauth
        .refresh(auth(&secret), &ApiKey::new("btr1_old").expect("token"))
        .await
        .expect_err("revoked");
    assert!(
        matches!(revoked, ProviderError::Unauthorized { .. }),
        "{revoked:?}"
    );
    let busy = oauth
        .refresh(auth(&secret), &ApiKey::new("btr1_busy").expect("token"))
        .await
        .expect_err("busy");
    assert!(busy.is_retriable(), "{busy:?}");
}

#[tokio::test]
async fn revoking_sends_the_token_and_the_client() {
    let server = server().await;
    Mock::given(method("POST"))
        .and(path("/oauth/revoke"))
        .and(header(
            "authorization",
            format!("Basic {}", STANDARD.encode("btc1_client:btcs1_secret")).as_str(),
        ))
        .and(body_string_contains("token=btr1_live"))
        .respond_with(ResponseTemplate::new(200))
        .expect(1)
        .mount(&server)
        .await;
    let secret = secret();
    OAuth::at(&server.uri())
        .expect("client")
        .revoke(auth(&secret), &ApiKey::new("btr1_live").expect("token"))
        .await
        .expect("revokes");
}

#[tokio::test]
async fn metadata_for_another_issuer_is_refused() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/.well-known/oauth-authorization-server"))
        .respond_with(ResponseTemplate::new(200).set_body_json(metadata("https://evil.example")))
        .mount(&server)
        .await;
    let error = OAuth::at(&server.uri())
        .expect("client")
        .register(REDIRECT, None)
        .await
        .expect_err("refused");
    assert!(
        matches!(error, ProviderError::Malformed { .. }),
        "{error:?}"
    );
}

#[tokio::test]
async fn a_public_client_sends_its_id_in_the_form() {
    let server = server().await;
    Mock::given(method("POST"))
        .and(path("/oauth/token"))
        .and(body_string_contains("client_id=btc1_public"))
        .respond_with(ResponseTemplate::new(200).set_body_json(token_answer("btk1_p", "btr1_p")))
        .expect(1)
        .mount(&server)
        .await;
    let tokens = OAuth::at(&server.uri())
        .expect("client")
        .refresh(
            ClientAuth {
                client_id: "btc1_public",
                secret: None,
            },
            &ApiKey::new("btr1_x").expect("token"),
        )
        .await
        .expect("refreshes");
    assert_eq!(tokens.access.expose(), "btk1_p");
}
