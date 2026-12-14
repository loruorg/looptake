//! A team's `ViceVox` connection against a real Postgres, under the application role: one refresh
//! per grant when many callers need a token at once (the row lock), a revoked grant that destroys
//! the secrets, a schema that refuses a half connection, tenancy, and one OAuth client per
//! instance address.
//!
//! Skipped unless `LOOPTAKE_TEST_DATABASE_URL` names a database the test may own.

use std::sync::Arc;

use looptake_api::store::{IdentityStore as _, PgStore, ViceVoxStore as _};
use looptake_core::{
    Clock as _, ConnectionState, Credential, FixedClock, OAuthClient, SeededEntropy, TeamId,
    UserId, WorkspaceId,
};
use looptake_db::vicevox::NewConnection;
use looptake_db::{Db, PoolConfig};
use looptake_providers::{ApiKey, ConnectionError, ConnectionStore as _, Connector};
use serde_json::json;
use uuid::Uuid;
use wiremock::matchers::{body_string_contains, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

const ENV_URL: &str = "LOOPTAKE_TEST_DATABASE_URL";
const APP_ROLE: &str = "looptake_vicevox_connection_test_app";
const APP_PASSWORD: &str = "vicevox-connection-test-app";
const REDIRECT: &str = "https://looptake.test/api/session/vicevox/oauth/callback";

fn app_url(owner: &str) -> String {
    let (_, rest) = owner.split_once("://").unwrap_or(("postgres", owner));
    let host = rest.split_once('@').map_or(rest, |(_, host)| host);
    format!("postgres://{APP_ROLE}:{APP_PASSWORD}@{host}")
}

struct Fixture {
    owner: Db,
    store: Arc<PgStore>,
    connector: Arc<Connector>,
    clock: Arc<FixedClock>,
    server: MockServer,
    team: TeamId,
    other_team: TeamId,
}

/// Orders the tests' migrations and role creation, which race on one database.
static SETUP: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

async fn tenant(store: &PgStore, entropy: &SeededEntropy) -> TeamId {
    let tag = looptake_core::uuid_v4(entropy).simple().to_string()[..8].to_owned();
    let team = TeamId::generate(entropy);
    store
        .create_tenant(looptake_api::store::NewTenant {
            user: looptake_db::users::NewUser {
                id: UserId::generate(entropy),
                email: format!("connection-{tag}@vicevox.test"),
                password_hash: "x".to_owned(),
                display_name: None,
            },
            team_id: team,
            team_name: format!("connection {tag}"),
            team_slug: format!("connection-{tag}"),
            membership_id: looptake_core::uuid_v4(entropy),
            workspace: Some(looptake_db::workspaces::NewWorkspace {
                id: WorkspaceId::generate(entropy),
                name: "ViceVox".to_owned(),
                slug: format!("connection-{tag}"),
                website_url: None,
                timezone: "UTC".to_owned(),
                is_default: true,
            }),
        })
        .await
        .unwrap_or_else(|error| panic!("tenant: {error:?}"));
    team
}

async fn fixture() -> Option<Fixture> {
    let Ok(owner_url) = std::env::var(ENV_URL) else {
        eprintln!("{ENV_URL} is not set; skipping");
        return None;
    };
    let _setup = SETUP.lock().await;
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
        chrono::DateTime::parse_from_rfc3339("2026-12-13T09:00:00Z")
            .expect("instant")
            .with_timezone(&chrono::Utc),
    ));
    let entropy =
        SeededEntropy::for_tests(u64::try_from(Uuid::new_v4().as_u128() >> 64).unwrap_or(5));
    let store = Arc::new(PgStore::new(db, clock.clone() as _));
    let team = tenant(&store, &entropy).await;
    let other_team = tenant(&store, &entropy).await;

    let server = MockServer::start().await;
    let issuer = server.uri();
    Mock::given(method("GET"))
        .and(path("/.well-known/oauth-authorization-server"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "issuer": issuer,
            "authorization_endpoint": "https://vicevox.example/oauth/authorize",
            "token_endpoint": format!("{issuer}/oauth/token"),
            "registration_endpoint": format!("{issuer}/oauth/register"),
            "revocation_endpoint": format!("{issuer}/oauth/revoke"),
            "code_challenge_methods_supported": ["S256"],
        })))
        .mount(&server)
        .await;
    let connector = Arc::new(looptake_api::testing::vicevox_connector(
        &server.uri(),
        &[3_u8; 32],
        clock.clone() as _,
        Arc::new(SeededEntropy::for_tests(entropy_seed())) as _,
    ));
    Some(Fixture {
        owner,
        store,
        connector,
        clock,
        server,
        team,
        other_team,
    })
}

fn entropy_seed() -> u64 {
    u64::try_from(Uuid::new_v4().as_u128() >> 64).unwrap_or(13)
}

fn tokens(access: &str, refresh: &str) -> serde_json::Value {
    json!({
        "access_token": access, "token_type": "Bearer", "expires_in": 3600,
        "refresh_token": refresh,
        "scope": "content_read content_write content_publish",
    })
}

impl Fixture {
    /// Register a client and connect the team with OAuth, as the callback does.
    async fn connect(&self) -> OAuthClient {
        let registration = looptake_providers::ViceVoxRegistration {
            client_id: format!("btc1_{}", Uuid::new_v4().simple()),
            client_secret: Some(ApiKey::new("btcs1_secret").expect("secret")),
        };
        let client = self
            .connector
            .client(&registration, REDIRECT)
            .expect("sealed");
        let client = self
            .store
            .save_vicevox_client(&self.server.uri(), &client)
            .await
            .expect("registered");
        Mock::given(method("POST"))
            .and(path("/oauth/token"))
            .and(body_string_contains("grant_type=authorization_code"))
            .respond_with(
                ResponseTemplate::new(200).set_body_json(tokens("btk1_first", "btr1_first")),
            )
            .mount(&self.server)
            .await;
        let (grant, scopes) = self
            .connector
            .exchange(
                self.team,
                &client,
                "code",
                &ApiKey::new("verifier").expect("verifier"),
            )
            .await
            .expect("exchanged");
        self.store
            .save_vicevox_connection(
                self.team,
                &NewConnection {
                    credential: &Credential::OAuth(grant),
                    scopes: &scopes,
                    organization: Some("Northwind"),
                    connected_by: None,
                    connected_at: self.clock.now(),
                },
            )
            .await
            .expect("connected");
        client
    }

    async fn token(&self) -> Result<String, looptake_providers::ProviderError> {
        self.connector
            .access_token(self.store.as_ref(), self.team)
            .await
            .map(|key| key.expose().to_owned())
            .map_err(|error| match error {
                ConnectionError::Provider(error) => error,
                ConnectionError::Store(error) => panic!("the store failed: {error:?}"),
            })
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn concurrent_callers_share_one_refresh_under_the_row_lock() {
    let Some(fixture) = fixture().await else {
        return;
    };
    fixture.connect().await;
    Mock::given(method("POST"))
        .and(path("/oauth/token"))
        .and(body_string_contains("refresh_token=btr1_first"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(tokens("btk1_second", "btr1_second"))
                .set_delay(std::time::Duration::from_millis(300)),
        )
        .expect(1)
        .mount(&fixture.server)
        .await;
    fixture
        .clock
        .set(fixture.clock.now() + chrono::Duration::minutes(57));

    let fixture = Arc::new(fixture);
    let callers: Vec<_> = (0..6)
        .map(|_| {
            let fixture = Arc::clone(&fixture);
            tokio::spawn(async move { fixture.token().await })
        })
        .collect();
    for caller in callers {
        assert_eq!(
            caller.await.expect("joins").expect("a token"),
            "btk1_second"
        );
    }
    let stored = fixture
        .store
        .connection(fixture.team)
        .await
        .expect("read")
        .expect("connected");
    match stored.state {
        ConnectionState::Connected(Credential::OAuth(grant)) => {
            assert_eq!(
                grant.expires_at,
                fixture.clock.now() + chrono::Duration::hours(1),
                "the renewed grant was stored"
            );
        }
        other => panic!("expected a working OAuth grant, got {other:?}"),
    }
}

#[tokio::test]
async fn a_revoked_grant_destroys_the_secrets_and_asks_for_a_reconnect() {
    let Some(fixture) = fixture().await else {
        return;
    };
    fixture.connect().await;
    Mock::given(method("POST"))
        .and(path("/oauth/token"))
        .and(body_string_contains("grant_type=refresh_token"))
        .respond_with(ResponseTemplate::new(400).set_body_json(json!({
            "error": "invalid_grant", "error_description": "The grant is revoked.",
        })))
        .expect(1)
        .mount(&fixture.server)
        .await;
    fixture
        .clock
        .set(fixture.clock.now() + chrono::Duration::hours(2));

    let error = fixture.token().await.expect_err("revoked");
    assert!(
        matches!(
            error,
            looptake_providers::ProviderError::Config(looptake_providers::RECONNECT)
        ),
        "{error:?}"
    );
    let row: (String, Option<String>, Option<String>, Option<String>) = sqlx::query_as(
        "select status, access_token_encrypted, refresh_token_encrypted, last_error
           from vicevox_connections where team_id = $1",
    )
    .bind(fixture.team.as_uuid())
    .fetch_one(fixture.owner.pool())
    .await
    .expect("the row stays");
    assert_eq!(row.0, "needs_reconnect");
    assert_eq!((row.1, row.2), (None, None), "no secret survives");
    assert_eq!(row.3.as_deref(), Some(looptake_providers::RECONNECT));
}

#[tokio::test]
async fn the_schema_refuses_a_half_connection_and_another_team_sees_none() {
    let Some(fixture) = fixture().await else {
        return;
    };
    fixture.connect().await;
    // As the owner, so row-level security is not what refuses these.
    for statement in [
        "update vicevox_connections set refresh_token_encrypted = null where team_id = $1",
        "update vicevox_connections set status = 'needs_reconnect', last_error = 'x' where team_id = $1",
        "update vicevox_connections set last_error = 'x' where team_id = $1",
    ] {
        let refused = sqlx::query(statement)
            .bind(fixture.team.as_uuid())
            .execute(fixture.owner.pool())
            .await
            .expect_err(statement);
        assert!(
            refused
                .to_string()
                .contains("vicevox_connections_connected_has_secrets"),
            "{statement}: {refused}"
        );
    }
    assert_eq!(
        fixture
            .store
            .connection(fixture.other_team)
            .await
            .expect("read"),
        None,
        "another team's scope sees no connection"
    );
}

#[tokio::test]
async fn an_instance_address_keeps_its_first_registration() {
    let Some(fixture) = fixture().await else {
        return;
    };
    let issuer = format!("{}/{}", fixture.server.uri(), Uuid::new_v4().simple());
    let first = OAuthClient {
        client_id: format!("btc1_{}", Uuid::new_v4().simple()),
        secret: None,
        redirect_uri: REDIRECT.to_owned(),
    };
    let second = OAuthClient {
        client_id: format!("btc1_{}", Uuid::new_v4().simple()),
        ..first.clone()
    };
    assert_eq!(
        fixture
            .store
            .save_vicevox_client(&issuer, &first)
            .await
            .expect("stored"),
        first
    );
    assert_eq!(
        fixture
            .store
            .save_vicevox_client(&issuer, &second)
            .await
            .expect("read back"),
        first,
        "a replica that registered at the same moment uses the registration that stands"
    );
    assert_eq!(
        fixture
            .store
            .vicevox_client(&issuer, REDIRECT)
            .await
            .expect("read"),
        Some(first)
    );
}
