//! A Lab plan: a chain of at most [`MAX_STEPS`] steps, where a step may take the outputs of
//! earlier ones.
//!
//! The API checks a plan, prices each step and stores it as `lab_chains.steps`; nothing runs
//! until the customer presses Run. The worker then starts a step once every step it takes from has
//! succeeded, puts their outputs into its run ([`fill`]), and stops the chain at the first failure
//! ([`advance`]). A post step makes a scheduled post, or one that waits for approval, from its
//! input video.

use chrono::{DateTime, Utc};
use serde_json::{Value, json};
use uuid::Uuid;

use crate::{AccountId, Declarations, LabKind, Platform};

/// The most steps one plan has.
pub const MAX_STEPS: usize = 8;

/// The most steps one step takes from: a join's ten clips and its track.
pub const MAX_INPUTS: usize = 11;

/// What a step makes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Output {
    Video,
    Image,
    Audio,
    /// A scheduled post, or one waiting for approval.
    Post,
}

impl Output {
    /// The wire string.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Video => "video",
            Self::Image => "image",
            Self::Audio => "audio",
            Self::Post => "post",
        }
    }
}

/// Where an earlier step's output goes in a step's run.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Slot {
    /// `sourceVideoUrl`: the clip a tool works on.
    SourceVideo,
    /// `sourceImageUrl`: the picture an image tool works on.
    SourceImage,
    /// `sourceAudioUrl`: the recording a dub works on.
    SourceAudio,
    /// `firstFrame`: the picture a video starts from, or the portrait a lip-sync moves.
    FirstFrame,
    /// One of `references`: a picture an image takes after, or an avatar's portrait.
    Reference,
    /// `audioUrl`: the recording a lip-sync follows.
    Recording,
    /// One of a join's clips, in the order the step names them.
    Clip,
    /// A join's track.
    Track,
    /// The video a post publishes.
    Post,
}

/// Why a step cannot take the inputs it names.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("{}", self.message())]
pub enum InputError {
    NoInput,
    OneVideo,
    OneImage,
    Pictures,
    Portrait,
    FirstFrame,
    Dub,
    Join,
    Lipsync,
    Post,
}

impl InputError {
    /// What is wrong, in a sentence.
    #[must_use]
    pub const fn message(self) -> &'static str {
        match self {
            Self::NoInput => "This tool takes no earlier step.",
            Self::OneVideo => "This tool takes one earlier video.",
            Self::OneImage => "This tool takes one earlier picture.",
            Self::Pictures => "A picture step takes earlier pictures only, as references.",
            Self::Portrait => "An avatar takes at most one earlier picture, its portrait.",
            Self::FirstFrame => "A video step takes at most one earlier picture, its first frame.",
            Self::Dub => "A dub takes one earlier video or recording.",
            Self::Join => "A join takes 2 to 10 earlier videos and at most one earlier track.",
            Self::Lipsync => "A lip-sync takes one earlier picture and one earlier recording.",
            Self::Post => "A post takes one earlier video.",
        }
    }
}

/// The slot each input of a `kind` step goes to, in order, from the outputs of the steps it
/// names. A step that names none takes its sources from its own settings.
///
/// # Errors
///
/// [`InputError`] when the kind is not chained or the inputs do not fit it.
pub fn slots_for(kind: LabKind, inputs: &[Output]) -> Result<Vec<Slot>, InputError> {
    let only = |output: Output, slot: Slot, error: InputError| match inputs {
        [] => Ok(Vec::new()),
        [one] if *one == output => Ok(vec![slot]),
        _ => Err(error),
    };
    match kind {
        LabKind::Video => only(Output::Image, Slot::FirstFrame, InputError::FirstFrame),
        LabKind::Avatar => only(Output::Image, Slot::Reference, InputError::Portrait),
        LabKind::Image => {
            if inputs.iter().all(|input| *input == Output::Image) {
                Ok(vec![Slot::Reference; inputs.len()])
            } else {
                Err(InputError::Pictures)
            }
        }
        LabKind::Speech | LabKind::Music => {
            if inputs.is_empty() {
                Ok(Vec::new())
            } else {
                Err(InputError::NoInput)
            }
        }
        LabKind::Caption
        | LabKind::Reframe
        | LabKind::Trim
        | LabKind::Speed
        | LabKind::Grade
        | LabKind::Sound
        | LabKind::Upscale
        | LabKind::Edit
        | LabKind::Voice
        | LabKind::Remix
        | LabKind::Faceswap
        | LabKind::Resync => only(Output::Video, Slot::SourceVideo, InputError::OneVideo),
        LabKind::Cutout | LabKind::Relight | LabKind::Expand => {
            only(Output::Image, Slot::SourceImage, InputError::OneImage)
        }
        LabKind::Dub => match inputs {
            [] => Ok(Vec::new()),
            [Output::Video] => Ok(vec![Slot::SourceVideo]),
            [Output::Audio] => Ok(vec![Slot::SourceAudio]),
            _ => Err(InputError::Dub),
        },
        LabKind::Join => {
            if inputs.is_empty() {
                return Ok(Vec::new());
            }
            let clips = inputs
                .iter()
                .filter(|&&input| input == Output::Video)
                .count();
            let tracks = inputs
                .iter()
                .filter(|&&input| input == Output::Audio)
                .count();
            if !crate::clip_tools::JOIN_CLIPS.contains(&clips)
                || tracks > 1
                || clips + tracks != inputs.len()
            {
                return Err(InputError::Join);
            }
            Ok(inputs
                .iter()
                .map(|input| {
                    if *input == Output::Video {
                        Slot::Clip
                    } else {
                        Slot::Track
                    }
                })
                .collect())
        }
        LabKind::Lipsync => match inputs {
            [] => Ok(Vec::new()),
            [Output::Image, Output::Audio] => Ok(vec![Slot::FirstFrame, Slot::Recording]),
            [Output::Audio, Output::Image] => Ok(vec![Slot::Recording, Slot::FirstFrame]),
            _ => Err(InputError::Lipsync),
        },
    }
}

/// The slots of a post step.
///
/// # Errors
///
/// [`InputError::Post`] unless it names exactly one earlier video.
pub fn post_slots(inputs: &[Output]) -> Result<Vec<Slot>, InputError> {
    match inputs {
        [Output::Video] => Ok(vec![Slot::Post]),
        _ => Err(InputError::Post),
    }
}

/// Where a step is.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum StepState {
    /// Waiting for the steps it takes from.
    #[default]
    Waiting,
    Running,
    Succeeded,
    Failed,
    /// Never started: an earlier step failed.
    Skipped,
}

impl StepState {
    /// The wire string.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Waiting => "waiting",
            Self::Running => "running",
            Self::Succeeded => "succeeded",
            Self::Failed => "failed",
            Self::Skipped => "skipped",
        }
    }
}

/// Where a chain is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ChainStatus {
    Running,
    Succeeded,
    Failed,
}

impl ChainStatus {
    pub const ALL: [Self; 3] = [Self::Running, Self::Succeeded, Self::Failed];

    /// The wire string.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Running => "running",
            Self::Succeeded => "succeeded",
            Self::Failed => "failed",
        }
    }
}

/// A string that is not a chain status.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("`{0}` is not a chain status")]
pub struct UnknownChainStatus(pub String);

impl std::str::FromStr for ChainStatus {
    type Err = UnknownChainStatus;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        Self::ALL
            .into_iter()
            .find(|status| status.as_str() == value)
            .ok_or_else(|| UnknownChainStatus(value.to_owned()))
    }
}

/// The run a step starts, worked out when the plan was checked: the worker only fills in its
/// inputs.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RunTemplate {
    pub kind: LabKind,
    pub prompt: String,
    pub draft: bool,
    /// The run's `params`, every input from an earlier step still empty.
    pub params: Value,
    pub model: String,
    pub tier: String,
    pub seed: Option<i64>,
    /// The item's own `params`.
    pub item_params: Value,
    /// The quote, in micro-USD.
    pub quote_micros: i64,
    /// What the item reserves, in micro-USD.
    pub reserved_micros: i64,
}

/// One account a post step publishes to.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PostTarget {
    pub account_id: AccountId,
    pub platform: Platform,
    pub handle: String,
    /// The account's network, such as `tiktok`. `None` on a plan stored before it was recorded.
    #[serde(default)]
    pub vicevox_platform: Option<String>,
}

/// The post a post step makes.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PostTemplate {
    pub targets: Vec<PostTarget>,
    /// When it publishes. A video that is ready later publishes when it is ready.
    pub at: DateTime<Utc>,
    pub timezone: String,
    pub caption: String,
    pub hashtags: Vec<String>,
    #[serde(default)]
    pub declarations: Declarations,
    /// It waits for a reviewer: the workspace asks for approval, or the author's seat does.
    pub approval: bool,
    /// A test key's post never reaches a platform.
    #[serde(default)]
    pub sandbox: bool,
}

/// What a step does.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Work {
    Run(RunTemplate),
    Post(PostTemplate),
}

/// What a finished step made.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StepResult {
    pub url: String,
    pub kind: Output,
    #[serde(default)]
    pub seconds: Option<f64>,
}

/// One step of a plan.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Step {
    /// Plain words: "Captions", "Reframe to 9:16".
    pub title: String,
    /// The steps it takes from, by number (the first is 1), each before it.
    pub from: Vec<usize>,
    /// Where each of those goes, in the same order.
    pub slots: Vec<Slot>,
    pub output: Output,
    /// How long its output is planned to be.
    pub seconds: Option<u32>,
    /// Its quote in USD, the provider's list price. A run holds 1.5 times it.
    pub estimate_usd: f64,
    pub work: Work,
    #[serde(default)]
    pub state: StepState,
    #[serde(default)]
    pub run_id: Option<Uuid>,
    #[serde(default)]
    pub item_id: Option<Uuid>,
    #[serde(default)]
    pub post_id: Option<Uuid>,
    #[serde(default)]
    pub result: Option<StepResult>,
    #[serde(default)]
    pub error: Option<String>,
}

impl Step {
    /// The tool's wire name: the run's kind, or `post`.
    #[must_use]
    pub const fn tool(&self) -> &'static str {
        match &self.work {
            Work::Run(run) => run.kind.as_str(),
            Work::Post(_) => "post",
        }
    }
}

/// Where a running step's item is.
#[derive(Debug, Clone, PartialEq)]
pub enum ItemState {
    Active,
    /// Its `outputs`: `[{url, kind, seconds?}]`.
    Succeeded(Value),
    Failed(Option<String>),
}

/// What the worker does next for a chain.
#[derive(Debug, Clone, PartialEq)]
pub enum Move {
    /// Start the step at `step` (an index) with these inputs, one per slot.
    Start {
        step: usize,
        inputs: Vec<StepResult>,
    },
    /// Make the post of the step at `step` from this video.
    Post { step: usize, video: StepResult },
}

/// The output a finished item gives the next step: the first of the step's kind, else the first.
pub(crate) fn result_of(outputs: &Value, kind: Output) -> Option<StepResult> {
    let list = outputs.as_array()?;
    let wanted = list
        .iter()
        .find(|output| output["kind"].as_str() == Some(kind.as_str()))
        .or_else(|| list.first())?;
    let url = wanted["url"].as_str().filter(|url| !url.is_empty())?;
    let made = match wanted["kind"].as_str() {
        Some("image") => Output::Image,
        Some("audio") => Output::Audio,
        _ => Output::Video,
    };
    Some(StepResult {
        url: url.to_owned(),
        kind: made,
        seconds: wanted["seconds"].as_f64().filter(|seconds| *seconds > 0.0),
    })
}

/// Mark the step at `index` failed and every step still waiting skipped.
pub fn fail(steps: &mut [Step], index: usize, error: impl Into<String>) {
    if let Some(step) = steps.get_mut(index) {
        step.state = StepState::Failed;
        step.error = Some(error.into());
    }
    for step in steps.iter_mut() {
        if step.state == StepState::Waiting {
            step.state = StepState::Skipped;
        }
    }
}

/// Settle every running step from its item, stop the chain at a failure, and give the moves that
/// start each waiting step whose inputs are all ready.
///
/// A failed step skips every step still waiting; steps already running finish on their own. The
/// caller marks a started step running, and a made post succeeded.
pub fn advance(steps: &mut [Step], item: impl Fn(Uuid) -> Option<ItemState>) -> Vec<Move> {
    for index in 0..steps.len() {
        let step = &steps[index];
        if step.state != StepState::Running {
            continue;
        }
        let Some(state) = step.item_id.and_then(&item) else {
            continue;
        };
        match state {
            ItemState::Active => {}
            ItemState::Succeeded(outputs) => match result_of(&outputs, step.output) {
                Some(result) => {
                    let step = &mut steps[index];
                    step.state = StepState::Succeeded;
                    step.result = Some(result);
                }
                None => fail(steps, index, "It finished with no output."),
            },
            ItemState::Failed(error) => fail(
                steps,
                index,
                error.unwrap_or_else(|| "The model did not make it.".to_owned()),
            ),
        }
    }
    if steps.iter().any(|step| step.state == StepState::Failed) {
        for step in steps.iter_mut() {
            if step.state == StepState::Waiting {
                step.state = StepState::Skipped;
            }
        }
        return Vec::new();
    }
    let mut moves = Vec::new();
    for (index, step) in steps.iter().enumerate() {
        if step.state != StepState::Waiting {
            continue;
        }
        let inputs: Option<Vec<StepResult>> = step
            .from
            .iter()
            .map(|number| {
                let earlier = steps.get(number.checked_sub(1)?)?;
                (earlier.state == StepState::Succeeded)
                    .then(|| earlier.result.clone())
                    .flatten()
            })
            .collect();
        let Some(inputs) = inputs else {
            continue;
        };
        match &step.work {
            Work::Run(_) => moves.push(Move::Start {
                step: index,
                inputs,
            }),
            Work::Post(_) => {
                if let Some(video) = inputs.into_iter().next() {
                    moves.push(Move::Post { step: index, video });
                }
            }
        }
    }
    moves
}

/// Where a chain is, from its steps, and the number of its first failed step.
#[must_use]
pub fn status(steps: &[Step]) -> (ChainStatus, Option<usize>) {
    if let Some(index) = steps
        .iter()
        .position(|step| step.state == StepState::Failed)
    {
        return (ChainStatus::Failed, Some(index + 1));
    }
    if steps.iter().all(|step| step.state == StepState::Succeeded) {
        return (ChainStatus::Succeeded, None);
    }
    (ChainStatus::Running, None)
}

/// Whole seconds of a measured length, at least one.
fn whole(seconds: f64) -> u64 {
    // A measured length is a small positive number.
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "clamped to a positive whole number of seconds first"
    )]
    let whole = seconds.ceil().clamp(1.0, 86_400.0) as u64;
    whole
}

/// Put a step's inputs into its run's `params`, one per slot. A source's measured length replaces
/// the planned `seconds`, as a run on that source would be sent.
pub fn fill(params: &mut Value, slots: &[Slot], inputs: &[StepResult]) {
    if !params.is_object() {
        *params = json!({});
    }
    let mut clips = Vec::new();
    let mut measured: Option<f64> = None;
    for (slot, input) in slots.iter().zip(inputs) {
        let url = json!(input.url);
        match slot {
            Slot::SourceVideo => {
                params["sourceVideoUrl"] = url;
                measured = input.seconds;
            }
            Slot::SourceImage => params["sourceImageUrl"] = url,
            Slot::SourceAudio => {
                params["sourceAudioUrl"] = url;
                measured = input.seconds;
            }
            Slot::FirstFrame => params["firstFrame"] = url,
            Slot::Reference => match params["references"].as_array_mut() {
                Some(references) => references.push(url),
                None => params["references"] = Value::Array(vec![url]),
            },
            Slot::Recording => {
                params["audioUrl"] = url;
                measured = input.seconds;
            }
            Slot::Clip => {
                clips.push(url);
                measured = match (measured, input.seconds) {
                    (Some(sum), Some(seconds)) => Some(sum + seconds),
                    (None, seconds) if clips.len() == 1 => seconds,
                    _ => None,
                };
            }
            Slot::Track => {
                if params["edit"].is_object() {
                    params["edit"]["track"] = url;
                }
            }
            Slot::Post => {}
        }
    }
    if !clips.is_empty() && params["edit"].is_object() {
        params["edit"]["clips"] = Value::Array(clips);
    }
    if let Some(seconds) = measured
        && !params["seconds"].is_null()
    {
        params["seconds"] = json!(whole(seconds));
    }
}

#[cfg(test)]
mod tests {
    use pretty_assertions::assert_eq;

    use super::*;

    fn run_step(kind: LabKind, from: &[usize], slots: &[Slot], output: Output) -> Step {
        Step {
            title: kind.as_str().to_owned(),
            from: from.to_vec(),
            slots: slots.to_vec(),
            output,
            seconds: Some(5),
            estimate_usd: 0.1,
            work: Work::Run(RunTemplate {
                kind,
                prompt: "A bottle on a bench.".to_owned(),
                draft: true,
                params: json!({ "seconds": 5 }),
                model: "m".to_owned(),
                tier: "720p".to_owned(),
                seed: None,
                item_params: json!({}),
                quote_micros: 100,
                reserved_micros: 150,
            }),
            state: StepState::Waiting,
            run_id: None,
            item_id: None,
            post_id: None,
            result: None,
            error: None,
        }
    }

    fn post_step(from: usize) -> Step {
        Step {
            work: Work::Post(PostTemplate {
                targets: Vec::new(),
                at: DateTime::<Utc>::UNIX_EPOCH,
                timezone: "UTC".to_owned(),
                caption: "New bottle.".to_owned(),
                hashtags: vec!["#water".to_owned()],
                declarations: Declarations::default(),
                approval: false,
                sandbox: true,
            }),
            ..run_step(LabKind::Video, &[from], &[Slot::Post], Output::Post)
        }
    }

    fn video_out(url: &str, seconds: f64) -> Value {
        json!([{ "url": url, "kind": "video", "seconds": seconds }])
    }

    fn running(step: &mut Step, item: u128) {
        step.state = StepState::Running;
        step.item_id = Some(Uuid::from_u128(item));
    }

    #[test]
    fn the_slots_follow_what_each_tool_takes() {
        use Output::{Audio, Image, Video};
        assert_eq!(slots_for(LabKind::Video, &[]), Ok(vec![]));
        assert_eq!(
            slots_for(LabKind::Video, &[Image]),
            Ok(vec![Slot::FirstFrame])
        );
        assert_eq!(
            slots_for(LabKind::Video, &[Video]),
            Err(InputError::FirstFrame)
        );
        assert_eq!(
            slots_for(LabKind::Caption, &[Video]),
            Ok(vec![Slot::SourceVideo])
        );
        assert_eq!(
            slots_for(LabKind::Reframe, &[Image]),
            Err(InputError::OneVideo)
        );
        assert_eq!(
            slots_for(LabKind::Cutout, &[Image]),
            Ok(vec![Slot::SourceImage])
        );
        assert_eq!(
            slots_for(LabKind::Dub, &[Audio]),
            Ok(vec![Slot::SourceAudio])
        );
        assert_eq!(
            slots_for(LabKind::Join, &[Video, Audio, Video]),
            Ok(vec![Slot::Clip, Slot::Track, Slot::Clip])
        );
        assert_eq!(
            slots_for(LabKind::Join, &[Video, Audio]),
            Err(InputError::Join)
        );
        assert_eq!(
            slots_for(LabKind::Join, &[Video, Video, Audio, Audio]),
            Err(InputError::Join)
        );
        assert_eq!(
            slots_for(LabKind::Lipsync, &[Audio, Image]),
            Ok(vec![Slot::Recording, Slot::FirstFrame])
        );
        assert_eq!(
            slots_for(LabKind::Music, &[Video]),
            Err(InputError::NoInput)
        );
        assert_eq!(slots_for(LabKind::Remix, &[]), Ok(vec![]));
        assert_eq!(
            slots_for(LabKind::Faceswap, &[Video]),
            Ok(vec![Slot::SourceVideo])
        );
        assert_eq!(
            slots_for(LabKind::Image, &[Image, Image]),
            Ok(vec![Slot::Reference, Slot::Reference])
        );
        assert_eq!(
            slots_for(LabKind::Image, &[Video]),
            Err(InputError::Pictures)
        );
        assert_eq!(
            slots_for(LabKind::Avatar, &[Image]),
            Ok(vec![Slot::Reference])
        );
        assert_eq!(post_slots(&[Video]), Ok(vec![Slot::Post]));
        assert_eq!(post_slots(&[Video, Video]), Err(InputError::Post));
    }

    #[test]
    fn a_step_starts_when_every_input_has_succeeded() {
        let mut steps = vec![
            run_step(LabKind::Video, &[], &[], Output::Video),
            run_step(LabKind::Caption, &[1], &[Slot::SourceVideo], Output::Video),
            post_step(2),
        ];
        // At Run, only the first step can start.
        let moves = advance(&mut steps, |_| None);
        assert_eq!(
            moves,
            vec![Move::Start {
                step: 0,
                inputs: vec![]
            }]
        );
        running(&mut steps[0], 1);
        assert!(advance(&mut steps, |_| Some(ItemState::Active)).is_empty());

        let moves = advance(&mut steps, |_| {
            Some(ItemState::Succeeded(video_out("https://cdn/a.mp4", 5.04)))
        });
        assert_eq!(steps[0].state, StepState::Succeeded);
        let made = StepResult {
            url: "https://cdn/a.mp4".to_owned(),
            kind: Output::Video,
            seconds: Some(5.04),
        };
        assert_eq!(
            moves,
            vec![Move::Start {
                step: 1,
                inputs: vec![made.clone()]
            }]
        );
        running(&mut steps[1], 2);
        let moves = advance(&mut steps, |id| {
            (id == Uuid::from_u128(2))
                .then(|| ItemState::Succeeded(video_out("https://cdn/b.mp4", 5.0)))
        });
        assert!(
            matches!(moves.as_slice(), [Move::Post { step: 2, video }] if video.url == "https://cdn/b.mp4")
        );
        assert_eq!(status(&steps), (ChainStatus::Running, None));
        steps[2].state = StepState::Succeeded;
        assert_eq!(status(&steps), (ChainStatus::Succeeded, None));
    }

    #[test]
    fn a_failed_step_stops_the_chain_and_names_itself() {
        let mut steps = vec![
            run_step(LabKind::Video, &[], &[], Output::Video),
            run_step(LabKind::Video, &[], &[], Output::Video),
            run_step(
                LabKind::Join,
                &[1, 2],
                &[Slot::Clip, Slot::Clip],
                Output::Video,
            ),
            post_step(3),
        ];
        running(&mut steps[0], 1);
        running(&mut steps[1], 2);
        let moves = advance(&mut steps, |id| {
            Some(if id == Uuid::from_u128(2) {
                ItemState::Failed(Some("The provider refused the prompt.".to_owned()))
            } else {
                ItemState::Active
            })
        });
        assert!(moves.is_empty());
        assert_eq!(
            steps[0].state,
            StepState::Running,
            "a running step finishes"
        );
        assert_eq!(steps[1].state, StepState::Failed);
        assert_eq!(
            steps[1].error.as_deref(),
            Some("The provider refused the prompt.")
        );
        assert_eq!(steps[2].state, StepState::Skipped);
        assert_eq!(steps[3].state, StepState::Skipped);
        assert_eq!(status(&steps), (ChainStatus::Failed, Some(2)));
        // The other step finishing later starts nothing.
        let moves = advance(&mut steps, |_| {
            Some(ItemState::Succeeded(video_out("https://cdn/a.mp4", 5.0)))
        });
        assert!(moves.is_empty());
        assert_eq!(status(&steps), (ChainStatus::Failed, Some(2)));
    }

    #[test]
    fn an_item_with_no_output_fails_its_step() {
        let mut steps = vec![run_step(LabKind::Image, &[], &[], Output::Image)];
        running(&mut steps[0], 1);
        advance(&mut steps, |_| Some(ItemState::Succeeded(json!([]))));
        assert_eq!(steps[0].state, StepState::Failed);
        assert_eq!(status(&steps), (ChainStatus::Failed, Some(1)));
    }

    #[test]
    fn fill_puts_each_input_in_its_slot_and_measures_the_source() {
        let video = |url: &str, seconds: f64| StepResult {
            url: url.to_owned(),
            kind: Output::Video,
            seconds: Some(seconds),
        };
        let mut caption = json!({ "seconds": 5, "sourceVideoUrl": null });
        fill(
            &mut caption,
            &[Slot::SourceVideo],
            &[video("https://cdn/a.mp4", 6.2)],
        );
        assert_eq!(caption["sourceVideoUrl"], "https://cdn/a.mp4");
        assert_eq!(caption["seconds"], 7);

        let mut join =
            json!({ "seconds": 10, "edit": { "tool": "join", "clips": [], "track": null } });
        let track = StepResult {
            url: "https://cdn/t.mp3".to_owned(),
            kind: Output::Audio,
            seconds: Some(30.0),
        };
        fill(
            &mut join,
            &[Slot::Clip, Slot::Track, Slot::Clip],
            &[
                video("https://cdn/a.mp4", 5.0),
                track,
                video("https://cdn/b.mp4", 4.5),
            ],
        );
        assert_eq!(
            join["edit"]["clips"],
            json!(["https://cdn/a.mp4", "https://cdn/b.mp4"])
        );
        assert_eq!(join["edit"]["track"], "https://cdn/t.mp3");
        assert_eq!(join["seconds"], 10);

        let mut animate = json!({ "seconds": 5 });
        let picture = StepResult {
            url: "https://cdn/p.png".to_owned(),
            kind: Output::Image,
            seconds: None,
        };
        fill(&mut animate, &[Slot::FirstFrame], &[picture]);
        assert_eq!(animate["firstFrame"], "https://cdn/p.png");
        assert_eq!(animate["seconds"], 5, "a video's own length stays");
    }

    #[test]
    fn steps_round_trip_through_json() {
        let mut steps = vec![
            run_step(LabKind::Video, &[], &[], Output::Video),
            post_step(1),
        ];
        steps[0].result = Some(StepResult {
            url: "https://cdn/a.mp4".to_owned(),
            kind: Output::Video,
            seconds: Some(5.0),
        });
        let json = serde_json::to_value(&steps).expect("serialise");
        assert_eq!(json[0]["work"]["run"]["kind"], "video");
        assert_eq!(json[1]["work"]["post"]["caption"], "New bottle.");
        assert_eq!(json[0]["state"], "waiting");
        let back: Vec<Step> = serde_json::from_value(json).expect("deserialise");
        assert_eq!(back, steps);
        assert_eq!(back[1].tool(), "post");
        assert_eq!("failed".parse::<ChainStatus>(), Ok(ChainStatus::Failed));
    }
}
