//! Looptake's domain model: the types, invariants and state machines every other crate is written
//! against.
//!
//! No I/O and no `async`: everything is a pure function of its arguments, so domain rules are
//! testable without fixtures and shared by the API, worker and CLI. Time and randomness come in
//! through [`Clock`] and [`Entropy`]; [`crate::clock`] is the only module allowed the ambient ones.
//!
//! Conventions: money and usage are `i64`, never floats. Observable serialisations (hashes,
//! fingerprints, introspection) use a defined order, never `HashMap` order. No `unwrap` outside
//! `#[cfg(test)]`. Wire strings are written once, in the owning module, and derives are tested
//! against them.

pub mod brand;
pub mod brand_kit;
pub mod catalog;
pub mod chain;
pub mod clip_tools;
pub mod clock;
pub mod consent;
pub mod deck;
pub mod element;
pub mod error;
pub mod format;
pub mod idempotency;
pub mod ids;
pub mod image_tools;
pub mod lab;
pub mod language;
pub mod limits;
pub mod llm;
pub mod period;
pub mod plan;
pub mod platform;
pub mod production;
pub mod providers;
pub mod safety;
pub mod schedule;
pub mod scope;
pub mod speech;
pub mod state;
pub mod subscription;
pub mod subtitles;
pub mod trend;
pub mod usage;
pub mod vicevox;

pub use brand::{BRAND_CONTEXT_MAX_AGE_DAYS, BrandContext, BrandError, ContentAngle, Palette};
pub use brand_kit::{BrandKit, BrandKitError, CaptionKit, CaptionPlacement, OutroKit};
pub use catalog::{
    Catalog, CatalogModel, ModelKind, QuoteInput, UnknownModelKind, provider_usd, quote_micros,
};
pub use clock::{Clock, Entropy, FixedClock, OsEntropy, SeededEntropy, SystemClock};
pub use consent::{
    ArtefactKind, ConsentAction, ConsentStatus, INFLUENCER_CREATED_ACTION,
    INFLUENCER_DELETED_ACTION, SubjectKind, UnknownConsentValue,
};
pub use deck::{
    Align, Audio, Background, CaptionStyle, Captions, DECK_VERSION, Deck, DeckError, Enter,
    EnterKind, Exit, ExitKind, Fit, FontFamily, GROUND_COLOR, MAX_DECK_DURATION_MS, MAX_FPS,
    MIN_FPS, Media, Motion, Overlay, RECT_TOLERANCE, Ratio, Rect, Shadow, Slide, TextBox,
    TextStyle, TextTransform, Transition, TransitionKind, UnknownRatio, Watermark, is_hex_color,
};
pub use element::{
    ElementBody, ElementError, ElementImage, ElementKind, ElementVoice, Handle, View,
};
pub use error::{ApiErrorType, CoreError, UnknownApiErrorType};
pub use format::{Format, UnknownFormat};
pub use idempotency::{canonical_json, fingerprint};
pub use ids::{
    AccountId, ApiKeyId, AssetId, AutomationId, ContentId, ElementId, GenerationId, IdParseError,
    InfluencerId, JobId, PostId, TeamId, TrendId, UserId, VideoId, WorkspaceId, stable_uuid,
    uuid_v4,
};
pub use lab::{LabKind, UnknownLabKind};
pub use language::Language;
pub use limits::{LIMITS, Limits, Quota, Resolution};
pub use llm::{
    ChatMessage, ChatRequest, ChatRequestError, ChatRole, ChatSchema, ChatTask, UnknownChatTask,
};
pub use period::BillingPeriod;
pub use plan::{
    DEFAULT_CLIP_MODEL, DEFAULT_PICTURE_MODEL, Features, Interval, PLANS, Plan, PlanId, Pricing,
    REFERENCE_JOBS, ReferenceJob, UnknownPlan,
};
pub use platform::{
    ACCOUNT_NETWORKS, CopyOverride, Declarations, NetworkLimits, Platform, PlatformViolation,
    PublishingConstraints, UnknownPlatform, Visibility, body_text,
};
pub use providers::{
    Capability, ConnectionId, ConnectionRecord, ConnectionScope, ConnectionSource,
    CustomModelRecord, ModelRole, ProviderConfig, ProviderKind, RouteRecord, UnknownModelRole,
    UnknownProviderKind,
};
pub use safety::{
    SafetyFinding, SafetyOrigin, SafetyReview, SafetyRule, SafetySeverity, SafetyVerdict,
    UnknownSafetyRule, UnknownSafetyVerdict,
};
pub use schedule::{Cadence, CadenceError, MAX_CADENCE_DAYS, MAX_CADENCE_SLOTS, MAX_POSTS_PER_DAY};
pub use scope::{OAuthScope, Scope, ScopeParseError, ScopeSet};
pub use speech::{TimingError, WordTiming, validate_timings};
pub use state::{
    AccountStatus, ApprovalStatus, AutomationStatus, GenerationStatus, IllegalTransition,
    PostStatus, RenderStatus, StateMachine, UnknownState, VideoStatus,
};
pub use subscription::{
    Allowance, BillingMode, Entitlement, PAST_DUE_GRACE_DAYS, Purchase, Rollover, Source,
    Status as SubscriptionStatus, Subscription,
};
pub use trend::{Trend, TrendKind, UnknownTrendKind, fold_title};
pub use usage::{
    Ceiling, Credits, Estimate, Lane, MICROS_PER_CREDIT, MICROS_PER_USD, Meter, OverLimit,
    PROVIDER_FEE_PERMILLE, TTS_BILLING_SECONDS, UnknownUsageKind, UsageKind, charge_micros,
    credits_for, hold_for, micros_for_usd, price_credits, real_cost, usd_of, whole_credits,
};
pub use vicevox::{
    Connection, ConnectionMethod, ConnectionState, Credential, OAuthClient, OAuthGrant,
    SealedToken, VICEVOX_POSTING_SCOPES, VICEVOX_SCOPES,
};
