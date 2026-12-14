//! Presets: the Director's controls, and the effects and one-click apps a person runs in one click.
//!
//! `apps/web/src/data` is the source; `scripts/sync-lab-library.mjs` writes `presets.json` from it
//! (the camera moves are in `lab_library.json`, see [`crate::brief::library`]).
//!
//! [`direct`] turns Director choices into Look and Camera text, as `direct` in
//! `apps/web/src/lib/presets.ts` does; `director_cases.json` holds what the site writes and a test
//! checks this side writes the same. [`plan`] turns a preset and its inputs into the steps of a
//! Lab chain: the `{key}` slots filled, each model picked from the models a provider here serves.

use std::collections::BTreeMap;
use std::sync::OnceLock;

use looptake_core::LabKind;
use looptake_core::catalog::CatalogModel;
use serde_json::{Map, Value, json};

use crate::lab::{line, sentence, sentences};

/// The longest text input, in characters.
pub const MAX_TEXT_CHARS: usize = 500;

/// The longest URL input, in characters.
pub const MAX_URL_CHARS: usize = 2_048;

// ── the data ────────────────────────────────────────────────────────────────

/// One choice of a Director control.
#[derive(Debug, Clone, PartialEq, Eq, serde::Deserialize, serde::Serialize)]
pub struct DirectorOption {
    pub id: String,
    pub name: String,
    pub summary: String,
    pub prompt: String,
}

/// Where a control's text goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Section {
    Look,
    Camera,
}

/// A single-choice control of the Director: genre, era, camera body and the rest.
#[derive(Debug, Clone, PartialEq, Eq, serde::Deserialize, serde::Serialize)]
pub struct Control {
    pub key: String,
    pub label: String,
    pub section: Section,
    pub options: Vec<DirectorOption>,
}

/// What a preset asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "lowercase")]
pub enum InputKind {
    Image,
    Video,
    Audio,
    Character,
    Product,
    Location,
    Text,
    Url,
    Choice,
}

impl InputKind {
    /// Whether the value is a media URL: a picture, a clip, a recording or an Element's picture.
    #[must_use]
    pub const fn is_media(self) -> bool {
        matches!(
            self,
            Self::Image
                | Self::Video
                | Self::Audio
                | Self::Character
                | Self::Product
                | Self::Location
        )
    }
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Deserialize, serde::Serialize)]
pub struct ChoiceOption {
    pub value: String,
    pub label: String,
}

/// One input of a preset.
#[derive(Debug, Clone, PartialEq, Eq, serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Input {
    pub key: String,
    pub kind: InputKind,
    pub label: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hint: Option<String>,
    #[serde(default)]
    pub optional: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub placeholder: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub options: Vec<ChoiceOption>,
}

/// The Director's choices, by id.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
pub struct DirectorChoices {
    #[serde(default)]
    pub moves: Vec<String>,
    pub genre: Option<String>,
    pub era: Option<String>,
    pub body: Option<String>,
    pub lens: Option<String>,
    pub aperture: Option<String>,
    pub light: Option<String>,
    pub grade: Option<String>,
    pub ramp: Option<String>,
    pub pacing: Option<String>,
}

impl DirectorChoices {
    /// The id chosen for the control named `key`.
    #[must_use]
    pub fn get(&self, key: &str) -> Option<&str> {
        match key {
            "genre" => self.genre.as_deref(),
            "era" => self.era.as_deref(),
            "body" => self.body.as_deref(),
            "lens" => self.lens.as_deref(),
            "aperture" => self.aperture.as_deref(),
            "light" => self.light.as_deref(),
            "grade" => self.grade.as_deref(),
            "ramp" => self.ramp.as_deref(),
            "pacing" => self.pacing.as_deref(),
            _ => None,
        }
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self == &Self::default()
    }
}

/// One step of a preset, as the data has it.
#[derive(Debug, Clone, PartialEq, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Step {
    pub tool: LabKind,
    #[serde(default)]
    pub from: Vec<usize>,
    #[serde(default)]
    pub models: Vec<String>,
    #[serde(default)]
    pub needs: Vec<String>,
    #[serde(default)]
    pub director: Option<DirectorChoices>,
    /// `POST /lab/runs` fields with `{key}` slots.
    pub settings: Value,
}

/// Whether a preset is an app or an effect.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "lowercase")]
pub enum PresetKind {
    App,
    Effect,
}

/// Work before the steps.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Prepare {
    /// Read the product page in the `url` input: `{pageTitle}`, `{pageSummary}`, `{pageImage}`.
    Page,
}

/// The slots a [`Prepare::Page`] fills.
pub const PAGE_SLOTS: [&str; 3] = ["pageTitle", "pageSummary", "pageImage"];

/// An effect or an app: what a person runs in one click.
#[derive(Debug, Clone, PartialEq)]
pub struct Preset {
    pub kind: PresetKind,
    pub id: String,
    pub name: String,
    pub summary: String,
    pub category: String,
    pub output: String,
    pub inputs: Vec<Input>,
    pub steps: Vec<Step>,
    pub prepare: Option<Prepare>,
    pub trending: bool,
    pub tags: Vec<String>,
    pub slug: String,
    pub preview: Option<Value>,
}

#[derive(Debug, Clone, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawPreset {
    id: String,
    name: String,
    summary: String,
    category: String,
    output: String,
    inputs: Vec<Input>,
    #[serde(default)]
    step: Option<Step>,
    #[serde(default)]
    steps: Vec<Step>,
    #[serde(default)]
    prepare: Option<Prepare>,
    #[serde(default)]
    trending: bool,
    #[serde(default)]
    tags: Vec<String>,
    slug: String,
    #[serde(default)]
    preview: Option<Value>,
}

impl RawPreset {
    fn into_preset(self, kind: PresetKind) -> Preset {
        Preset {
            kind,
            id: self.id,
            name: self.name,
            summary: self.summary,
            category: self.category,
            output: self.output,
            inputs: self.inputs,
            steps: self.step.into_iter().chain(self.steps).collect(),
            prepare: self.prepare,
            trending: self.trending,
            tags: self.tags,
            slug: self.slug,
            preview: self.preview.filter(|preview| !preview.is_null()),
        }
    }
}

#[derive(Debug, Clone, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawPresets {
    max_moves: usize,
    controls: Vec<Control>,
    effects: Vec<RawPreset>,
    apps: Vec<RawPreset>,
}

/// The Director's controls, the effects and the apps.
#[derive(Debug, Clone, PartialEq)]
pub struct Presets {
    pub max_moves: usize,
    pub controls: Vec<Control>,
    /// Apps first, then effects, each in the data's order.
    pub runnable: Vec<Preset>,
}

impl Presets {
    /// Parse `presets.json`.
    ///
    /// # Errors
    ///
    /// The parser's, for a file that does not match.
    pub fn parse(json: &str) -> Result<Self, serde_json::Error> {
        let raw: RawPresets = serde_json::from_str(json)?;
        let runnable = raw
            .apps
            .into_iter()
            .map(|app| app.into_preset(PresetKind::App))
            .chain(
                raw.effects
                    .into_iter()
                    .map(|effect| effect.into_preset(PresetKind::Effect)),
            )
            .collect();
        Ok(Self {
            max_moves: raw.max_moves,
            controls: raw.controls,
            runnable,
        })
    }

    /// The app or effect with this id.
    #[must_use]
    pub fn preset(&self, id: &str) -> Option<&Preset> {
        self.runnable.iter().find(|preset| preset.id == id)
    }

    /// The presets of one kind, in order.
    pub fn of_kind(&self, kind: PresetKind) -> impl Iterator<Item = &Preset> {
        self.runnable
            .iter()
            .filter(move |preset| preset.kind == kind)
    }
}

/// The presets, parsed once.
///
/// # Panics
///
/// When the embedded JSON does not parse, which a test catches before a build ships.
#[must_use]
pub fn presets() -> &'static Presets {
    static PRESETS: OnceLock<Presets> = OnceLock::new();
    PRESETS.get_or_init(|| {
        Presets::parse(include_str!("presets.json"))
            .unwrap_or_else(|error| panic!("presets.json does not parse: {error}"))
    })
}

// ── the Director ────────────────────────────────────────────────────────────

/// Director choices as text: the Look sentences, and the Camera parts (moves first).
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Deserialize, serde::Serialize)]
pub struct Directed {
    pub look: String,
    pub camera: Vec<String>,
}

/// Why a choice is refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("{}", self.message())]
pub enum ChoiceError {
    Move,
    TooManyMoves,
    Option,
}

impl ChoiceError {
    /// What is wrong, in a sentence.
    #[must_use]
    pub const fn message(self) -> &'static str {
        match self {
            Self::Move => {
                "`director.moves` names a camera move that does not exist. GET /camera-moves lists them."
            }
            Self::TooManyMoves => "`director.moves` takes at most three moves.",
            Self::Option => {
                "A `director` choice names an option that does not exist. GET /camera-moves lists them."
            }
        }
    }
}

/// Check that every id names an option, at the boundary.
///
/// # Errors
///
/// [`ChoiceError`] for the first id that names nothing, or too many moves.
pub fn check_choices(choices: &DirectorChoices) -> Result<(), ChoiceError> {
    let presets = presets();
    if choices.moves.len() > presets.max_moves {
        return Err(ChoiceError::TooManyMoves);
    }
    let library = crate::brief::library();
    if choices
        .moves
        .iter()
        .any(|id| library.camera_move(id).is_none())
    {
        return Err(ChoiceError::Move);
    }
    for control in &presets.controls {
        if let Some(id) = choices.get(&control.key)
            && !control.options.iter().any(|option| option.id == id)
        {
            return Err(ChoiceError::Option);
        }
    }
    Ok(())
}

/// Director choices as prompt text. Look: one sentence per Look control, in the controls' order.
/// Camera: the moves, then each Camera control. Unknown ids add nothing.
#[must_use]
pub fn direct(choices: &DirectorChoices) -> Directed {
    let presets = presets();
    let prompt_of = |control: &'static Control| -> &'static str {
        choices
            .get(&control.key)
            .and_then(|id| control.options.iter().find(|option| option.id == id))
            .map_or("", |option| option.prompt.as_str())
    };
    let look: Vec<&str> = presets
        .controls
        .iter()
        .filter(|control| control.section == Section::Look)
        .map(prompt_of)
        .collect();
    let library = crate::brief::library();
    let camera = choices
        .moves
        .iter()
        .filter_map(|id| library.camera_move(id))
        .take(presets.max_moves)
        .map(|camera_move| camera_move.prompt.as_str())
        .chain(
            presets
                .controls
                .iter()
                .filter(|control| control.section == Section::Camera)
                .map(prompt_of),
        )
        .filter(|part| !part.trim().is_empty())
        .map(str::to_owned)
        .collect();
    Directed {
        look: sentences(&look),
        camera,
    }
}

/// A prompt with the Director's text after it: a `Look:` line, and for video a `Camera:` line, as
/// `renderRaw` in `apps/web/src/lib/director.ts` appends them.
#[must_use]
pub fn with_direction(prompt: &str, directed: &Directed, video: bool) -> String {
    let mut out = vec![prompt.trim().to_owned()];
    let look = sentence(&directed.look);
    if !look.is_empty() {
        out.push(format!("Look: {look}"));
    }
    let camera: Vec<&str> = directed.camera.iter().map(String::as_str).collect();
    let camera = sentences(&camera);
    if video && !camera.is_empty() {
        out.push(format!("Camera: {camera}"));
    }
    out.retain(|part| !part.is_empty());
    out.join("\n")
}

// ── availability ────────────────────────────────────────────────────────────

/// The words a person reads for what a model must take.
fn need_words(need: &str) -> &'static str {
    match need {
        "first_frame" => "a first frame",
        "last_frame" => "a last frame",
        "reference" => "reference pictures",
        "video" => "a reference clip",
        "audio" => "a reference recording",
        _ => "an input this instance lacks",
    }
}

/// Whether `model` can run `step`: its kind takes it and it accepts every input the step needs.
fn fits(step: &Step, model: &CatalogModel) -> bool {
    step.tool.takes(model) && step.needs.iter().all(|need| model.accepts(need))
}

/// The model a step runs on, from `served` (the models a provider here serves): the first of its
/// own that fits, else the first served model that does. `Ok(None)` for a clip tool, which runs
/// no model.
///
/// # Errors
///
/// Why no model can run it, in a sentence.
pub fn pick<'c>(
    step: &Step,
    served: &[&'c CatalogModel],
) -> Result<Option<&'c CatalogModel>, String> {
    if step.tool.is_clip_tool() {
        return Ok(None);
    }
    step.models
        .iter()
        .filter_map(|id| served.iter().find(|model| &model.id == id))
        .chain(served.iter())
        .copied()
        .find(|model| fits(step, model))
        .map(Some)
        .ok_or_else(|| {
            let needs: Vec<&str> = step.needs.iter().map(|need| need_words(need)).collect();
            if needs.is_empty() {
                format!(
                    "Needs a model for {} runs. Add a provider that serves one.",
                    step.tool.as_str()
                )
            } else {
                format!(
                    "Needs a {} model that takes {}. Add a provider that serves one.",
                    step.tool.as_str(),
                    needs.join(" and ")
                )
            }
        })
}

/// The model each step runs on, or why the preset cannot run on the `served` models.
///
/// # Errors
///
/// The first step's reason, from [`pick`].
pub fn models_for<'c>(
    preset: &Preset,
    served: &[&'c CatalogModel],
) -> Result<Vec<Option<&'c CatalogModel>>, String> {
    preset.steps.iter().map(|step| pick(step, served)).collect()
}

// ── a run ───────────────────────────────────────────────────────────────────

/// Why a run's inputs are refused. Every message is fixed text plus the preset's own input key.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InputError {
    /// `inputs` names a key the preset does not have.
    Unknown,
    /// A value that is not a string.
    NotText,
    Missing(&'static str),
    TooLong(&'static str),
    NotUrl(&'static str),
    NotChoice(&'static str),
    /// The preset takes a clip and the run does not say how long it is.
    ClipSeconds,
    /// A face swap step and no consent.
    Consent,
}

impl InputError {
    /// The input it is about, when it is about one.
    #[must_use]
    pub const fn key(self) -> Option<&'static str> {
        match self {
            Self::Missing(key) | Self::TooLong(key) | Self::NotUrl(key) | Self::NotChoice(key) => {
                Some(key)
            }
            Self::Unknown | Self::NotText | Self::ClipSeconds | Self::Consent => None,
        }
    }

    /// What is wrong, without the key.
    #[must_use]
    pub const fn reason(self) -> &'static str {
        match self {
            Self::Unknown => "`inputs` names an input this preset does not have.",
            Self::NotText => "Every value in `inputs` is a string.",
            Self::Missing(_) => "is required.",
            Self::TooLong(_) => "is too long.",
            Self::NotUrl(_) => "must be an https URL.",
            Self::NotChoice(_) => "must be one of the preset's options.",
            Self::ClipSeconds => {
                "`seconds` (the length of the clip input, in seconds) is required for this preset."
            }
            Self::Consent => {
                "This preset swaps a face: send `consent: true`. I have the right to use this \
                 face. I will not use it to impersonate or mislead anyone."
            }
        }
    }
}

/// A run's inputs, checked: each key's value, or `None` for an optional input left empty.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Inputs {
    values: BTreeMap<String, Option<String>>,
}

impl Inputs {
    /// The value of `key`, when given.
    #[must_use]
    pub fn get(&self, key: &str) -> Option<&str> {
        self.values.get(key).and_then(Option::as_deref)
    }

    /// Set a value the server worked out, such as a [`PAGE_SLOTS`] slot.
    pub fn set(&mut self, key: &str, value: Option<String>) {
        self.values.insert(key.to_owned(), value);
    }
}

fn is_https(value: &str) -> bool {
    value.len() <= MAX_URL_CHARS
        && value.starts_with("https://")
        && value.len() > "https://".len()
        && !value.contains(char::is_whitespace)
}

/// Check a run's `inputs` against the preset's. An empty optional text takes its placeholder, an
/// empty choice its first option.
///
/// # Errors
///
/// The first [`InputError`].
pub fn read_inputs(
    preset: &'static Preset,
    given: &Map<String, Value>,
) -> Result<Inputs, InputError> {
    if given
        .keys()
        .any(|key| !preset.inputs.iter().any(|input| &input.key == key))
    {
        return Err(InputError::Unknown);
    }
    let mut values = BTreeMap::new();
    for input in &preset.inputs {
        let key = input.key.as_str();
        let raw = match given.get(key) {
            None | Some(Value::Null) => "",
            Some(Value::String(text)) => text.as_str(),
            Some(_) => return Err(InputError::NotText),
        };
        let text = line(raw);
        let value = if text.is_empty() {
            match input.kind {
                InputKind::Choice => input.options.first().map(|option| option.value.clone()),
                InputKind::Text if input.optional => input.placeholder.clone(),
                _ if input.optional => None,
                _ => return Err(InputError::Missing(key)),
            }
        } else {
            match input.kind {
                InputKind::Text if text.chars().count() > MAX_TEXT_CHARS => {
                    return Err(InputError::TooLong(key));
                }
                InputKind::Text => Some(text),
                InputKind::Choice => {
                    if !input.options.iter().any(|option| option.value == text) {
                        return Err(InputError::NotChoice(key));
                    }
                    Some(text)
                }
                _ if !is_https(&text) => return Err(InputError::NotUrl(key)),
                _ => Some(text),
            }
        };
        values.insert(key.to_owned(), value);
    }
    Ok(Inputs { values })
}

/// What a run adds to its inputs.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct RunOptions {
    /// The length of the clip input, in seconds.
    pub seconds: Option<u32>,
    /// The person agreed to the face swap sentence.
    pub consent: bool,
    pub draft: bool,
}

/// One step of the chain a run makes: what `POST /lab/chains` takes.
#[derive(Debug, Clone, PartialEq)]
pub struct PlannedStep {
    pub tool: LabKind,
    pub from: Vec<usize>,
    /// `POST /lab/runs` fields, the slots filled and one model named.
    pub settings: Value,
}

/// What a slot-only string or list item becomes.
enum Filled {
    Keep(Value),
    Drop,
}

/// `{key}` in a string, when the whole string is the slot.
fn whole_slot(text: &str) -> Option<&str> {
    let key = text.strip_prefix('{')?.strip_suffix('}')?;
    (!key.is_empty() && key.chars().all(char::is_alphanumeric)).then_some(key)
}

fn fill_text(text: &str, inputs: &Inputs) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(open) = rest.find('{') {
        out.push_str(&rest[..open]);
        let after = &rest[open + 1..];
        match after.find('}') {
            Some(close)
                if !after[..close].is_empty()
                    && after[..close].chars().all(char::is_alphanumeric) =>
            {
                out.push_str(inputs.get(&after[..close]).unwrap_or_default());
                rest = &after[close + 1..];
            }
            _ => {
                out.push('{');
                rest = after;
            }
        }
    }
    out.push_str(rest);
    // Runs of spaces an empty slot leaves collapse to one, as `fillSlots` in the Lab does.
    while out.contains("  ") {
        out = out.replace("  ", " ");
    }
    out.trim().to_owned()
}

fn fill(value: &Value, inputs: &Inputs) -> Filled {
    match value {
        Value::String(text) => match whole_slot(text) {
            Some(key) => inputs
                .get(key)
                .map_or(Filled::Drop, |value| Filled::Keep(json!(value))),
            None => Filled::Keep(json!(fill_text(text, inputs))),
        },
        Value::Array(items) => Filled::Keep(Value::Array(
            items
                .iter()
                .filter_map(|item| match fill(item, inputs) {
                    Filled::Keep(kept) => Some(kept),
                    Filled::Drop => None,
                })
                .collect(),
        )),
        Value::Object(fields) => Filled::Keep(Value::Object(
            fields
                .iter()
                .filter_map(|(key, item)| match fill(item, inputs) {
                    Filled::Keep(kept) => Some((key.clone(), kept)),
                    Filled::Drop => None,
                })
                .collect(),
        )),
        other => Filled::Keep(other.clone()),
    }
}

/// The steps of the chain a run of `preset` makes on the `served` models.
///
/// # Errors
///
/// [`PlanError::Input`] for a missing clip length or consent, [`PlanError::Unavailable`] when a
/// step has no model here.
pub fn plan(
    preset: &Preset,
    inputs: &Inputs,
    options: RunOptions,
    served: &[&CatalogModel],
) -> Result<Vec<PlannedStep>, PlanError> {
    let clip = preset
        .inputs
        .iter()
        .find(|input| input.kind == InputKind::Video)
        .and_then(|input| inputs.get(&input.key));
    let clip_seconds = match (clip, options.seconds) {
        (Some(_), None) => return Err(PlanError::Input(InputError::ClipSeconds)),
        (_, seconds) => seconds,
    };
    if preset
        .steps
        .iter()
        .any(|step| step.tool == LabKind::Faceswap)
        && !options.consent
    {
        return Err(PlanError::Input(InputError::Consent));
    }
    let models = models_for(preset, served).map_err(PlanError::Unavailable)?;
    preset
        .steps
        .iter()
        .zip(models)
        .map(|(step, model)| {
            let mut settings = match fill(&step.settings, inputs) {
                Filled::Keep(settings @ Value::Object(_)) => settings,
                Filled::Keep(_) | Filled::Drop => json!({}),
            };
            if let Some(choices) = &step.director {
                let prompt = settings["prompt"].as_str().unwrap_or_default();
                settings["prompt"] = json!(with_direction(
                    prompt,
                    &direct(choices),
                    step.tool == LabKind::Video
                ));
            }
            let on_clip =
                clip.is_some_and(|clip| settings["sourceVideoUrl"].as_str() == Some(clip));
            if on_clip
                && settings.get("seconds").is_none()
                && let Some(seconds) = clip_seconds
            {
                settings["seconds"] = json!(seconds);
            }
            if step.tool == LabKind::Faceswap {
                settings["consent"] = json!(options.consent);
            }
            if let Some(model) = model {
                settings["models"] = json!([model.id]);
            }
            // A draft runs a picture or a clip at its model's cheapest tier; other runs take no
            // `draft`.
            if options.draft && matches!(step.tool, LabKind::Image | LabKind::Video) {
                settings["draft"] = json!(true);
            }
            Ok(PlannedStep {
                tool: step.tool,
                from: step.from.clone(),
                settings,
            })
        })
        .collect()
}

/// Why a run cannot be planned.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PlanError {
    Input(InputError),
    /// No model on this instance can run a step: why, in a sentence.
    Unavailable(String),
}

#[cfg(test)]
mod tests {
    use pretty_assertions::assert_eq;

    use super::*;

    #[derive(serde::Deserialize)]
    struct Case {
        choices: DirectorChoices,
        look: String,
        camera: Vec<String>,
    }

    #[test]
    fn the_server_writes_the_director_text_the_lab_writes() {
        let cases: Vec<Case> =
            serde_json::from_str(include_str!("director_cases.json")).expect("cases parse");
        assert!(!cases.is_empty());
        for case in cases {
            assert_eq!(
                direct(&case.choices),
                Directed {
                    look: case.look,
                    camera: case.camera
                },
                "{:?}",
                case.choices
            );
        }
    }

    #[test]
    fn the_presets_parse_and_every_id_is_unique() {
        let presets = presets();
        assert!(!presets.controls.is_empty());
        let mut ids: Vec<&str> = presets
            .runnable
            .iter()
            .map(|preset| preset.id.as_str())
            .collect();
        ids.extend(
            crate::brief::library()
                .moves
                .iter()
                .map(|camera_move| camera_move.id.as_str()),
        );
        let count = ids.len();
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), count);
        for preset in &presets.runnable {
            assert!(!preset.steps.is_empty(), "{}", preset.id);
            if preset.kind == PresetKind::Effect {
                assert_eq!(preset.steps.len(), 1, "{}", preset.id);
            }
        }
    }
}
