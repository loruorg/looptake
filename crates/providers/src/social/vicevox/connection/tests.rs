use super::*;
use crate::social::vicevox::oauth::tests::{server, token_answer};
use looptake_core::{FixedClock, SeededEntropy};
use wiremock::matchers::{body_string_contains, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

const REDIRECT: &str = "https://looptake.example/api/session/vicevox/oauth/callback";

fn team() -> TeamId {
    TeamId::from_uuid(uuid::Uuid::from_u128(
        0x0199_d509_98af_7a36_9728_f5ec_6871_cc2a,
    ))
}

fn now() -> DateTime<Utc> {
    DateTime::from_timestamp(1_800_000_000, 0).expect("valid")
}

struct Fixture {
    connector: Arc<Connector>,
    store: Arc<MemoryConnections>,
    clock: Arc<FixedClock>,
}

fn fixture(server: &MockServer) -> Fixture {
    let clock = Arc::new(FixedClock::new(now()));
    let vault = TokenVault::from_master_secret(b"a-looptake-master-secret-of-32-bytes-or-more")
        .expect("vault");
    let connector = Connector::new(
        OAuth::at(&server.uri()).expect("oauth"),
        vault,
        clock.clone(),
        Arc::new(SeededEntropy::for_tests(3)),
    );
    Fixture {
        connector: Arc::new(connector),
        store: Arc::new(MemoryConnections::default()),
        clock,
    }
}

impl Fixture {
    fn client(&self) -> OAuthClient {
        self.connector
            .client(
                &Registration {
                    client_id: "btc1_client".to_owned(),
                    client_secret: Some(ApiKey::new("btcs1_secret").expect("secret")),
                },
                REDIRECT,
            )
            .expect("client")
    }

    /// Store an OAuth connection whose access token expires `expires_in` from now.
    async fn connect(&self, access: &str, refresh: &str, expires_in: std::time::Duration) {
        let tokens = Tokens {
            access: ApiKey::new(access).expect("access"),
            refresh: ApiKey::new(refresh).expect("refresh"),
            expires_in,
            scopes: vec!["content_read".to_owned()],
        };
        let grant = self
            .connector
            .grant(team(), &tokens, &self.client(), self.clock.now())
            .expect("grant");
        self.store
            .put(
                team(),
                Connection {
                    state: ConnectionState::Connected(Credential::OAuth(grant)),
                    scopes: tokens.scopes,
                    organization: Some("Northwind".to_owned()),
                    connected_at: self.clock.now(),
                },
            )
            .await;
    }

    async fn token(&self) -> ProviderResult<ApiKey> {
        self.connector
            .access_token(self.store.as_ref(), team())
            .await
            .map_err(provider)
    }

    async fn stored_grant(&self) -> OAuthGrant {
        match self
            .store
            .get(team())
            .await
            .map(|connection| connection.state)
        {
            Some(ConnectionState::Connected(Credential::OAuth(grant))) => grant,
            other => panic!("expected an OAuth grant, got {other:?}"),
        }
    }
}

fn provider(error: ConnectionError<std::convert::Infallible>) -> ProviderError {
    match error {
        ConnectionError::Provider(error) => error,
        ConnectionError::Store(never) => match never {},
    }
}

fn hour() -> std::time::Duration {
    std::time::Duration::from_secs(3600)
}

#[tokio::test]
async fn a_fresh_token_is_used_as_it_is() {
    let server = server().await;
    Mock::given(method("POST"))
        .and(path("/oauth/token"))
        .respond_with(ResponseTemplate::new(500))
        .expect(0)
        .mount(&server)
        .await;
    let fixture = fixture(&server);
    fixture.connect("btk1_fresh", "btr1_one", hour()).await;
    assert_eq!(fixture.token().await.expect("token").expose(), "btk1_fresh");
}

#[tokio::test]
async fn a_pasted_key_is_used_as_it_is_and_never_refreshed() {
    let server = server().await;
    let fixture = fixture(&server);
    let key = ApiKey::new("btk1_pasted").expect("key");
    fixture
        .store
        .put(
            team(),
            Connection {
                state: ConnectionState::Connected(
                    fixture.connector.api_key(team(), &key).expect("seals"),
                ),
                scopes: Vec::new(),
                organization: None,
                connected_at: now(),
            },
        )
        .await;
    fixture.clock.set(now() + Duration::days(400));
    assert_eq!(
        fixture.token().await.expect("token").expose(),
        "btk1_pasted"
    );
}

#[tokio::test]
async fn a_token_near_its_end_is_refreshed_and_the_refresh_token_rotates() {
    let server = server().await;
    Mock::given(method("POST"))
        .and(path("/oauth/token"))
        .and(body_string_contains("grant_type=refresh_token"))
        .and(body_string_contains("refresh_token=btr1_one"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(token_answer("btk1_two", "btr1_two")),
        )
        .expect(1)
        .mount(&server)
        .await;
    let fixture = fixture(&server);
    fixture.connect("btk1_one", "btr1_one", hour()).await;
    fixture.clock.set(now() + Duration::minutes(56));

    assert_eq!(fixture.token().await.expect("token").expose(), "btk1_two");
    let grant = fixture.stored_grant().await;
    assert_eq!(
        fixture
            .connector
            .open(&grant.refresh, &refresh_binding(team()))
            .expect("opens")
            .expose(),
        "btr1_two"
    );
    assert_eq!(
        grant.expires_at,
        now() + Duration::minutes(56) + Duration::hours(1)
    );
    // The new token is fresh, so the next call refreshes nothing (`expect(1)` above).
    assert_eq!(fixture.token().await.expect("token").expose(), "btk1_two");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn concurrent_callers_share_one_refresh() {
    // An old refresh token revokes the grant, so two refreshes of one grant would end it.
    let server = server().await;
    Mock::given(method("POST"))
        .and(path("/oauth/token"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(token_answer("btk1_new", "btr1_new"))
                .set_delay(std::time::Duration::from_millis(200)),
        )
        .expect(1)
        .mount(&server)
        .await;
    let fixture = fixture(&server);
    fixture.connect("btk1_old", "btr1_old", hour()).await;
    fixture.clock.set(now() + Duration::minutes(58));

    let callers: Vec<_> = (0..8)
        .map(|_| {
            let connector = Arc::clone(&fixture.connector);
            let store = Arc::clone(&fixture.store);
            tokio::spawn(async move {
                connector
                    .access_token(store.as_ref(), team())
                    .await
                    .map(|key| key.expose().to_owned())
                    .map_err(provider)
            })
        })
        .collect();
    for caller in callers {
        assert_eq!(caller.await.expect("joins").expect("token"), "btk1_new");
    }
}

#[tokio::test]
async fn a_revoked_grant_marks_the_connection_for_a_reconnect() {
    let server = server().await;
    Mock::given(method("POST"))
        .and(path("/oauth/token"))
        .respond_with(ResponseTemplate::new(400).set_body_json(serde_json::json!({
            "error": "invalid_grant", "error_description": "The grant is revoked.",
        })))
        .expect(1)
        .mount(&server)
        .await;
    let fixture = fixture(&server);
    fixture.connect("btk1_old", "btr1_old", hour()).await;
    fixture.clock.set(now() + Duration::hours(2));

    let error = fixture.token().await.expect_err("revoked");
    assert!(
        matches!(error, ProviderError::Config(RECONNECT)),
        "{error:?}"
    );
    let stored = fixture.store.get(team()).await.expect("kept");
    assert_eq!(
        stored.state,
        ConnectionState::NeedsReconnect {
            method: looptake_core::ConnectionMethod::OAuth,
            reason: RECONNECT.to_owned(),
        }
    );
    // Nothing is left to refresh: the next call answers at once (`expect(1)` above).
    let again = fixture.token().await.expect_err("still revoked");
    assert!(
        matches!(again, ProviderError::Config(RECONNECT)),
        "{again:?}"
    );
}

#[tokio::test]
async fn a_failed_refresh_keeps_a_token_that_still_works() {
    let server = server().await;
    Mock::given(method("POST"))
        .and(path("/oauth/token"))
        .respond_with(ResponseTemplate::new(503))
        .mount(&server)
        .await;
    let fixture = fixture(&server);
    fixture.connect("btk1_live", "btr1_live", hour()).await;
    fixture.clock.set(now() + Duration::minutes(57));
    assert_eq!(fixture.token().await.expect("token").expose(), "btk1_live");

    fixture.clock.set(now() + Duration::minutes(61));
    let error = fixture.token().await.expect_err("expired");
    assert!(error.is_retriable(), "{error:?}");
    assert!(matches!(
        fixture
            .store
            .get(team())
            .await
            .map(|connection| connection.state),
        Some(ConnectionState::Connected(_))
    ));
}

#[tokio::test]
async fn no_connection_is_not_connected() {
    let server = server().await;
    let error = fixture(&server).token().await.expect_err("none");
    assert!(
        matches!(error, ProviderError::Config(NOT_CONNECTED)),
        "{error:?}"
    );
}

#[tokio::test]
async fn a_401_after_a_rotation_does_not_end_the_connection() {
    let server = server().await;
    let fixture = fixture(&server);
    fixture
        .connect("btk1_current", "btr1_current", hour())
        .await;
    let stale = ApiKey::new("btk1_before_the_refresh").expect("key");
    assert!(
        !fixture
            .connector
            .refused(fixture.store.as_ref(), team(), &stale)
            .await
            .map_err(provider)
            .expect("store")
    );
    assert!(fixture.token().await.is_ok());

    let current = ApiKey::new("btk1_current").expect("key");
    assert!(
        fixture
            .connector
            .refused(fixture.store.as_ref(), team(), &current)
            .await
            .map_err(provider)
            .expect("store")
    );
    let error = fixture.token().await.expect_err("refused");
    assert!(
        matches!(error, ProviderError::Config(RECONNECT)),
        "{error:?}"
    );
    assert!(matches!(
        fixture.store.get(team()).await.map(|connection| connection.state),
        Some(ConnectionState::NeedsReconnect { reason, .. }) if reason == REFUSED
    ));
}

#[tokio::test]
async fn disconnecting_revokes_the_grant_with_its_refresh_token() {
    let server = server().await;
    Mock::given(method("POST"))
        .and(path("/oauth/revoke"))
        .and(body_string_contains("token=btr1_live"))
        .respond_with(ResponseTemplate::new(200))
        .expect(1)
        .mount(&server)
        .await;
    let fixture = fixture(&server);
    fixture.connect("btk1_live", "btr1_live", hour()).await;
    let credential = Credential::OAuth(fixture.stored_grant().await);
    fixture
        .connector
        .revoke(team(), &credential)
        .await
        .expect("revokes");
}

#[tokio::test]
async fn a_code_becomes_a_grant_sealed_to_the_team() {
    let server = server().await;
    Mock::given(method("POST"))
        .and(path("/oauth/token"))
        .and(body_string_contains("grant_type=authorization_code"))
        .respond_with(ResponseTemplate::new(200).set_body_json(token_answer("btk1_a", "btr1_a")))
        .mount(&server)
        .await;
    let fixture = fixture(&server);
    let (grant, scopes) = fixture
        .connector
        .exchange(
            team(),
            &fixture.client(),
            "code",
            &ApiKey::new("verifier").expect("verifier"),
        )
        .await
        .expect("exchanges");
    assert_eq!(scopes.len(), 3);
    assert_eq!(grant.expires_at, now() + Duration::hours(1));
    let credential = Credential::OAuth(grant);
    assert_eq!(
        fixture
            .connector
            .open_access(team(), &credential)
            .expect("opens")
            .expose(),
        "btk1_a"
    );
    let other = TeamId::from_uuid(uuid::Uuid::from_u128(7));
    assert!(fixture.connector.open_access(other, &credential).is_err());
}
