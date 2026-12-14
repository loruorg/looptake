//! B-roll for a composed video: up to two generated cutaways behind its motion graphics.
//!
//! The agent picks the windows and writes the prompts ([`looptake_agent::broll`]); each clip is
//! made on [`BROLL_VIDEO_MODEL`] through the Lab's provider. The plan, and each provider job id,
//! are saved on the video's output before the first poll, so a retry polls the jobs it already
//! paid for instead of starting new ones. A clip that fails, or is not ready after [`MAX_POLLS`]
//! polls, is dropped: the video renders without it and its usage is not counted, so the
//! creation's closing refund returns them. Nothing here fails the video.
//!
//! An edit starts from the cutaways of the video it was edited from. Each one placed there whose
//! sentence the edit's voice-over still says, in a window the planner's rules still allow, is
//! placed again from its saved job, re-timed to the new voice: no new clip and no charge, so its
//! hold is refunded. Only the rest (a sentence that changed or went, a clip the provider no longer
//! has, a count raised) is planned and made, and charged. An edit that keeps the narration pays
//! nothing for B-roll.

use looptake_agent::broll::{BrollRequest, Cutaway, MIN_GAP_MS, Window, plan, windows};
use looptake_agent::create::{PromptBrief, brand_for};
use looptake_agent::safety::BrandSupport;
use looptake_core::TeamId;
use looptake_core::catalog::{BROLL_VIDEO_MODEL, BROLL_VIDEO_TIER};
use looptake_core::deck::Deck;
use looptake_core::speech::WordTiming;
use looptake_core::usage::BROLL_SECONDS;
use looptake_db::creations::{Creation, KIND_EDIT};
use looptake_providers::{LabJobStatus, LabRequest, MediaType, ProviderJobId};
use looptake_render::MemoryMedia;
use looptake_render::compose::{Cutaway as Placement, place_cutaway};
use serde_json::{Value, json};

use crate::context::WorkerContext;
use crate::error::{WorkerError, WorkerResult};

/// Polls before a clip still rendering is dropped: about five minutes at the publish backoff,
/// which a five-second clip finishes well inside. Longer holds the whole video back.
pub const MAX_POLLS: u32 = 14;

/// Where in a generated clip a cutaway starts: its first frames are often still while the model
/// gets going.
pub const TRIM_MS: u32 = 500;

/// One planned cutaway, as saved on the video's output under `broll`.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct Shot {
    #[serde(flatten)]
    cutaway: Cutaway,
    /// The sentence it plays under, as the voice-over said it: what an edit looks for in its own.
    /// A shot saved without it is not carried into an edit.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    text: Option<String>,
    /// The provider's job, once submitted.
    #[serde(default)]
    job_id: Option<String>,
    /// Set when the clip will not be used: refused, failed or too slow.
    #[serde(default)]
    dropped: Option<String>,
    /// The clip was made for the video this one was edited from, which paid for it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    reused: bool,
}

impl Shot {
    /// A shot not made yet, on its window's sentence.
    fn new(cutaway: Cutaway, windows: &[Window]) -> Self {
        let text = windows
            .iter()
            .find(|window| window.sentence == cutaway.sentence)
            .map(|window| window.text.clone());
        Self {
            cutaway,
            text,
            job_id: None,
            dropped: None,
            reused: false,
        }
    }
}

/// What one video's B-roll came to.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct Placed {
    /// Cutaways made for this video and on its deck: what is charged. A reused one is not.
    pub cutaways: u32,
}

/// Plan, generate and place this video's cutaways. `index` is the video's place in the
/// creation's outputs, where the plan is saved.
#[allow(clippy::too_many_arguments)] // The creation's render state, passed through rather than bundled.
pub(super) async fn add(
    context: &WorkerContext,
    team: TeamId,
    row: &mut Creation,
    index: usize,
    output: &mut Value,
    deck: &mut Deck,
    own: &mut MemoryMedia,
    words: &[WordTiming],
    brief: Option<&PromptBrief>,
) -> WorkerResult<Placed> {
    let wanted = usize::from(row.broll());
    if wanted == 0 || words.is_empty() {
        return Ok(Placed::default());
    }
    let mut shots = match serde_json::from_value::<Vec<Shot>>(output["broll"].clone()) {
        Ok(shots) => shots,
        Err(_) => first_plan(context, team, row, output, words, brief, wanted).await,
    };
    save(context, team, row, index, output, &shots).await?;

    for (number, shot) in shots.iter_mut().enumerate() {
        if shot.job_id.is_some() || shot.dropped.is_some() {
            continue;
        }
        match context
            .lab_models
            .submit_video(&request(&shot.cutaway))
            .await
        {
            Ok(id) => shot.job_id = Some(id.as_str().to_owned()),
            Err(error) => {
                tracing::warn!(%error, number, "a B-roll clip was not accepted");
                shot.dropped = Some(error.to_string());
            }
        }
    }
    // Saved before the first poll: a retry polls these jobs rather than paying for new ones.
    save(context, team, row, index, output, &shots).await?;

    let clips = wait(context, &mut shots).await;
    let mut placed = Placed::default();
    for (number, (shot, bytes)) in shots.iter_mut().zip(clips).enumerate() {
        let Some(bytes) = bytes else { continue };
        let src = format!("creation-broll-{number}");
        let window = Placement {
            src: src.clone(),
            trim_ms: TRIM_MS,
            start_ms: shot.cutaway.start_ms,
            end_ms: shot.cutaway.end_ms,
        };
        if place_cutaway(deck, &window) {
            own.insert(src, bytes);
            if !shot.reused {
                placed.cutaways += 1;
            }
        } else {
            shot.dropped = Some("the window no longer fits the video".to_owned());
        }
    }
    save(context, team, row, index, output, &shots).await?;
    Ok(placed)
}

/// The first plan for this video: what an edit carries over, then the planner's picks for the
/// rest.
async fn first_plan(
    context: &WorkerContext,
    team: TeamId,
    row: &Creation,
    output: &Value,
    words: &[WordTiming],
    brief: Option<&PromptBrief>,
    wanted: usize,
) -> Vec<Shot> {
    let windows = windows(words);
    let mut shots = carried(context, team, row, &windows, wanted).await;
    if shots.len() < wanted {
        // The full count is asked for: the planner's best pick may be a sentence a carried shot
        // already covers, and the next one is then taken instead.
        for cutaway in planned(context, team, row, output, words, brief, wanted).await {
            if shots.len() < wanted && fits(&shots, &cutaway) {
                shots.push(Shot::new(cutaway, &windows));
            }
        }
    }
    shots
}

/// The cutaways of the video an edit came from that fit the edit, re-timed to its voice-over:
/// placed there, on a sentence `windows` still lists with the same words, spaced as the planner
/// spaces them, and still held by the provider. At most `wanted`; none for anything but an edit.
async fn carried(
    context: &WorkerContext,
    team: TeamId,
    row: &Creation,
    windows: &[Window],
    wanted: usize,
) -> Vec<Shot> {
    let source = row.source.as_ref().filter(|_| row.kind == KIND_EDIT);
    let Some(original) = source
        .and_then(|source| source["creationId"].as_str())
        .and_then(|id| id.parse::<uuid::Uuid>().ok())
    else {
        return Vec::new();
    };
    let index = source
        .and_then(|source| source["outputIndex"].as_u64())
        .and_then(|index| usize::try_from(index).ok())
        .unwrap_or(0);
    let shots = match context.creations.creation(team, original).await {
        Ok(original) => original
            .outputs
            .get(index)
            .and_then(|output| serde_json::from_value::<Vec<Shot>>(output["broll"].clone()).ok())
            .unwrap_or_default(),
        Err(error) => {
            tracing::warn!(%error, "the edited video is gone; its B-roll is made again");
            return Vec::new();
        }
    };

    let mut kept: Vec<Shot> = Vec::new();
    for shot in shots {
        if kept.len() >= wanted {
            break;
        }
        let (Some(job), None, Some(said)) = (&shot.job_id, &shot.dropped, &shot.text) else {
            continue;
        };
        let Some(window) = windows.iter().find(|window| same_words(&window.text, said)) else {
            continue;
        };
        let cutaway = Cutaway {
            sentence: window.sentence,
            start_ms: window.start_ms,
            end_ms: window.end_ms,
            prompt: shot.cutaway.prompt.clone(),
        };
        if !fits(&kept, &cutaway) || !still_held(context, job).await {
            continue;
        }
        kept.push(Shot {
            cutaway,
            text: Some(window.text.clone()),
            job_id: Some(job.clone()),
            dropped: None,
            reused: true,
        });
    }
    kept
}

/// Whether the provider still has a finished clip for `job`. One it has let go (`expired`, or
/// unknown) is made again rather than dropped, since the edit asked for it.
async fn still_held(context: &WorkerContext, job: &str) -> bool {
    match context
        .lab_models
        .poll_video(&ProviderJobId::new(job))
        .await
    {
        Ok(state) => state.status == LabJobStatus::Succeeded,
        Err(error) => {
            tracing::info!(%error, "a reused B-roll clip is gone; it is made again");
            false
        }
    }
}

/// Whether two sentences say the same words, whatever their case and punctuation.
fn same_words(a: &str, b: &str) -> bool {
    let words = |text: &str| {
        text.split(|c: char| !c.is_alphanumeric())
            .filter(|word| !word.is_empty())
            .map(str::to_lowercase)
            .collect::<Vec<_>>()
    };
    words(a) == words(b)
}

/// Whether a cutaway keeps the planner's spacing from those already taken: never on the same or
/// a neighbouring sentence, and [`MIN_GAP_MS`] clear of each.
fn fits(taken: &[Shot], cutaway: &Cutaway) -> bool {
    taken.iter().all(|shot| {
        let other = &shot.cutaway;
        other.sentence.abs_diff(cutaway.sentence) > 1
            && (cutaway.start_ms >= other.end_ms.saturating_add(MIN_GAP_MS)
                || other.start_ms >= cutaway.end_ms.saturating_add(MIN_GAP_MS))
    })
}

/// Ask the agent for the cutaways. A failed call is no B-roll, never a failed video.
async fn planned(
    context: &WorkerContext,
    team: TeamId,
    row: &Creation,
    output: &Value,
    words: &[WordTiming],
    brief: Option<&PromptBrief>,
    wanted: usize,
) -> Vec<Cutaway> {
    let stored = match context
        .automations
        .brand_context(team, row.workspace_id)
        .await
    {
        Ok(brand) => Some(brand),
        Err(WorkerError::Missing { .. }) => None,
        Err(error) => {
            tracing::warn!(%error, "no brand for B-roll; the video has none");
            return Vec::new();
        }
    };
    let brand = match (stored, brief) {
        (stored, Some(brief)) => brand_for(brief, stored.as_ref(), row.workspace_id, context.now()),
        (Some(stored), None) => stored,
        (None, None) => return Vec::new(),
    };
    let narration = output["narration"].as_str().unwrap_or_default();
    let support = BrandSupport::new(&brand, &[narration]);
    let meter = looptake_providers::Metered::new(context.chat.as_ref());
    let cutaways = plan(
        &meter,
        &BrollRequest {
            words,
            wanted,
            identity: &brand.identity,
            palette: &brand.palette,
            support: &support,
        },
    )
    .await;
    crate::jobs::record_language_model(context, team, row.workspace_id, "creation.broll", &meter)
        .await;
    match cutaways {
        Ok(cutaways) => cutaways,
        Err(error) => {
            tracing::warn!(%error, "B-roll could not be planned; the video has none");
            Vec::new()
        }
    }
}

/// The generation request for one cutaway: 9:16, silent, at the B-roll model's tier and length.
fn request(cutaway: &Cutaway) -> LabRequest {
    LabRequest {
        model: BROLL_VIDEO_MODEL.to_owned(),
        prompt: cutaway.prompt.clone(),
        tier: Some(BROLL_VIDEO_TIER.to_owned()),
        seconds: Some(BROLL_SECONDS),
        aspect_ratio: Some("9:16".to_owned()),
        audio: Some(false),
        ..LabRequest::default()
    }
}

/// Poll every submitted job until each is done or [`MAX_POLLS`] runs out, and download what
/// finished. One entry per shot, in order; `None` for a shot that will not be used, which is
/// marked dropped.
async fn wait(context: &WorkerContext, shots: &mut [Shot]) -> Vec<Option<Vec<u8>>> {
    let mut clips: Vec<Option<Vec<u8>>> = vec![None; shots.len()];
    let mut done: Vec<bool> = shots
        .iter()
        .map(|shot| shot.job_id.is_none() || shot.dropped.is_some())
        .collect();
    let mut polls = 0_u32;
    while done.iter().any(|finished| !finished) {
        if polls >= MAX_POLLS {
            for (shot, finished) in shots.iter_mut().zip(&done) {
                if !finished {
                    shot.dropped = Some("the clip was not ready in time".to_owned());
                }
            }
            break;
        }
        polls += 1;
        context
            .sleeper
            .sleep(context.publish_backoff.delay(
                i32::try_from(polls).unwrap_or(i32::MAX),
                context.entropy.as_ref(),
            ))
            .await;
        for ((shot, finished), clip) in shots.iter_mut().zip(done.iter_mut()).zip(&mut clips) {
            if *finished {
                continue;
            }
            let Some(id) = shot.job_id.clone().map(ProviderJobId::new) else {
                *finished = true;
                continue;
            };
            match context.lab_models.poll_video(&id).await {
                Ok(state) if state.status == LabJobStatus::Succeeded => {
                    *finished = true;
                    match download(context, &id).await {
                        Ok(bytes) => *clip = Some(bytes),
                        Err(reason) => shot.dropped = Some(reason),
                    }
                }
                Ok(state) if state.status == LabJobStatus::Failed => {
                    *finished = true;
                    shot.dropped = Some(
                        state
                            .error
                            .unwrap_or_else(|| "the provider could not make this clip".to_owned()),
                    );
                }
                Ok(_) => {}
                // A throttle or an outage drops this cutaway, not the video.
                Err(error) => {
                    *finished = true;
                    shot.dropped = Some(error.to_string());
                }
            }
        }
    }
    clips
}

/// The finished clip's bytes, checked to be a video.
async fn download(context: &WorkerContext, id: &ProviderJobId) -> Result<Vec<u8>, String> {
    let bytes = context
        .lab_models
        .download_video(id, 0)
        .await
        .map_err(|error| error.to_string())?;
    if MediaType::sniff(&bytes).is_some_and(MediaType::is_video) {
        Ok(bytes.to_vec())
    } else {
        Err("the provider's output is not a video".to_owned())
    }
}

/// Keep the plan on the video's output, and the output on the row.
async fn save(
    context: &WorkerContext,
    team: TeamId,
    row: &mut Creation,
    index: usize,
    output: &mut Value,
    shots: &[Shot],
) -> WorkerResult<()> {
    output["broll"] = json!(shots);
    if let Some(slot) = row.outputs.get_mut(index) {
        *slot = output.clone();
    }
    *row = context.creations.save_creation(team, row).await?;
    Ok(())
}
