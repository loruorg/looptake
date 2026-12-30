//! Every outbound call Looptake makes: AI providers, website reading, media fetch, publishing
//! through `ViceVox`, email and webhooks.
//!
//! Shared rules: one failure taxonomy ([`ProviderError::releases_usage`] is the exact complement
//! of [`ProviderError::is_retriable`]), one transport ([`HttpTransport`]: deadline, bounded retry,
//! byte cap), and [`site::UrlGuard`] on every customer-chosen URL. Time and entropy are injected.

pub mod chat;
pub mod completions;
pub mod email;
pub mod error;
pub mod gateway;
pub mod http;
pub mod image;
pub mod lab;
pub mod lab_audio;
pub mod media;
pub mod music;
pub mod openrouter;
pub mod remix;
pub mod seal;
pub mod secret;
pub mod site;
pub mod social;
pub mod speech;
pub mod stripe;
pub mod traces;
pub mod transcribe;
pub mod trends;
pub mod turmite;
pub mod video;
pub mod webhook;

pub use chat::{
    ANTHROPIC_BASE_URL, ANTHROPIC_VERSION, AnthropicChat, ChatBackend, ChatCompletion,
    ChatProvider, FAKE_CALL_USD, FakeChatProvider, JsonCompletion, Metered, RecordedChat,
    TokenUsage, model_accepts_sampling,
};
pub use completions::{CompletionsChat, Dialect, OpenRouterChat};
pub use email::{
    CloudflareMailer, EmailMessage, FakeMailer, LogMailer, MailTransport, Mailer, SmtpMailer,
    looks_like_address,
};
pub use error::{BlockReason, ProviderError, ProviderResult};
pub use gateway::{Builder, Gateway, ModelChoice, PreferredModels, Router};
pub use http::{
    DEFAULT_MAX_RESPONSE_BYTES, DEFAULT_TIMEOUT, HttpResponse, HttpTransport, RetryPolicy,
    USER_AGENT, default_client_builder,
};
pub use image::{
    FakeImageProvider, GeneratedImage, ImageEditRequest, ImageProvider, ImageRequest, ImageSet,
};
pub use lab::{
    FAKE_MP3, FakeLab, LabImage, LabImages, LabJobState, LabJobStatus, LabProvider, LabReference,
    LabRequest, ReferenceKind,
};
pub use lab_audio::{
    LabAudio, LabTranscript, LabTranslation, MusicCall, PCM_RATE, SpeechCall, SpeechTurn,
    TranscribeCall, TranslateCall, TranslateLine, VoiceSample,
};
pub use media::{
    AudioType, FakeRemoteMedia, FetchedMedia, FetchedSound, MAX_MEDIA_BYTES, MEDIA_DEADLINE,
    MEDIA_REQUEST_TIMEOUT, MediaFetcher, MediaType, OwnMedia, RemoteMedia,
};
pub use music::{FakeMusic, MusicProvider};
pub use openrouter::{OpenRouter, decode_data_url, estimate_word_timings};
pub use remix::{
    FakeSourceResolver, HttpSourceResolver, SourceMeta, SourcePlatform, SourceResolver,
};
pub use seal::{APP_KEY_BYTES, AppKey, ENV_APP_KEY, SEAL_VERSION, SealPurpose, Sealer};
pub use secret::ApiKey;
pub use site::{
    AddressPolicy, CrawlLimits, CrawledPage, FakeResolver, FakeSite, Heading, MAX_CRAWL_BYTES,
    MAX_CRAWL_PAGES, PageExtract, Resolver, RobotsTxt, SiteCrawler, SiteFetcher, SiteSnapshot,
    SiteSource, SkippedUrl, SystemResolver, UrlGuard,
};
pub use social::{
    AccountCredentials, ConnectionError, ConnectionLock, ConnectionStore, Connector, FakePlatform,
    Identity, Insights, Interaction, MemoryConnections, NOT_CONNECTED, Privacy, PublishCopy,
    PublishHandle, PublishReceipt, PublishRequest, PublishState, PublishedPost, RECONNECT, REFUSED,
    RecordedPublish, SealedToken, SocialPlatform, StagedMedia, TikTokOptions, TokenAad, TokenVault,
    UNTITLED, UploadSource, ViceVox, ViceVoxOAuth, ViceVoxRegistration, derived_title,
};
pub use speech::{
    FakeSpeechProvider, MAX_SCRIPT_CHARS, SpeechOutput, SpeechProvider, SpeechRequest, Voice,
};
pub use stripe::{FakeStripe, PRODUCT_TAG, StripeApi, StripeCall, StripeError, StripeHttp};
pub use transcribe::{
    FakeTranscriber, TranscribeRequest, Transcriber, Transcript, TranscriptSegment,
};
pub use trends::{OpenRouterTrends, TrendReading};
pub use video::{
    FakeVideoProvider, ProviderJobId, VideoJobSpec, VideoJobState, VideoOutput, VideoProvider,
};
pub use webhook::{
    DELIVERY_HEADER, DELIVERY_TIMEOUT, EVENT_HEADER, FakeWebhookSender, HttpWebhookSender,
    MAX_RESPONSE_BYTES, SIGNATURE_HEADER, SIGNATURE_TOLERANCE, WebhookDelivery, WebhookResponse,
    WebhookSender, mac_hex, signature,
};
