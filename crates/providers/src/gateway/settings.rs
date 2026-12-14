//! A connection's settings and a ComfyUI workflow template: parsed once, at the boundary (the API
//! refuses a bad one) and when the router builds the adapter.

use std::collections::BTreeMap;

use looptake_core::ProviderKind;
use serde::Deserialize;
use serde_json::Value;

/// An OpenAI-compatible server's settings.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct OpenAiCompatibleSettings {
    /// The chat models the server runs (`llama3.1:8b`). Each is offered under its own name.
    #[serde(default)]
    pub chat_models: Vec<String>,
    /// The vendor prefix of the catalog's chat ids it serves: `openai` serves `openai/gpt-5.5`
    /// as `gpt-5.5`.
    #[serde(default)]
    pub vendor: Option<String>,
    /// The catalog speech models it runs (`hexgrad/kokoro-82m` on a local Kokoro server), by
    /// catalog id and the server's own model name.
    #[serde(default)]
    pub speech_models: BTreeMap<String, String>,
    /// The catalog transcription models it runs, as for speech.
    #[serde(default)]
    pub transcription_models: BTreeMap<String, String>,
}

/// Settings with no fields: what every other kind takes.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
struct NoSettings {}

/// Check `settings` against what `kind` takes.
///
/// # Errors
///
/// A message for the admin naming what is wrong.
pub fn check_settings(kind: ProviderKind, settings: &Value) -> Result<(), &'static str> {
    match kind {
        ProviderKind::OpenAiCompatible => {
            serde_json::from_value::<OpenAiCompatibleSettings>(settings.clone())
                .map(|_| ())
                .map_err(|_| {
                    "`settings` for an OpenAI-compatible server take `chatModels`, `vendor`, \
             `speechModels` and `transcriptionModels`."
                })
        }
        _ => serde_json::from_value::<NoSettings>(settings.clone())
            .map(|_| ())
            .map_err(|_| "This kind takes no `settings`."),
    }
}

/// Where a template's value goes: a node id, then the path inside it (`["6", "inputs", "text"]`).
pub type Binding = Vec<String>;

/// A ComfyUI workflow template: the workflow in API format, where each input goes, and which
/// nodes hold the result.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ComfyTemplate {
    /// The workflow, exported from ComfyUI with "Export (API)".
    pub workflow: serde_json::Map<String, Value>,
    /// Our input name (`prompt`, `negative`, `seed`, `width`, `height`, `frames`, `fps`,
    /// `first_frame`, `image`, `video`) to where it goes.
    pub bind: BTreeMap<String, Binding>,
    /// The nodes whose files are the result.
    pub outputs: Vec<String>,
    /// Frames a second, for a video workflow.
    #[serde(default)]
    pub fps: Option<u32>,
    /// Whether a clip of `n` seconds has `n * fps + 1` frames (Wan) rather than `n * fps`.
    #[serde(default)]
    pub frames_plus_one: bool,
}

/// The inputs a template may bind.
pub const TEMPLATE_INPUTS: [&str; 10] = [
    "prompt",
    "negative",
    "seed",
    "width",
    "height",
    "frames",
    "fps",
    "first_frame",
    "image",
    "video",
];

impl ComfyTemplate {
    /// Parse and check a template: every binding names a node of the workflow and every output
    /// is a node.
    ///
    /// # Errors
    ///
    /// A message for the admin.
    pub fn parse(value: &Value) -> Result<Self, &'static str> {
        let template: Self = serde_json::from_value(value.clone())
            .map_err(|_| "`template` must have `workflow` (API format), `bind` and `outputs`.")?;
        for (input, path) in &template.bind {
            if !TEMPLATE_INPUTS.contains(&input.as_str()) {
                return Err("`template.bind` names an input this app does not send.");
            }
            let Some((node, rest)) = path.split_first() else {
                return Err("`template.bind` has an empty path.");
            };
            if rest.is_empty() || !template.workflow.contains_key(node) {
                return Err("`template.bind` points at a node the workflow does not have.");
            }
        }
        if template.outputs.is_empty()
            || template
                .outputs
                .iter()
                .any(|node| !template.workflow.contains_key(node))
        {
            return Err("`template.outputs` must name nodes of the workflow.");
        }
        Ok(template)
    }
}

/// Check a template, for the API.
///
/// # Errors
///
/// As [`ComfyTemplate::parse`].
pub fn check_template(value: &Value) -> Result<(), &'static str> {
    ComfyTemplate::parse(value).map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn settings_are_checked_per_kind() {
        assert!(check_settings(ProviderKind::Fal, &json!({})).is_ok());
        assert!(check_settings(ProviderKind::Fal, &json!({ "x": 1 })).is_err());
        assert!(
            check_settings(
                ProviderKind::OpenAiCompatible,
                &json!({ "chatModels": ["llama3.1:8b"], "speechModels": { "hexgrad/kokoro-82m": "kokoro" } })
            )
            .is_ok()
        );
    }

    #[test]
    fn a_template_binds_nodes_the_workflow_has() {
        let good = json!({
            "workflow": { "6": { "inputs": { "text": "" } }, "9": { "inputs": {} } },
            "bind": { "prompt": ["6", "inputs", "text"] },
            "outputs": ["9"],
        });
        assert!(check_template(&good).is_ok());
        let mut bad = good.clone();
        bad["bind"]["prompt"] = json!(["7", "inputs", "text"]);
        assert!(check_template(&bad).is_err());
        let mut unknown_input = good.clone();
        unknown_input["bind"] = json!({ "lora": ["6", "inputs", "lora"] });
        assert!(check_template(&unknown_input).is_err());
        let mut unknown = good;
        unknown["outputs"] = json!(["10"]);
        assert!(check_template(&unknown).is_err());
    }

    #[test]
    fn the_starter_templates_the_docs_offer_are_valid() {
        for (name, source) in [
            (
                "flux-image",
                include_str!("../../../../apps/web/public/comfyui/flux-image.json"),
            ),
            (
                "wan22-video",
                include_str!("../../../../apps/web/public/comfyui/wan22-video.json"),
            ),
            (
                "upscale-image",
                include_str!("../../../../apps/web/public/comfyui/upscale-image.json"),
            ),
        ] {
            let value: Value =
                serde_json::from_str(source).unwrap_or_else(|error| panic!("{name}: {error}"));
            check_template(&value).unwrap_or_else(|error| panic!("{name}: {error}"));
        }
    }
}
