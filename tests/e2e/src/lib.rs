//! One application, one worker, one database: the fixture the end-to-end scenarios drive.
//!
//! Real: the axum router, every handler, the usage meter, the job payloads and the worker with
//! all its consumers (the deck rasteriser draws real frames). Fake: everything that is a socket in
//! production (Postgres, `ViceVox`, model, website, video gateway, bucket, encoder). The clock is
//! fixed and moves only on request. Producer and consumer run over one set of rows.

pub mod bridge;

use std::sync::Arc;

use axum::Router;
use axum::body::Body;
use axum::http::Request;
use http_body_util::BodyExt as _;
use looptake_api::state::{AppState, Settings};
use looptake_api::store::MemoryStore;
use looptake_core::{
    AccountId, Clock as _, ContentId, FixedClock, GenerationId, PostId, SeededEntropy, TeamId,
    WorkspaceId,
};
use looptake_providers::{FakeChatProvider, FakePlatform, FakeSite, FakeVideoProvider};
use looptake_render::{FontSet, MemoryMedia, NullEncoder};
use looptake_worker::{
    Backoff, JobOutcome, JobReport, RecordingSleeper, Shutdown, Worker, WorkerConfig, WorkerContext,
};
use tower::ServiceExt as _;

use crate::bridge::Bridge;

/// The instant every scenario starts at. A round number somebody can write in an assertion.
pub const NOW: &str = "2026-08-12T09:00:00Z";

/// The website the scenarios analyse.
pub const SITE_URL: &str = "https://northwind.example/";

/// Its homepage: enough copy that the crawl is readable and the model's claims are grounded in it.
pub const SITE_HTML: &str = r#"<!doctype html><html><head><title>Northwind</title>
    <meta name="description" content="Inventory forecasting for independent retailers."></head>
    <body><h1>Inventory forecasting for independent retailers</h1>
    <p>Northwind reorders before the shelf empties, so you stop losing the sale you already won.</p>
    <p>Owner-operators running one to five shops use Northwind to cut dead stock by a third.</p>
    </body></html>"#;

/// One HTTP response, already read.
#[derive(Debug, Clone)]
pub struct Reply {
    /// The status code.
    pub status: u16,
    /// Every response header, lower-cased.
    pub headers: Vec<(String, String)>,
    body: String,
}

impl Reply {
    /// The body as JSON, or `null` for a body that is not.
    #[must_use]
    pub fn body(&self) -> serde_json::Value {
        serde_json::from_str(&self.body).unwrap_or(serde_json::Value::Null)
    }

    /// The `data` member.
    #[must_use]
    pub fn data(&self) -> serde_json::Value {
        self.body()["data"].clone()
    }

    /// The body exactly as it came back. Use for non-JSON responses such as the CSV from
    /// `GET /analytics/export`, where [`Self::body`] is `null`.
    #[must_use]
    pub fn text(&self) -> &str {
        &self.body
    }

    /// `error.type`, for a failure.
    #[must_use]
    pub fn error_type(&self) -> Option<String> {
        self.body()["error"]["type"].as_str().map(str::to_owned)
    }

    /// One header's first value.
    #[must_use]
    pub fn header(&self, name: &str) -> Option<String> {
        self.headers
            .iter()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value.clone())
    }

    /// A string field of `data`, or the empty string.
    #[must_use]
    pub fn id(&self) -> String {
        self.data()["id"].as_str().unwrap_or_default().to_owned()
    }
}

/// The plan every [`World::sign_up`] team gets, so the scenario's models and language-model
/// features have room in the month.
pub const SIGN_UP_PLAN: looptake_core::PlanId = looptake_core::PlanId::Ultra;

/// The whole product, wired together over one in-memory database.
pub struct World {
    /// The real router.
    pub app: Router,
    /// The one database.
    pub store: Arc<MemoryStore>,
    /// What the API half was built with.
    pub state: AppState,
    /// What the worker half was built with. Every port on it reaches [`Self::store`].
    pub context: WorkerContext,
    /// The queue's leasing half, for a test that wants to see how a job ended.
    pub bridge: Arc<Bridge>,
    /// Stripe, as the API calls it: a webhook reads the subscription back through it.
    pub stripe: Arc<looptake_api::billing::FakeStripe>,

    /// Frozen, and moved only by the sleeper or by [`Self::advance`].
    pub clock: Arc<FixedClock>,
    /// Seeded, so every id in a failing assertion is reproducible.
    pub entropy: Arc<SeededEntropy>,
    /// The bucket renders land in.
    pub objects: Arc<looptake_storage::MemoryStore>,
    /// What a customer-supplied `videoUrl` resolves to. Seeded per scenario by [`Self::seed_video`].
    pub remote_media: Arc<looptake_providers::FakeRemoteMedia>,
    /// The model.
    pub chat: Arc<FakeChatProvider>,
    /// The video gateway every Studio format goes through.
    pub video: Arc<FakeVideoProvider>,
    /// `ViceVox`, through which every post reaches every network. Its publish count is the most
    /// important number in this crate. [`Self::publishes_to`] reads one account's share of it.
    ///
    /// It stages every account under TikTok's rules and records `tiktok` as the network, whatever
    /// network the account row names.
    pub publisher: Arc<FakePlatform>,
    /// The `ViceVox` account id behind each account [`Self::connect_account`] made.
    remote_ids: parking_lot::Mutex<std::collections::BTreeMap<AccountId, String>>,
    /// The customer's own webhook endpoint, scriptable so a scenario can make it fail.
    pub webhook_sender: Arc<looptake_providers::FakeWebhookSender>,
    /// Every email the worker sent.
    pub mailer: Arc<looptake_providers::FakeMailer>,
}

impl std::fmt::Debug for World {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("World").finish_non_exhaustive()
    }
}

impl World {
    /// Build the application, the worker and the database they share. Nothing is seeded.
    #[must_use]
    pub fn new() -> Self {
        let clock = Arc::new(FixedClock::parse(NOW).unwrap_or_else(|_| {
            panic!("the fixed instant must parse or every assertion below is about the wrong day")
        }));
        let entropy = Arc::new(SeededEntropy::for_tests(0x0BE1));
        let store = Arc::new(MemoryStore::new(Arc::clone(&clock) as _));
        let objects = Arc::new(looptake_storage::MemoryStore::new(Arc::clone(&clock) as _));

        let publisher = Arc::new(FakePlatform::new().with_clock(Arc::clone(&clock) as _));

        let chat = Arc::new(FakeChatProvider::new());
        // One poll before it is ready, so the studio consumer's poll loop is genuinely exercised.
        let video = Arc::new(FakeVideoProvider::new(1));
        // Empty: a scenario that posts a `videoUrl` must seed a real video with `seed_video`,
        // because the ingest applies the production format allowlist.
        let remote_media = Arc::new(looptake_providers::FakeRemoteMedia::new());
        // Where a customer's endpoint would be. Scriptable, so a scenario can make the endpoint
        // answer 500 and assert what `GET /webhooks` then shows its owner.
        let webhook_sender = Arc::new(looptake_providers::FakeWebhookSender::new());
        let mailer = Arc::new(looptake_providers::FakeMailer::new());
        let app_key = vec![7_u8; looptake_api::config::APP_KEY_BYTES];
        // One key, two sides: the `AppState` seals webhook secrets and `ViceVox` tokens, and the
        // bridge opens both, so one side's ciphertext must be the other side's plaintext.
        let connector = Arc::new(looptake_api::testing::vicevox_connector(
            looptake_api::testing::UNREACHABLE_VICEVOX,
            &app_key,
            Arc::clone(&clock) as _,
            Arc::clone(&entropy) as _,
        ));
        let bridge = Arc::new(Bridge::new(
            Arc::clone(&store),
            Arc::clone(&clock) as _,
            looptake_api::crypto::Sealer::new(&app_key),
            Arc::clone(&connector),
        ));
        let stripe = Arc::new(looptake_api::billing::FakeStripe::default());
        let state = AppState {
            store: Arc::clone(&store) as _,
            clock: Arc::clone(&clock) as _,
            entropy: Arc::clone(&entropy) as _,
            sealer: looptake_api::crypto::Sealer::new(&app_key),
            connector,
            vicevox: Arc::new(
                looptake_providers::ViceVox::at(
                    looptake_api::testing::UNREACHABLE_VICEVOX,
                    Arc::clone(&clock) as _,
                )
                .unwrap_or_else(|_| panic!("the ViceVox client must build")),
            ),
            suggester: Arc::new(looptake_api::ports::FakeSuggester::default()),
            chat: Arc::new(looptake_providers::FakeChatProvider::new()),
            router: Arc::new(looptake_providers::Router::new(Arc::new(
                looptake_providers::gateway::FakeFactory::new(),
            ))),
            extractor: Arc::new(looptake_api::ports::FakeAudioExtractor::default()),
            storage: Arc::clone(&objects) as _,
            limiter: Arc::new(looptake_api::ratelimit::Limiter::new(
                Arc::clone(&clock) as _
            )),
            client_metadata: Arc::new(looptake_api::oauth::FakeClientMetadata::default()),
            pages: Arc::new(looptake_api::pages::FakePages::default()),
            config: Arc::new(Settings {
                public_url: "https://looptake.test".to_owned(),
                api_base: "https://looptake.test/api/v1".to_owned(),
                cookie_domain: None,
                secure_cookies: true,
                allowed_origins: vec!["https://looptake.test".to_owned()],
                admin_emails: Vec::new(),
                mail: true,
            }),
            billing: looptake_api::billing::Billing::Stripe(looptake_api::billing::Stripe::new(
                Arc::clone(&stripe) as _,
                looptake_api::testing::TEST_WEBHOOK_SECRET.to_owned(),
            )),
        };

        let context = WorkerContext {
            config: WorkerConfig::new(entropy.as_ref()).with_worker_id("worker-under-test"),
            clock: Arc::clone(&clock) as _,
            entropy: Arc::clone(&entropy) as _,
            sleeper: Arc::new(RecordingSleeper::advancing(Arc::clone(&clock))),
            backoff: Backoff::new(),
            publish_backoff: Backoff::with(
                std::time::Duration::from_secs(2),
                std::time::Duration::from_secs(30),
            ),
            queue: Arc::clone(&bridge) as _,
            content: Arc::clone(&bridge) as _,
            creations: Arc::clone(&bridge) as _,
            lab: Arc::clone(&bridge) as _,
            chains: Arc::clone(&bridge) as _,
            productions: Arc::clone(&bridge) as _,
            posts: Arc::clone(&bridge) as _,
            accounts: Arc::clone(&bridge) as _,
            usage: Arc::clone(&bridge) as _,
            automations: Arc::clone(&bridge) as _,
            brand: Arc::clone(&bridge) as _,
            influencers: Arc::clone(&bridge) as _,
            assets: Arc::clone(&bridge) as _,
            trends: Arc::clone(&bridge) as _,
            sessions: Arc::clone(&bridge) as _,
            webhooks: Arc::clone(&bridge) as _,
            notify: Arc::clone(&bridge) as _,
            brand_kits: Arc::clone(&bridge) as _,
            elements: Arc::clone(&bridge) as _,
            feed: Arc::new(looptake_worker::FakeTrendFeed::new()),
            publisher: Arc::clone(&publisher) as _,
            chat: Arc::clone(&chat) as _,
            site: Arc::new(FakeSite::new().page(SITE_URL, SITE_HTML).without_links()),
            video: Arc::clone(&video) as _,
            speech: Arc::new(looptake_providers::FakeSpeechProvider::new()),
            image: Arc::new(looptake_providers::FakeImageProvider::new()),
            lab_models: Arc::new(looptake_providers::FakeLab::new(1)),
            models: Arc::new(looptake_providers::PreferredModels),
            router: None,
            webhook_sender: Arc::clone(&webhook_sender) as _,
            mailer: Arc::clone(&mailer) as _,
            remote_media: Arc::clone(&remote_media) as _,
            sources: Arc::new(looptake_providers::FakeSourceResolver::new()),
            transcriber: Arc::new(looptake_providers::FakeTranscriber::new()),
            music: Arc::new(looptake_providers::FakeMusic::new()),
            clipper: Arc::new(looptake_render::FakeClipTool::new(60_000)),
            objects: Arc::clone(&objects) as _,
            // The deck is really rasterised; only the muxing is stubbed (no `ffmpeg` here).
            encoder: Arc::new(NullEncoder::new().without_frame_hashes()),
            fonts: Arc::new(FontSet::embedded().unwrap_or_else(|error| {
                panic!("the embedded fonts must parse for any render assertion to mean anything: {error}")
            })),
            media: Arc::new(MemoryMedia::new()),
            // Clip media is drawn from fake frames: no `ffmpeg` here either.
            footage: Arc::new(looptake_render::FakeFootage::new(300)),
        };

        Self {
            app: looptake_api::routes::router(state.clone()),
            store,
            state,
            context,
            bridge,
            stripe,
            clock,
            entropy,
            objects,
            remote_media,
            chat,
            video,
            publisher,
            remote_ids: parking_lot::Mutex::default(),
            webhook_sender,
            mailer,
        }
    }

    // ── the worker ────────────────────────────────────────────────────────

    /// A worker over this world.
    #[must_use]
    pub fn worker(&self) -> Worker {
        Worker::new(self.context.clone(), Shutdown::new())
    }

    /// Claim and run one job. `None` when the queue is empty.
    pub async fn run_one(&self) -> Option<JobReport> {
        self.worker()
            .run_once()
            .await
            .unwrap_or_else(|error| panic!("the worker loop failed: {error}"))
    }

    /// Drain the queue, running at most `budget` jobs, and report each one. Bounded because some
    /// consumers queue their own successors, which could loop forever.
    pub async fn drain(&self, budget: usize) -> Vec<JobReport> {
        let mut reports = Vec::new();
        for _ in 0..budget {
            match self.run_one().await {
                Some(report) => reports.push(report),
                None => break,
            }
        }
        reports
    }

    /// Run every claimable job of one kind, and report them. The kind filter is the one a
    /// deployment uses for specialised workers.
    pub async fn run_kind(&self, kind: looptake_worker::JobKind, budget: usize) -> Vec<JobReport> {
        let mut context = self.context.clone();
        context.config = context
            .config
            .clone()
            .with_kinds(vec![kind.as_str().to_owned()]);
        let worker = Worker::new(context, Shutdown::new());

        let mut reports = Vec::new();
        for _ in 0..budget {
            match worker
                .run_once()
                .await
                .unwrap_or_else(|error| panic!("the worker loop failed: {error}"))
            {
                Some(report) => reports.push(report),
                None => break,
            }
        }
        reports
    }

    /// Put a real, publishable video behind a URL a scenario will post as `videoUrl`. The ingest
    /// reads the leading bytes, so the fake serves a real ISO base media header.
    pub fn seed_video(&self, url: &str, seconds: u32, width: u32, height: u32) {
        self.remote_media.insert(url, mp4(seconds, width, height));
    }

    /// Let the fetcher answer for the video provider's output URLs. A finished studio render must
    /// copy the output into the bucket before the row says `ready`. Matched by suffix, and not in
    /// [`World::new`], so ingest scenarios about unresolvable links still fail to resolve.
    pub fn seed_provider_outputs(&self) {
        self.remote_media.insert_suffix(".mp4", mp4(12, 1080, 1920));
        self.remote_media
            .insert_suffix(".jpg", b"\xff\xd8\xff\xe0\0\x10JFIF\0".to_vec());
    }

    /// Move time forward without anything having waited.
    pub fn advance(&self, by: chrono::TimeDelta) {
        self.clock.advance(by);
    }

    /// The current instant.
    #[must_use]
    pub fn now(&self) -> chrono::DateTime<chrono::Utc> {
        self.clock.now()
    }

    /// Every job kind that reached the dead-letter queue, with its error.
    #[must_use]
    pub fn dead_letters(&self) -> Vec<(String, String)> {
        self.bridge
            .queued()
            .into_iter()
            .filter(|job| job.status == looptake_db::JobStatus::Dead)
            .map(|job| (job.kind, job.last_error.unwrap_or_default()))
            .collect()
    }

    // ── driving the router ────────────────────────────────────────────────

    async fn send(&self, request: Request<Body>) -> Reply {
        let response = self
            .app
            .clone()
            .oneshot(request)
            .await
            .unwrap_or_else(|error| panic!("the router must answer: {error}"));
        let status = response.status().as_u16();
        let headers = response
            .headers()
            .iter()
            .map(|(name, value)| {
                (
                    name.as_str().to_owned(),
                    value.to_str().unwrap_or_default().to_owned(),
                )
            })
            .collect();
        let bytes = response
            .into_body()
            .collect()
            .await
            .unwrap_or_else(|error| panic!("a readable body: {error}"))
            .to_bytes();
        Reply {
            status,
            headers,
            body: String::from_utf8_lossy(&bytes).into_owned(),
        }
    }

    fn build(
        method: &str,
        path: &str,
        body: Option<serde_json::Value>,
        headers: &[(&str, String)],
    ) -> Request<Body> {
        let mut builder = Request::builder().method(method).uri(path);
        for (name, value) in headers {
            builder = builder.header(*name, value.clone());
        }
        match body {
            Some(value) => builder
                .header("content-type", "application/json")
                .body(Body::from(value.to_string()))
                .unwrap_or_else(|error| panic!("a request: {error}")),
            None => builder
                .body(Body::empty())
                .unwrap_or_else(|error| panic!("a request: {error}")),
        }
    }

    /// A signed Stripe webhook delivery.
    pub async fn post_stripe(&self, event: serde_json::Value) -> Reply {
        use looptake_core::Clock as _;
        let now = self.clock.now().timestamp();
        let signature = format!(
            "t={now},v1={}",
            looptake_api::billing::sign(
                event.to_string().as_bytes(),
                now,
                looptake_api::testing::TEST_WEBHOOK_SECRET.as_bytes(),
            )
        );
        self.send(Self::build(
            "POST",
            "/api/billing/webhook",
            Some(event),
            &[("stripe-signature", signature)],
        ))
        .await
    }

    /// A `POST` to the first-party session surface, with no credential.
    pub async fn post_public(&self, path: &str, body: serde_json::Value) -> Reply {
        self.send(Self::build("POST", path, Some(body), &[])).await
    }

    /// A `POST` carrying a session cookie.
    pub async fn post_session(&self, session: &str, path: &str, body: serde_json::Value) -> Reply {
        let cookie = format!("{}={session}", self.session_cookie());
        self.send(Self::build("POST", path, Some(body), &[("cookie", cookie)]))
            .await
    }

    /// A `PATCH` carrying a session cookie.
    pub async fn patch_session(&self, session: &str, path: &str, body: serde_json::Value) -> Reply {
        let cookie = format!("{}={session}", self.session_cookie());
        self.send(Self::build(
            "PATCH",
            path,
            Some(body),
            &[("cookie", cookie)],
        ))
        .await
    }

    /// A `GET` carrying a session cookie.
    pub async fn get_session(&self, session: &str, path: &str) -> Reply {
        let cookie = format!("{}={session}", self.session_cookie());
        self.send(Self::build("GET", path, None, &[("cookie", cookie)]))
            .await
    }

    /// A `GET` on `/api/v1` with an API key.
    pub async fn get(&self, key: &str, path: &str) -> Reply {
        let auth = format!("Bearer {key}");
        self.send(Self::build("GET", path, None, &[("authorization", auth)]))
            .await
    }

    /// A `PATCH` on `/api/v1` with an API key.
    pub async fn patch(&self, key: &str, path: &str, body: serde_json::Value) -> Reply {
        let auth = format!("Bearer {key}");
        self.send(Self::build(
            "PATCH",
            path,
            Some(body),
            &[("authorization", auth)],
        ))
        .await
    }

    /// A `POST` on `/api/v1` with an API key.
    pub async fn post(&self, key: &str, path: &str, body: serde_json::Value) -> Reply {
        let auth = format!("Bearer {key}");
        self.send(Self::build(
            "POST",
            path,
            Some(body),
            &[("authorization", auth)],
        ))
        .await
    }

    /// A `POST` on `/api/v1` with an API key and an `Idempotency-Key`.
    pub async fn post_idempotent(
        &self,
        key: &str,
        path: &str,
        body: serde_json::Value,
        idempotency_key: &str,
    ) -> Reply {
        let auth = format!("Bearer {key}");
        self.send(Self::build(
            "POST",
            path,
            Some(body),
            &[
                ("authorization", auth),
                ("idempotency-key", idempotency_key.to_owned()),
            ],
        ))
        .await
    }

    /// A `DELETE` on `/api/v1` with an API key.
    pub async fn delete(&self, key: &str, path: &str) -> Reply {
        let auth = format!("Bearer {key}");
        self.send(Self::build(
            "DELETE",
            path,
            None,
            &[("authorization", auth)],
        ))
        .await
    }

    /// The name this deployment gives the session cookie.
    #[must_use]
    pub fn session_cookie(&self) -> &'static str {
        looptake_api::cookie::session_cookie_name(
            self.state.config.cookie_domain.as_ref(),
            self.state.config.secure_cookies,
        )
    }

    /// The session token a response set, if any.
    #[must_use]
    pub fn session_from(&self, reply: &Reply) -> Option<String> {
        let name = self.session_cookie();
        reply
            .headers
            .iter()
            .filter(|(key, _)| key == "set-cookie")
            .find_map(|(_, value)| {
                let (pair, _) = value.split_once(';')?;
                let (key, token) = pair.split_once('=')?;
                (key == name && !token.is_empty()).then(|| token.to_owned())
            })
    }

    // ── the journey, as far as most scenarios need it ─────────────────────

    /// The password of every account this harness signs up. `POST /api/session/api-keys`
    /// re-authenticates with it.
    pub const PASSWORD: &'static str = "correct horse battery staple";

    /// Sign up and give the team [`SIGN_UP_PLAN`], as a paying customer has.
    ///
    /// Sign-up itself leaves the team on Free; [`Self::sign_up_empty`] is the account as sign-up
    /// leaves it.
    pub async fn sign_up(&self, email: &str) -> Account {
        let account = self.sign_up_empty(email).await;
        self.give_plan(account.team, SIGN_UP_PLAN);
        account
    }

    /// Sign up through `POST /api/session/sign-up`, open the verification link as the owner does,
    /// and return the session token and the team the sign-up created. The team is on Free.
    pub async fn sign_up_empty(&self, email: &str) -> Account {
        let reply = self
            .post_public(
                "/api/session/sign-up",
                serde_json::json!({
                    "email": email,
                    "password": Self::PASSWORD,
                    "websiteUrl": SITE_URL,
                }),
            )
            .await;
        assert_eq!(reply.status, 201, "sign-up failed: {}", reply.body());
        let session = self
            .session_from(&reply)
            .unwrap_or_else(|| panic!("sign-up must set a session cookie"));

        // Through the same endpoint the dashboard's own header reads, so the id this fixture works
        // with is the id a customer's browser would have been given.
        let team_reply = self.get_session(&session, "/api/session/team").await;
        let team = team_reply.data()["id"]
            .as_str()
            .and_then(|raw| raw.parse::<TeamId>().ok())
            .unwrap_or_else(|| panic!("the session must resolve a team: {}", team_reply.body()));
        self.verify_email(email).await;

        Account {
            session,
            team,
            workspace: None,
        }
    }

    /// Open the newest verification link mailed to `email`, as its owner does before paid work.
    pub async fn verify_email(&self, email: &str) {
        let mailed = self
            .bridge
            .queued()
            .into_iter()
            .rev()
            .filter(|job| job.kind == "email.send" && job.payload["to"] == email)
            .filter_map(|job| job.payload["text"].as_str().map(str::to_owned))
            .find(|text| text.contains("verify?token="))
            .unwrap_or_else(|| panic!("no verification link was mailed to {email}"));
        let start = mailed.find("verify?token=").unwrap_or_default() + "verify?token=".len();
        let token = mailed[start..]
            .split_whitespace()
            .next()
            .unwrap_or_default();
        let reply = self
            .post_public(
                "/api/session/verify-email",
                serde_json::json!({ "token": token }),
            )
            .await;
        assert_eq!(reply.status, 200, "verification failed: {}", reply.body());
    }

    /// The workspace the sign-up created, through `GET /workspaces` with the owner's session.
    pub async fn default_workspace(&self, session: &str) -> WorkspaceId {
        let reply = self.get_session(session, "/api/v1/workspaces").await;
        reply.data()[0]["id"]
            .as_str()
            .and_then(|raw| raw.parse().ok())
            .unwrap_or_else(|| panic!("a workspace in {}", reply.body()))
    }

    /// Mint an API key with `scopes`, through the first-party surface a customer uses.
    pub async fn mint_key(&self, session: &str, scopes: &[&str]) -> String {
        self.mint_key_in(session, scopes, "live").await
    }

    /// Mint a key in a named environment: `live` or `test`. Lets a scenario prove that an
    /// `lt_test_` key reaches no platform.
    pub async fn mint_key_in(&self, session: &str, scopes: &[&str], environment: &str) -> String {
        let reply = self
            .post_session(
                session,
                "/api/session/api-keys",
                serde_json::json!({
                    "password": Self::PASSWORD,
                    "name": "e2e",
                    "scopes": scopes,
                    "environment": environment,
                }),
            )
            .await;
        assert_eq!(reply.status, 201, "key creation failed: {}", reply.body());
        assert_eq!(
            reply.data()["environment"],
            serde_json::json!(environment),
            "the key was minted in the wrong environment: {}",
            reply.body()
        );
        reply.data()["key"]
            .as_str()
            .unwrap_or_else(|| panic!("a key is shown exactly once, in this response"))
            .to_owned()
    }

    /// Connect one `ViceVox` account on `network` (`tiktok`, `instagram` or `youtube`), as
    /// `POST /api/session/accounts/vicevox` would, and give the team a `ViceVox` connection when it
    /// has none. The key is sealed as the connect flow seals it, so the worker must open it the
    /// same way.
    pub fn connect_account(
        &self,
        workspace: WorkspaceId,
        network: &str,
        handle: &str,
    ) -> AccountId {
        let id = AccountId::generate(self.entropy.as_ref());
        let now = self.now();
        let remote_account_id = format!("remote-{network}-{handle}");
        let team = self
            .store
            .workspace_team(workspace)
            .unwrap_or_else(|| panic!("the workspace {workspace} must exist"));
        if self.store.vicevox_connection(team).is_none() {
            let key = looptake_providers::ApiKey::new(looptake_api::testing::FIXTURE_VICEVOX_KEY)
                .unwrap_or_else(|_| panic!("the fixture's key is not empty"));
            let credential = self
                .state
                .connector
                .api_key(team, &key)
                .unwrap_or_else(|error| panic!("the fixture's key must seal: {error}"));
            self.store.seed_vicevox(
                team,
                looptake_core::Connection {
                    state: looptake_core::ConnectionState::Connected(credential),
                    scopes: looptake_core::VICEVOX_SCOPES.map(str::to_owned).to_vec(),
                    organization: None,
                    connected_at: now,
                },
            );
        }
        self.remote_ids.lock().insert(id, remote_account_id.clone());
        self.store
            .put_account(looptake_db::accounts::SocialAccount {
                id,
                workspace_id: workspace,
                vicevox_platform: network.to_owned(),
                remote_account_id,
                handle: handle.to_owned(),
                display_name: Some(handle.to_owned()),
                avatar_url: None,
                owner_type: looptake_db::OwnerType::Brand,
                influencer_id: None,
                status: looptake_core::AccountStatus::Connected,
                connected_at: now,
                last_error: None,
                created_at: now,
                updated_at: now,
            });
        id
    }

    /// What [`Self::publisher`] published as one account [`Self::connect_account`] made, in order.
    #[must_use]
    pub fn publishes_to(&self, account: AccountId) -> Vec<looptake_providers::RecordedPublish> {
        let remote = self
            .remote_ids
            .lock()
            .get(&account)
            .cloned()
            .unwrap_or_else(|| panic!("{account} was not connected through this fixture"));
        self.publisher
            .publishes()
            .into_iter()
            .filter(|sent| sent.remote_id == remote)
            .collect()
    }

    /// Give a team `plan` for a month from now, as an operator's grant would. The plan's smallest
    /// seat count.
    pub fn give_plan(&self, team: TeamId, plan: looptake_core::PlanId) {
        use looptake_core::Clock as _;
        let now = self.clock.now();
        self.store.put_subscription(
            team,
            looptake_core::Subscription {
                plan,
                interval: looptake_core::Interval::Monthly,
                seats: plan.plan().seat_range().0,
                status: looptake_core::SubscriptionStatus::Active,
                source: looptake_core::Source::Grant,
                started_at: now,
                period_start: now,
                period_end: now + chrono::Duration::days(30),
                budget_override: None,
                parallel_jobs_override: None,
            },
        );
    }

    /// What the team's meter counts as used this period, in micro-USD: reservations included.
    #[must_use]
    pub fn used(&self, team: TeamId) -> i64 {
        self.store.usage_book(team).used
    }
}

impl Default for World {
    fn default() -> Self {
        Self::new()
    }
}

/// What a sign-up produced.
#[derive(Debug, Clone)]
pub struct Account {
    /// The session cookie's value.
    pub session: String,
    /// The team the sign-up created.
    pub team: TeamId,
    /// Its first workspace, when the sign-up carried a website.
    pub workspace: Option<WorkspaceId>,
}

impl Account {
    /// The workspace, or a panic naming what was missing.
    #[must_use]
    pub fn workspace(&self) -> WorkspaceId {
        self.workspace
            .unwrap_or_else(|| panic!("this sign-up carried a website and must have a workspace"))
    }
}

/// Whether every job in a run succeeded or was skipped. On failure, names which job died and why.
pub fn all_settled(reports: &[JobReport]) -> Result<(), String> {
    for report in reports {
        match &report.outcome {
            JobOutcome::Succeeded | JobOutcome::Skipped { .. } => {}
            other => {
                return Err(format!(
                    "`{}` ended as {other:?}: {}",
                    report.kind,
                    report.error.clone().unwrap_or_default()
                ));
            }
        }
    }
    Ok(())
}

/// A suggestion id out of a `GET`/`POST /generations` response.
#[must_use]
pub fn first_generation(reply: &Reply) -> GenerationId {
    reply.data()[0]["id"]
        .as_str()
        .and_then(|raw| raw.parse().ok())
        .unwrap_or_else(|| panic!("a generation id in {}", reply.body()))
}

/// A post id out of a `POST /posts` response.
#[must_use]
pub fn post_id(reply: &Reply) -> PostId {
    reply
        .id()
        .parse()
        .unwrap_or_else(|_| panic!("a post id in {}", reply.body()))
}

/// A content id out of a studio response.
#[must_use]
pub fn content_id(reply: &Reply) -> ContentId {
    reply.data()["contentId"]
        .as_str()
        .and_then(|raw| raw.parse().ok())
        .unwrap_or_else(|| panic!("a content id in {}", reply.body()))
}

/// A minimal but real ISO base media file: a `ftyp` brand, an `mvhd` stating the timescale and the
/// duration, and one video `trak` whose `tkhd` states the frame. The ingest reads these fields.
#[must_use]
pub fn mp4(seconds: u32, width: u32, height: u32) -> Vec<u8> {
    fn boxed(kind: [u8; 4], payload: &[u8]) -> Vec<u8> {
        let mut out = Vec::with_capacity(payload.len() + 8);
        let size = u32::try_from(payload.len() + 8).unwrap_or(u32::MAX);
        out.extend_from_slice(&size.to_be_bytes());
        out.extend_from_slice(&kind);
        out.extend_from_slice(payload);
        out
    }

    // version 0, then creation, modification, timescale, duration, then the fixed tail.
    let mut mvhd = vec![0, 0, 0, 0];
    mvhd.extend_from_slice(&[0; 8]);
    mvhd.extend_from_slice(&1_000_u32.to_be_bytes());
    mvhd.extend_from_slice(&seconds.saturating_mul(1_000).to_be_bytes());
    mvhd.extend_from_slice(&[0; 80]);

    // The dimensions are the last eight bytes of a `tkhd`, as 16.16 fixed point.
    let mut tkhd = vec![0, 0, 0, 0];
    tkhd.extend_from_slice(&[0; 72]);
    tkhd.extend_from_slice(&(width << 16).to_be_bytes());
    tkhd.extend_from_slice(&(height << 16).to_be_bytes());

    let mut moov = boxed(*b"mvhd", &mvhd);
    moov.extend_from_slice(&boxed(*b"trak", &boxed(*b"tkhd", &tkhd)));
    let mut out = boxed(*b"ftyp", b"isom\0\0\0\0isomiso2");
    out.extend_from_slice(&boxed(*b"moov", &moov));
    out
}

/// Give a team `plan` for a month from `at` in a real database, as an operator's grant does, and
/// return the terms its reservations are checked against.
///
/// # Panics
///
/// When the database refuses the grant: every assertion after it would be about a team on Free.
pub async fn grant_plan(
    db: &looptake_db::Db,
    team: TeamId,
    plan: looptake_core::PlanId,
    at: chrono::DateTime<chrono::Utc>,
) -> looptake_db::usage::Terms {
    let mut scope = db
        .scope(team)
        .await
        .unwrap_or_else(|error| panic!("a scope: {error}"));
    looptake_db::subscriptions::grant(
        &mut scope,
        &looptake_db::subscriptions::Grant {
            plan,
            seats: plan.plan().seat_range().0,
            until: at + chrono::Duration::days(30),
            budget_override: None,
            parallel_jobs_override: None,
            note: "end-to-end test".to_owned(),
        },
        at,
    )
    .await
    .unwrap_or_else(|error| panic!("the grant must land: {error}"));
    let loaded = looptake_db::subscriptions::load(&mut scope)
        .await
        .unwrap_or_else(|error| panic!("the plan reads back: {error}"));
    scope
        .commit()
        .await
        .unwrap_or_else(|error| panic!("commit: {error}"));
    looptake_db::usage::Terms::of(&loaded.allowance(looptake_core::BillingMode::Plans, at))
}

/// The terms a team on `plan` reserves against now, for a Postgres test that writes its
/// reservations through the store directly. Built from a grant that starts now; nothing is read.
#[must_use]
pub fn plan_terms(plan: looptake_core::PlanId) -> looptake_db::usage::Terms {
    let now = looptake_core::SystemClock.now();
    let subscription = looptake_core::Subscription {
        plan,
        interval: looptake_core::Interval::Monthly,
        seats: plan.plan().seat_range().0,
        status: looptake_core::SubscriptionStatus::Active,
        source: looptake_core::Source::Grant,
        started_at: now,
        period_start: now,
        period_end: now + chrono::Duration::days(30),
        budget_override: None,
        parallel_jobs_override: None,
    };
    looptake_db::usage::Terms::of(&looptake_core::Allowance::of(
        looptake_core::BillingMode::Plans,
        Some(&subscription),
        now,
        now,
    ))
}
