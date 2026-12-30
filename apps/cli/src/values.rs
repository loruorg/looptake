//! Value parsing: the closed sets, the booleans, and the fields that accept a file.
//!
//! A flag (`--scheduled-time`) and its wire name (`scheduledTime`) both derive from one Rust
//! identifier via clap kebab-case and serde camelCase, so they cannot diverge. Closed sets come
//! from `looptake_core` enums where one exists, so the CLI never accepts a value the API rejects.

use std::fmt;
use std::str::FromStr;

use clap::builder::PossibleValuesParser;
use looptake_core::{
    ArtefactKind, ConsentAction, Format, GenerationStatus, Platform, PostStatus, SubjectKind,
    TrendKind,
};
use serde::{Serialize, Serializer};
use serde_json::Value;

use crate::exit::CliError;

/// The eighteen formats, from the domain.
pub fn format_values() -> PossibleValuesParser {
    PossibleValuesParser::new(Format::ALL.iter().map(|f| f.as_str()).collect::<Vec<_>>())
}

/// The AI provider kinds a connection can be.
pub fn provider_kind_values() -> PossibleValuesParser {
    PossibleValuesParser::new(
        looptake_core::ProviderKind::ALL
            .iter()
            .map(|kind| kind.as_str())
            .collect::<Vec<_>>(),
    )
}

/// What a default model is for.
pub fn model_role_values() -> PossibleValuesParser {
    PossibleValuesParser::new(
        looptake_core::ModelRole::ALL
            .iter()
            .map(|role| role.as_str())
            .collect::<Vec<_>>(),
    )
}

/// The networks of `ViceVox` accounts, for the analytics `platform` filter.
pub fn network_values() -> PossibleValuesParser {
    PossibleValuesParser::new(looptake_core::ACCOUNT_NETWORKS)
}

/// The networks trends are read from.
pub fn trend_platform_values() -> PossibleValuesParser {
    PossibleValuesParser::new(
        Platform::NETWORKS
            .iter()
            .map(|p| p.as_str())
            .collect::<Vec<_>>(),
    )
}

/// The eight post states.
pub fn post_status_values() -> PossibleValuesParser {
    PossibleValuesParser::new(
        PostStatus::ALL
            .iter()
            .map(|s| s.as_str())
            .collect::<Vec<_>>(),
    )
}

/// The four suggestion states.
pub fn generation_status_values() -> PossibleValuesParser {
    PossibleValuesParser::new(
        GenerationStatus::ALL
            .iter()
            .map(|s| s.as_str())
            .collect::<Vec<_>>(),
    )
}

/// The four kinds of trend.
pub fn trend_kind_values() -> PossibleValuesParser {
    PossibleValuesParser::new(
        TrendKind::ALL
            .iter()
            .map(|k| k.as_str())
            .collect::<Vec<_>>(),
    )
}

/// What a portrait is: an invented character, or a likeness of a living human being.
///
/// From `SubjectKind::ALL`, in that order: the parity test compares it to the registry
/// positionally.
pub fn subject_kind_values() -> PossibleValuesParser {
    PossibleValuesParser::new(
        SubjectKind::ALL
            .iter()
            .map(|kind| kind.as_str())
            .collect::<Vec<_>>(),
    )
}

/// The review queue as a filter: `pending`, `rejected`, `none`.
///
/// Deliberately not `ApprovalStatus::ALL`: `none` is the absence of a state, and `approved` is
/// left out because a queue holds only open items. `parity.rs` pins this to the registry.
pub fn approval_filter_values() -> PossibleValuesParser {
    PossibleValuesParser::new(vec!["pending", "rejected", "none"])
}

/// Attest, withdraw or refuse. The three things a consent record can say.
pub fn consent_action_values() -> PossibleValuesParser {
    PossibleValuesParser::new(
        ConsentAction::ALL
            .iter()
            .map(|action| action.as_str())
            .collect::<Vec<_>>(),
    )
}

/// A written release or a recorded statement.
///
/// The value decides which file extensions the upload URL allows.
pub fn artefact_kind_values() -> PossibleValuesParser {
    PossibleValuesParser::new(
        ArtefactKind::ALL
            .iter()
            .map(|kind| kind.as_str())
            .collect::<Vec<_>>(),
    )
}

/// A closed set with no type of its own in `looptake_core`, written down once here.
macro_rules! value_set {
    ($(#[$doc:meta])* $name:ident = [$($value:literal),+ $(,)?]) => {
        $(#[$doc])*
        pub const $name: &[&str] = &[$($value),+];
    };
}

value_set! {
    /// `POST /assets` and `GET /assets`: what kind of file an asset is.
    ASSET_KINDS = ["image", "video", "audio", "font"]
}
value_set! {
    /// `GET /assets`: where an asset came from.
    ASSET_SOURCES = ["upload", "lab", "import"]
}
value_set! {
    /// `POST /uploads`: the file types the library takes.
    UPLOAD_TYPES = [
        "image/png",
        "image/jpeg",
        "image/webp",
        "video/mp4",
        "video/quicktime",
        "video/webm",
        "audio/mpeg",
        "audio/wav",
        "audio/mp4",
    ]
}
value_set! {
    /// Whether a post or automation belongs to the brand or to an AI influencer.
    OWNER_TYPES = ["brand", "influencer"]
}
value_set! {
    /// `asap` publishes as soon as the render is ready; `scheduled` needs a time; `draft` saves the
    /// post unfinished and publishes nothing until `looptake posts publish` releases it. A `draft`
    /// may carry a `--scheduled-time` as well, and releasing it then sends it at that instant.
    SCHEDULE_MODES = ["asap", "scheduled", "draft"]
}
value_set! {
    /// `POST /posts/import`: the two `SCHEDULE_MODES` a whole file may take.
    ///
    /// A separate set so it cannot drift into offering `asap`: a hundred posts at once to one
    /// account is a pattern networks penalise. Absent means `draft`, the safe default.
    IMPORT_SCHEDULE_MODES = ["draft", "scheduled"]
}
value_set! {
    /// Whose provider connections: the caller's team, or the instance (a platform admin).
    PROVIDER_SCOPES = ["team", "instance"]
}
value_set! {
    /// The three analytics windows.
    ANALYTICS_WINDOWS = ["7d", "28d", "90d"]
}
value_set! {
    /// What `analytics posts` can sort on.
    ANALYTICS_SORTS = [
        "views", "likes", "comments", "shares", "saves", "clicks", "publishedAt",
    ]
}
value_set! {
    /// Sort direction.
    SORT_ORDERS = ["asc", "desc"]
}
value_set! {
    /// The webhook events. Dotted, so they cannot be a clap-derived enum without writing each
    /// name twice.
    WEBHOOK_EVENTS = [
        "post.published",
        "post.failed",
        "content.ready",
        "usage.threshold",
        "lab.item.finished",
    ]
}
value_set! {
    /// What a catalog model makes.
    MODEL_KINDS = [
        "video",
        "image",
        "edit",
        "upscale",
        "avatar",
        "speech",
        "transcription",
        "music",
    ]
}
value_set! {
    /// What a Lab run makes. `voice` and `dub` take speech models, `caption` a transcriber;
    /// `lipsync`, `remix` and `faceswap` take models with that tag; the image tools take image
    /// models; the clip tools take none; `resync` takes a lipsync model.
    LAB_RUN_KINDS = [
        "video", "image", "edit", "upscale", "avatar", "speech", "voice", "music", "dub", "lipsync",
        "caption", "remix", "faceswap", "trim", "reframe", "sound", "speed", "grade", "join",
        "cutout", "relight", "expand", "resync",
    ]
}
value_set! {
    /// How a remix remakes its clip, and what a sound run does.
    LAB_MODES = ["motion", "swap", "extract", "remove"]
}
value_set! {
    /// How a reframe fills its frame.
    REFRAME_FITS = ["crop", "pad"]
}
value_set! {
    /// A grade's colour preset, or a relight's light.
    LAB_PRESETS = [
        "warm",
        "cool",
        "mono",
        "noir",
        "faded",
        "contrast",
        "vivid",
        "vhs",
        "film",
        "golden-hour",
        "softbox",
        "neon",
        "overcast",
        "candle",
    ]
}
value_set! {
    /// The shots `lab advise` ranks models for.
    ADVISE_KINDS = ["video", "image", "edit", "upscale", "avatar"]
}
value_set! {
    /// The two Director forms `lab compose` writes.
    DIRECTOR_KINDS = ["video", "image"]
}
value_set! {
    /// The kinds `elements from-prompt` designs: every kind but a voice.
    PROMPT_ELEMENT_KINDS = ["character", "location", "prop", "product", "outfit", "style"]
}
value_set! {
    /// The kinds `elements from-photos` builds a pack of.
    PHOTO_ELEMENT_KINDS = ["character", "location", "prop", "product", "outfit"]
}
value_set! {
    /// The default model `elements resolve` targets without `--models`.
    RESOLVE_KINDS = ["image", "video"]
}

/// Every element kind, from `looptake_core`, so the parity test checks the domain.
#[must_use]
pub fn element_kind_values() -> PossibleValuesParser {
    PossibleValuesParser::new(
        looptake_core::ElementKind::ALL
            .iter()
            .map(|kind| kind.as_str())
            .collect::<Vec<_>>(),
    )
}

/// Every production template, from `looptake_core`.
#[must_use]
pub fn production_templates() -> PossibleValuesParser {
    PossibleValuesParser::new(
        looptake_core::production::template::all()
            .iter()
            .map(|template| template.id.as_str())
            .collect::<Vec<_>>(),
    )
}

/// Every view an element image can show, from `looptake_core`.
#[must_use]
pub fn element_view_values() -> PossibleValuesParser {
    PossibleValuesParser::new(
        looptake_core::View::ALL
            .iter()
            .map(|view| view.as_str())
            .collect::<Vec<_>>(),
    )
}

/// Every language the API generates, as `--language` accepts them.
///
/// Derived from `looptake_core::Language::ALL`, so the parity test checks the API, not a copy.
#[must_use]
pub fn language_tags() -> PossibleValuesParser {
    PossibleValuesParser::new(
        looptake_core::Language::ALL
            .iter()
            .map(|language| language.tag)
            .collect::<Vec<_>>(),
    )
}

/// A `PossibleValuesParser` over one of the sets above.
pub fn one_of(values: &[&'static str]) -> PossibleValuesParser {
    PossibleValuesParser::new(values.to_vec())
}

/// Where a `@file` or `@-` argument reads from.
///
/// A trait so tests can feed `@-` without temporary files or the shared process stdin.
pub trait InputSource: Send + Sync + fmt::Debug {
    fn read_stdin(&self) -> Result<String, CliError>;
    fn read_file(&self, path: &str) -> Result<String, CliError>;
}

/// The real one.
#[derive(Debug, Clone, Copy, Default)]
pub struct SystemInput;

impl InputSource for SystemInput {
    fn read_stdin(&self) -> Result<String, CliError> {
        use std::io::Read as _;
        let mut buffer = String::new();
        std::io::stdin()
            .read_to_string(&mut buffer)
            .map_err(|err| CliError::usage(format!("cannot read stdin: {err}")))?;
        Ok(buffer)
    }

    fn read_file(&self, path: &str) -> Result<String, CliError> {
        std::fs::read_to_string(path)
            .map_err(|err| CliError::usage(format!("cannot read {path}: {err}")))
    }
}

/// A JSON-valued parameter: inline JSON, `@file.json`, or `@-` for stdin.
///
/// The raw text is kept until [`JsonSource::resolve`] runs, so argument parsing stays pure:
/// `--help` opens nothing, and an unrelated typo fails before any file is read.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct JsonSource {
    raw: String,
    value: Option<Value>,
    flag: &'static str,
}

impl FromStr for JsonSource {
    type Err = std::convert::Infallible;

    fn from_str(raw: &str) -> Result<Self, Self::Err> {
        Ok(Self {
            raw: raw.to_owned(),
            value: None,
            flag: "",
        })
    }
}

impl JsonSource {
    /// Read the indirection and parse. Idempotent.
    ///
    /// `flag` is only used in the error message, which quotes the spelling the caller typed.
    pub fn resolve(&mut self, flag: &'static str, io: &dyn InputSource) -> Result<(), CliError> {
        self.flag = flag;
        if self.value.is_some() {
            return Ok(());
        }
        // A bare `@` is a literal: handles start with one.
        let text = match self.raw.strip_prefix('@') {
            Some("") | None => self.raw.clone(),
            Some("-") => io.read_stdin()?,
            Some(path) => io.read_file(path)?,
        };
        let value: Value = serde_json::from_str(text.trim()).map_err(|err| {
            CliError::usage(format!("--{flag} expects JSON: {err}"))
                .with_hint("Pass inline JSON, @file.json, or @- to read stdin.")
        })?;
        self.value = Some(value);
        Ok(())
    }

    /// The parsed value, once resolved.
    #[must_use]
    pub const fn value(&self) -> Option<&Value> {
        self.value.as_ref()
    }

    /// Merge `{platform: [ids]}` into this object, creating it if the caller passed no JSON.
    ///
    /// Used by `--vicevox acc_1`, a short form of `--selected-accounts`; the two compose.
    pub fn merge_string_list(&mut self, key: &str, ids: &[String]) {
        if ids.is_empty() {
            return;
        }
        let object = self
            .value
            .get_or_insert_with(|| Value::Object(serde_json::Map::new()));
        if !object.is_object() {
            // A non-object `--selected-accounts` is a caller error; do not make it look valid.
            return;
        }
        let Some(map) = object.as_object_mut() else {
            return;
        };
        let entry = map
            .entry(key.to_owned())
            .or_insert_with(|| Value::Array(Vec::new()));
        let Some(list) = entry.as_array_mut() else {
            return;
        };
        for id in ids {
            let candidate = Value::String(id.clone());
            if !list.contains(&candidate) {
                list.push(candidate);
            }
        }
    }

    /// Whether this object has at least one non-empty list in it.
    #[must_use]
    pub fn has_any_entry(&self) -> bool {
        self.value
            .as_ref()
            .and_then(Value::as_object)
            .is_some_and(|map| {
                map.values().any(|entry| match entry {
                    Value::Array(items) => !items.is_empty(),
                    Value::Null => false,
                    _ => true,
                })
            })
    }
}

/// Serialising an unresolved source is a dispatcher bug, so it fails loudly instead of sending
/// the raw string.
impl Serialize for JsonSource {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match &self.value {
            Some(value) => value.serialize(serializer),
            None => Err(serde::ser::Error::custom(format!(
                "--{} was never resolved to JSON",
                self.flag
            ))),
        }
    }
}

/// A text-valued parameter with the same `@file`, `@-` or inline indirection as [`JsonSource`].
///
/// Used for `--csv` on `posts import`; the text is not parsed as JSON. Not trimmed: a leading
/// blank line is an empty header row, which the endpoint must refuse rather than promote row two.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct TextSource {
    raw: String,
    text: Option<String>,
    flag: &'static str,
}

impl FromStr for TextSource {
    type Err = std::convert::Infallible;

    fn from_str(raw: &str) -> Result<Self, Self::Err> {
        Ok(Self {
            raw: raw.to_owned(),
            text: None,
            flag: "",
        })
    }
}

impl TextSource {
    /// Read the indirection. Idempotent, so calling it twice is harmless.
    pub fn resolve(&mut self, flag: &'static str, io: &dyn InputSource) -> Result<(), CliError> {
        self.flag = flag;
        if self.text.is_some() {
            return Ok(());
        }
        // A bare `@` is a literal, for [`JsonSource::resolve`]'s reason: handles start with one.
        let text = match self.raw.strip_prefix('@') {
            Some("") | None => self.raw.clone(),
            Some("-") => io.read_stdin()?,
            Some(path) => io.read_file(path)?,
        };
        self.text = Some(text);
        Ok(())
    }

    /// The resolved text, once read.
    #[must_use]
    pub fn text(&self) -> Option<&str> {
        self.text.as_deref()
    }
}

/// Serialising an unresolved source is a dispatcher bug, so it fails loudly instead of sending
/// the literal `@plan.csv` as the file.
impl Serialize for TextSource {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match &self.text {
            Some(text) => serializer.serialize_str(text),
            None => Err(serde::ser::Error::custom(format!(
                "--{} was never resolved to text",
                self.flag
            ))),
        }
    }
}

/// Turn a serialisable struct into a JSON object with the absent fields removed.
///
/// API defaults are shown, never sent: sending one would change the idempotency key and pin
/// behaviour the API may improve.
pub fn object_from<T: Serialize>(value: &T) -> Result<serde_json::Map<String, Value>, CliError> {
    let encoded = serde_json::to_value(value)
        .map_err(|err| CliError::usage(format!("cannot encode the request: {err}")))?;
    let Value::Object(map) = encoded else {
        return Err(CliError::failure(
            "internal: a request struct did not encode as an object",
        ));
    };
    Ok(map
        .into_iter()
        .filter(|(_, value)| !value.is_null())
        .collect())
}

/// Flatten a query object into the repeated pairs a URL wants.
///
/// Repeated keys, not comma-joined, so values may contain commas. Sorted by name (stable) so the
/// URL does not depend on struct field order.
#[must_use]
pub fn query_pairs(query: &Value) -> Vec<(String, String)> {
    let Some(map) = query.as_object() else {
        return Vec::new();
    };
    let mut pairs = Vec::new();
    for (name, value) in map {
        match value {
            Value::Array(items) => {
                for item in items {
                    pairs.push((name.clone(), scalar(item)));
                }
            }
            Value::Null => {}
            other => pairs.push((name.clone(), scalar(other))),
        }
    }
    pairs.sort_by(|left, right| left.0.cmp(&right.0));
    pairs
}

fn scalar(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        other => other.to_string(),
    }
}

#[cfg(test)]
pub(crate) mod testing {
    use super::{CliError, InputSource};

    /// Stdin and files, from memory.
    #[derive(Debug, Default)]
    pub(crate) struct FakeInput {
        pub(crate) stdin: Option<String>,
        pub(crate) files: std::collections::BTreeMap<String, String>,
    }

    impl FakeInput {
        pub(crate) fn with_stdin(text: &str) -> Self {
            Self {
                stdin: Some(text.to_owned()),
                files: std::collections::BTreeMap::new(),
            }
        }

        pub(crate) fn with_file(name: &str, text: &str) -> Self {
            let mut files = std::collections::BTreeMap::new();
            files.insert(name.to_owned(), text.to_owned());
            Self { stdin: None, files }
        }
    }

    impl InputSource for FakeInput {
        fn read_stdin(&self) -> Result<String, CliError> {
            self.stdin
                .clone()
                .ok_or_else(|| CliError::usage("nothing on stdin"))
        }

        fn read_file(&self, path: &str) -> Result<String, CliError> {
            self.files
                .get(path)
                .cloned()
                .ok_or_else(|| CliError::usage(format!("cannot read {path}: no such file")))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::testing::FakeInput;
    use super::*;
    use serde_json::json;

    fn source(raw: &str) -> JsonSource {
        raw.parse().expect("infallible")
    }

    #[test]
    fn inline_json_a_file_and_stdin_all_arrive_as_the_same_value() {
        let expected = json!({"version": 1, "slides": []});

        let mut inline = source(r#"{"version":1,"slides":[]}"#);
        inline
            .resolve("deck", &FakeInput::default())
            .expect("inline");
        assert_eq!(inline.value(), Some(&expected));

        let mut from_file = source("@deck.json");
        from_file
            .resolve(
                "deck",
                &FakeInput::with_file("deck.json", r#"{"version":1,"slides":[]}"#),
            )
            .expect("file");
        assert_eq!(from_file.value(), Some(&expected));

        let mut from_stdin = source("@-");
        from_stdin
            .resolve(
                "deck",
                &FakeInput::with_stdin(r#"{"version":1,"slides":[]}"#),
            )
            .expect("stdin");
        assert_eq!(from_stdin.value(), Some(&expected));
    }

    #[test]
    fn a_missing_file_names_the_flag_the_caller_typed() {
        let err = source("@nope.json")
            .resolve("cadence", &FakeInput::default())
            .expect_err("no such file");
        assert!(err.message.contains("nope.json"), "{}", err.message);
        assert_eq!(err.exit, crate::exit::Exit::Usage);
    }

    #[test]
    fn broken_json_is_a_usage_error_before_anything_is_sent() {
        let err = source("{not json")
            .resolve("deck", &FakeInput::default())
            .expect_err("invalid");
        assert!(
            err.message.starts_with("--deck expects JSON"),
            "{}",
            err.message
        );
        assert_eq!(err.exit, crate::exit::Exit::Usage);
    }

    #[test]
    fn platform_flags_merge_into_selected_accounts_without_replacing_it() {
        let mut selected = source(r#"{"vicevox":["acc_1"]}"#);
        selected
            .resolve("selected-accounts", &FakeInput::default())
            .expect("json");
        selected.merge_string_list("vicevox", &["acc_2".to_owned(), "acc_1".to_owned()]);
        assert_eq!(
            selected.value(),
            Some(&json!({"vicevox": ["acc_1", "acc_2"]}))
        );
        assert!(selected.has_any_entry());
    }

    #[test]
    fn platform_flags_alone_build_the_object() {
        let mut selected = JsonSource::default();
        assert!(!selected.has_any_entry());
        selected.merge_string_list("vicevox", &["acc_1".to_owned()]);
        assert_eq!(selected.value(), Some(&json!({"vicevox": ["acc_1"]})));
        assert!(selected.has_any_entry());
    }

    #[test]
    fn an_unresolved_source_refuses_to_serialise() {
        // Otherwise it would go on the wire as the string "{...}" and fail with a 400.
        let err = serde_json::to_value(source("{}")).expect_err("refuses");
        assert!(err.to_string().contains("never resolved"), "{err}");
    }

    #[test]
    fn absent_fields_are_removed_rather_than_sent_as_null() {
        #[derive(serde::Serialize)]
        #[serde(rename_all = "camelCase")]
        struct Body {
            caption: Option<String>,
            scheduled_time: Option<String>,
        }
        let map = object_from(&Body {
            caption: Some("hi".to_owned()),
            scheduled_time: None,
        })
        .expect("encodes");
        assert_eq!(map.len(), 1);
        assert_eq!(map.get("caption"), Some(&json!("hi")));
        assert!(!map.contains_key("scheduledTime"));
    }

    #[test]
    fn a_list_query_becomes_repeated_keys() {
        let pairs = query_pairs(&json!({"status": "scheduled", "limit": 20, "ids": ["a", "b"]}));
        assert_eq!(
            pairs,
            vec![
                ("ids".to_owned(), "a".to_owned()),
                ("ids".to_owned(), "b".to_owned()),
                ("limit".to_owned(), "20".to_owned()),
                ("status".to_owned(), "scheduled".to_owned()),
            ]
        );
    }

    #[test]
    fn the_value_sets_written_down_here_are_the_ones_the_api_documents() {
        // These four have no domain type, so this is the only place their contents are asserted.
        assert_eq!(ASSET_KINDS, &["image", "video", "audio", "font"]);
        assert_eq!(ASSET_SOURCES, &["upload", "lab", "import"]);
        assert_eq!(OWNER_TYPES, &["brand", "influencer"]);
        assert_eq!(SCHEDULE_MODES, &["asap", "scheduled", "draft"]);
        assert_eq!(
            WEBHOOK_EVENTS,
            &[
                "post.published",
                "post.failed",
                "content.ready",
                "usage.threshold",
                "lab.item.finished"
            ]
        );
    }
}
