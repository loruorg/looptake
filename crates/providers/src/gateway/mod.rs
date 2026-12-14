//! Any provider, one path: connections, routes, adapters and the router.
//!
//! - A **connection** is one provider account an admin (or a team, with its own key) set up:
//!   [`looptake_core::ConnectionRecord`].
//! - An **adapter** is the code for one provider kind ([`Adapter`]).
//! - A **route** runs one catalog model on one connection, under the provider's own id for it.
//! - The [`Router`] resolves a model to its routes and falls over between them; [`Gateway`] is the
//!   router as the ports the worker and the API call.
//!
//! Billing seam: every Lab answer carries `team_owned` (see [`crate::LabImages::team_owned`]).
//! It is true when the call ran on a team's own connection, so the provider billed the team and
//! the job does not count against a plan's budget.

mod adapter;
mod anthropic;
mod build;
mod cloud;
mod comfyui;
mod elevenlabs;
mod env;
mod fake;
mod fal;
mod gemini;
mod handle;
mod jobs;
mod modelark;
mod openai_compatible;
mod openrouter;
mod replicate;
mod router;
mod settings;
#[cfg(test)]
mod tests;

pub use adapter::{Adapter, LiveModels, Target, unsupported};
pub use anthropic::{AnthropicAdapter, anthropic_model};
pub use build::{AdapterFactory, Builder};
pub use cloud::CloudAdapter;
pub use comfyui::ComfyUiAdapter;
pub use elevenlabs::{ElevenLabsAdapter, elevenlabs_model};
pub use env::{
    OPENROUTER_KEY_VAR, environment_connection, environment_connection_id, key_hint,
    with_environment,
};
pub use fake::{FakeAdapter, FakeFactory};
pub use fal::{FAL_QUEUE_URL, FalAdapter};
pub use gemini::GeminiAdapter;
pub use handle::JobHandle;
pub use jobs::{GATEWAY, Gateway, ModelChoice, PreferredModels};
pub use modelark::ModelArkAdapter;
pub use openai_compatible::{OpenAiClient, OpenAiCompatibleAdapter};
pub use openrouter::OpenRouterAdapter;
pub use replicate::ReplicateAdapter;
pub use router::{
    ChatRoute, Connection, NO_ROUTE, Route, RouteChoice, Router, fails_over, first_ok,
};
pub use settings::{
    Binding, ComfyTemplate, OpenAiCompatibleSettings, TEMPLATE_INPUTS, check_settings,
    check_template,
};
