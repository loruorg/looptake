//! The fixture every consumer test drives: a whole worker with nothing real behind it.
//!
//! [`Harness::new`] builds a [`WorkerContext`] with every fake reachable, so each test changes
//! only what it is about. Deterministic: a [`FixedClock`] moved only by the [`RecordingSleeper`],
//! [`SeededEntropy`] for ids and jitter, and no network.

use std::sync::Arc;

use chrono::{DateTime, TimeDelta, Utc};
use looptake_core::{
    AccountId, AutomationId, AutomationStatus, BrandContext, Cadence, ContentAngle, ContentId,
    Deck, FixedClock, Format, Palette, Platform, PostId, Ratio, SeededEntropy, TeamId, WorkspaceId,
};
use looptake_providers::{
    FakeChatProvider, FakePlatform, FakeRemoteMedia, FakeSite, FakeSpeechProvider,
    FakeVideoProvider, FakeWebhookSender,
};
use looptake_render::{FontSet, MediaError, MediaSource, NullEncoder};
use looptake_storage::MemoryStore as MemoryObjects;
use uuid::Uuid;

use crate::backoff::Backoff;
use crate::config::WorkerConfig;
use crate::context::WorkerContext;
use crate::memory::{FakeTrendFeed, MemoryStore};
use crate::sleep::RecordingSleeper;

/// The instant every test starts at. A round number somebody can write in an assertion.
pub(crate) const EPOCH: &str = "2026-03-01T09:00:00Z";

/// Everything a test needs to reach.
pub(crate) struct Harness {
    /// The context handed to every consumer.
    pub(crate) context: WorkerContext,
    /// The store behind every database port.
    pub(crate) store: Arc<MemoryStore>,
    /// The clock, which only moves when something sleeps.
    pub(crate) clock: Arc<FixedClock>,
    /// Every wait, recorded.
    pub(crate) sleeper: Arc<RecordingSleeper>,
    /// The bucket.
    pub(crate) objects: Arc<MemoryObjects>,
    /// The `ViceVox` fake every post goes out through. Its accounts are on TikTok.
    pub(crate) publisher: Arc<FakePlatform>,
    /// The model.
    pub(crate) chat: Arc<FakeChatProvider>,
    /// The video provider every Studio format goes through.
    pub(crate) video: Arc<FakeVideoProvider>,
    /// The voice catalogue the influencer preview picks from.
    pub(crate) speech: Arc<FakeSpeechProvider>,
    /// Stills for prompt-first videos.
    pub(crate) image: Arc<looptake_providers::FakeImageProvider>,
    /// The trend feed.
    pub(crate) feed: Arc<FakeTrendFeed>,
    /// Where webhook deliveries land, and what they were answered with.
    pub(crate) sender: Arc<FakeWebhookSender>,
    /// Every email accepted.
    pub(crate) mailer: Arc<looptake_providers::FakeMailer>,
    /// Where deck images and probed assets are fetched from.
    pub(crate) media: Arc<SharedMedia>,
    /// Where a customer-supplied media URL is fetched from, offline.
    pub(crate) remote_media: Arc<FakeRemoteMedia>,
    /// Remix source links.
    pub(crate) sources: Arc<looptake_providers::FakeSourceResolver>,
    /// Scripted transcripts.
    pub(crate) transcriber: Arc<looptake_providers::FakeTranscriber>,
    /// The clip tool; reports a 150 s source.
    pub(crate) clipper: Arc<looptake_render::FakeClipTool>,
    /// Background music.
    pub(crate) music: Arc<looptake_providers::FakeMusic>,
    /// Every catalog model, for the Lab.
    pub(crate) lab: Arc<looptake_providers::FakeLab>,
}

/// A media source a running test can add to (`MemoryMedia` cannot be changed once handed to
/// the context).
#[derive(Debug, Default)]
pub(crate) struct SharedMedia {
    objects: std::sync::Mutex<std::collections::BTreeMap<String, Vec<u8>>>,
}

impl SharedMedia {
    /// Store bytes under a source string.
    pub(crate) fn insert(&self, src: &str, bytes: impl Into<Vec<u8>>) {
        self.objects
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .insert(src.to_owned(), bytes.into());
    }
}

#[async_trait::async_trait]
impl MediaSource for SharedMedia {
    async fn fetch(&self, src: &str) -> Result<Vec<u8>, MediaError> {
        self.objects
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .get(src)
            .cloned()
            .ok_or_else(|| MediaError::NotFound {
                src: src.to_owned(),
            })
    }
}

impl Harness {
    /// A worker with empty stores, frozen at [`EPOCH`].
    #[must_use]
    pub(crate) fn new() -> Self {
        let clock = Arc::new(
            FixedClock::parse(EPOCH).unwrap_or_else(|_| FixedClock::new(DateTime::UNIX_EPOCH)),
        );
        let entropy = Arc::new(SeededEntropy::for_tests(20_260_301));
        let sleeper = Arc::new(RecordingSleeper::advancing(Arc::clone(&clock)));
        let store = Arc::new(MemoryStore::new(Arc::clone(&clock) as _));
        let objects = Arc::new(MemoryObjects::new(Arc::clone(&clock) as _));
        // The file every `PostSeed::ready` post publishes. The in-memory store never waits, so
        // blocking on it here is immediate.
        let video = looptake_storage::StorageKey::parse(crate::memory::SEEDED_VIDEO_KEY)
            .unwrap_or_else(|error| panic!("the seeded video key must parse: {error}"));
        futures::executor::block_on(looptake_storage::ObjectStore::put(
            objects.as_ref(),
            &video,
            bytes::Bytes::from_static(b"an mp4"),
            &looptake_storage::PutOptions::for_key(&video),
        ))
        .unwrap_or_else(|error| panic!("the seeded video must store: {error}"));

        let publisher = Arc::new(FakePlatform::new().with_clock(Arc::clone(&clock) as _));

        let chat = Arc::new(FakeChatProvider::new());
        // One poll before ready, so the studio poll loop is exercised.
        let video = Arc::new(FakeVideoProvider::new(1));
        let speech = Arc::new(FakeSpeechProvider::new());
        let image = Arc::new(looptake_providers::FakeImageProvider::new());
        let media = Arc::new(SharedMedia::default());
        // Runs the same format allowlist as the guarded fetcher.
        let remote_media = Arc::new(FakeRemoteMedia::new());
        let feed = Arc::new(FakeTrendFeed::new());
        let sender = Arc::new(FakeWebhookSender::new());
        let mailer = Arc::new(looptake_providers::FakeMailer::new());
        let sources = Arc::new(looptake_providers::FakeSourceResolver::new());
        let transcriber = Arc::new(looptake_providers::FakeTranscriber::new());
        let clipper = Arc::new(looptake_render::FakeClipTool::new(150_000));
        let music = Arc::new(looptake_providers::FakeMusic::new());
        let lab = Arc::new(looptake_providers::FakeLab::new(1));

        let config = WorkerConfig::new(entropy.as_ref()).with_worker_id("worker-under-test");

        let context = WorkerContext {
            config,
            clock: Arc::clone(&clock) as _,
            entropy: entropy as _,
            sleeper: Arc::clone(&sleeper) as _,
            backoff: Backoff::new(),
            publish_backoff: Backoff::with(
                std::time::Duration::from_secs(2),
                std::time::Duration::from_secs(30),
            ),
            queue: Arc::clone(&store) as _,
            content: Arc::clone(&store) as _,
            creations: Arc::clone(&store) as _,
            lab: Arc::clone(&store) as _,
            chains: Arc::clone(&store) as _,
            productions: Arc::clone(&store) as _,
            posts: Arc::clone(&store) as _,
            accounts: Arc::clone(&store) as _,
            usage: Arc::clone(&store) as _,
            automations: Arc::clone(&store) as _,
            brand: Arc::clone(&store) as _,
            influencers: Arc::clone(&store) as _,
            assets: Arc::clone(&store) as _,
            trends: Arc::clone(&store) as _,
            sessions: Arc::clone(&store) as _,
            webhooks: Arc::clone(&store) as _,
            notify: Arc::clone(&store) as _,
            brand_kits: Arc::clone(&store) as _,
            elements: Arc::clone(&store) as _,
            feed: Arc::clone(&feed) as _,
            publisher: Arc::clone(&publisher) as _,
            webhook_sender: Arc::clone(&sender) as _,
            mailer: Arc::clone(&mailer) as _,
            chat: Arc::clone(&chat) as _,
            site: Arc::new(FakeSite::new()),
            video: Arc::clone(&video) as _,
            image: Arc::clone(&image) as _,
            lab_models: Arc::clone(&lab) as _,
            models: Arc::new(looptake_providers::PreferredModels),
            router: None,
            speech: Arc::clone(&speech) as _,
            objects: Arc::clone(&objects) as _,
            // No `ffmpeg` here: the null encoder consumes every rasterised frame, so the render
            // path still runs end to end.
            encoder: Arc::new(NullEncoder::new().without_frame_hashes()),
            fonts: Arc::new(FontSet::embedded().unwrap_or_else(|error| {
                panic!(
                    "the embedded fonts must parse for any render test to mean anything: {error}"
                )
            })),
            media: Arc::clone(&media) as _,
            remote_media: Arc::clone(&remote_media) as _,
            sources: Arc::clone(&sources) as _,
            transcriber: Arc::clone(&transcriber) as _,
            clipper: Arc::clone(&clipper) as _,
            music: Arc::clone(&music) as _,
            // Ten seconds of solid frames, so a deck with a clip renders end to end.
            footage: Arc::new(looptake_render::FakeFootage::new(300)),
        };

        Self {
            context,
            store,
            clock,
            sleeper,
            objects,
            publisher,
            chat,
            video,
            speech,
            image,
            feed,
            sender,
            mailer,
            media,
            remote_media,
            sources,
            transcriber,
            clipper,
            music,
            lab,
        }
    }

    /// The same harness with its configuration adjusted through the real [`WorkerConfig`]
    /// builders, so tests get production's clamps.
    #[must_use]
    pub(crate) fn with_config(mutate: impl FnOnce(WorkerConfig) -> WorkerConfig) -> Self {
        let mut harness = Self::new();
        harness.context.config = mutate(harness.context.config.clone());
        harness
    }

    /// A worker over this harness, with a fresh stop signal.
    #[must_use]
    pub(crate) fn worker(&self) -> crate::runtime::Worker {
        crate::runtime::Worker::new(self.context.clone(), crate::runtime::Shutdown::new())
    }

    /// Every object in the bucket except the video every seeded post publishes, which
    /// [`Harness::new`] stored.
    #[must_use]
    pub(crate) fn stored(&self) -> Vec<String> {
        self.objects
            .paths()
            .into_iter()
            .filter(|path| path != crate::memory::SEEDED_VIDEO_KEY)
            .collect()
    }

    /// Move time forward without anything having waited.
    pub(crate) fn advance(&self, by: TimeDelta) {
        self.clock.advance(by);
    }

    /// The current instant.
    #[must_use]
    pub(crate) fn now(&self) -> DateTime<Utc> {
        looptake_core::Clock::now(self.clock.as_ref())
    }

    /// Put [`team`] on `billing`.
    pub(crate) fn bill(&self, billing: Billing) {
        if billing == Billing::Off {
            return;
        }
        self.store.seed_team(team(), self.now());
        if billing == Billing::Paid {
            self.store.set_subscription(
                team(),
                looptake_core::Subscription {
                    plan: looptake_core::PlanId::Plus,
                    interval: looptake_core::Interval::Monthly,
                    seats: 1,
                    status: looptake_core::SubscriptionStatus::Active,
                    source: looptake_core::Source::Grant,
                    started_at: self.now(),
                    period_start: self.now(),
                    period_end: self.now() + TimeDelta::days(30),
                    budget_override: None,
                    parallel_jobs_override: None,
                },
            );
        }
    }
}

/// How a test's team pays, for what a plan switches on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Billing {
    /// A server without Stripe: no plans. The team is not seeded.
    Off,
    /// Billing on, no subscription.
    Free,
    /// Billing on, a Plus subscription.
    Paid,
}

impl Billing {
    pub(crate) const ALL: [Self; 3] = [Self::Off, Self::Free, Self::Paid];
}

impl Default for Harness {
    fn default() -> Self {
        Self::new()
    }
}

/// A job as a worker sees it after claiming: running, leased by the harness's worker, first attempt.
/// Built directly; claiming is [`crate::runtime`]'s subject.
#[must_use]
pub(crate) fn job(
    kind: crate::jobs::JobKind,
    team: Option<TeamId>,
    payload: serde_json::Value,
) -> looptake_db::jobs::Job {
    let at = DateTime::parse_from_rfc3339(EPOCH)
        .map_or(DateTime::UNIX_EPOCH, |value| value.with_timezone(&Utc));
    looptake_db::jobs::Job {
        id: looptake_core::JobId::from_uuid(Uuid::from_u128(0x900)),
        team_id: team,
        workspace_id: Some(workspace()),
        kind: kind.as_str().to_owned(),
        payload,
        status: looptake_db::JobStatus::Running,
        priority: 100,
        run_at: at,
        attempts: 1,
        max_attempts: looptake_db::jobs::DEFAULT_MAX_ATTEMPTS,
        locked_by: Some("worker-under-test".to_owned()),
        locked_at: Some(at),
        lease_expires_at: Some(at + TimeDelta::seconds(60)),
        last_error: None,
        result: None,
        finished_at: None,
        dedupe_key: None,
        created_at: at,
        updated_at: at,
    }
}

// ---------------------------------------------------------------------------------------------
// Stable ids. Written as small integers so a failing assertion prints something readable.
// ---------------------------------------------------------------------------------------------

/// The tenant every fixture belongs to.
#[must_use]
pub(crate) fn team() -> TeamId {
    TeamId::from_uuid(Uuid::from_u128(0x01))
}

/// A second tenant, for the cross-tenant tests.
#[must_use]
pub(crate) fn other_team() -> TeamId {
    TeamId::from_uuid(Uuid::from_u128(0x02))
}

/// The workspace every fixture belongs to.
#[must_use]
pub(crate) fn workspace() -> WorkspaceId {
    WorkspaceId::from_uuid(Uuid::from_u128(0x10))
}

/// A second brand in the same team, for the tests about workspace-scoped subscriptions.
#[must_use]
pub(crate) fn other_workspace() -> WorkspaceId {
    WorkspaceId::from_uuid(Uuid::from_u128(0x11))
}

/// A content id.
#[must_use]
pub(crate) fn content_id(n: u128) -> ContentId {
    ContentId::from_uuid(Uuid::from_u128(0x100 + n))
}

/// A post id.
#[must_use]
pub(crate) fn post_id(n: u128) -> PostId {
    PostId::from_uuid(Uuid::from_u128(0x200 + n))
}

/// A post-target row id.
#[must_use]
pub(crate) fn target_id(n: u128) -> Uuid {
    Uuid::from_u128(0x300 + n)
}

/// A connected-account id.
#[must_use]
pub(crate) fn account_id(n: u128) -> AccountId {
    AccountId::from_uuid(Uuid::from_u128(0x400 + n))
}

/// An automation id.
#[must_use]
pub(crate) fn automation_id(n: u128) -> AutomationId {
    AutomationId::from_uuid(Uuid::from_u128(0x500 + n))
}

// ---------------------------------------------------------------------------------------------
// Domain fixtures.
// ---------------------------------------------------------------------------------------------

/// A deck that `Deck::validate` accepts: one second at `MIN_FPS` (24), so it renders quickly.
#[must_use]
pub(crate) fn deck() -> Deck {
    Deck::new(Ratio::R9x16, 1_000, looptake_core::MIN_FPS)
}

/// A brand context that passes `BrandContext::validate`.
#[must_use]
pub(crate) fn brand(refreshed_at: DateTime<Utc>) -> BrandContext {
    BrandContext {
        workspace_id: workspace(),
        identity: "Looptake turns a website into a daily content engine".to_owned(),
        audience: "Founders shipping a product alone".to_owned(),
        tone: "Direct, concrete, no hype".to_owned(),
        value_props: vec![
            "Paste a URL and get a week of posts".to_owned(),
            "Publishes to TikTok, Reels and Shorts on a schedule".to_owned(),
        ],
        content_angles: vec![
            ContentAngle {
                title: "Marketing that ships while you build".to_owned(),
                premise: "Founders stop posting because posting is a second job".to_owned(),
                proof: "One URL produces a month of scheduled posts".to_owned(),
                audience_pain: "No time to write content every day".to_owned(),
            },
            ContentAngle {
                title: "Your site already wrote the script".to_owned(),
                premise: "The copy that converts on a landing page converts in a video".to_owned(),
                proof: "Every suggestion quotes a sentence from the site".to_owned(),
                audience_pain: "Staring at an empty editor".to_owned(),
            },
        ],
        keywords: vec!["short form".to_owned(), "automation".to_owned()],
        competitors: vec!["clipforge".to_owned()],
        palette: Palette::looptake(),
        logo_url: None,
        source_url: "https://looptake.com/".to_owned(),
        refreshed_at,
    }
}

/// A cadence: one post a day at 09:00 UTC for three days, starting `on`.
#[must_use]
pub(crate) fn cadence(on: chrono::NaiveDate) -> Cadence {
    Cadence {
        posts_per_day: 1,
        days: 3,
        start_date: on,
        times: vec![chrono::NaiveTime::from_hms_opt(9, 0, 0).unwrap_or_default()],
        timezone: chrono_tz::UTC,
    }
}

/// An automation in `draft`, ready to generate.
#[must_use]
pub(crate) fn automation(
    id: AutomationId,
    on: chrono::NaiveDate,
) -> crate::ports::AutomationSubject {
    crate::ports::AutomationSubject {
        id,
        workspace_id: workspace(),
        status: AutomationStatus::Draft,
        // `MemoryStore::load` overwrites this from its archived set; tests archive a workspace.
        workspace_archived: false,
        cadence: cadence(on),
        prompt: None,
        format: Some(Format::Slideshow),
        max_posts: 3,
        networks: vec![Platform::TikTok],
        accounts: vec![account_id(1)],
        timezone: "UTC".to_owned(),
        declarations: looptake_core::Declarations::default(),
        // A `draft` has no horizon yet; the generator writes it.
        scheduled_through: None,
    }
}
