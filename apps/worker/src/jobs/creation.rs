//! `video.create`: a prompt becomes finished videos.
//!
//! Stages: hook and script (the agent), visuals (one AI still), voice and captions (TTS with word
//! timings, then any B-roll cutaways the request asked for, placed on the spoken sentences),
//! music, render. Media that fails is left out and its usage is released; one release at the end
//! returns whatever was reserved and not used.

use async_trait::async_trait;
use looptake_agent::create::{CreateRequest, PromptBrief, plan};
use looptake_agent::edit::{SceneEdit, scene_suggestion};
use looptake_agent::remix::{VideoStructure, extract_structure};
use looptake_agent::{Suggestion, VideoLength, narration};
use looptake_core::ModelRole;
use looptake_core::deck::{Audio, Background, Motion};
use looptake_core::safety::{SafetyReview, SafetyRule, SafetySeverity};
use looptake_core::{ContentId, Format, GenerationId, PostId, Ratio, TeamId, UsageKind};
use looptake_db::creations::Creation;
use looptake_db::creations::CreationSchedule;
use looptake_db::jobs::Job;
use looptake_db::jobs::NewJob;
use looptake_providers::{ImageRequest, SpeechRequest, decode_data_url};
use looptake_render::compose::{anchor_to_speech, fit_deck};
use looptake_render::{
    AudioInput, AudioKind, CaptionScript, MediaError, MediaSource, MemoryMedia, RenderAssets,
    render_deck,
};
use serde::Deserialize;
use serde_json::{Value, json};
use uuid::Uuid;

use crate::context::WorkerContext;
use crate::error::{WorkerError, WorkerResult};
use crate::jobs::{payload, team};
use crate::ports::{CreationCopy, RenderClaim, Settlement, UsageSubject};

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreationPayload {
    pub creation_id: Uuid,
}

const STILL: &str = "creation-still";

pub async fn run(context: &WorkerContext, job: &Job) -> WorkerResult<Value> {
    let team = team(job)?;
    let input: CreationPayload = payload(job)?;
    let row = context.creations.creation(team, input.creation_id).await?;
    if row.is_terminal() {
        return Err(WorkerError::skipped("this video is already finished"));
    }
    let made = if row.kind == looptake_db::creations::KIND_CLIP {
        super::clip::make(context, team, row).await
    } else {
        make(context, team, row).await
    };
    match made {
        Ok(value) => Ok(value),
        Err(error) => {
            if !error.is_retriable() {
                // The refund job marks it too; this is so the customer sees it now.
                let _ = context
                    .creations
                    .fail_creation(team, input.creation_id, &error.to_string())
                    .await;
            }
            Err(error)
        }
    }
}

async fn save(context: &WorkerContext, team: TeamId, row: &mut Creation) -> WorkerResult<()> {
    *row = context.creations.save_creation(team, row).await?;
    Ok(())
}

async fn stage(
    context: &WorkerContext,
    team: TeamId,
    row: &mut Creation,
    stage: &str,
    progress: i32,
) -> WorkerResult<()> {
    stage.clone_into(&mut row.stage);
    row.progress = row.progress.max(progress);
    save(context, team, row).await
}

async fn make(context: &WorkerContext, team: TeamId, mut row: Creation) -> WorkerResult<Value> {
    "running".clone_into(&mut row.status);
    let length = VideoLength::from_seconds(row.length_s);

    // A retry after the plan was stored renders what was planned rather than planning again.
    if row.outputs.as_array().is_none_or(Vec::is_empty) {
        if row.kind == looptake_db::creations::KIND_EDIT {
            stage(context, team, &mut row, "visuals", 5).await?;
            edit_and_record(context, team, &mut row, length).await?;
        } else {
            stage(context, team, &mut row, "hook", 5).await?;
            plan_and_record(context, team, &mut row, length).await?;
        }
    }

    let outputs: Vec<Value> = row.outputs.as_array().cloned().unwrap_or_default();
    let brief: Option<PromptBrief> = row
        .brief
        .clone()
        .and_then(|value| serde_json::from_value(value).ok());
    let mut stills = 0_u32;
    let mut speech_ms = 0_u32;
    let mut tracks = 0_u32;
    let mut cutaways = 0_u32;
    let mut done = Vec::with_capacity(outputs.len());
    let share = 60 / i32::try_from(outputs.len().max(1)).unwrap_or(1);
    for (index, output) in outputs.into_iter().enumerate() {
        let base = 30 + share * i32::try_from(index).unwrap_or(0);
        let rendered = render_one(
            context,
            team,
            &mut row,
            (index, output),
            brief.as_ref(),
            length,
            base,
            &mut Used {
                stills: &mut stills,
                speech_ms: &mut speech_ms,
                tracks: &mut tracks,
                cutaways: &mut cutaways,
            },
        )
        .await?;
        done.push(rendered);
        row.outputs = Value::Array(
            done.iter()
                .cloned()
                .chain(
                    row.outputs
                        .as_array()
                        .into_iter()
                        .flatten()
                        .skip(done.len())
                        .cloned(),
                )
                .collect(),
        );
        save(context, team, &mut row).await?;
    }

    let spent = UsageKind::Image.cost(stills)
        + UsageKind::TtsPer15s.cost(UsageKind::tts_units_for_seconds(speech_ms.div_ceil(1_000)))
        + UsageKind::Music.cost(tracks)
        + UsageKind::Broll.cost(cutaways);
    let spent = spent.min(row.reserved_micros);
    let unused = row.reserved_micros - spent;
    let mut refunded = 0;
    if unused > 0 {
        let request = Settlement {
            entry_id: context.uuid(),
            total: spent,
            subject: UsageSubject::Creation,
            ref_id: row.id,
            note: Some("AI media this video did not use".to_owned()),
        };
        refunded = context.usage.settle(team, &request).await?.released();
    }

    schedule_post(context, team, &mut row).await?;

    row.usage_micros = spent;
    "ready".clone_into(&mut row.status);
    "done".clone_into(&mut row.stage);
    row.progress = 100;
    row.error = None;
    save(context, team, &mut row).await?;

    super::webhook::emit(
        context,
        team,
        row.workspace_id,
        "video.ready",
        row.id,
        json!({ "videoId": row.id, "outputs": row.outputs, "viralScore": row.viral_score }),
    )
    .await;

    Ok(json!({
        "creationId": row.id,
        "videos": row.outputs.as_array().map_or(0, Vec::len),
        "usedMicros": spent,
        "releasedMicros": refunded,
    }))
}

/// A bulk row with a schedule posts its first video. Done before the row reads `ready`, so a
/// retry finds the post id on the output and does not post twice.
async fn schedule_post(
    context: &WorkerContext,
    team: TeamId,
    row: &mut Creation,
) -> WorkerResult<()> {
    let Some(schedule) = row
        .schedule
        .clone()
        .and_then(|value| serde_json::from_value::<CreationSchedule>(value).ok())
    else {
        return Ok(());
    };
    let Some(output) = row.outputs.get(0).cloned() else {
        return Ok(());
    };
    if output["postId"].is_string() || schedule.targets.is_empty() {
        return Ok(());
    }
    let content: ContentId = serde_json::from_value(output["contentId"].clone())
        .map_err(|_| WorkerError::payload("an output has no content id"))?;
    let post = PostId::from_uuid(context.uuid());
    let copy = CreationCopy {
        caption: output["postCaption"]
            .as_str()
            .unwrap_or_default()
            .to_owned(),
        hashtags: serde_json::from_value(output["hashtags"].clone()).unwrap_or_default(),
        target_ids: schedule.targets.iter().map(|_| context.uuid()).collect(),
    };
    context
        .creations
        .schedule_creation(team, row.workspace_id, post, content, &copy, &schedule)
        .await?;
    let mut payload = json!({ "postId": post });
    if schedule.sandbox {
        payload["sandbox"] = json!(true);
    }
    // The same job and key `apps/api` writes for a scheduled post.
    context
        .queue
        .enqueue(
            Some(team),
            &NewJob {
                id: looptake_core::JobId::from_uuid(context.uuid()),
                workspace_id: Some(row.workspace_id),
                kind: super::JobKind::Publish.as_str().to_owned(),
                payload,
                run_at: Some(schedule.at),
                priority: None,
                max_attempts: None,
                dedupe_key: Some(format!("post.publish:{post}")),
            },
        )
        .await?;
    if let Some(first) = row.outputs.get_mut(0) {
        first["postId"] = json!(post);
        first["scheduledAt"] = json!(schedule.at);
    }
    save(context, team, row).await
}

/// The review with brand-claim withholds lowered to flags.
fn relax_brand_claims(review: &SafetyReview) -> SafetyReview {
    let findings = review
        .findings()
        .iter()
        .cloned()
        .map(|mut finding| {
            if matches!(
                finding.rule,
                SafetyRule::UnsupportedClaim | SafetyRule::RegulatedClaim
            ) && finding.severity == SafetySeverity::Withhold
            {
                finding.severity = SafetySeverity::Flag;
            }
            finding
        })
        .collect();
    SafetyReview::new(findings)
}

/// Brief, hooks, script, format; then the suggestions and content rows.
async fn plan_and_record(
    context: &WorkerContext,
    team: TeamId,
    row: &mut Creation,
    length: VideoLength,
) -> WorkerResult<()> {
    let brand = match context
        .automations
        .brand_context(team, row.workspace_id)
        .await
    {
        Ok(brand) => Some(brand),
        Err(WorkerError::Missing { .. }) => None,
        Err(error) => return Err(error),
    };
    let count = usize::try_from(row.count).unwrap_or(1);
    let structure = if row.kind == looptake_db::creations::KIND_REMIX {
        Some(remix_structure(context, team, row).await?)
    } else {
        None
    };
    let format = row
        .format
        .as_deref()
        .and_then(|raw| raw.parse::<Format>().ok());
    let meter = looptake_providers::Metered::new(context.chat.as_ref());
    let planned = plan(
        &meter,
        &CreateRequest {
            prompt: &row.prompt,
            length,
            format,
            language: &row.language,
            count,
            brand: brand.as_ref(),
            workspace_id: row.workspace_id,
            now: context.now(),
            structure: structure.as_ref(),
        },
    )
    .await;
    crate::jobs::record_language_model(context, team, row.workspace_id, "creation.plan", &meter)
        .await;
    let mut planned = planned?;

    // With no brand there is no site to back a claim, so the brand-claim rules cannot fairly
    // withhold. Platform policy and impersonation still do.
    if brand.is_none() {
        for candidate in &mut planned.candidates {
            candidate.review = relax_brand_claims(&candidate.review);
        }
    }

    let ids: Vec<GenerationId> = planned
        .candidates
        .iter()
        .map(|_| GenerationId::from_uuid(context.uuid()))
        .collect();
    let chosen: Vec<usize> = planned
        .candidates
        .iter()
        .enumerate()
        .filter(|(_, s)| !s.is_withheld())
        .map(|(index, _)| index)
        .take(count)
        .collect();
    if chosen.is_empty() {
        return Err(WorkerError::payload(
            "the brand-safety review withheld every hook for this prompt",
        ));
    }

    row.brief = serde_json::to_value(&planned.brief).ok();
    row.chosen_format = Some(planned.format.as_str().to_owned());
    row.viral_score = planned.viral.get(chosen[0]).map(|v| i32::from(*v));
    row.hooks = Value::Array(
        planned
            .candidates
            .iter()
            .zip(&planned.viral)
            .zip(&ids)
            .enumerate()
            .map(|(index, ((s, viral), id))| {
                json!({
                    "generationId": id,
                    "text": s.caption,
                    "score": s.total_score(),
                    "viralScore": viral,
                    "chosen": chosen.contains(&index),
                    "withheld": s.is_withheld(),
                })
            })
            .collect(),
    );
    stage(context, team, row, "script", 20).await?;

    let news: Vec<looptake_db::generations::NewGeneration> = planned
        .candidates
        .iter()
        .zip(&ids)
        .map(|(s, id)| new_generation(*id, row.workspace_id, s))
        .collect();
    let pairs: Vec<(GenerationId, ContentId)> = chosen
        .iter()
        .map(|index| (ids[*index], ContentId::from_uuid(context.uuid())))
        .collect();
    let contents = context
        .creations
        .record_creation(team, &news, &pairs)
        .await?;

    row.outputs = Value::Array(
        chosen
            .iter()
            .zip(&contents)
            .map(|(index, content)| {
                let s = &planned.candidates[*index];
                json!({
                    "contentId": content.id,
                    "generationId": ids[*index],
                    "hook": s.caption,
                    "lines": s.lines,
                    "cta": s.cta,
                    "narration": narration(s),
                    "postCaption": s.post_caption,
                    "hashtags": s.hashtags,
                    "viralScore": planned.viral[*index],
                    "previewUrl": null,
                    "thumbnailUrl": null,
                    "durationMs": null,
                })
            })
            .collect(),
    );
    stage(context, team, row, "visuals", 30).await
}

/// A scene edit: the customer's scenes, the original's format, no model call.
async fn edit_and_record(
    context: &WorkerContext,
    team: TeamId,
    row: &mut Creation,
    length: VideoLength,
) -> WorkerResult<()> {
    let source = row.source.clone().unwrap_or_else(|| json!({}));
    let scenes: Vec<String> = serde_json::from_value(source["scenes"].clone())
        .map_err(|_| WorkerError::payload("an edit has no scenes"))?;
    let content_id: ContentId = serde_json::from_value(source["contentId"].clone())
        .map_err(|_| WorkerError::payload("an edit has no original content id"))?;
    let original_content = context.content.load(team, content_id).await?;
    let original = match source["creationId"]
        .as_str()
        .and_then(|id| id.parse::<Uuid>().ok())
    {
        Some(id) => context.creations.creation(team, id).await.ok(),
        None => None,
    };
    let index = source["outputIndex"]
        .as_u64()
        .and_then(|i| usize::try_from(i).ok())
        .unwrap_or(0);
    let output = original
        .as_ref()
        .and_then(|o| o.outputs.get(index).cloned())
        .unwrap_or(Value::Null);
    let lines: Vec<looptake_agent::Line> =
        serde_json::from_value(output["lines"].clone()).unwrap_or_default();
    let hashtags: Vec<String> =
        serde_json::from_value(output["hashtags"].clone()).unwrap_or_default();
    let brief = original.as_ref().and_then(|o| o.brief.clone());
    let angle = brief
        .as_ref()
        .and_then(|b| b["angle"]["title"].as_str())
        .unwrap_or_default()
        .to_owned();
    let palette = match context
        .automations
        .brand_context(team, row.workspace_id)
        .await
    {
        Ok(brand) => brand.palette,
        Err(WorkerError::Missing { .. }) => looptake_core::Palette::default(),
        Err(error) => return Err(error),
    };
    let (suggestion, viral) = scene_suggestion(&SceneEdit {
        format: original_content.format,
        palette: &palette,
        scenes: &scenes,
        original: &lines,
        cta: output["cta"].as_str(),
        post_caption: output["postCaption"].as_str().unwrap_or_default(),
        hashtags: &hashtags,
        angle: &angle,
        length,
    })?;

    let generation = GenerationId::from_uuid(context.uuid());
    let content = ContentId::from_uuid(context.uuid());
    let contents = context
        .creations
        .record_creation(
            team,
            &[new_generation(generation, row.workspace_id, &suggestion)],
            &[(generation, content)],
        )
        .await?;
    let content = contents
        .first()
        .ok_or_else(|| WorkerError::payload("the edit was not recorded"))?;

    row.brief = brief;
    row.chosen_format = Some(suggestion.format.as_str().to_owned());
    row.viral_score = Some(i32::from(viral));
    row.hooks = json!([{
        "generationId": generation,
        "text": suggestion.caption,
        "score": suggestion.total_score(),
        "viralScore": viral,
        "chosen": true,
        "withheld": false,
    }]);
    row.outputs = json!([{
        "contentId": content.id,
        "generationId": generation,
        "hook": suggestion.caption,
        "lines": suggestion.lines,
        "cta": suggestion.cta,
        "narration": narration(&suggestion),
        "postCaption": suggestion.post_caption,
        "hashtags": suggestion.hashtags,
        "viralScore": viral,
        "previewUrl": null,
        "thumbnailUrl": null,
        "durationMs": null,
    }]);
    stage(context, team, row, "visuals", 30).await
}

/// Read the source link and its structure once; a retry reuses what was stored.
async fn remix_structure(
    context: &WorkerContext,
    team: TeamId,
    row: &mut Creation,
) -> WorkerResult<VideoStructure> {
    let mut source = row.source.clone().unwrap_or_else(|| json!({}));
    if let Ok(structure) = serde_json::from_value::<VideoStructure>(source["structure"].clone()) {
        return Ok(structure);
    }
    let url = source["url"]
        .as_str()
        .ok_or_else(|| WorkerError::payload("a remix has no source URL"))?
        .to_owned();
    let meta = context.sources.resolve(&url).await?;
    let meter = looptake_providers::Metered::new(context.chat.as_ref());
    let structure = extract_structure(&meter, &meta).await;
    crate::jobs::record_language_model(context, team, row.workspace_id, "creation.remix", &meter)
        .await;
    let structure = structure?;
    source["title"] = json!(meta.title);
    source["caption"] = json!(meta.caption);
    source["author"] = json!(meta.author);
    source["authorUrl"] = json!(meta.author_url);
    source["thumbnailUrl"] = json!(meta.thumbnail_url);
    source["platform"] = json!(meta.platform);
    source["structure"] = json!(structure);
    row.source = Some(source);
    save(context, team, row).await?;
    Ok(structure)
}

fn new_generation(
    id: GenerationId,
    workspace: looptake_core::WorkspaceId,
    s: &Suggestion,
) -> looptake_db::generations::NewGeneration {
    looptake_db::generations::NewGeneration {
        id,
        workspace_id: workspace,
        format: s.format,
        caption: s.caption.clone(),
        post_caption: s.post_caption.clone(),
        hashtags: s.hashtags.clone(),
        why: Some(s.why.clone()),
        angle: Some(s.angle.clone()),
        deck: Some(s.deck.clone()),
        automation_id: None,
        influencer_id: None,
        remix_source_id: None,
        score: Some(i32::from(s.total_score())),
        review: Some(s.review.clone()),
    }
}

/// Generated bytes first, then the worker's own media source.
struct Layered<'a> {
    own: MemoryMedia,
    rest: &'a dyn MediaSource,
}

#[async_trait]
impl MediaSource for Layered<'_> {
    async fn fetch(&self, src: &str) -> Result<Vec<u8>, MediaError> {
        match self.own.fetch(src).await {
            Ok(bytes) => Ok(bytes),
            Err(_) => self.rest.fetch(src).await,
        }
    }
}

/// The bytes behind a provider URL: inline data, or a public fetch.
async fn bytes_of(context: &WorkerContext, url: &str) -> Option<Vec<u8>> {
    if let Some((_, bytes)) = decode_data_url(url) {
        return Some(bytes);
    }
    match context.remote_media.fetch(url).await {
        Ok(fetched) => Some(fetched.bytes.to_vec()),
        Err(error) => {
            tracing::warn!(%error, "a generated asset could not be fetched");
            None
        }
    }
}

/// The AI media the videos of one creation used, which is what it is charged for.
struct Used<'a> {
    stills: &'a mut u32,
    speech_ms: &'a mut u32,
    tracks: &'a mut u32,
    cutaways: &'a mut u32,
}

/// Make one video. `slot` is its place in the creation's outputs and the output itself.
async fn render_one(
    context: &WorkerContext,
    team: TeamId,
    row: &mut Creation,
    slot: (usize, Value),
    brief: Option<&PromptBrief>,
    length: VideoLength,
    base: i32,
    used: &mut Used<'_>,
) -> WorkerResult<Value> {
    let (index, mut output) = slot;
    if output["previewUrl"].is_string() {
        return Ok(output);
    }
    let content_id: ContentId = serde_json::from_value(output["contentId"].clone())
        .map_err(|_| WorkerError::payload("an output has no content id"))?;
    let content = context.content.load(team, content_id).await?;
    let Some(mut deck) = content.deck.clone() else {
        return Err(WorkerError::payload("the content row has no deck"));
    };
    fit_deck(&mut deck, length.seconds() * 1_000);
    let mut own = MemoryMedia::new();

    // Visuals: one still behind the text. A wall of text the customer picked stays text-only
    // (and free); one the planner picked for an Auto request gets the still.
    stage(context, team, row, "visuals", base).await?;
    let explicit_text = row.format.as_deref() == Some(Format::WallOfText.as_str());
    if row.media_allowed && !(content.format == Format::WallOfText && explicit_text) {
        let prompt = brief
            .map(|b| b.visual.clone())
            .filter(|v| !v.is_empty())
            .unwrap_or_else(|| row.prompt.clone());
        // No image model served: the video is made without a still.
        let request = ImageRequest::new(
            context
                .models
                .model_for(ModelRole::Image)
                .unwrap_or_default(),
            format!("{prompt}. Vertical, no text, darker so white text reads on it."),
            Ratio::R9x16,
        );
        match context.image.generate(&request).await {
            Ok(set) => {
                if let Some(bytes) = match set.images.first() {
                    Some(image) => bytes_of(context, &image.url).await,
                    None => None,
                } {
                    own.insert(STILL, bytes);
                    // Pushed in across the deck, so the one still behind the text reads as
                    // footage rather than a frozen frame.
                    deck.background = Background::Image {
                        src: STILL.to_owned(),
                        motion: Motion::PushIn,
                    };
                    *used.stills += 1;
                }
            }
            Err(error) => tracing::warn!(%error, "no still for this video"),
        }
    }

    // Voice and captions.
    stage(context, team, row, "voice", base + 5).await?;
    let mut captions = None;
    let mut words = Vec::new();
    // What gets muxed, and what it holds: the encoder levels raw narration, not a finished mix.
    let mut audio: Option<AudioInput> = None;
    if let Some(voice) = row.voice.clone()
        && row.media_allowed
    {
        let text = output["narration"].as_str().unwrap_or_default().to_owned();
        // No speech model served: the request is refused and the video has no voice.
        let request = SpeechRequest::new(
            context
                .models
                .model_for(ModelRole::Speech)
                .unwrap_or_default(),
            voice,
            row.language.clone(),
            text,
        );
        match context.speech.synthesize(&request).await {
            Ok(speech) => {
                if let Some(bytes) = bytes_of(context, &speech.audio_url).await {
                    let path =
                        std::env::temp_dir().join(format!("looptake-voice-{}.wav", context.uuid()));
                    if tokio::fs::write(&path, &bytes).await.is_ok() {
                        *used.speech_ms += speech.duration_ms;
                        // Slides and delayed boxes land on the words that name them.
                        let fitted = anchor_to_speech(&mut deck, &speech.words, speech.duration_ms);
                        tracing::debug!(?fitted, "deck fitted to the voice-over");
                        deck.audio = Audio::Tts {
                            src: path.to_string_lossy().into_owned(),
                            gain_db: 0.0,
                        };
                        deck.captions.enabled = true;
                        words.clone_from(&speech.words);
                        captions = CaptionScript::new(speech.words).ok();
                        audio = Some(AudioInput::new(path, AudioKind::Tts));
                    }
                }
            }
            Err(error) => tracing::warn!(%error, "no voice for this video"),
        }
    }
    stage(context, team, row, "captions", base + 10).await?;

    // B-roll: footage behind the sentences that describe something filmable. It needs the
    // voice's word timings, so a video whose voice failed has none.
    if row.media_allowed {
        let placed = super::broll::add(
            context,
            team,
            row,
            index,
            &mut output,
            &mut deck,
            &mut own,
            &words,
            brief,
        )
        .await?;
        *used.cutaways += placed.cutaways;
    }

    // Music: one track, looped and mixed under the voice (or alone), same rule as the still.
    stage(context, team, row, "music", base + 12).await?;
    let mut scratch = Vec::new();
    let music_wanted = row
        .source
        .as_ref()
        .and_then(|source| source["music"].as_bool())
        .unwrap_or(true);
    if music_wanted && row.media_allowed && !(content.format == Format::WallOfText && explicit_text)
    {
        let mood = brief.map_or_else(
            || row.prompt.clone(),
            |b| format!("{}. Topic: {}", b.tone, b.topic),
        );
        match context.music.compose(&mood).await {
            Ok(track) => {
                let id = context.uuid();
                let music = std::env::temp_dir().join(format!("looptake-music-{id}.mp3"));
                let mixed = std::env::temp_dir().join(format!("looptake-mix-{id}.wav"));
                if tokio::fs::write(&music, &track).await.is_ok() {
                    scratch.push(music.clone());
                    let voice = audio.as_ref().map(|voice| voice.path.as_path());
                    match context
                        .clipper
                        .mix_music(voice, &music, deck.duration_ms, &mixed)
                        .await
                    {
                        Ok(()) => {
                            let kind = if audio.is_some() {
                                AudioKind::Mix
                            } else {
                                AudioKind::Track
                            };
                            let mix = AudioInput::new(&mixed, kind);
                            scratch.extend(audio.replace(mix).map(|voice| voice.path));
                            let src = mixed.to_string_lossy().into_owned();
                            deck.audio = if captions.is_some() {
                                Audio::Tts { src, gain_db: 0.0 }
                            } else {
                                Audio::Track { src, gain_db: 0.0 }
                            };
                            *used.tracks += 1;
                        }
                        Err(error) => tracing::warn!(%error, "music could not be mixed"),
                    }
                }
            }
            Err(error) => tracing::warn!(%error, "no music for this video"),
        }
    }

    // Render.
    stage(context, team, row, "render", base + 15).await?;
    let claim = context.content.begin_render(team, content_id).await?;
    if claim == RenderClaim::Proceed {
        let media = Layered {
            own,
            rest: context.media.as_ref(),
        };
        let mut assets = RenderAssets::new(context.fonts.as_ref(), &media)
            .with_footage(context.footage.as_ref())
            .marked(super::mark::applies(context, team).await?);
        if let Some(script) = captions.as_ref() {
            assets = assets.with_captions(script);
        }
        if let Some(input) = audio.clone() {
            assets = assets.with_audio(input);
        }
        let rendered = render_deck(&deck, &assets, context.encoder.as_ref()).await;
        for path in audio.iter().map(|input| &input.path).chain(scratch.iter()) {
            let _ = tokio::fs::remove_file(path).await;
        }
        let rendered = rendered?;
        let stored = super::render::store(context, team, &content, &rendered).await?;
        context
            .content
            .finish_render(team, content_id, &stored)
            .await?;
        output["previewUrl"] = json!(stored.output_url);
        output["thumbnailUrl"] = json!(stored.thumbnail_url);
        output["durationMs"] = json!(stored.duration_ms);
    } else {
        let content = context.content.load(team, content_id).await?;
        output["previewUrl"] = json!(content.output_url);
        output["thumbnailUrl"] = json!(content.thumbnail_url);
        output["durationMs"] = json!(content.duration_ms);
    }
    Ok(output)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::harness::{Harness, job, team, workspace};
    use crate::jobs::JobKind;
    use looptake_core::ChatTask;

    fn brief() -> Value {
        json!({
            "topic": "Cold brew at home",
            "audience": "Coffee drinkers",
            "tone": "Friendly",
            "angleTitle": "Cafe cold brew at home",
            "premise": "Cold brew needs only a jar.",
            "proof": "Cold brew needs only a jar.",
            "audiencePain": "Paying cafe prices",
            "keyPoints": ["Use a coarse grind.", "Steep it overnight."],
            "keywords": ["cold brew"],
            "format": "slideshow",
            "formatReason": "Steps read well as cards.",
            "visual": "A jar of cold brew on a kitchen counter"
        })
    }

    fn batch() -> Value {
        let hooks = [
            "Stop paying cafe prices for cold brew you can make tonight",
            "Nobody tells you cold brew needs only a jar",
            "Why does your cafe cold brew cost so much?",
        ];
        json!({"items": hooks.iter().enumerate().map(|(slot, hook)| json!({
            "slot": slot,
            "hook": hook,
            "lines": [
                {"label": "Grind", "text": "Use a coarse grind."},
                {"label": "Steep", "text": "Steep it overnight."},
                {"label": "Strain", "text": "Strain it over ice."}
            ],
            "postCaption": "Cold brew at home takes a jar.",
            "hashtags": ["coldbrew"],
            "why": "It promises a saving."
        })).collect::<Vec<_>>()})
    }

    fn seeded(h: &Harness, reserved: i64, voice: Option<&str>) -> Uuid {
        seeded_with_broll(h, reserved, voice, 0)
    }

    fn seeded_with_broll(h: &Harness, reserved: i64, voice: Option<&str>, broll: u8) -> Uuid {
        let id = Uuid::from_u128(77);
        let new = looptake_db::creations::NewCreation {
            id,
            workspace_id: workspace(),
            prompt: "Show how to make cold brew at home with a jar".to_owned(),
            length_s: 15,
            format: None,
            language: "en".to_owned(),
            voice: voice.map(ToOwned::to_owned),
            count: 1,
            media_allowed: true,
            reserved_micros: reserved,
            kind: looptake_db::creations::KIND_PROMPT.to_owned(),
            source: None,
            batch_id: None,
            schedule: None,
        }
        .with_broll(broll);
        h.store
            .seed_creation(team(), Creation::queued(&new, h.now()));
        h.chat.push_json(ChatTask::ScriptWriting, brief());
        h.chat.push_json(ChatTask::CaptionBatch, batch());
        h.chat.push_json_from(
            ChatTask::SafetyReview,
            &looptake_agent::ModelFindings::none(),
        );
        id
    }

    #[tokio::test]
    async fn a_prompt_with_no_brand_becomes_a_rendered_video() {
        let h = Harness::new();
        let id = seeded(
            &h,
            UsageKind::Image.cost(1) + UsageKind::TtsPer15s.cost(2) + UsageKind::Music.cost(1),
            Some("nova"),
        );

        let result = run(
            &h.context,
            &job(
                JobKind::VideoCreate,
                Some(team()),
                json!({ "creationId": id }),
            ),
        )
        .await
        .expect("the video is made");
        assert_eq!(result["videos"], 1);

        let row = h.store.creation_row(id).expect("the row");
        assert_eq!(row.status, "ready");
        assert_eq!(row.stage, "done");
        assert_eq!(row.progress, 100);
        assert_eq!(row.chosen_format.as_deref(), Some("slideshow"));
        assert!(row.viral_score.is_some_and(|v| (0..=100).contains(&v)));
        assert_eq!(row.hooks.as_array().map(Vec::len), Some(3));
        let output = &row.outputs[0];
        assert!(output["previewUrl"].is_string(), "{output}");
        assert_eq!(h.store.created_generations().len(), 3);
        assert_eq!(h.speech.requests().len(), 1, "the voice was asked for");
        assert_eq!(h.music.calls().len(), 1, "one music track");
        assert!(
            row.usage_micros >= UsageKind::Music.cost(1),
            "the track is charged"
        );
    }

    /// The B-roll model's pick for the one filmable sentence of the fixture's narration.
    fn broll_picks() -> Value {
        json!({"cutaways": [{
            "sentence": 1,
            "scene": "A hand pours coarse ground coffee into a glass jar on a kitchen counter",
            "camera": "slow push-in",
            "light": "warm amber lamp against deep blue shadow",
        }]})
    }

    async fn make_with_broll(h: &Harness) -> Creation {
        let reserved = 73_920 + 76_667 + 38_334 + 2 * UsageKind::Broll.cost(1);
        let id = seeded_with_broll(h, reserved, Some("nova"), 2);
        h.chat.push_json(ChatTask::BrollPlanning, broll_picks());
        // The fake voice is a URL rather than inline audio. Any bytes the guarded fetch takes stand
        // in for it: the null encoder never decodes them, and B-roll needs only the word timings.
        h.remote_media.insert_suffix(
            ".mp3",
            b"\x00\x00\x00\x18ftypmp42\x00\x00\x00\x00mp42isom".to_vec(),
        );
        run(
            &h.context,
            &job(
                JobKind::VideoCreate,
                Some(team()),
                json!({ "creationId": id }),
            ),
        )
        .await
        .expect("the video is made");
        h.store.creation_row(id).expect("the row")
    }

    #[tokio::test]
    async fn a_broll_cutaway_is_generated_placed_and_charged_once_used() {
        let h = Harness::new();
        let row = make_with_broll(&h).await;
        assert_eq!(row.status, "ready");
        let shots = row.outputs[0]["broll"]
            .as_array()
            .cloned()
            .unwrap_or_default();
        // Two were asked for; the narration has one filmable sentence that is not the hook or
        // the last line, so one is made.
        assert_eq!(shots.len(), 1, "{shots:?}");
        assert!(shots[0]["jobId"].is_string(), "saved before polling");
        assert!(shots[0]["dropped"].is_null(), "{shots:?}");
        assert!(
            shots[0]["prompt"]
                .as_str()
                .is_some_and(|p| p.contains("No text"))
        );

        let requests = h.lab.requests();
        assert_eq!(requests.len(), 1, "one clip, paid for once");
        let request = &requests[0];
        assert_eq!(request.model, looptake_core::catalog::BROLL_VIDEO_MODEL);
        assert_eq!(request.seconds, Some(looptake_core::usage::BROLL_SECONDS));
        assert_eq!(request.aspect_ratio.as_deref(), Some("9:16"));
        assert_eq!(request.audio, Some(false), "B-roll is never heard");

        // The unused second cutaway is part of what goes back.
        let reserved = row.reserved_micros;
        let spent = row.usage_micros;
        assert!(spent >= UsageKind::Broll.cost(1), "the cutaway is charged");
        assert!(
            reserved - spent >= UsageKind::Broll.cost(1),
            "the other is refunded"
        );
    }

    #[tokio::test]
    async fn a_broll_clip_that_fails_is_dropped_and_refunded_and_the_video_still_renders() {
        let made = make_with_broll(&Harness::new()).await;

        let h = Harness::new();
        h.lab.fail_jobs("the model refused the prompt");
        let row = make_with_broll(&h).await;
        assert_eq!(row.status, "ready", "a cutaway never fails the video");
        assert!(row.outputs[0]["previewUrl"].is_string());
        assert_eq!(
            row.outputs[0]["broll"][0]["dropped"],
            "the model refused the prompt"
        );
        assert_eq!(
            made.usage_micros - row.usage_micros,
            UsageKind::Broll.cost(1),
            "the dropped cutaway is not charged"
        );
    }

    /// What the B-roll original said, scene by scene: its hook, then its lines.
    fn scenes_of(original: &Creation) -> Vec<String> {
        let output = &original.outputs[0];
        std::iter::once(&output["hook"])
            .chain(
                output["lines"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .map(|line| &line["text"]),
            )
            .map(|text| text.as_str().unwrap_or_default().to_owned())
            .collect()
    }

    /// Edit `original` to say `scenes`, with a voice and `broll` cutaways, and make it. The hold
    /// covers a minute of voice, so what is charged is never capped by it.
    async fn edit_of(h: &Harness, original: &Creation, scenes: &[String], broll: u8) -> Creation {
        let id = Uuid::from_u128(80);
        let mut new = looptake_db::creations::NewCreation::prompt(
            id,
            workspace(),
            original.prompt.clone(),
            15,
            1,
        );
        new.kind = looptake_db::creations::KIND_EDIT.to_owned();
        new.voice = Some("nova".to_owned());
        new.reserved_micros = UsageKind::Image.cost(1)
            + UsageKind::TtsPer15s.cost(4)
            + UsageKind::Broll.cost(u32::from(broll));
        new.source = Some(json!({
            "creationId": original.id,
            "outputIndex": 0,
            "contentId": original.outputs[0]["contentId"],
            "scenes": scenes,
            "music": false,
        }));
        let new = new.with_broll(broll);
        h.store
            .seed_creation(team(), Creation::queued(&new, h.now()));
        run(
            &h.context,
            &job(
                JobKind::VideoCreate,
                Some(team()),
                json!({ "creationId": id }),
            ),
        )
        .await
        .expect("the edit is made");
        h.store.creation_row(id).expect("the edit")
    }

    #[tokio::test]
    async fn an_edit_that_keeps_the_narration_places_the_same_broll_and_pays_nothing_for_it() {
        let h = Harness::new();
        let original = make_with_broll(&h).await;
        let scenes = scenes_of(&original);
        let calls = h.chat.call_count();
        let edit = edit_of(&h, &original, &scenes, 1).await;

        assert_eq!(edit.status, "ready");
        let output = &edit.outputs[0];
        assert_eq!(output["narration"], original.outputs[0]["narration"]);
        assert!(output["previewUrl"].is_string(), "{output}");
        let shot = &output["broll"][0];
        assert_eq!(shot["reused"], true, "{shot}");
        assert_eq!(shot["jobId"], original.outputs[0]["broll"][0]["jobId"]);
        assert_eq!(shot["text"], original.outputs[0]["broll"][0]["text"]);
        assert!(shot["dropped"].is_null(), "{shot}");
        assert_eq!(h.lab.submitted(), 1, "no new clip");
        assert_eq!(h.chat.call_count(), calls, "no new plan");

        // What the same edit without B-roll spends: the reused cutaway adds nothing.
        let h = Harness::new();
        let original = make_with_broll(&h).await;
        let plain = edit_of(&h, &original, &scenes, 0).await;
        assert_eq!(edit.usage_micros, plain.usage_micros);
    }

    #[tokio::test]
    async fn an_edit_makes_broll_again_only_where_its_window_changed() {
        let h = Harness::new();
        let original = make_with_broll(&h).await;
        let mut scenes = scenes_of(&original);
        // The cutaway's sentence, said differently: its window is not the one the clip was for.
        "Use a medium grind for a smoother jar.".clone_into(&mut scenes[1]);
        h.chat.push_json(ChatTask::BrollPlanning, broll_picks());
        let edit = edit_of(&h, &original, &scenes, 1).await;

        let shot = &edit.outputs[0]["broll"][0];
        assert!(shot["reused"].is_null(), "{shot}");
        assert_ne!(shot["jobId"], original.outputs[0]["broll"][0]["jobId"]);
        assert_eq!(shot["text"], "Use a medium grind for a smoother jar.");
        assert_eq!(h.lab.submitted(), 2, "one new clip");
        assert!(
            edit.usage_micros >= UsageKind::Broll.cost(1),
            "the new cutaway is charged"
        );
    }

    #[tokio::test]
    async fn a_clip_the_provider_let_go_is_made_again_for_an_edit() {
        let h = Harness::new();
        let original = make_with_broll(&h).await;
        h.store.with_creation_mut(original.id, |row| {
            row.outputs[0]["broll"][0]["jobId"] = json!("gen-vid-expired");
        });
        let original = h.store.creation_row(original.id).expect("the original");
        h.chat.push_json(ChatTask::BrollPlanning, broll_picks());
        let edit = edit_of(&h, &original, &scenes_of(&original), 1).await;

        let shot = &edit.outputs[0]["broll"][0];
        assert!(shot["reused"].is_null(), "{shot}");
        assert_eq!(shot["jobId"], "gen-vid-fake-2");
        assert!(shot["dropped"].is_null(), "{shot}");
        assert!(edit.usage_micros >= UsageKind::Broll.cost(1));
    }

    #[tokio::test]
    async fn unused_media_usage_is_released() {
        let h = Harness::new();
        h.image
            .push_error(looptake_providers::ProviderError::Config("no images today"));
        h.music.fail_from_now();
        let id = seeded(&h, 3, None);
        // What the API reserved when it accepted the request, which the settle releases from.
        h.store.reserve_usage(
            team(),
            &looptake_db::usage::NewUsage::new(
                Uuid::from_u128(78),
                UsageKind::Image,
                looptake_core::Lane::Metered,
                3,
                Some(id),
                looptake_db::creations::REF_KIND,
            ),
        );
        let result = run(
            &h.context,
            &job(
                JobKind::VideoCreate,
                Some(team()),
                json!({ "creationId": id }),
            ),
        )
        .await
        .expect("made without the still");
        assert_eq!(result["usedMicros"], 0);
        assert_eq!(result["releasedMicros"], 3);
        assert!(
            h.store
                .creation_row(id)
                .is_some_and(|row| row.refunded_at.is_some())
        );
    }

    #[tokio::test]
    async fn a_remix_reads_the_source_structure_and_keeps_it() {
        let h = Harness::new();
        let id = Uuid::from_u128(78);
        let mut new = looptake_db::creations::NewCreation::prompt(
            id,
            workspace(),
            "Cold brew at home".to_owned(),
            30,
            1,
        );
        new.kind = looptake_db::creations::KIND_REMIX.to_owned();
        new.source = Some(json!({ "url": "https://www.tiktok.com/@a/video/1" }));
        h.store
            .seed_creation(team(), Creation::queued(&new, h.now()));
        h.sources.insert(looptake_providers::SourceMeta {
            url: "https://www.tiktok.com/@a/video/1".to_owned(),
            platform: Some(looptake_providers::SourcePlatform::TikTok),
            caption: Some("I tried this for 30 days".to_owned()),
            ..Default::default()
        });
        h.chat.push_json(
            ChatTask::ScriptWriting,
            json!({
                "hookPattern": "I tried X for N days",
                "beats": ["Challenge", "Struggle", "Result"],
                "pacing": "Fast",
                "format": "listicle",
                "onScreenText": "Big captions",
                "lengthS": 30,
                "whyItWorks": "Promise then payoff."
            }),
        );
        h.chat.push_json(ChatTask::ScriptWriting, brief());
        h.chat.push_json(ChatTask::CaptionBatch, batch());
        h.chat.push_json_from(
            ChatTask::SafetyReview,
            &looptake_agent::ModelFindings::none(),
        );
        run(
            &h.context,
            &job(
                JobKind::VideoCreate,
                Some(team()),
                json!({ "creationId": id }),
            ),
        )
        .await
        .expect("the remix is made");
        let row = h.store.creation_row(id).expect("row");
        assert_eq!(row.status, "ready");
        assert_eq!(
            row.chosen_format.as_deref(),
            Some("listicle"),
            "the source's format"
        );
        let source = row.source.expect("source");
        assert_eq!(source["structure"]["hookPattern"], "I tried X for N days");
        assert_eq!(source["caption"], "I tried this for 30 days");
        let batch = h.chat.call_for(ChatTask::CaptionBatch).expect("batch");
        let said: String = batch.messages.iter().map(|m| m.content.as_str()).collect();
        assert!(said.contains("HOOK PATTERN: I tried X for N days"));
    }

    #[tokio::test]
    async fn an_edit_renders_the_given_scenes_without_the_chat_model() {
        let h = Harness::new();
        let original = seeded(&h, 2 + 1 + 2, Some("nova"));
        let made = job(
            JobKind::VideoCreate,
            Some(team()),
            json!({ "creationId": original }),
        );
        run(&h.context, &made).await.expect("the original");
        let first = h.store.creation_row(original).expect("row");
        let content_id = first.outputs[0]["contentId"].clone();
        let calls = h.chat.call_count();
        let music = h.music.calls().len();

        let id = Uuid::from_u128(79);
        let scenes = [
            "Your cafe is overcharging you for cold brew",
            "Use a coarse grind",
            "Steep it overnight in a jar",
        ];
        let mut new = looptake_db::creations::NewCreation::prompt(
            id,
            workspace(),
            first.prompt.clone(),
            15,
            1,
        );
        new.kind = looptake_db::creations::KIND_EDIT.to_owned();
        new.voice = Some("nova".to_owned());
        new.reserved_micros = 2 + 1;
        new.source = Some(json!({
            "creationId": original,
            "outputIndex": 0,
            "contentId": content_id,
            "scenes": scenes,
            "music": false,
        }));
        h.store
            .seed_creation(team(), Creation::queued(&new, h.now()));
        run(
            &h.context,
            &job(
                JobKind::VideoCreate,
                Some(team()),
                json!({ "creationId": id }),
            ),
        )
        .await
        .expect("the edit is made");

        assert_eq!(h.chat.call_count(), calls, "no chat call");
        assert_eq!(h.music.calls().len(), music, "music was turned off");
        let row = h.store.creation_row(id).expect("row");
        assert_eq!(row.status, "ready");
        assert_eq!(row.chosen_format.as_deref(), Some("slideshow"));
        assert!(row.viral_score.is_some_and(|v| (0..=100).contains(&v)));
        let output = &row.outputs[0];
        assert!(output["previewUrl"].is_string(), "{output}");
        assert_ne!(output["contentId"], content_id, "a new content item");
        assert_eq!(output["hook"], scenes[0]);
        assert_eq!(output["lines"][1]["text"], scenes[2]);
        assert_eq!(
            output["narration"],
            "Your cafe is overcharging you for cold brew. Use a coarse grind. \
             Steep it overnight in a jar."
        );
        assert_eq!(output["postCaption"], first.outputs[0]["postCaption"]);
        let speech = h.speech.requests();
        assert_eq!(
            speech.last().map(|r| r.text.as_str()),
            output["narration"].as_str()
        );
        let generation = h.store.created_generations().pop().expect("a generation");
        assert_eq!(generation.caption, scenes[0]);
    }

    #[tokio::test]
    async fn a_bulk_row_with_a_schedule_posts_when_ready() {
        let h = Harness::new();
        let id = seeded(&h, 0, None);
        let at = h.now() + chrono::Duration::days(1);
        h.store.with_creation_mut(id, |row| {
            row.schedule = Some(json!({
                "at": at,
                "timezone": "UTC",
                "targets": [{"accountId": crate::harness::account_id(1), "platform": "tiktok"}],
            }));
        });
        run(
            &h.context,
            &job(
                JobKind::VideoCreate,
                Some(team()),
                json!({ "creationId": id }),
            ),
        )
        .await
        .expect("made and scheduled");
        let scheduled = h.store.scheduled_creations();
        assert_eq!(scheduled.len(), 1);
        assert_eq!(scheduled[0].2.at, at);
        let publish = h.store.enqueued_of(JobKind::Publish.as_str());
        assert_eq!(publish.len(), 1);
        let row = h.store.creation_row(id).expect("row");
        assert!(row.outputs[0]["postId"].is_string());
    }
}
