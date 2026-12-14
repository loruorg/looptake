//! The OAuth flow for the hosted MCP endpoint against a real Postgres, under the application role.
//!
//! Skipped unless `LOOPTAKE_TEST_DATABASE_URL` names a database the test may own. It migrates,
//! creates a login role in `looptake_app`, and drives the real router over `PgStore`, so the
//! unscoped client tables, the tenant policies on grants, codes and tokens, and the `security
//! definer` lookups are the real ones.

// A module, so the helpers may `expect` as test code does.
#[cfg(test)]
mod flow {
    use std::sync::Arc;

    use axum::Router;
    use axum::body::Body;
    use axum::http::Request;
    use http_body_util::BodyExt as _;
    use looptake_api::state::{AppState, Settings};
    use looptake_api::store::{IdentityStore as _, PgStore};
    use looptake_core::{Clock as _, FixedClock, SeededEntropy, TeamId, UserId, WorkspaceId};
    use looptake_db::{Db, PoolConfig};
    use serde_json::{Value, json};
    use tower::ServiceExt as _;

    const ENV_URL: &str = "LOOPTAKE_TEST_DATABASE_URL";
    const APP_ROLE: &str = "looptake_oauth_test_app";
    const APP_PASSWORD: &str = "oauth-test-app";
    const ORIGIN: &str = "https://looptake.test";
    const REDIRECT: &str = "https://client.example/callback";
    /// RFC 7636 appendix B.
    const VERIFIER: &str = "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk";
    const CHALLENGE: &str = "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM";

    fn app_url(owner: &str) -> String {
        let (_, rest) = owner.split_once("://").unwrap_or(("postgres", owner));
        let host = rest.split_once('@').map_or(rest, |(_, host)| host);
        format!("postgres://{APP_ROLE}:{APP_PASSWORD}@{host}")
    }

    struct Reply {
        status: u16,
        location: Option<String>,
        body: Value,
    }

    async fn send(app: &Router, request: Request<Body>) -> Reply {
        let response = app
            .clone()
            .oneshot(request)
            .await
            .expect("the router answers");
        let status = response.status().as_u16();
        let location = response
            .headers()
            .get("location")
            .and_then(|value| value.to_str().ok())
            .map(str::to_owned);
        let bytes = response
            .into_body()
            .collect()
            .await
            .expect("a body")
            .to_bytes();
        Reply {
            status,
            location,
            body: serde_json::from_slice(&bytes).unwrap_or(Value::Null),
        }
    }

    fn form(pairs: &[(&str, &str)]) -> String {
        url::form_urlencoded::Serializer::new(String::new())
            .extend_pairs(pairs)
            .finish()
    }

    fn param(url: &str, name: &str) -> Option<String> {
        url::Url::parse(url)
            .ok()?
            .query_pairs()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value.into_owned())
    }

    struct World {
        app: Router,
        cookie: String,
    }

    impl World {
        async fn token(&self, pairs: &[(&str, &str)]) -> Reply {
            send(
                &self.app,
                Request::post("/oauth/token")
                    .header("content-type", "application/x-www-form-urlencoded")
                    .body(Body::from(form(pairs)))
                    .expect("request"),
            )
            .await
        }

        async fn mcp(&self, bearer: &str, method: &str, params: Value) -> Reply {
            send(
                &self.app,
                Request::post("/mcp")
                    .header("authorization", format!("Bearer {bearer}"))
                    .header("content-type", "application/json")
                    .body(Body::from(
                        json!({ "jsonrpc": "2.0", "id": 1, "method": method, "params": params })
                            .to_string(),
                    ))
                    .expect("request"),
            )
            .await
        }

        async fn session(&self, method: &str, path: &str, body: Option<Value>) -> Reply {
            let builder = Request::builder()
                .method(method)
                .uri(path)
                .header("cookie", &self.cookie)
                .header("origin", ORIGIN)
                .header("content-type", "application/json");
            send(
                &self.app,
                builder
                    .body(body.map_or_else(Body::empty, |value| Body::from(value.to_string())))
                    .expect("request"),
            )
            .await
        }

        /// Register a public client, authorize, approve: the client id, the code and its tokens.
        async fn connect(&self) -> (String, String, Value) {
            let registered = send(
                &self.app,
                Request::post("/oauth/register")
                    .header("content-type", "application/json")
                    .body(Body::from(
                        json!({
                            "client_name": "Postgres Agent",
                            "redirect_uris": [REDIRECT],
                            "token_endpoint_auth_method": "none",
                        })
                        .to_string(),
                    ))
                    .expect("request"),
            )
            .await;
            assert_eq!(registered.status, 201, "{}", registered.body);
            let client_id = registered.body["client_id"]
                .as_str()
                .expect("client_id")
                .to_owned();

            let query = form(&[
                ("response_type", "code"),
                ("client_id", &client_id),
                ("redirect_uri", REDIRECT),
                ("state", "pg"),
                ("code_challenge", CHALLENGE),
                ("code_challenge_method", "S256"),
                ("scope", "read create"),
                ("resource", &format!("{ORIGIN}/mcp")),
            ]);
            let authorized = send(
                &self.app,
                Request::get(format!("/oauth/authorize?{query}"))
                    .header("cookie", &self.cookie)
                    .body(Body::empty())
                    .expect("request"),
            )
            .await;
            let consent = authorized.location.expect("a redirect to consent");
            let request = param(&consent, "request").expect("a request id");

            let shown = self
                .session(
                    "GET",
                    &format!("/api/session/oauth/requests/{request}"),
                    None,
                )
                .await;
            assert_eq!(shown.status, 200, "{}", shown.body);
            assert_eq!(shown.body["data"]["client"]["name"], "Postgres Agent");

            let decided = self
                .session(
                    "POST",
                    "/api/session/oauth/decision",
                    Some(json!({ "request": request, "approve": true })),
                )
                .await;
            assert_eq!(decided.status, 200, "{}", decided.body);
            let redirect = decided.body["data"]["redirectTo"]
                .as_str()
                .expect("redirectTo")
                .to_owned();
            let code = param(&redirect, "code").expect("code");
            assert_eq!(param(&redirect, "state").as_deref(), Some("pg"));

            let issued = self
                .token(&[
                    ("grant_type", "authorization_code"),
                    ("code", &code),
                    ("redirect_uri", REDIRECT),
                    ("client_id", &client_id),
                    ("code_verifier", VERIFIER),
                ])
                .await;
            assert_eq!(issued.status, 200, "{}", issued.body);
            (client_id, code, issued.body)
        }
    }

    fn text(value: &Value, name: &str) -> String {
        value[name].as_str().expect(name).to_owned()
    }

    #[tokio::test]
    async fn the_oauth_flow_runs_under_row_level_security() {
        let Ok(owner_url) = std::env::var(ENV_URL) else {
            eprintln!("{ENV_URL} is not set; skipping");
            return;
        };
        let owner = Db::connect_unchecked(&PoolConfig::new(&owner_url))
            .await
            .expect("owner connects");
        owner.migrate().await.expect("migrations apply");
        sqlx::query(sqlx::AssertSqlSafe(format!(
            "do $$ begin
            if not exists (select 1 from pg_roles where rolname = '{APP_ROLE}') then
                create role {APP_ROLE} login password '{APP_PASSWORD}' in role looptake_app;
            end if;
         end $$"
        )))
        .execute(owner.pool())
        .await
        .expect("app role");
        let db = Db::connect(&PoolConfig::new(app_url(&owner_url)))
            .await
            .expect("the app role connects");
        let clock = Arc::new(FixedClock::new(
            chrono::DateTime::parse_from_rfc3339("2026-10-29T09:00:00Z")
                .expect("instant")
                .with_timezone(&chrono::Utc),
        ));
        let entropy = Arc::new(SeededEntropy::for_tests(
            u64::try_from(uuid::Uuid::new_v4().as_u128() >> 64).unwrap_or(11),
        ));
        let store = Arc::new(PgStore::new(db, clock.clone() as _));
        let app_key = vec![7_u8; looptake_api::config::APP_KEY_BYTES];
        let state = AppState {
            store: store.clone() as _,
            clock: clock.clone() as _,
            entropy: entropy.clone() as _,
            sealer: looptake_api::crypto::Sealer::new(&app_key),
            connector: Arc::new(looptake_api::testing::vicevox_connector(
                looptake_api::testing::UNREACHABLE_VICEVOX,
                &app_key,
                clock.clone() as _,
                entropy.clone() as _,
            )),
            vicevox: Arc::new(
                looptake_providers::ViceVox::at(
                    looptake_api::testing::UNREACHABLE_VICEVOX,
                    clock.clone() as _,
                )
                .expect("a ViceVox client"),
            ),
            suggester: Arc::new(looptake_api::ports::FakeSuggester::default()),
            chat: Arc::new(looptake_providers::FakeChatProvider::new()),
            router: Arc::new(looptake_providers::Router::new(Arc::new(
                looptake_providers::gateway::FakeFactory::new(),
            ))),
            extractor: Arc::new(looptake_api::ports::FakeAudioExtractor::default()),
            storage: Arc::new(looptake_storage::MemoryStore::new(clock.clone() as _)),
            limiter: Arc::new(looptake_api::ratelimit::Limiter::new(clock.clone() as _)),
            client_metadata: Arc::new(looptake_api::oauth::FakeClientMetadata::default()),
            pages: Arc::new(looptake_api::pages::FakePages::default()),
            config: Arc::new(Settings {
                public_url: ORIGIN.to_owned(),
                api_base: format!("{ORIGIN}/api/v1"),
                cookie_domain: None,
                secure_cookies: true,
                allowed_origins: vec![ORIGIN.to_owned()],
                admin_emails: Vec::new(),
                mail: true,
            }),
            billing: looptake_api::billing::Billing::Off,
        };
        let app = looptake_api::routes::router(state);

        // A person with a team and a signed-in session.
        let tag = looptake_core::uuid_v4(entropy.as_ref())
            .simple()
            .to_string()[..8]
            .to_owned();
        let user = UserId::generate(entropy.as_ref());
        let team = TeamId::generate(entropy.as_ref());
        store
            .create_tenant(looptake_api::store::NewTenant {
                user: looptake_db::users::NewUser {
                    id: user,
                    email: format!("oauth-{tag}@oauth.test"),
                    password_hash: "x".to_owned(),
                    display_name: None,
                },
                team_id: team,
                team_name: format!("OAuth {tag}"),
                team_slug: format!("oauth-{tag}"),
                membership_id: looptake_core::uuid_v4(entropy.as_ref()),
                workspace: Some(looptake_db::workspaces::NewWorkspace {
                    id: WorkspaceId::generate(entropy.as_ref()),
                    name: "OAuth".to_owned(),
                    slug: format!("oauth-{tag}"),
                    website_url: None,
                    timezone: "UTC".to_owned(),
                    is_default: true,
                }),
            })
            .await
            .expect("tenant");
        let session_token = format!("session-{tag}-{}", looptake_core::uuid_v4(entropy.as_ref()));
        store
            .create_session(looptake_db::sessions::NewSession {
                id: looptake_core::uuid_v4(entropy.as_ref()),
                user_id: user,
                token_hash: looptake_api::crypto::digest(&session_token),
                team_id: Some(team),
                user_agent: None,
                ip_address: None,
                expires_at: clock.now() + chrono::Duration::days(1),
            })
            .await
            .expect("session");
        let world = World {
            app,
            cookie: format!(
                "{}={session_token}",
                looptake_api::cookie::session_cookie_name(None, true)
            ),
        };

        // A connection, used through the hosted MCP endpoint.
        let (client_id, _, first) = world.connect().await;
        let me = world
            .mcp(
                &text(&first, "access_token"),
                "tools/call",
                json!({ "name": "looptake_get_me", "arguments": {} }),
            )
            .await;
        assert_eq!(me.status, 200, "{}", me.body);
        assert!(me.body["result"].get("isError").is_none(), "{}", me.body);
        assert_eq!(
            me.body["result"]["structuredContent"]["data"]["team"]["id"],
            team.to_string()
        );

        let apps = world.session("GET", "/api/session/oauth/apps", None).await;
        assert_eq!(apps.status, 200, "{}", apps.body);
        let listed = apps.body["data"]["apps"].as_array().expect("apps").clone();
        assert_eq!(listed.len(), 1);
        assert!(
            listed[0]["lastUsedAt"].is_string(),
            "the bearer check recorded the use"
        );

        // Rotation, then reuse of the old refresh token, which ends the family.
        let second = world
            .token(&[
                ("grant_type", "refresh_token"),
                ("refresh_token", &text(&first, "refresh_token")),
                ("client_id", &client_id),
            ])
            .await;
        assert_eq!(second.status, 200, "{}", second.body);
        let second = second.body;
        assert_eq!(
            world
                .mcp(&text(&second, "access_token"), "tools/list", json!({}))
                .await
                .status,
            200
        );
        let reused = world
            .token(&[
                ("grant_type", "refresh_token"),
                ("refresh_token", &text(&first, "refresh_token")),
                ("client_id", &client_id),
            ])
            .await;
        assert_eq!(reused.body["error"], "invalid_grant");
        assert_eq!(
            world
                .mcp(&text(&second, "access_token"), "tools/list", json!({}))
                .await
                .status,
            401
        );

        // A second connection, revoked from Settings.
        let (_, _, third) = world.connect().await;
        assert_eq!(
            world
                .mcp(&text(&third, "access_token"), "tools/list", json!({}))
                .await
                .status,
            200
        );
        let apps = world.session("GET", "/api/session/oauth/apps", None).await;
        let listed = apps.body["data"]["apps"].as_array().expect("apps").clone();
        assert_eq!(listed.len(), 1, "the first connection is gone: {listed:?}");
        let id = text(&listed[0], "id");
        let revoked = world
            .session("DELETE", &format!("/api/session/oauth/apps/{id}"), None)
            .await;
        assert_eq!(revoked.status, 200, "{}", revoked.body);
        assert_eq!(
            world
                .mcp(&text(&third, "access_token"), "tools/list", json!({}))
                .await
                .status,
            401
        );

        // RFC 7009 on a refresh token nobody holds any more: still 200.
        let revoke = send(
            &world.app,
            Request::post("/oauth/revoke")
                .header("content-type", "application/x-www-form-urlencoded")
                .body(Body::from(form(&[
                    ("token", &text(&third, "refresh_token")),
                    ("client_id", &client_id),
                ])))
                .expect("request"),
        )
        .await;
        assert_eq!(revoke.status, 200);

        // A code is single use, and a replay revokes what it bought.
        let (fourth_client, code, fourth) = world.connect().await;
        let replay = world
            .token(&[
                ("grant_type", "authorization_code"),
                ("code", &code),
                ("client_id", &fourth_client),
                ("code_verifier", VERIFIER),
            ])
            .await;
        assert_eq!(replay.body["error"], "invalid_grant");
        assert_eq!(
            world
                .mcp(&text(&fourth, "access_token"), "tools/list", json!({}))
                .await
                .status,
            401
        );
    }
}
