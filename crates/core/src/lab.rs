//! What a Lab run makes, and how the runs that chain several models are quoted.
//!
//! Most run kinds compare models of one catalog kind. Voice change and dubbing chain a
//! transcriber, a chat model (dubbing only) and a speech model; lip-sync, re-sync, remix and face
//! swap take any model tagged for them; a caption run takes a transcriber that times each word.
//! A lip-sync or re-sync with a script speaks it first. Their quotes are estimates from the
//! source or script length, held at 1.5 times like every other item and settled at the sum of
//! the receipts. `estimateRun` in `apps/web/src/lib/director.ts` uses the
//! same constants, so the page shows what the API holds.

use crate::catalog::{
    Catalog, CatalogModel, DEFAULT_AVATAR_MODEL, DEFAULT_TRANSCRIBE_MODEL, ModelKind, QuoteInput,
    provider_usd,
};

/// Characters of text a voice speaks per second, near enough for a quote. The catalog sync
/// converts per-second and per-token speech prices at the same rate.
pub const SPEECH_CHARS_PER_SECOND: u32 = 15;

/// What translating a minute of speech costs the chat model, in USD, as quoted. The receipt
/// replaces it.
pub const TRANSLATE_USD_PER_MINUTE: f64 = 0.005;

/// The tag a model carries when it lip-syncs a portrait to a recording.
pub const LIPSYNC_TAG: &str = "lipsync";

/// The speech model a lip-sync or re-sync script is spoken with when the caller names none: the
/// first featured speech model, the one the Lab's speech mode starts with.
pub const DEFAULT_SPEECH_MODEL: &str = "elevenlabs/eleven-v4";

/// The tag a model carries when it remakes a clip: a character from a picture performing the
/// clip's motion, or a thing in the clip swapped.
pub const REMIX_TAG: &str = "remix";

/// The tag a model carries when it puts the face in a picture on the person in a clip.
pub const FACESWAP_TAG: &str = "faceswap";

/// What a face swap's caller agrees to, stored with the run.
pub const FACESWAP_CONSENT: &str =
    "I have the right to use this face. I will not use it to impersonate or mislead anyone.";

/// The longest clip a remix or face swap works on, in seconds: the longest a remix model makes.
pub const MAX_REMIX_SECONDS: u32 = 30;

/// The longest clip a caption run works on, in seconds.
pub const MAX_CAPTION_SECONDS: u32 = 300;

/// What a motion remix asks of the model, before the caller's own direction.
pub const MOTION_PROMPT: &str = "Replace the main person or character in video 1 with the \
     character from image 1. The character performs the same moves with the same timing, \
     framing, camera and background as video 1, and keeps its own look from image 1.";

/// What a re-sync asks of the clip's frame when the caller asks nothing.
pub const RESYNC_PROMPT: &str = "Talk to the camera with natural lip, jaw and head movement. Keep \
     the face, hair, clothes, body, light and background as they are in the picture.";

/// What a face swap asks of the model, before the caller's own direction.
pub const FACESWAP_PROMPT: &str = "Swap the face of the person in video 1 for the face of the \
     person in image 1, including the hair. Keep everything else from video 1: the body, the \
     clothes, the hands, the moves, the expressions, the timing, the light and the camera.";

/// How a remix remakes its clip.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RemixMode {
    /// The character in a picture performs the clip's motion.
    Motion,
    /// A thing in the clip is replaced, as the caller describes, optionally after a picture.
    Swap,
}

impl RemixMode {
    pub const ALL: [Self; 2] = [Self::Motion, Self::Swap];

    /// The wire string.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Motion => "motion",
            Self::Swap => "swap",
        }
    }

    #[must_use]
    pub fn parse(value: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|mode| mode.as_str() == value)
    }
}

/// The prompt a remix sends: the mode's instruction and the caller's words. A swap's words are
/// the instruction; with a picture, the new thing looks like it.
#[must_use]
pub fn remix_prompt(mode: RemixMode, words: Option<&str>, picture: bool) -> String {
    let words = words.map(str::trim).filter(|words| !words.is_empty());
    match mode {
        RemixMode::Motion => words.map_or_else(
            || MOTION_PROMPT.to_owned(),
            |words| format!("{MOTION_PROMPT}\n{words}"),
        ),
        RemixMode::Swap => {
            let mut prompt = words.unwrap_or_default().to_owned();
            if picture {
                prompt.push_str(" The new subject looks like image 1.");
            }
            prompt.push_str(
                " Keep everything else in the source video the same: the people, the moves, the \
                 timing, the light and the camera.",
            );
            prompt.trim_start().to_owned()
        }
    }
}

/// The prompt a face swap sends: the swap, then the caller's words.
#[must_use]
pub fn faceswap_prompt(words: Option<&str>) -> String {
    match words.map(str::trim).filter(|words| !words.is_empty()) {
        Some(words) => format!("{FACESWAP_PROMPT}\n{words}"),
        None => FACESWAP_PROMPT.to_owned(),
    }
}

/// The ratio in `ratios` closest to a `width` x `height` frame, for a model that makes only the
/// ratios it lists. `None` with no ratios or no frame size.
#[must_use]
pub fn nearest_ratio(width: u32, height: u32, ratios: &[String]) -> Option<&str> {
    if width == 0 || height == 0 {
        return None;
    }
    let target = f64::from(width) / f64::from(height);
    // How many times wider or narrower than the frame: 1 is the same shape.
    let distance = |ratio: &str| {
        let (w, h) = ratio.split_once(':')?;
        let (w, h) = (w.parse::<f64>().ok()?, h.parse::<f64>().ok()?);
        (w > 0.0 && h > 0.0).then(|| {
            let shape = w / h;
            if shape > target {
                shape / target
            } else {
                target / shape
            }
        })
    };
    ratios
        .iter()
        .filter_map(|ratio| Some((distance(ratio)?, ratio.as_str())))
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .map(|(_, ratio)| ratio)
}

/// What a run makes.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize, serde::Deserialize,
)]
#[serde(rename_all = "lowercase")]
pub enum LabKind {
    Video,
    Edit,
    Avatar,
    Upscale,
    Image,
    /// Text to speech.
    Speech,
    /// Voice change: a recording transcribed, then spoken again in another voice.
    Voice,
    Music,
    /// A clip's speech in another language, one item per language.
    Dub,
    /// A portrait lip-synced to a recording.
    Lipsync,
    /// A clip's speech transcribed and burned in as captions.
    Caption,
    /// A clip remade: a character performs its motion, or a thing in it is swapped.
    Remix,
    /// The face in a picture put on the person in a clip.
    Faceswap,
    /// A clip cut to a stretch of it. This and the next five run only `ffmpeg`: see
    /// [`crate::clip_tools`].
    Trim,
    /// A clip put in another frame, cropped or over a blurred fill.
    Reframe,
    /// A clip's sound pulled out as an MP3, or taken off.
    Sound,
    /// A clip played faster or slower, its sound at its own pitch.
    Speed,
    /// A colour preset on a clip.
    Grade,
    /// Clips played one after another, with a track under them.
    Join,
    /// A picture's background removed. This and the next two run on image models: see
    /// [`crate::image_tools`].
    Cutout,
    /// A picture lit again.
    Relight,
    /// A picture extended to a new frame.
    Expand,
    /// One frame of a clip lip-synced to new speech: the head and face move with it.
    Resync,
}

impl LabKind {
    /// Every kind, in the order the `lab_runs.kind` check lists them.
    pub const ALL: [Self; 23] = [
        Self::Video,
        Self::Edit,
        Self::Avatar,
        Self::Upscale,
        Self::Image,
        Self::Speech,
        Self::Voice,
        Self::Music,
        Self::Dub,
        Self::Lipsync,
        Self::Caption,
        Self::Remix,
        Self::Faceswap,
        Self::Trim,
        Self::Reframe,
        Self::Sound,
        Self::Speed,
        Self::Grade,
        Self::Join,
        Self::Cutout,
        Self::Relight,
        Self::Expand,
        Self::Resync,
    ];

    /// The wire string.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Video => "video",
            Self::Edit => "edit",
            Self::Avatar => "avatar",
            Self::Upscale => "upscale",
            Self::Image => "image",
            Self::Speech => "speech",
            Self::Voice => "voice",
            Self::Music => "music",
            Self::Dub => "dub",
            Self::Lipsync => "lipsync",
            Self::Caption => "caption",
            Self::Remix => "remix",
            Self::Faceswap => "faceswap",
            Self::Trim => "trim",
            Self::Reframe => "reframe",
            Self::Sound => "sound",
            Self::Speed => "speed",
            Self::Grade => "grade",
            Self::Join => "join",
            Self::Cutout => "cutout",
            Self::Relight => "relight",
            Self::Expand => "expand",
            Self::Resync => "resync",
        }
    }

    /// The kind of model a run of this kind compares. `None` for the kinds that take any model
    /// carrying their tag (see [`Self::tag`]) and for the clip tools, which take none.
    #[must_use]
    pub const fn model_kind(self) -> Option<ModelKind> {
        match self {
            Self::Video => Some(ModelKind::Video),
            Self::Edit => Some(ModelKind::Edit),
            Self::Avatar => Some(ModelKind::Avatar),
            Self::Upscale => Some(ModelKind::Upscale),
            Self::Image | Self::Cutout | Self::Relight | Self::Expand => Some(ModelKind::Image),
            Self::Speech | Self::Voice | Self::Dub => Some(ModelKind::Speech),
            Self::Music => Some(ModelKind::Music),
            Self::Caption => Some(ModelKind::Transcription),
            Self::Lipsync
            | Self::Resync
            | Self::Remix
            | Self::Faceswap
            | Self::Trim
            | Self::Reframe
            | Self::Sound
            | Self::Speed
            | Self::Grade
            | Self::Join => None,
        }
    }

    /// Whether the run only runs `ffmpeg` on our workers: no model, no charge.
    #[must_use]
    pub const fn is_clip_tool(self) -> bool {
        matches!(
            self,
            Self::Trim | Self::Reframe | Self::Sound | Self::Speed | Self::Grade | Self::Join
        )
    }

    /// Whether the run sends a picture to an image model with a fixed instruction.
    #[must_use]
    pub const fn is_image_tool(self) -> bool {
        matches!(self, Self::Cutout | Self::Relight | Self::Expand)
    }

    /// The tag a model needs for a run of this kind, for the kinds that take models of several
    /// catalog kinds.
    #[must_use]
    pub const fn tag(self) -> Option<&'static str> {
        match self {
            Self::Lipsync | Self::Resync => Some(LIPSYNC_TAG),
            Self::Remix => Some(REMIX_TAG),
            Self::Faceswap => Some(FACESWAP_TAG),
            _ => None,
        }
    }

    /// Whether `model` can run in a run of this kind. A caption run needs a transcriber that
    /// returns timestamps; an image tool, an image model that takes a reference.
    #[must_use]
    pub fn takes(self, model: &CatalogModel) -> bool {
        if self.is_image_tool() {
            return crate::image_tools::edits_pictures(model);
        }
        match (self.model_kind(), self.tag()) {
            (Some(ModelKind::Transcription), _) => {
                model.kind == ModelKind::Transcription
                    && model.takes_param("timestamp_granularities")
            }
            (Some(kind), _) => model.kind == kind,
            (None, Some(tag)) => model.has_tag(tag),
            (None, None) => false,
        }
    }

    /// Whether the run's items work on a source recording or clip the caller sent.
    #[must_use]
    pub const fn has_source(self) -> bool {
        matches!(
            self,
            Self::Edit
                | Self::Upscale
                | Self::Voice
                | Self::Dub
                | Self::Caption
                | Self::Remix
                | Self::Faceswap
                | Self::Trim
                | Self::Reframe
                | Self::Sound
                | Self::Speed
                | Self::Grade
                | Self::Resync
        )
    }
}

impl From<ModelKind> for LabKind {
    fn from(kind: ModelKind) -> Self {
        match kind {
            ModelKind::Video => Self::Video,
            ModelKind::Edit => Self::Edit,
            ModelKind::Avatar => Self::Avatar,
            ModelKind::Upscale => Self::Upscale,
            ModelKind::Image => Self::Image,
            ModelKind::Speech | ModelKind::Transcription => Self::Speech,
            ModelKind::Music => Self::Music,
        }
    }
}

impl std::fmt::Display for LabKind {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

/// A string that is not a run kind.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("`{0}` is not a lab run kind")]
pub struct UnknownLabKind(pub String);

impl std::str::FromStr for LabKind {
    type Err = UnknownLabKind;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::ALL
            .into_iter()
            .find(|kind| kind.as_str() == s)
            .ok_or_else(|| UnknownLabKind(s.chars().take(64).collect()))
    }
}

/// Characters of speech in `seconds` of a recording.
#[must_use]
pub const fn spoken_characters(seconds: u32) -> u32 {
    seconds.saturating_mul(SPEECH_CHARS_PER_SECOND)
}

/// The provider's price for transcribing `seconds` of audio with the default transcriber, in USD.
/// The worker records it as the receipt when the real one never shows. as a receipt when the real one never shows.
#[must_use]
pub fn transcribe_usd(seconds: u32) -> f64 {
    Catalog::get()
        .model(DEFAULT_TRANSCRIBE_MODEL)
        .map_or(0.0, |model| {
            provider_usd(
                model,
                &QuoteInput {
                    seconds: Some(seconds),
                    ..QuoteInput::default()
                },
            )
        })
}

/// The provider's price for translating `seconds` of speech, in USD:
/// [`TRANSLATE_USD_PER_MINUTE`] per started minute.
#[must_use]
pub fn translate_usd(seconds: u32) -> f64 {
    TRANSLATE_USD_PER_MINUTE * f64::from(seconds.div_ceil(60).max(1))
}

/// The provider's price for speaking what `seconds` of a recording said, with `speech`, in USD.
#[must_use]
pub fn respeak_usd(speech: &CatalogModel, seconds: u32) -> f64 {
    provider_usd(
        speech,
        &QuoteInput {
            characters: Some(spoken_characters(seconds)),
            ..QuoteInput::default()
        },
    )
}

/// One voice-change item at the providers' prices: transcribe the source, then speak it again.
///
#[must_use]
pub fn voice_change_usd(speech: &CatalogModel, seconds: u32) -> f64 {
    transcribe_usd(seconds) + respeak_usd(speech, seconds)
}

/// One dub item at the providers' prices: transcribe the source, translate it, then speak it in
/// the new language.
#[must_use]
pub fn dub_usd(speech: &CatalogModel, seconds: u32) -> f64 {
    transcribe_usd(seconds) + translate_usd(seconds) + respeak_usd(speech, seconds)
}

/// The provider's price for transcribing `seconds` of a clip with `transcriber`, in USD:
/// a caption run's first step. Burning edited lines calls no model and is quoted at
/// nothing.
#[must_use]
pub fn caption_usd(transcriber: &CatalogModel, seconds: u32) -> f64 {
    provider_usd(
        transcriber,
        &QuoteInput {
            seconds: Some(seconds),
            ..QuoteInput::default()
        },
    )
}

/// Seconds a script takes to say, near enough for a quote: [`SPEECH_CHARS_PER_SECOND`], at least
/// one.
#[must_use]
pub const fn spoken_seconds(characters: u32) -> u32 {
    let seconds = characters.div_ceil(SPEECH_CHARS_PER_SECOND);
    if seconds == 0 { 1 } else { seconds }
}

/// The provider's price for saying `characters` with `speech`, in USD.
#[must_use]
pub fn speech_usd(speech: &CatalogModel, characters: u32) -> f64 {
    provider_usd(
        speech,
        &QuoteInput {
            characters: Some(characters),
            ..QuoteInput::default()
        },
    )
}

/// The provider's price for lip-syncing `seconds` of speech with `model` at `tier`, in USD:
/// one picture in, the portrait or the frame. A re-sync's frame is picked with ffmpeg
/// on our servers and costs nothing.
#[must_use]
pub fn lipsync_usd(model: &CatalogModel, tier: &str, seconds: u32) -> f64 {
    provider_usd(
        model,
        &QuoteInput {
            tier: Some(tier.to_owned()),
            seconds: Some(seconds),
            audio: Some(false),
            images: Some(1),
            ..QuoteInput::default()
        },
    )
}

/// One lip-sync or re-sync item at the providers' prices: a script of `script` characters spoken
/// first with `speech`, when there is one, then `seconds` of speech lip-synced.
#[must_use]
pub fn lips_usd(
    model: &CatalogModel,
    tier: &str,
    seconds: u32,
    script: Option<(&CatalogModel, u32)>,
) -> f64 {
    lipsync_usd(model, tier, seconds)
        + script.map_or(0.0, |(speech, characters)| speech_usd(speech, characters))
}

/// What re-syncing the lips of a dubbed clip of `seconds` adds to each dub item, in USD:
/// [`DEFAULT_AVATAR_MODEL`] at its default tier.
#[must_use]
pub fn resync_dub_usd(seconds: u32) -> f64 {
    Catalog::get()
        .model(DEFAULT_AVATAR_MODEL)
        .map_or(0.0, |model| {
            lipsync_usd(model, model.default_tier(), seconds)
        })
}

/// Seconds of output a remix or face swap asks `model` for, to cover a source of `seconds`: the
/// shortest length it makes that is at least as long. An edit model lists no lengths and keeps
/// the source's. `None` when the model makes no length that long.
#[must_use]
pub fn remix_seconds(model: &CatalogModel, seconds: u32) -> Option<u32> {
    if model.durations.is_empty() {
        return Some(seconds);
    }
    model
        .durations
        .iter()
        .copied()
        .filter(|length| *length >= seconds)
        .min()
}

/// One remix or face swap item at `tier`, at the provider's price in USD. The
/// provider reads the source clip as well as making a new one, so the price is the rate for the
/// output plus the source; a model priced by the source alone (an edit model) is priced for the
/// source.
#[must_use]
pub fn remix_usd(model: &CatalogModel, tier: &str, seconds: u32) -> f64 {
    let out = remix_seconds(model, seconds).unwrap_or(seconds);
    let quoted = if model.kind == ModelKind::Video {
        out.saturating_add(seconds)
    } else {
        seconds
    };
    provider_usd(
        model,
        &QuoteInput {
            tier: Some(tier.to_owned()),
            seconds: Some(quoted),
            audio: Some(false),
            ..QuoteInput::default()
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn model(id: &str) -> &'static CatalogModel {
        Catalog::get().model(id).expect("in the catalog")
    }

    #[test]
    fn kinds_round_trip_and_name_the_models_they_take() {
        use std::str::FromStr as _;
        for kind in LabKind::ALL {
            assert_eq!(LabKind::from_str(kind.as_str()).expect("parse"), kind);
            assert_eq!(
                serde_json::to_string(&kind).expect("serialise"),
                format!("\"{kind}\"")
            );
        }
        assert!(LabKind::from_str("transcription").is_err());
        for kind in ModelKind::ALL {
            if kind != ModelKind::Transcription {
                assert_eq!(LabKind::from(kind).as_str(), kind.as_str());
            }
        }
        let eleven = model("elevenlabs/eleven-v4");
        assert!(LabKind::Speech.takes(eleven) && LabKind::Voice.takes(eleven));
        assert!(LabKind::Dub.takes(eleven) && !LabKind::Music.takes(eleven));
        assert!(LabKind::Lipsync.takes(model("heygen/avatar-iv")));
        assert!(
            !LabKind::Lipsync.takes(model("bytedance/seedance-2.0-mini")),
            "Seedance ignores the recording"
        );
        assert!(!LabKind::Speech.takes(model(DEFAULT_TRANSCRIBE_MODEL)));
        assert!(LabKind::Caption.takes(model(DEFAULT_TRANSCRIBE_MODEL)));
        assert!(
            !LabKind::Caption.takes(model("openai/gpt-4o-transcribe")),
            "no timestamps"
        );
        assert!(LabKind::Remix.takes(model("bytedance/seedance-2.0-mini")));
        assert!(LabKind::Remix.takes(model("black-forest-labs/flux-video-edit")));
        assert!(!LabKind::Remix.takes(model("runway/aleph-2")));
        assert!(LabKind::Faceswap.takes(model("alibaba/wan-3.0")));
        assert!(
            !LabKind::Faceswap.takes(model("bytedance/seedance-2.0-mini")),
            "Seedance refuses real faces"
        );
        assert!(LabKind::Caption.has_source() && LabKind::Faceswap.has_source());
        let nano = model(crate::image_tools::IMAGE_EDIT_MODEL);
        for kind in [LabKind::Cutout, LabKind::Relight, LabKind::Expand] {
            assert!(kind.is_image_tool() && !kind.is_clip_tool() && kind.takes(nano));
            assert!(
                !kind.takes(model("recraft/recraft-v4.1-flash")),
                "no reference"
            );
        }
        for kind in LabKind::ALL.into_iter().filter(|kind| kind.is_clip_tool()) {
            assert!(kind.model_kind().is_none() && kind.tag().is_none());
            assert!(!kind.takes(nano));
        }
        assert!(LabKind::Trim.has_source() && !LabKind::Join.has_source());
        assert!(LabKind::Resync.takes(model("heygen/avatar-iv")) && LabKind::Resync.has_source());
        assert!(!LabKind::Resync.takes(model("bytedance/seedance-2.0-mini")));
        assert!(
            !LabKind::Lipsync.has_source(),
            "a lip-sync animates a portrait"
        );
    }

    #[test]
    fn a_lip_sync_is_quoted_for_the_speech_and_the_script_said_first() {
        let speech = model(DEFAULT_SPEECH_MODEL);
        assert_eq!(speech.kind, ModelKind::Speech);
        assert!(
            speech.default_voice().is_some(),
            "a stock voice to speak in"
        );
        assert_eq!(spoken_seconds(0), 1);
        assert_eq!(spoken_seconds(15), 1);
        assert_eq!(spoken_seconds(16), 2);
        let avatar = model(DEFAULT_AVATAR_MODEL);
        // $0.05 a second at 720p.
        assert!((lipsync_usd(avatar, "720p", 6) - 0.3).abs() < 1e-9);
        // 90 characters at $0.08 per 1,000, then six seconds of lip-sync.
        let usd = lips_usd(avatar, "720p", 6, Some((speech, 90)));
        assert!((usd - (0.3 + 0.0072)).abs() < 1e-9, "{usd}");
        assert!((lips_usd(avatar, "720p", 6, None) - 0.3).abs() < 1e-9);
        assert!((resync_dub_usd(8) - 0.4).abs() < 1e-9);
    }

    #[test]
    fn a_remix_is_quoted_for_the_source_and_the_new_clip() {
        let wan = model("alibaba/wan-3.0");
        assert_eq!(remix_seconds(wan, 6), Some(6));
        let seedance = model("bytedance/seedance-2.0-mini");
        assert_eq!(remix_seconds(seedance, 3), Some(4), "its shortest is four");
        assert_eq!(
            remix_seconds(seedance, 16),
            None,
            "it makes fifteen at most"
        );
        // Six seconds read and six made at 480p, $0.05 a second.
        assert!((remix_usd(wan, "480p", 6) - 0.6).abs() < 1e-9);
        let flux = model("black-forest-labs/flux-video-edit");
        assert_eq!(remix_seconds(flux, 9), Some(9));
        assert!(
            (remix_usd(flux, "*", 5) - 0.15).abs() < 1e-9,
            "the source only"
        );
        let whisper = model(DEFAULT_TRANSCRIBE_MODEL);
        let per_minute = whisper.from_usd();
        assert!((caption_usd(whisper, 60) - per_minute).abs() < 1e-12);
    }

    #[test]
    fn a_remix_prompt_carries_the_mode_and_the_callers_words() {
        for mode in RemixMode::ALL {
            assert_eq!(RemixMode::parse(mode.as_str()), Some(mode));
        }
        assert!(RemixMode::parse("restyle").is_none());
        assert_eq!(
            remix_prompt(RemixMode::Motion, Some("  "), true),
            MOTION_PROMPT
        );
        assert!(remix_prompt(RemixMode::Motion, Some("Slower."), true).ends_with("\nSlower."));
        let swap = remix_prompt(RemixMode::Swap, Some("Replace the cup with a lemon."), true);
        assert!(
            swap.starts_with("Replace the cup with a lemon. The new subject looks like image 1.")
        );
        let plain = remix_prompt(RemixMode::Swap, Some("Make the car red."), false);
        assert!(!plain.contains("image 1") && plain.contains("the same"));
        assert!(faceswap_prompt(None).starts_with("Swap the face"));
        assert!(faceswap_prompt(Some("Keep the smile.")).ends_with("\nKeep the smile."));
    }

    #[test]
    fn the_nearest_ratio_is_the_one_a_model_makes() {
        let ratios: Vec<String> = ["16:9", "1:1", "9:16"].map(str::to_owned).to_vec();
        assert_eq!(nearest_ratio(720, 1280, &ratios), Some("9:16"));
        assert_eq!(
            nearest_ratio(1080, 1350, &ratios),
            Some("1:1"),
            "4:5 is closest to square"
        );
        assert_eq!(nearest_ratio(1920, 800, &ratios), Some("16:9"));
        assert_eq!(nearest_ratio(0, 1280, &ratios), None);
        assert_eq!(nearest_ratio(720, 1280, &[]), None);
    }

    #[test]
    fn a_voice_change_is_the_transcript_plus_the_speech() {
        let kokoro = model("hexgrad/kokoro-82m");
        // A minute: 900 characters at $0.004 per 1,000, plus a minute of transcription.
        let speech = 0.004 * 0.9;
        let stt = model(DEFAULT_TRANSCRIBE_MODEL).from_usd();
        assert!((voice_change_usd(kokoro, 60) - (speech + stt)).abs() < 1e-12);
        assert!((dub_usd(kokoro, 60) - (speech + stt + 0.005)).abs() < 1e-12);
        assert!(
            (translate_usd(61) - 0.01).abs() < 1e-12,
            "per started minute"
        );
        assert!((translate_usd(1) - 0.005).abs() < 1e-12);
    }
}
