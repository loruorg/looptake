//! The OAuth flow end to end on the memory store: registration, authorization, consent, the token
//! endpoint, rotation, revocation, metadata documents and the hosted MCP endpoint.

use std::sync::Arc;

use base64::Engine as _;

use serde_json::{Value, json};

use crate::oauth::{FakeClientMetadata, HttpClientMetadata};
use crate::testing::{Harness, Reply};

/// RFC 7636 appendix B.
const VERIFIER: &str = "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk";
const CHALLENGE: &str = "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM";
const REDIRECT: &str = "https://client.example/callback";
const ORIGIN: &str = "https://looptake.test";
const RESOURCE: &str = "https://looptake.test/mcp";

fn encode(text: &str) -> String {
    percent_encoding::utf8_percent_encode(text, percent_encoding::NON_ALPHANUMERIC).to_string()
}

fn form(pairs: &[(&str, &str)]) -> String {
    pairs
        .iter()
        .map(|(name, value)| format!("{name}={}", encode(value)))
        .collect::<Vec<_>>()
        .join("&")
}

/// One query parameter of a URL.
fn param(url: &str, name: &str) -> Option<String> {
    url::Url::parse(url)
        .ok()?
        .query_pairs()
        .find(|(key, _)| key == name)
        .map(|(_, value)| value.into_owned())
}

fn location(reply: &Reply) -> String {
    reply.header("location").expect("a redirect")
}

async fn register(harness: &Harness, body: &Value) -> Reply {
    harness
        .request_raw(
            "POST",
            "/oauth/register",
            &body.to_string(),
            &[("content-type", "application/json".to_owned())],
        )
        .await
}

async fn public_client(harness: &Harness, scope_redirects: &[&str]) -> String {
    let reply = register(
        harness,
        &json!({
            "client_name": "Example Agent",
            "redirect_uris": scope_redirects,
            "token_endpoint_auth_method": "none",
        }),
    )
    .await;
    assert_eq!(reply.status, 201, "{}", reply.text());
    reply.body()["client_id"]
        .as_str()
        .expect("client_id")
        .to_owned()
}

fn authorize_path(client_id: &str, extra: &[(&str, &str)]) -> String {
    let mut pairs = vec![
        ("response_type", "code"),
        ("client_id", client_id),
        ("redirect_uri", REDIRECT),
        ("state", "xyz"),
        ("code_challenge", CHALLENGE),
        ("code_challenge_method", "S256"),
        ("resource", RESOURCE),
    ];
    for (name, value) in extra {
        pairs.retain(|(key, _)| key != name);
        if !value.is_empty() {
            pairs.push((name, value));
        }
    }
    format!("/oauth/authorize?{}", form(&pairs))
}

async fn get_signed_in(harness: &Harness, path: &str) -> Reply {
    harness.get_as_session(&harness.session, path).await
}

/// The pending request id an authorization redirect points at.
fn request_id(target: &str) -> String {
    let consent = if target.contains("/app/sign-in") {
        let next = param(target, "next").expect("next");
        format!("{ORIGIN}{next}")
    } else {
        target.to_owned()
    };
    param(&consent, "request").expect("a request id")
}

async fn decide(harness: &Harness, request: &str, approve: bool) -> Reply {
    let cookie = format!("{}={}", harness.session_cookie(), harness.session);
    harness
        .request_raw(
            "POST",
            "/api/session/oauth/decision",
            &json!({ "request": request, "approve": approve }).to_string(),
            &[
                ("cookie", cookie),
                ("origin", ORIGIN.to_owned()),
                ("content-type", "application/json".to_owned()),
            ],
        )
        .await
}

async fn token(harness: &Harness, pairs: &[(&str, &str)]) -> Reply {
    harness
        .request_raw(
            "POST",
            "/oauth/token",
            &form(pairs),
            &[(
                "content-type",
                "application/x-www-form-urlencoded".to_owned(),
            )],
        )
        .await
}

/// Authorize and approve; the code the client receives.
async fn code_for(harness: &Harness, client_id: &str, extra: &[(&str, &str)]) -> String {
    let reply = get_signed_in(harness, &authorize_path(client_id, extra)).await;
    assert_eq!(reply.status, 303, "{}", reply.text());
    let request = request_id(&location(&reply));
    let decided = decide(harness, &request, true).await;
    assert_eq!(decided.status, 200, "{}", decided.text());
    let redirect = decided.data()["redirectTo"]
        .as_str()
        .expect("redirectTo")
        .to_owned();
    assert_eq!(param(&redirect, "state").as_deref(), Some("xyz"));
    assert_eq!(param(&redirect, "iss").as_deref(), Some(ORIGIN));
    param(&redirect, "code").expect("a code")
}

/// A connected public client: its id and the first token response.
async fn connect(harness: &Harness, scope: &str) -> (String, Value) {
    let client_id = public_client(harness, &[REDIRECT]).await;
    let code = code_for(harness, &client_id, &[("scope", scope)]).await;
    let reply = token(
        harness,
        &[
            ("grant_type", "authorization_code"),
            ("code", &code),
            ("redirect_uri", REDIRECT),
            ("client_id", &client_id),
            ("code_verifier", VERIFIER),
            ("resource", RESOURCE),
        ],
    )
    .await;
    assert_eq!(reply.status, 200, "{}", reply.text());
    (client_id, reply.body())
}

fn access(tokens: &Value) -> String {
    tokens["access_token"].as_str().expect("access").to_owned()
}

fn refresh(tokens: &Value) -> String {
    tokens["refresh_token"]
        .as_str()
        .expect("refresh")
        .to_owned()
}

async fn mcp(harness: &Harness, bearer: &str, method: &str, params: &Value) -> Reply {
    harness
        .post_as(
            bearer,
            "/mcp",
            json!({ "jsonrpc": "2.0", "id": 1, "method": method, "params": params }),
        )
        .await
}

// ─────────────────────────────── discovery ───────────────────────────────

#[tokio::test]
async fn discovery_documents_name_the_resource_and_the_server() {
    let harness = Harness::new().await;
    for path in [
        "/.well-known/oauth-protected-resource",
        "/.well-known/oauth-protected-resource/mcp",
    ] {
        let reply = harness.request_raw("GET", path, "", &[]).await;
        assert_eq!(reply.status, 200, "{path}");
        let body = reply.body();
        assert_eq!(body["resource"], RESOURCE);
        assert_eq!(body["authorization_servers"], json!([ORIGIN]));
        assert_eq!(
            body["scopes_supported"],
            json!(["read", "create", "publish"])
        );
        assert_eq!(body["bearer_methods_supported"], json!(["header"]));
        assert_eq!(body["resource_name"], "Looptake");
        assert!(body["resource_documentation"].is_string());
    }

    let server = harness
        .request_raw("GET", "/.well-known/oauth-authorization-server", "", &[])
        .await;
    let alias = harness
        .request_raw("GET", "/.well-known/openid-configuration", "", &[])
        .await;
    assert_eq!(server.status, 200);
    assert_eq!(server.body(), alias.body());
    let body = server.body();
    assert_eq!(body["issuer"], ORIGIN);
    assert_eq!(
        body["authorization_endpoint"],
        format!("{ORIGIN}/oauth/authorize")
    );
    assert_eq!(body["token_endpoint"], format!("{ORIGIN}/oauth/token"));
    assert_eq!(
        body["registration_endpoint"],
        format!("{ORIGIN}/oauth/register")
    );
    assert_eq!(
        body["revocation_endpoint"],
        format!("{ORIGIN}/oauth/revoke")
    );
    assert_eq!(body["response_types_supported"], json!(["code"]));
    assert_eq!(
        body["grant_types_supported"],
        json!(["authorization_code", "refresh_token"])
    );
    assert_eq!(body["code_challenge_methods_supported"], json!(["S256"]));
    assert_eq!(
        body["token_endpoint_auth_methods_supported"],
        json!(["none", "client_secret_post", "client_secret_basic"])
    );
    assert_eq!(body["client_id_metadata_document_supported"], true);

    // Any origin may read them, without credentials.
    let cors = harness
        .request_raw(
            "GET",
            "/.well-known/oauth-authorization-server",
            "",
            &[("origin", "https://elsewhere.example".to_owned())],
        )
        .await;
    assert_eq!(
        cors.header("access-control-allow-origin").as_deref(),
        Some("*")
    );
    assert!(cors.header("access-control-allow-credentials").is_none());
}

// ─────────────────────────────── registration ───────────────────────────────

#[tokio::test]
async fn registration_issues_a_secret_only_to_a_confidential_client() {
    let harness = Harness::new().await;
    let public = register(
        &harness,
        &json!({
            "client_name": "Native",
            "redirect_uris": ["http://127.0.0.1/callback", "cursor://anysphere.cursor-mcp/oauth/callback"],
            "token_endpoint_auth_method": "none",
            "software_id": "ignored",
        }),
    )
    .await;
    assert_eq!(public.status, 201, "{}", public.text());
    let body = public.body();
    assert!(
        body["client_id"]
            .as_str()
            .expect("id")
            .starts_with("lt_client_")
    );
    assert!(body.get("client_secret").is_none());
    assert_eq!(body["token_endpoint_auth_method"], "none");
    assert_eq!(public.header("cache-control").as_deref(), Some("no-store"));

    // RFC 7591's default method is `client_secret_basic`.
    let confidential = register(&harness, &json!({ "redirect_uris": [REDIRECT] })).await;
    assert_eq!(confidential.status, 201);
    let body = confidential.body();
    assert_eq!(body["token_endpoint_auth_method"], "client_secret_basic");
    assert!(
        body["client_secret"]
            .as_str()
            .expect("secret")
            .starts_with("lt_secret_")
    );
    assert_eq!(body["client_secret_expires_at"], 0);

    for (redirects, error) in [
        (json!([]), "invalid_redirect_uri"),
        (
            json!(["http://client.example/callback"]),
            "invalid_redirect_uri",
        ),
        (
            json!(["https://client.example/callback#x"]),
            "invalid_redirect_uri",
        ),
        (json!(["javascript:alert(1)"]), "invalid_redirect_uri"),
    ] {
        let refused = register(&harness, &json!({ "redirect_uris": redirects })).await;
        assert_eq!(refused.status, 400, "{redirects}");
        assert_eq!(refused.body()["error"], error, "{redirects}");
    }
    let bad_grant = register(
        &harness,
        &json!({ "redirect_uris": [REDIRECT], "grant_types": ["client_credentials"] }),
    )
    .await;
    assert_eq!(bad_grant.body()["error"], "invalid_client_metadata");
    let not_json = harness
        .request_raw("POST", "/oauth/register", "nope", &[])
        .await;
    assert_eq!(not_json.body()["error"], "invalid_client_metadata");
}

#[tokio::test]
async fn registration_is_limited_per_address() {
    let harness = Harness::new().await;
    let body =
        json!({ "redirect_uris": [REDIRECT], "token_endpoint_auth_method": "none" }).to_string();
    let from = |address: &str| {
        vec![
            ("content-type", "application/json".to_owned()),
            ("x-forwarded-for", address.to_owned()),
        ]
    };
    for _ in 0..crate::ratelimit::Group::Connect.limit() {
        let reply = harness
            .request_raw("POST", "/oauth/register", &body, &from("198.51.100.7"))
            .await;
        assert_eq!(reply.status, 201);
    }
    let refused = harness
        .request_raw("POST", "/oauth/register", &body, &from("198.51.100.7"))
        .await;
    assert_eq!(refused.status, 429);
    let elsewhere = harness
        .request_raw("POST", "/oauth/register", &body, &from("198.51.100.8"))
        .await;
    assert_eq!(elsewhere.status, 201);
}

// ─────────────────────────────── authorization ───────────────────────────────

#[tokio::test]
async fn an_untrusted_client_or_redirect_uri_gets_our_error_page_and_nothing_else() {
    let harness = Harness::new().await;
    let client_id = public_client(&harness, &[REDIRECT]).await;

    let unknown = get_signed_in(&harness, &authorize_path("lt_client_nope", &[])).await;
    assert_eq!(
        location(&unknown),
        format!("{ORIGIN}/app/authorize?error=unknown_client")
    );

    for redirect in [
        "https://evil.example/callback",
        "https://client.example/callback/",
        "https://client.example/callback?x=1",
    ] {
        let reply = get_signed_in(
            &harness,
            &authorize_path(&client_id, &[("redirect_uri", redirect)]),
        )
        .await;
        assert_eq!(
            location(&reply),
            format!("{ORIGIN}/app/authorize?error=invalid_redirect"),
            "{redirect}"
        );
    }
}

#[tokio::test]
async fn a_bad_request_is_answered_at_the_trusted_redirect_uri() {
    let harness = Harness::new().await;
    let client_id = public_client(&harness, &[REDIRECT]).await;
    for (extra, error) in [
        (vec![("code_challenge", "")], "invalid_request"),
        (vec![("code_challenge_method", "plain")], "invalid_request"),
        (vec![("code_challenge_method", "")], "invalid_request"),
        (
            vec![("response_type", "token")],
            "unsupported_response_type",
        ),
        (
            vec![("resource", "https://other.example/mcp")],
            "invalid_target",
        ),
    ] {
        let reply = get_signed_in(&harness, &authorize_path(&client_id, &extra)).await;
        let target = location(&reply);
        assert!(target.starts_with(REDIRECT), "{target}");
        assert_eq!(param(&target, "error").as_deref(), Some(error), "{extra:?}");
        assert_eq!(param(&target, "state").as_deref(), Some("xyz"));
        assert_eq!(param(&target, "iss").as_deref(), Some(ORIGIN));
    }
    let stateless = get_signed_in(&harness, &authorize_path(&client_id, &[("state", "")])).await;
    assert_eq!(
        param(&location(&stateless), "error").as_deref(),
        Some("invalid_request")
    );
}

#[tokio::test]
async fn a_signed_out_browser_signs_in_first_and_a_signed_in_one_goes_to_consent() {
    let harness = Harness::new().await;
    let client_id = public_client(&harness, &[REDIRECT]).await;

    let signed_out = harness
        .request_raw("GET", &authorize_path(&client_id, &[]), "", &[])
        .await;
    let target = location(&signed_out);
    assert!(
        target.starts_with(&format!("{ORIGIN}/app/sign-in?next=")),
        "{target}"
    );
    let next = param(&target, "next").expect("next");
    assert!(next.starts_with("/app/authorize?request="), "{next}");

    let signed_in = get_signed_in(&harness, &authorize_path(&client_id, &[])).await;
    let target = location(&signed_in);
    assert!(
        target.starts_with(&format!("{ORIGIN}/app/authorize?request=")),
        "{target}"
    );

    // Omitting `resource` means the MCP resource.
    let without = get_signed_in(&harness, &authorize_path(&client_id, &[("resource", "")])).await;
    assert!(location(&without).contains("/app/authorize?request="));
}

#[tokio::test]
async fn a_loopback_redirect_uri_matches_on_any_port() {
    let harness = Harness::new().await;
    let client_id = public_client(&harness, &["http://127.0.0.1/callback"]).await;
    let reply = get_signed_in(
        &harness,
        &authorize_path(
            &client_id,
            &[("redirect_uri", "http://127.0.0.1:53682/callback")],
        ),
    )
    .await;
    let request = request_id(&location(&reply));
    let decided = decide(&harness, &request, true).await;
    let redirect = decided.data()["redirectTo"]
        .as_str()
        .expect("redirect")
        .to_owned();
    assert!(
        redirect.starts_with("http://127.0.0.1:53682/callback?code="),
        "{redirect}"
    );
}

// ─────────────────────────────── consent ───────────────────────────────

#[tokio::test]
async fn the_consent_page_shows_who_asks_for_what_and_the_decision_is_single_use() {
    let harness = Harness::new().await;
    let client_id = public_client(&harness, &[REDIRECT]).await;
    let reply = get_signed_in(
        &harness,
        &authorize_path(&client_id, &[("scope", "read publish")]),
    )
    .await;
    let request = request_id(&location(&reply));

    let shown = harness
        .get_as_session(
            &harness.session,
            &format!("/api/session/oauth/requests/{request}"),
        )
        .await;
    assert_eq!(shown.status, 200, "{}", shown.text());
    let data = shown.data();
    assert_eq!(data["client"]["name"], "Example Agent");
    assert_eq!(data["redirectHost"], "client.example");
    assert_eq!(
        data["scopes"]
            .as_array()
            .expect("scopes")
            .iter()
            .map(|scope| scope["name"].as_str().expect("name"))
            .collect::<Vec<_>>(),
        vec!["read", "publish"]
    );
    assert!(
        data["scopes"][0]["label"]
            .as_str()
            .expect("label")
            .starts_with("Read")
    );
    assert_eq!(data["team"]["id"], harness.team.to_string());

    // Signed out, the page learns nothing.
    let anonymous = harness
        .request_raw(
            "GET",
            &format!("/api/session/oauth/requests/{request}"),
            "",
            &[],
        )
        .await;
    assert_eq!(anonymous.status, 401);

    // A decision from another site is refused, and leaves the request in place.
    let cookie = format!("{}={}", harness.session_cookie(), harness.session);
    let forged = harness
        .request_raw(
            "POST",
            "/api/session/oauth/decision",
            &json!({ "request": request, "approve": true }).to_string(),
            &[
                ("cookie", cookie.clone()),
                ("origin", "https://evil.example".to_owned()),
                ("content-type", "application/json".to_owned()),
            ],
        )
        .await;
    assert_eq!(forged.status, 403, "{}", forged.text());
    let no_origin = harness
        .request_raw(
            "POST",
            "/api/session/oauth/decision",
            &json!({ "request": request, "approve": true }).to_string(),
            &[
                ("cookie", cookie),
                ("content-type", "application/json".to_owned()),
            ],
        )
        .await;
    assert_eq!(no_origin.status, 403);

    let denied = decide(&harness, &request, false).await;
    assert_eq!(denied.status, 200, "{}", denied.text());
    let redirect = denied.data()["redirectTo"]
        .as_str()
        .expect("redirect")
        .to_owned();
    assert!(redirect.starts_with(REDIRECT));
    assert_eq!(param(&redirect, "error").as_deref(), Some("access_denied"));
    assert_eq!(param(&redirect, "state").as_deref(), Some("xyz"));
    assert_eq!(param(&redirect, "iss").as_deref(), Some(ORIGIN));
    assert_eq!(param(&redirect, "code"), None);

    let again = decide(&harness, &request, true).await;
    assert_eq!(again.status, 404);
}

#[tokio::test]
async fn a_pending_request_expires() {
    let harness = Harness::new().await;
    let client_id = public_client(&harness, &[REDIRECT]).await;
    let reply = get_signed_in(&harness, &authorize_path(&client_id, &[])).await;
    let request = request_id(&location(&reply));
    harness.clock.advance(chrono::Duration::minutes(
        crate::oauth::REQUEST_TTL_MINUTES + 1,
    ));
    assert_eq!(decide(&harness, &request, true).await.status, 404);
}

// ─────────────────────────────── token ───────────────────────────────

#[tokio::test]
async fn a_code_buys_tokens_once_with_the_right_verifier() {
    let harness = Harness::new().await;
    let client_id = public_client(&harness, &[REDIRECT]).await;
    let code = code_for(&harness, &client_id, &[("scope", "read create")]).await;
    assert!(code.starts_with("lt_code_"));
    let exchange = |verifier: &'static str, redirect: &'static str| {
        let code = code.clone();
        let client_id = client_id.clone();
        let harness = &harness;
        async move {
            token(
                harness,
                &[
                    ("grant_type", "authorization_code"),
                    ("code", &code),
                    ("redirect_uri", redirect),
                    ("client_id", &client_id),
                    ("code_verifier", verifier),
                ],
            )
            .await
        }
    };

    // A wrong verifier and a wrong redirect URI are refused, and spend nothing.
    let wrong = exchange("wrong-verifier-wrong-verifier-wrong-verifier-00", REDIRECT).await;
    assert_eq!(wrong.status, 400);
    assert_eq!(wrong.body()["error"], "invalid_grant");
    assert_eq!(wrong.header("cache-control").as_deref(), Some("no-store"));
    let elsewhere = exchange(VERIFIER, "https://client.example/other").await;
    assert_eq!(elsewhere.body()["error"], "invalid_grant");

    let issued = exchange(VERIFIER, REDIRECT).await;
    assert_eq!(issued.status, 200, "{}", issued.text());
    let tokens = issued.body();
    assert!(access(&tokens).starts_with("lt_oauth_"));
    assert!(refresh(&tokens).starts_with("lt_refresh_"));
    assert_eq!(tokens["token_type"], "Bearer");
    assert_eq!(tokens["expires_in"], 3_600);
    assert_eq!(tokens["scope"], "read create");
    assert_eq!(issued.header("cache-control").as_deref(), Some("no-store"));

    let me = mcp(
        &harness,
        &access(&tokens),
        "tools/call",
        &json!({ "name": "looptake_get_me" }),
    )
    .await;
    assert_eq!(me.status, 200);
    assert!(
        me.body()["result"].get("isError").is_none(),
        "{}",
        me.text()
    );

    // A second exchange is a replay: refused, and everything the code bought is revoked.
    let replay = exchange(VERIFIER, REDIRECT).await;
    assert_eq!(replay.body()["error"], "invalid_grant");
    let after = mcp(&harness, &access(&tokens), "tools/list", &json!({})).await;
    assert_eq!(after.status, 401);
    let refreshed = token(
        &harness,
        &[
            ("grant_type", "refresh_token"),
            ("refresh_token", &refresh(&tokens)),
            ("client_id", &client_id),
        ],
    )
    .await;
    assert_eq!(refreshed.body()["error"], "invalid_grant");
}

#[tokio::test]
async fn a_code_expires_after_ten_minutes_and_belongs_to_its_client() {
    let harness = Harness::new().await;
    let client_id = public_client(&harness, &[REDIRECT]).await;
    let other = public_client(&harness, &[REDIRECT]).await;
    let code = code_for(&harness, &client_id, &[]).await;

    let stolen = token(
        &harness,
        &[
            ("grant_type", "authorization_code"),
            ("code", &code),
            ("client_id", &other),
            ("code_verifier", VERIFIER),
        ],
    )
    .await;
    assert_eq!(stolen.body()["error"], "invalid_grant");

    harness.clock.advance(
        chrono::Duration::minutes(crate::oauth::CODE_TTL_MINUTES) + chrono::Duration::seconds(1),
    );
    let late = token(
        &harness,
        &[
            ("grant_type", "authorization_code"),
            ("code", &code),
            ("client_id", &client_id),
            ("code_verifier", VERIFIER),
        ],
    )
    .await;
    assert_eq!(late.status, 400);
    assert_eq!(late.body()["error"], "invalid_grant");

    let unknown_client = token(
        &harness,
        &[
            ("grant_type", "authorization_code"),
            ("code", &code),
            ("client_id", "lt_client_nope"),
            ("code_verifier", VERIFIER),
        ],
    )
    .await;
    assert_eq!(unknown_client.status, 401);
    assert_eq!(unknown_client.body()["error"], "invalid_client");
    let unsupported = token(
        &harness,
        &[("grant_type", "password"), ("client_id", &client_id)],
    )
    .await;
    assert_eq!(unsupported.body()["error"], "unsupported_grant_type");
}

#[tokio::test]
async fn refresh_tokens_rotate_and_a_reused_one_revokes_the_family() {
    let harness = Harness::new().await;
    let (client_id, first) = connect(&harness, "read").await;

    let rotate = |presented: String| {
        let client_id = client_id.clone();
        let harness = &harness;
        async move {
            token(
                harness,
                &[
                    ("grant_type", "refresh_token"),
                    ("refresh_token", &presented),
                    ("client_id", &client_id),
                ],
            )
            .await
        }
    };
    let second = rotate(refresh(&first)).await;
    assert_eq!(second.status, 200, "{}", second.text());
    let second = second.body();
    assert_ne!(refresh(&second), refresh(&first));
    assert_eq!(second["scope"], "read");
    let listed = mcp(&harness, &access(&second), "tools/list", &json!({})).await;
    assert_eq!(listed.status, 200);

    // Asking for more than the grant holds is refused.
    let wider = token(
        &harness,
        &[
            ("grant_type", "refresh_token"),
            ("refresh_token", &refresh(&second)),
            ("client_id", &client_id),
            ("scope", "read publish"),
        ],
    )
    .await;
    assert_eq!(wider.body()["error"], "invalid_scope");

    // The first refresh token again: somebody else has a copy. The whole family ends.
    let reused = rotate(refresh(&first)).await;
    assert_eq!(reused.body()["error"], "invalid_grant");
    assert_eq!(
        mcp(&harness, &access(&second), "tools/list", &json!({}))
            .await
            .status,
        401
    );
    assert_eq!(
        rotate(refresh(&second)).await.body()["error"],
        "invalid_grant"
    );
}

#[tokio::test]
async fn an_access_token_lasts_an_hour() {
    let harness = Harness::new().await;
    let (_, tokens) = connect(&harness, "read").await;
    harness
        .clock
        .advance(chrono::Duration::seconds(crate::oauth::ACCESS_TTL_SECONDS));
    let expired = mcp(&harness, &access(&tokens), "tools/list", &json!({})).await;
    assert_eq!(expired.status, 401);
    assert!(
        expired
            .header("www-authenticate")
            .expect("challenge")
            .contains("error=\"invalid_token\"")
    );
}

#[tokio::test]
async fn a_confidential_client_must_authenticate() {
    let harness = Harness::new().await;
    let registered = register(&harness, &json!({ "redirect_uris": [REDIRECT] })).await;
    let body = registered.body();
    let client_id = body["client_id"].as_str().expect("id").to_owned();
    let secret = body["client_secret"].as_str().expect("secret").to_owned();
    let code = code_for(&harness, &client_id, &[]).await;
    let pairs = |with: Option<&str>| {
        let mut pairs = vec![
            ("grant_type", "authorization_code".to_owned()),
            ("code", code.clone()),
            ("code_verifier", VERIFIER.to_owned()),
            ("client_id", client_id.clone()),
        ];
        if let Some(secret) = with {
            pairs.push(("client_secret", secret.to_owned()));
        }
        pairs
    };
    let send = |pairs: Vec<(&'static str, String)>, basic: Option<String>| {
        let harness = &harness;
        async move {
            let borrowed: Vec<(&str, &str)> = pairs
                .iter()
                .map(|(name, value)| (*name, value.as_str()))
                .collect();
            let mut headers = vec![(
                "content-type",
                "application/x-www-form-urlencoded".to_owned(),
            )];
            if let Some(basic) = basic {
                headers.push(("authorization", format!("Basic {basic}")));
            }
            harness
                .request_raw("POST", "/oauth/token", &form(&borrowed), &headers)
                .await
        }
    };
    let missing = send(pairs(None), None).await;
    assert_eq!(missing.status, 401);
    assert_eq!(missing.body()["error"], "invalid_client");
    let wrong = send(pairs(Some("lt_secret_wrong")), None).await;
    assert_eq!(wrong.status, 401);

    let basic = base64::engine::general_purpose::STANDARD.encode(format!("{client_id}:{secret}"));
    let ok = send(
        pairs(None)
            .into_iter()
            .filter(|(name, _)| *name != "client_id")
            .collect(),
        Some(basic),
    )
    .await;
    assert_eq!(ok.status, 200, "{}", ok.text());
}

// ─────────────────────────────── revocation ───────────────────────────────

#[tokio::test]
async fn revoking_a_refresh_token_ends_the_grant() {
    let harness = Harness::new().await;
    let (client_id, tokens) = connect(&harness, "read").await;
    let revoke = |token: String| {
        let client_id = client_id.clone();
        let harness = &harness;
        async move {
            harness
                .request_raw(
                    "POST",
                    "/oauth/revoke",
                    &form(&[("token", &token), ("client_id", &client_id)]),
                    &[(
                        "content-type",
                        "application/x-www-form-urlencoded".to_owned(),
                    )],
                )
                .await
        }
    };
    assert_eq!(revoke("lt_oauth_unknown".to_owned()).await.status, 200);
    assert_eq!(revoke(refresh(&tokens)).await.status, 200);
    assert_eq!(
        mcp(&harness, &access(&tokens), "tools/list", &json!({}))
            .await
            .status,
        401
    );

    // An access token alone can be revoked too.
    let (client_id, tokens) = connect(&harness, "read").await;
    let reply = harness
        .request_raw(
            "POST",
            "/oauth/revoke",
            &form(&[("token", &access(&tokens)), ("client_id", &client_id)]),
            &[(
                "content-type",
                "application/x-www-form-urlencoded".to_owned(),
            )],
        )
        .await;
    assert_eq!(reply.status, 200);
    assert_eq!(
        mcp(&harness, &access(&tokens), "tools/list", &json!({}))
            .await
            .status,
        401
    );
    let refreshed = token(
        &harness,
        &[
            ("grant_type", "refresh_token"),
            ("refresh_token", &refresh(&tokens)),
            ("client_id", &client_id),
        ],
    )
    .await;
    assert_eq!(
        refreshed.status, 200,
        "the refresh token survives its access token"
    );
}

#[tokio::test]
async fn connected_apps_are_listed_and_revoked_from_settings() {
    let harness = Harness::new().await;
    let (_, tokens) = connect(&harness, "read create").await;
    let listed = harness
        .get_as_session(&harness.session, "/api/session/oauth/apps")
        .await;
    assert_eq!(listed.status, 200, "{}", listed.text());
    let apps = listed.data()["apps"].as_array().expect("apps").clone();
    assert_eq!(apps.len(), 1);
    assert_eq!(apps[0]["name"], "Example Agent");
    assert_eq!(apps[0]["scopes"][1]["name"], "create");
    assert!(apps[0]["lastUsedAt"].is_null());

    assert_eq!(
        mcp(&harness, &access(&tokens), "tools/list", &json!({}))
            .await
            .status,
        200
    );
    let used = harness
        .get_as_session(&harness.session, "/api/session/oauth/apps")
        .await;
    assert!(used.data()["apps"][0]["lastUsedAt"].is_string());

    // Another member sees none of it.
    let member = harness
        .get_as_session(&harness.member_session(), "/api/session/oauth/apps")
        .await;
    assert_eq!(member.data()["apps"], json!([]));

    let id = apps[0]["id"].as_str().expect("id").to_owned();
    let revoked = harness
        .delete_as_session(&harness.session, &format!("/api/session/oauth/apps/{id}"))
        .await;
    assert_eq!(revoked.status, 200, "{}", revoked.text());
    assert_eq!(revoked.data()["revoked"], 1);
    assert_eq!(
        mcp(&harness, &access(&tokens), "tools/list", &json!({}))
            .await
            .status,
        401
    );
    let after = harness
        .get_as_session(&harness.session, "/api/session/oauth/apps")
        .await;
    assert_eq!(after.data()["apps"], json!([]));
    let twice = harness
        .delete_as_session(&harness.session, &format!("/api/session/oauth/apps/{id}"))
        .await;
    assert_eq!(twice.status, 404);
}

// ─────────────────────────────── metadata documents ───────────────────────────────

#[tokio::test]
async fn a_metadata_document_client_is_read_once_and_cached() {
    let mut harness = Harness::new().await;
    let url = "https://agent.example/oauth/client.json";
    let documents = Arc::new(FakeClientMetadata::default());
    documents.insert(
        url,
        json!({
            "client_id": url,
            "client_name": "Agent",
            "redirect_uris": [REDIRECT],
            "token_endpoint_auth_method": "none",
        })
        .to_string(),
    );
    harness.state.client_metadata = documents.clone();
    harness.rebuild();

    let code = code_for(&harness, url, &[]).await;
    let issued = token(
        &harness,
        &[
            ("grant_type", "authorization_code"),
            ("code", &code),
            ("client_id", url),
            ("code_verifier", VERIFIER),
            ("redirect_uri", REDIRECT),
        ],
    )
    .await;
    assert_eq!(issued.status, 200, "{}", issued.text());
    let _ = get_signed_in(&harness, &authorize_path(url, &[])).await;
    assert_eq!(
        documents.fetched(),
        vec![url.to_owned()],
        "read once within the hour"
    );

    harness.clock.advance(chrono::Duration::minutes(
        crate::oauth::METADATA_TTL_MINUTES + 1,
    ));
    let _ = get_signed_in(&harness, &authorize_path(url, &[])).await;
    assert_eq!(documents.fetched().len(), 2, "read again after the hour");

    // A document that names another client is refused.
    let liar = "https://agent.example/oauth/liar.json";
    documents.insert(
        liar,
        json!({ "client_id": url, "redirect_uris": [REDIRECT] }).to_string(),
    );
    let refused = get_signed_in(&harness, &authorize_path(liar, &[])).await;
    assert_eq!(
        location(&refused),
        format!("{ORIGIN}/app/authorize?error=client_metadata")
    );
}

#[tokio::test]
async fn a_metadata_url_that_points_inside_is_never_fetched() {
    let mut harness = Harness::new().await;
    // The real fetcher, with a resolver that says where the hosts point. No packet leaves.
    let resolver = looptake_providers::FakeResolver::new()
        .with_host("internal.example", ["10.0.0.5".parse().expect("address")])
        .with_host(
            "metadata.example",
            ["169.254.169.254".parse().expect("address")],
        );
    harness.state.client_metadata = Arc::new(
        HttpClientMetadata::new(harness.state.entropy.clone()).with_resolver(Arc::new(resolver)),
    );
    harness.rebuild();
    for url in [
        "https://internal.example/client.json",
        "https://metadata.example/latest/meta-data",
        "https://127.0.0.1/client.json",
        "https://[::1]/client.json",
        "http://agent.example/client.json",
    ] {
        let reply = get_signed_in(&harness, &authorize_path(url, &[])).await;
        let target = location(&reply);
        assert!(
            target == format!("{ORIGIN}/app/authorize?error=client_metadata")
                || target == format!("{ORIGIN}/app/authorize?error=unknown_client"),
            "{url}: {target}"
        );
    }
    assert_eq!(harness.store.oauth_client_count(), 0);
}

// ─────────────────────────────── the MCP endpoint ───────────────────────────────

#[tokio::test]
async fn mcp_without_a_token_points_at_the_resource_metadata() {
    let harness = Harness::new().await;
    let reply = harness
        .post_anonymous(
            "/mcp",
            json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": { "name": "looptake_get_me" } }),
        )
        .await;
    assert_eq!(reply.status, 401);
    assert_eq!(
        reply.header("www-authenticate").as_deref(),
        Some(
            "Bearer resource_metadata=\"https://looptake.test/.well-known/oauth-protected-resource/mcp\", \
             scope=\"read create publish\""
        )
    );
    let wrong = mcp(&harness, "lt_oauth_forged", "tools/list", &json!({})).await;
    assert_eq!(wrong.status, 401);
    assert!(
        wrong
            .header("www-authenticate")
            .expect("challenge")
            .starts_with("Bearer error=\"invalid_token\"")
    );

    // A key still works, and the challenge lists only for /mcp.
    assert_eq!(
        mcp(&harness, &harness.key, "tools/list", &json!({}))
            .await
            .status,
        200
    );
}

#[tokio::test]
async fn an_oauth_token_lists_and_calls_tools_within_its_words() {
    let harness = Harness::new().await;
    let (_, tokens) = connect(&harness, "read").await;
    let bearer = access(&tokens);

    let listed = mcp(&harness, &bearer, "tools/list", &json!({})).await;
    assert_eq!(listed.status, 200, "{}", listed.text());
    let names: Vec<String> = listed.body()["result"]["tools"]
        .as_array()
        .expect("tools")
        .iter()
        .map(|tool| tool["name"].as_str().expect("name").to_owned())
        .collect();
    assert!(names.contains(&"looptake_get_post".to_owned()));
    assert!(!names.contains(&"looptake_create_post".to_owned()));
    assert!(!names.contains(&"looptake_create_webhook".to_owned()));

    let called = mcp(
        &harness,
        &bearer,
        "tools/call",
        &json!({ "name": "looptake_get_post", "arguments": { "id": harness.post.to_string() } }),
    )
    .await;
    assert_eq!(called.status, 200);
    let result = &called.body()["result"];
    assert!(result.get("isError").is_none(), "{result}");
    assert_eq!(
        result["structuredContent"]["data"]["id"],
        harness.post.to_string()
    );

    // A tool outside the grant: a step-up challenge naming the word to ask for.
    let refused = mcp(
        &harness,
        &bearer,
        "tools/call",
        &json!({ "name": "looptake_cancel_post", "arguments": { "id": harness.post.to_string(), "confirm": true } }),
    )
    .await;
    assert_eq!(refused.status, 403, "{}", refused.text());
    let challenge = refused.header("www-authenticate").expect("challenge");
    assert!(
        challenge.contains("error=\"insufficient_scope\""),
        "{challenge}"
    );
    assert!(challenge.contains("scope=\"read publish\""), "{challenge}");
    assert!(challenge.contains("resource_metadata="), "{challenge}");

    // Webhooks are in no word: an ordinary tool refusal, no step-up.
    let webhooks = mcp(
        &harness,
        &bearer,
        "tools/call",
        &json!({ "name": "looptake_list_webhooks" }),
    )
    .await;
    assert_eq!(webhooks.status, 200);
    assert_eq!(
        webhooks.body()["result"]["structuredContent"]["error"]["type"],
        "forbidden_scope"
    );

    // The audience is the MCP server: the REST API refuses the token directly.
    let direct = harness
        .get_as(&bearer, &format!("/api/v1/posts/{}", harness.post))
        .await;
    assert_eq!(direct.status, 401);
}

#[tokio::test]
async fn a_token_does_no_more_than_the_member_role_allows() {
    let harness = Harness::new().await;
    let client_id = public_client(&harness, &[REDIRECT]).await;
    // The reviewer approves the connection with every word.
    let reviewer = harness.reviewer_session();
    let reply = harness
        .get_as_session(&reviewer, &authorize_path(&client_id, &[]))
        .await;
    let request = request_id(&location(&reply));
    let cookie = format!("{}={reviewer}", harness.session_cookie());
    let decided = harness
        .request_raw(
            "POST",
            "/api/session/oauth/decision",
            &json!({ "request": request, "approve": true }).to_string(),
            &[
                ("cookie", cookie),
                ("origin", ORIGIN.to_owned()),
                ("content-type", "application/json".to_owned()),
            ],
        )
        .await;
    let redirect = decided.data()["redirectTo"]
        .as_str()
        .expect("redirect")
        .to_owned();
    let code = param(&redirect, "code").expect("code");
    let tokens = token(
        &harness,
        &[
            ("grant_type", "authorization_code"),
            ("code", &code),
            ("client_id", &client_id),
            ("code_verifier", VERIFIER),
        ],
    )
    .await
    .body();
    let listed = mcp(&harness, &access(&tokens), "tools/list", &json!({})).await;
    let names = listed.text();
    assert!(names.contains("looptake_list_posts"));
    assert!(
        !names.contains("looptake_create_post"),
        "a reviewer cannot publish"
    );
}
