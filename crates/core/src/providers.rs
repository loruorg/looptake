//! Who runs a model: provider connections, model routes and the default model for each role.
//!
//! A catalog id (`bytedance/seedance-2.0`) never changes. A [`ConnectionRecord`] is one configured
//! provider account. A [`RouteRecord`] is an admin's choice about one model on one connection:
//! its place in the order, an upstream id, or "off". The router in `looptake_providers` turns
//! these records into calls; this module holds only the shapes and the rules that need no I/O.

use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::catalog::{CatalogModel, ModelKind};
use crate::ids::TeamId;
use crate::llm::ChatTask;

/// What a provider can make. A model kind maps onto one of these.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Capability {
    Chat,
    Image,
    Video,
    Speech,
    Transcription,
    Music,
}

impl Capability {
    /// Every capability, in the order the settings screen lists them.
    pub const ALL: [Self; 6] = [
        Self::Chat,
        Self::Image,
        Self::Video,
        Self::Speech,
        Self::Transcription,
        Self::Music,
    ];

    /// The wire string.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Chat => "chat",
            Self::Image => "image",
            Self::Video => "video",
            Self::Speech => "speech",
            Self::Transcription => "transcription",
            Self::Music => "music",
        }
    }

    /// The capability a model kind needs. Edit, avatar and upscale models are video jobs.
    #[must_use]
    pub const fn of(kind: ModelKind) -> Self {
        match kind {
            ModelKind::Video | ModelKind::Edit | ModelKind::Avatar | ModelKind::Upscale => {
                Self::Video
            }
            ModelKind::Image => Self::Image,
            ModelKind::Speech => Self::Speech,
            ModelKind::Transcription => Self::Transcription,
            ModelKind::Music => Self::Music,
        }
    }
}

/// The kind of a provider connection: which adapter talks to it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProviderKind {
    /// Many models behind one key: chat, image, video, speech, transcription and music.
    #[serde(rename = "openrouter")]
    OpenRouter,
    /// fal's queue API: video, image and audio models.
    Fal,
    /// Replicate predictions.
    Replicate,
    /// A ComfyUI server, usually on the same network. Runs workflow templates.
    #[serde(rename = "comfyui")]
    ComfyUi,
    /// ElevenLabs: speech with timings, sound effects, music, voice clones and transcription.
    #[serde(rename = "elevenlabs")]
    ElevenLabs,
    /// BytePlus ModelArk: Seedance video and Seedream images.
    #[serde(rename = "modelark")]
    ModelArk,
    /// The Google Gemini API: images, Veo video, Lyria music and speech.
    Gemini,
    /// Anthropic's Messages API, for chat.
    Anthropic,
    /// Any server with the OpenAI API: OpenAI, xAI, Ollama, vLLM, LM Studio, a local speech
    /// server. Chat, speech, transcription and images.
    #[serde(rename = "openai_compatible")]
    OpenAiCompatible,
    /// Looptake Cloud: a self-hosted instance runs jobs on a Cloud team's plan.
    LooptakeCloud,
}

/// Whether a kind needs an API key.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyRule {
    Required,
    Optional,
}

impl ProviderKind {
    /// Every kind, in the order the settings screen offers them.
    pub const ALL: [Self; 10] = [
        Self::OpenRouter,
        Self::Fal,
        Self::Replicate,
        Self::ComfyUi,
        Self::ElevenLabs,
        Self::ModelArk,
        Self::Gemini,
        Self::Anthropic,
        Self::OpenAiCompatible,
        Self::LooptakeCloud,
    ];

    /// The wire string.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::OpenRouter => "openrouter",
            Self::Fal => "fal",
            Self::Replicate => "replicate",
            Self::ComfyUi => "comfyui",
            Self::ElevenLabs => "elevenlabs",
            Self::ModelArk => "modelark",
            Self::Gemini => "gemini",
            Self::Anthropic => "anthropic",
            Self::OpenAiCompatible => "openai_compatible",
            Self::LooptakeCloud => "looptake_cloud",
        }
    }

    /// The name people know it by.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::OpenRouter => "OpenRouter",
            Self::Fal => "fal",
            Self::Replicate => "Replicate",
            Self::ComfyUi => "ComfyUI",
            Self::ElevenLabs => "ElevenLabs",
            Self::ModelArk => "BytePlus ModelArk",
            Self::Gemini => "Google Gemini API",
            Self::Anthropic => "Anthropic",
            Self::OpenAiCompatible => "OpenAI-compatible",
            Self::LooptakeCloud => "Looptake Cloud",
        }
    }

    /// The base URL used when the connection names none. `None`: the admin must give one.
    #[must_use]
    pub const fn default_base_url(self) -> Option<&'static str> {
        match self {
            Self::OpenRouter => Some("https://openrouter.ai/api/v1"),
            Self::Fal => Some("https://queue.fal.run"),
            Self::Replicate => Some("https://api.replicate.com/v1"),
            Self::ElevenLabs => Some("https://api.elevenlabs.io"),
            Self::ModelArk => Some("https://ark.ap-southeast.bytepluses.com/api/v3"),
            Self::Gemini => Some("https://generativelanguage.googleapis.com/v1beta"),
            Self::Anthropic => Some("https://api.anthropic.com"),
            Self::LooptakeCloud => Some("https://looptake.com/api/v1"),
            Self::ComfyUi | Self::OpenAiCompatible => None,
        }
    }

    /// Whether the kind needs a key. A local ComfyUI or Ollama usually has none.
    #[must_use]
    pub const fn key_rule(self) -> KeyRule {
        match self {
            Self::ComfyUi | Self::OpenAiCompatible => KeyRule::Optional,
            _ => KeyRule::Required,
        }
    }

    /// Whether the base URL may point at a private address (a server on the same network).
    /// Only an instance admin can add such a connection; a team connection uses the default URL.
    #[must_use]
    pub const fn runs_locally(self) -> bool {
        matches!(self, Self::ComfyUi | Self::OpenAiCompatible)
    }

    /// What this kind can serve. A connection serves a subset: the models its routes name.
    #[must_use]
    pub const fn capabilities(self) -> &'static [Capability] {
        use Capability::{Chat, Image, Music, Speech, Transcription, Video};
        match self {
            Self::OpenRouter => &[Chat, Image, Video, Speech, Transcription, Music],
            Self::Fal | Self::Replicate | Self::LooptakeCloud => {
                &[Image, Video, Speech, Transcription, Music]
            }
            Self::ComfyUi | Self::ModelArk => &[Image, Video],
            Self::ElevenLabs => &[Speech, Transcription, Music],
            Self::Gemini => &[Chat, Image, Video, Speech, Music],
            Self::Anthropic => &[Chat],
            Self::OpenAiCompatible => &[Chat, Image, Speech, Transcription],
        }
    }

    /// Whether the kind can serve `capability`.
    #[must_use]
    pub fn serves(self, capability: Capability) -> bool {
        self.capabilities().contains(&capability)
    }

    /// Where an admin gets a key, for the settings screen and the docs.
    #[must_use]
    pub const fn key_url(self) -> Option<&'static str> {
        match self {
            Self::OpenRouter => Some("https://openrouter.ai/settings/keys"),
            Self::Fal => Some("https://fal.ai/dashboard/keys"),
            Self::Replicate => Some("https://replicate.com/account/api-tokens"),
            Self::ElevenLabs => Some("https://elevenlabs.io/app/settings/api-keys"),
            Self::ModelArk => {
                Some("https://console.byteplus.com/ark/region:ark+ap-southeast-1/apiKey")
            }
            Self::Gemini => Some("https://aistudio.google.com/apikey"),
            Self::Anthropic => Some("https://platform.claude.com/settings/keys"),
            Self::LooptakeCloud => Some("https://looptake.com/app/settings/developers"),
            Self::ComfyUi | Self::OpenAiCompatible => None,
        }
    }
}

impl fmt::Display for ProviderKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// A string that is not a provider kind.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("`{0}` is not a provider kind")]
pub struct UnknownProviderKind(pub String);

impl FromStr for ProviderKind {
    type Err = UnknownProviderKind;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::ALL
            .into_iter()
            .find(|kind| kind.as_str() == s)
            .ok_or_else(|| UnknownProviderKind(s.chars().take(64).collect()))
    }
}

/// One provider connection's id.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ConnectionId(Uuid);

impl ConnectionId {
    #[must_use]
    pub const fn from_uuid(id: Uuid) -> Self {
        Self(id)
    }

    #[must_use]
    pub const fn as_uuid(self) -> Uuid {
        self.0
    }
}

impl fmt::Display for ConnectionId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

impl FromStr for ConnectionId {
    type Err = uuid::Error;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Uuid::parse_str(s).map(Self)
    }
}

/// Who a connection belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "type", content = "team")]
pub enum ConnectionScope {
    /// Set up by the instance admin. Serves every team.
    Instance,
    /// A team's own key. Serves only that team, before the instance connections. A job that ran
    /// on one is paid by the team at the provider, so it is not counted against a plan.
    Team(TeamId),
}

impl ConnectionScope {
    /// The team, for a team connection.
    #[must_use]
    pub const fn team(self) -> Option<TeamId> {
        match self {
            Self::Instance => None,
            Self::Team(team) => Some(team),
        }
    }

    /// Whether `team` may use a connection with this scope.
    #[must_use]
    pub fn reaches(self, team: Option<TeamId>) -> bool {
        match self {
            Self::Instance => true,
            Self::Team(owner) => team == Some(owner),
        }
    }
}

/// Where a connection came from. One from the environment is shown read-only.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ConnectionSource {
    Settings,
    Environment,
}

impl ConnectionSource {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Settings => "settings",
            Self::Environment => "environment",
        }
    }
}

/// One provider connection as stored. The key is sealed; only the router opens it.
#[derive(Clone, PartialEq, Eq)]
pub struct ConnectionRecord {
    pub id: ConnectionId,
    pub scope: ConnectionScope,
    pub kind: ProviderKind,
    pub label: String,
    /// `None`: the kind's default.
    pub base_url: Option<String>,
    /// The sealed key, bound to the id, or `None` for a server with no key.
    pub secret_sealed: Option<Vec<u8>>,
    /// The last four characters of the key, for the settings screen.
    pub key_hint: Option<String>,
    /// Settings for the kind, checked by its adapter when the router loads.
    pub settings: serde_json::Value,
    pub enabled: bool,
    /// The connection's place in the default route order: lower runs first.
    pub position: i32,
    pub source: ConnectionSource,
}

impl fmt::Debug for ConnectionRecord {
    /// Hand-written so a sealed key never reaches a log.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ConnectionRecord")
            .field("id", &self.id)
            .field("scope", &self.scope)
            .field("kind", &self.kind)
            .field("label", &self.label)
            .field("base_url", &self.base_url)
            .field("enabled", &self.enabled)
            .field("position", &self.position)
            .finish_non_exhaustive()
    }
}

/// An admin's choice about one model on one connection. Without a record, a model a connection
/// serves runs there in the connection's position.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RouteRecord {
    pub model_id: String,
    pub connection_id: ConnectionId,
    /// Lower runs first. Overrides the connection's position for this model.
    pub priority: i32,
    /// The provider's own id for the model. `None`: the adapter's bundled id.
    pub upstream: Option<String>,
    pub enabled: bool,
}

/// The prefix of every custom model id, so it can never shadow a catalog id.
pub const CUSTOM_MODEL_PREFIX: &str = "custom/";

/// A model an admin added: a provider's model id mapped to a capability, with the catalog
/// fields that describe it. A ComfyUI workflow carries its template.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CustomModelRecord {
    pub connection_id: ConnectionId,
    /// The model as the catalog shows it. Its id starts with [`CUSTOM_MODEL_PREFIX`].
    pub model: CatalogModel,
    /// The provider's id for it (a chat model name, an endpoint).
    pub upstream: String,
    /// A ComfyUI workflow template, for a ComfyUI connection.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub template: Option<serde_json::Value>,
}

/// What the default model of a role is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ModelRole {
    /// Chat where a mistake is expensive: brand reading, safety review.
    ChatQuality,
    /// The main chat model: scripts, captions, plans.
    Chat,
    /// Chat where speed matters more: angle mining and the Lab's planner.
    ChatFast,
    /// The still behind a video's text.
    Image,
    /// A text-to-clip render.
    Video,
    /// Cutaways under the voice-over.
    Broll,
    /// A talking head.
    Avatar,
    /// A motion clone: a face driven by a reference clip.
    MotionClone,
    /// A video's voice-over.
    Speech,
    /// Clipping and captions.
    Transcription,
    /// Background music.
    Music,
}

impl ModelRole {
    pub const ALL: [Self; 11] = [
        Self::ChatQuality,
        Self::Chat,
        Self::ChatFast,
        Self::Image,
        Self::Video,
        Self::Broll,
        Self::Avatar,
        Self::MotionClone,
        Self::Speech,
        Self::Transcription,
        Self::Music,
    ];

    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::ChatQuality => "chat_quality",
            Self::Chat => "chat",
            Self::ChatFast => "chat_fast",
            Self::Image => "image",
            Self::Video => "video",
            Self::Broll => "broll",
            Self::Avatar => "avatar",
            Self::MotionClone => "motion_clone",
            Self::Speech => "speech",
            Self::Transcription => "transcription",
            Self::Music => "music",
        }
    }

    /// The model kinds a model for this role may be. `None`: a chat model, outside the catalog.
    #[must_use]
    pub const fn kinds(self) -> Option<&'static [ModelKind]> {
        match self {
            Self::ChatQuality | Self::Chat | Self::ChatFast => None,
            Self::Image => Some(&[ModelKind::Image]),
            Self::Video | Self::Broll => Some(&[ModelKind::Video]),
            Self::Avatar => Some(&[ModelKind::Avatar]),
            Self::MotionClone => Some(&[ModelKind::Edit, ModelKind::Video]),
            Self::Speech => Some(&[ModelKind::Speech]),
            Self::Transcription => Some(&[ModelKind::Transcription]),
            Self::Music => Some(&[ModelKind::Music]),
        }
    }

    /// The models tried in order when the admin chose none: the first one with a route runs.
    #[must_use]
    pub const fn preferred(self) -> &'static [&'static str] {
        match self {
            Self::ChatQuality | Self::Chat => &["anthropic/claude-sonnet-5.5"],
            Self::ChatFast => &["anthropic/claude-haiku-5.5"],
            Self::Image => &[crate::catalog::DEFAULT_IMAGE_MODEL],
            Self::Video => &[crate::catalog::DEFAULT_VIDEO_MODEL],
            Self::Broll => &[crate::catalog::BROLL_VIDEO_MODEL],
            Self::Avatar => &[crate::catalog::DEFAULT_AVATAR_MODEL],
            Self::MotionClone => &["alibaba/wan-3.0", "kwaivgi/kling-video-o1"],
            Self::Speech => &[
                crate::lab::DEFAULT_SPEECH_MODEL,
                "elevenlabs/eleven-v4-turbo",
                "hexgrad/kokoro-82m",
            ],
            Self::Transcription => &[crate::catalog::DEFAULT_TRANSCRIBE_MODEL],
            Self::Music => &["google/lyria-3-clip-preview"],
        }
    }
}

impl ModelRole {
    /// The chat role a task runs on.
    #[must_use]
    pub const fn for_task(task: ChatTask) -> Self {
        match task {
            ChatTask::AngleMining | ChatTask::LabPlanning => Self::ChatFast,
            task if task.wants_quality_model() => Self::ChatQuality,
            _ => Self::Chat,
        }
    }

    /// Whether the role picks a chat model rather than a catalog model.
    #[must_use]
    pub const fn is_chat(self) -> bool {
        self.kinds().is_none()
    }
}

impl fmt::Display for ModelRole {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// A string that is not a model role.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("`{0}` is not a model role")]
pub struct UnknownModelRole(pub String);

impl FromStr for ModelRole {
    type Err = UnknownModelRole;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::ALL
            .into_iter()
            .find(|role| role.as_str() == s)
            .ok_or_else(|| UnknownModelRole(s.chars().take(64).collect()))
    }
}

/// Everything the router is built from. Loaded from the database; one process reloads it when
/// another changes it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ProviderConfig {
    pub connections: Vec<ConnectionRecord>,
    pub routes: Vec<RouteRecord>,
    pub custom_models: Vec<CustomModelRecord>,
    /// The admin's model for a role. A role not listed uses [`ModelRole::preferred`].
    pub defaults: Vec<(ModelRole, String)>,
}

impl ProviderConfig {
    /// The admin's choice for `role`, if any.
    #[must_use]
    pub fn default_for(&self, role: ModelRole) -> Option<&str> {
        self.defaults
            .iter()
            .find(|(listed, _)| *listed == role)
            .map(|(_, model)| model.as_str())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_kind_round_trips_through_its_wire_string() {
        for kind in ProviderKind::ALL {
            assert_eq!(kind.as_str().parse::<ProviderKind>(), Ok(kind));
            let json = serde_json::to_value(kind).expect("serialises");
            assert_eq!(json, kind.as_str());
        }
        assert!("openai".parse::<ProviderKind>().is_err());
    }

    #[test]
    fn every_role_round_trips_and_prefers_a_model_of_its_kind() {
        let catalog = crate::catalog::Catalog::get();
        for role in ModelRole::ALL {
            assert_eq!(role.as_str().parse::<ModelRole>(), Ok(role));
            assert!(!role.preferred().is_empty(), "{role} prefers nothing");
            let Some(kinds) = role.kinds() else { continue };
            for id in role.preferred() {
                let model = catalog
                    .model(id)
                    .unwrap_or_else(|| panic!("{role} prefers {id}, which is not in the catalog"));
                assert!(
                    kinds.contains(&model.kind),
                    "{role} prefers {id}, a {}",
                    model.kind
                );
            }
        }
    }

    #[test]
    fn the_fast_tasks_and_the_expensive_tasks_have_their_own_role() {
        assert_eq!(
            ModelRole::for_task(ChatTask::AngleMining),
            ModelRole::ChatFast
        );
        assert_eq!(
            ModelRole::for_task(ChatTask::LabPlanning),
            ModelRole::ChatFast
        );
        assert_eq!(
            ModelRole::for_task(ChatTask::BrandExtraction),
            ModelRole::ChatQuality
        );
        assert_eq!(
            ModelRole::for_task(ChatTask::SafetyReview),
            ModelRole::ChatQuality
        );
        assert_eq!(
            ModelRole::for_task(ChatTask::ScriptWriting),
            ModelRole::Chat
        );
        assert_eq!(ModelRole::for_task(ChatTask::CaptionBatch), ModelRole::Chat);
    }

    #[test]
    fn a_kind_with_no_default_url_runs_locally_and_needs_no_key() {
        for kind in ProviderKind::ALL {
            if kind.default_base_url().is_none() {
                assert!(kind.runs_locally(), "{kind}");
                assert_eq!(kind.key_rule(), KeyRule::Optional, "{kind}");
            }
        }
    }

    #[test]
    fn a_team_connection_reaches_only_its_team() {
        let team = TeamId::from_uuid(Uuid::from_u128(7));
        let other = TeamId::from_uuid(Uuid::from_u128(8));
        assert!(ConnectionScope::Instance.reaches(None));
        assert!(ConnectionScope::Instance.reaches(Some(team)));
        assert!(ConnectionScope::Team(team).reaches(Some(team)));
        assert!(!ConnectionScope::Team(team).reaches(Some(other)));
        assert!(!ConnectionScope::Team(team).reaches(None));
    }

    #[test]
    fn every_model_kind_needs_a_capability_some_kind_serves() {
        for kind in ModelKind::ALL {
            let capability = Capability::of(kind);
            assert!(
                ProviderKind::ALL
                    .iter()
                    .any(|provider| provider.serves(capability))
            );
        }
    }
}
