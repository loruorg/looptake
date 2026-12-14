//! Everything a consumer is handed, in one value.
//!
//! Every field is an `Arc<dyn Trait>` chosen at start-up in `main.rs`; nothing is looked up by
//! name. Tests build it with [`MemoryStore`](crate::memory::MemoryStore) and provider fakes, so
//! the pipeline runs with no network, database or `ffmpeg`.

use std::fmt;
use std::sync::Arc;

use chrono::{DateTime, Utc};
use looptake_core::{Clock, Entropy};
use looptake_providers::{
    ChatProvider, ImageProvider, Mailer, RemoteMedia, SiteSource, SocialPlatform, SpeechProvider,
    VideoProvider, WebhookSender,
};
use looptake_render::{Encoder, FontSet, MediaSource};
use looptake_storage::ObjectStore;
use uuid::Uuid;

use crate::backoff::Backoff;
use crate::config::WorkerConfig;
use crate::ports::{
    AccountStore, AssetStore, AutomationStore, BrandStore, ContentStore, InfluencerStore, JobQueue,
    PostStore, SessionStore, TrendFeed, TrendStore, UsageStore, WebhookStore,
};
use crate::sleep::Sleeper;

/// Everything the consumers share.
///
/// Cloning is cheap — every field is an `Arc` or a small value — so a job can be spawned with its
/// own handle without any of it being rebuilt.
#[derive(Clone)]
pub struct WorkerContext {
    /// This process's settings.
    pub config: WorkerConfig,
    /// The only way time enters.
    pub clock: Arc<dyn Clock>,
    /// The only way randomness enters.
    pub entropy: Arc<dyn Entropy>,
    /// The only way this crate waits.
    pub sleeper: Arc<dyn Sleeper>,
    /// The retry schedule for failed jobs.
    pub backoff: Backoff,
    /// The retry schedule for polling an in-flight publish. Shorter and tighter than
    /// [`Self::backoff`]: this is waiting on a transcoder, not on a recovery.
    pub publish_backoff: Backoff,

    /// The queue itself.
    pub queue: Arc<dyn JobQueue>,
    /// Content rows.
    pub content: Arc<dyn ContentStore>,
    /// Prompt-first videos.
    pub creations: Arc<dyn crate::ports::CreationStore>,
    /// Lab items.
    pub lab: Arc<dyn crate::ports::LabStore>,
    /// Lab plans.
    pub chains: Arc<dyn crate::ports::ChainStore>,
    pub productions: Arc<dyn crate::ports::ProductionStore>,
    /// Posts and their targets.
    pub posts: Arc<dyn PostStore>,
    /// Connected accounts.
    pub accounts: Arc<dyn AccountStore>,
    /// The usage meter and ledger.
    pub usage: Arc<dyn UsageStore>,
    /// Automations and the suggestions they produce.
    pub automations: Arc<dyn AutomationStore>,
    /// Where a derived brand context is written.
    pub brand: Arc<dyn BrandStore>,
    /// AI presenters and their videos.
    pub influencers: Arc<dyn InfluencerStore>,
    /// The workspace media library.
    pub assets: Arc<dyn AssetStore>,
    /// The trend library.
    pub trends: Arc<dyn TrendStore>,
    /// Session retention only: a delete and no read (see [`SessionStore`]).
    pub sessions: Arc<dyn SessionStore>,
    /// Webhook subscriptions and their delivery history.
    pub webhooks: Arc<dyn WebhookStore>,
    pub notify: Arc<dyn crate::ports::NotifyStore>,
    pub brand_kits: Arc<dyn crate::ports::BrandKitStore>,
    pub elements: Arc<dyn crate::ports::ElementWriter>,
    /// Where trend readings come from.
    pub feed: Arc<dyn TrendFeed>,

    /// Publishes every post and reads its numbers: `ViceVox`.
    pub publisher: Arc<dyn SocialPlatform>,
    /// Posts signed events to a customer's server, behind the guard in
    /// `looptake_providers::webhook`.
    pub webhook_sender: Arc<dyn WebhookSender>,
    pub mailer: Arc<dyn Mailer>,
    /// The model, for automation generation.
    pub chat: Arc<dyn ChatProvider>,
    /// Where a website is read from, for the brand analysis.
    pub site: Arc<dyn SiteSource>,
    /// Where Studio formats are rendered. Each call uses the plan's budget, so the job must never submit
    /// the same work twice.
    pub video: Arc<dyn VideoProvider>,
    /// Stills for prompt-first videos.
    pub image: Arc<dyn ImageProvider>,
    /// Every catalog model, for the Lab. Each call costs money, so a video job is never submitted
    /// twice.
    pub lab_models: Arc<dyn looptake_providers::LabProvider>,
    /// The model each role runs on: the admin's choice, else the first that a provider serves.
    pub models: Arc<dyn looptake_providers::ModelChoice>,
    /// The provider router behind the model ports above, when they are the real ones. A job runs
    /// with them scoped to its team ([`Self::for_team`]); tests leave it `None` and use fakes.
    pub router: Option<Arc<looptake_providers::Router>>,
    /// Speech, and the voice catalogue the influencer preview picks a `voice_id` from.
    pub speech: Arc<dyn SpeechProvider>,
    /// Fetches customer-supplied media URLs, behind the SSRF guard. Not [`Self::media`], which
    /// reads the renderer's local cache.
    pub remote_media: Arc<dyn RemoteMedia>,
    /// Reads a remix source link's metadata.
    pub sources: Arc<dyn looptake_providers::SourceResolver>,
    /// Timed speech to text, for clipping.
    pub transcriber: Arc<dyn looptake_providers::Transcriber>,
    /// Cuts and reframes clips, and mixes music.
    pub clipper: Arc<dyn looptake_render::ClipTool>,
    /// Background music.
    pub music: Arc<dyn looptake_providers::MusicProvider>,
    /// The bucket.
    pub objects: Arc<dyn ObjectStore>,
    /// The video encoder.
    pub encoder: Arc<dyn Encoder>,
    /// The three faces, parsed once.
    pub fonts: Arc<FontSet>,
    /// Where a deck's image bytes come from.
    pub media: Arc<dyn MediaSource>,
    /// Decodes the frames of a deck's clip media.
    pub footage: Arc<dyn looptake_render::FootageDecoder>,
}

impl fmt::Debug for WorkerContext {
    /// Hand-written: half these fields are `dyn` traits with no `Debug`, and the useful part of a
    /// worker context in a log line is which worker it is and what it will claim.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("WorkerContext")
            .field("worker_id", &self.config.worker_id())
            .field("lease", &self.config.lease())
            .field("kinds", &self.config.kinds())
            .finish_non_exhaustive()
    }
}

impl WorkerContext {
    /// This context with every model port seen from `team`: its own provider keys first, then
    /// the instance's. Unchanged when the ports are not the router's (tests).
    #[must_use]
    pub fn for_team(&self, team: looptake_core::TeamId) -> Self {
        let Some(router) = &self.router else {
            return self.clone();
        };
        let gateway = Arc::new(looptake_providers::Gateway::new(
            Arc::clone(router),
            Some(team),
        ));
        Self {
            chat: Arc::clone(&gateway) as _,
            image: Arc::clone(&gateway) as _,
            video: Arc::clone(&gateway) as _,
            speech: Arc::clone(&gateway) as _,
            lab_models: Arc::clone(&gateway) as _,
            transcriber: Arc::clone(&gateway) as _,
            music: Arc::clone(&gateway) as _,
            models: gateway as _,
            ..self.clone()
        }
    }

    /// The current instant.
    #[must_use]
    pub fn now(&self) -> DateTime<Utc> {
        self.clock.now()
    }

    /// A fresh v4 UUID for a row this worker is about to write.
    #[must_use]
    pub fn uuid(&self) -> Uuid {
        looptake_core::uuid_v4(self.entropy.as_ref())
    }

    /// This worker's name, as it appears in `job_queue.locked_by`.
    #[must_use]
    pub fn worker_id(&self) -> &str {
        self.config.worker_id()
    }
}
