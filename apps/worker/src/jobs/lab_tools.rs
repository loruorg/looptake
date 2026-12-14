//! The Lab's clip tools: captions burned into a clip, a clip remade, and a face swap.
//!
//! A caption item transcribes the clip's sound with each word's time, or takes the lines its
//! caller edited, cuts the words into lines and burns them in the run's look with libass. What it
//! heard is kept on the item, so the caller can edit the lines and burn them again for nothing. A
//! remix or face swap item sends the clip and the picture to a video model as references, and the
//! clip's own sound goes back onto the result. Each item is billed at its receipts.

use looptake_core::TeamId;
use looptake_core::catalog::{CatalogModel, ModelKind};
use looptake_core::lab::{LabKind, caption_usd, nearest_ratio, remix_seconds};
use looptake_core::subtitles::{self, SubtitleLine, SubtitleLook, WireLine, spread_words};
use looptake_db::lab::{LabItem, LabRun};
use looptake_providers::{LabReference, LabRequest, MediaType, ReferenceKind, TranscribeCall};
use looptake_render::ClipInfo;
use looptake_render::clip::{CLIP_HEIGHT, CLIP_WIDTH};
use looptake_render::subtitles::{lines_from_words, styled_ass};
use serde_json::{Value, json};

use super::lab_audio::{Charge, SOURCE_SLACK_MS, Scratch, clip_error, read, text, total, write};
use super::lab_item::{Produced, store, video_job};
use crate::context::WorkerContext;
use crate::error::{WorkerError, WorkerResult};

/// Make one clip-tool item.
pub(super) async fn produce(
    context: &WorkerContext,
    team: TeamId,
    run: &LabRun,
    item: &LabItem,
    model: &CatalogModel,
) -> WorkerResult<Produced> {
    match run.kind {
        LabKind::Caption => caption(context, team, run, item, model).await,
        LabKind::Remix | LabKind::Faceswap => remake(context, team, run, item, model).await,
        other => Err(WorkerError::payload(format!(
            "a {other} item is not a clip tool item"
        ))),
    }
}

/// The clip at `url`, saved to the scratch directory as `name` and what it holds. Refused when
/// it is a recording.
pub(super) async fn fetch_clip(
    context: &WorkerContext,
    scratch: &Scratch,
    url: &str,
    name: &str,
) -> WorkerResult<(std::path::PathBuf, ClipInfo)> {
    let fetched = context.remote_media.fetch_sound(url).await?;
    if !fetched.is_video() {
        return Err(WorkerError::payload(
            "the source is a recording; this run needs a clip",
        ));
    }
    let shape = crate::probe::probe(&fetched.bytes);
    let ext = MediaType::sniff(&fetched.bytes).map_or("mp4", MediaType::extension);
    let path = scratch.path(&format!("{name}.{ext}"));
    write(&path, &fetched.bytes).await?;
    drop(fetched);
    let mut info = context.clipper.inspect(&path).await.map_err(clip_error)?;
    if info.width.is_none() || info.height.is_none() {
        info.width = shape.width;
        info.height = shape.height;
    }
    Ok((path, info))
}

/// The run's source clip, saved to the scratch directory, and what it holds. Refused when it is
/// a recording, or longer than the run was quoted for.
pub(super) async fn source_clip(
    context: &WorkerContext,
    scratch: &Scratch,
    run: &LabRun,
) -> WorkerResult<(std::path::PathBuf, String, ClipInfo)> {
    let url = text(run, "sourceVideoUrl")
        .ok_or_else(|| WorkerError::payload("this run has no source clip"))?;
    let (path, info) = fetch_clip(context, scratch, &url, "source").await?;
    let quoted = u32::try_from(run.params["seconds"].as_u64().unwrap_or(1)).unwrap_or(u32::MAX);
    if let Some(duration_ms) = info.duration_ms
        && duration_ms > quoted.saturating_mul(1_000).saturating_add(SOURCE_SLACK_MS)
    {
        return Err(WorkerError::payload(format!(
            "the source is {} seconds long and this run was quoted for {quoted}; run it again \
             with `seconds` set to the source's length",
            duration_ms.div_ceil(1_000)
        )));
    }
    Ok((path, url, info))
}

/// Caption lines from what a transcriber heard: its words, or each segment's words spread over
/// it when it gave none.
#[must_use]
pub fn heard_lines(transcript: &looptake_providers::LabTranscript) -> Vec<SubtitleLine> {
    let words = if transcript.words.is_empty() {
        transcript
            .segments
            .iter()
            .flat_map(|segment| {
                spread_words(
                    &segment.text,
                    segment.start_ms,
                    segment.end_ms.saturating_sub(segment.start_ms),
                )
            })
            .collect()
    } else {
        transcript.words.clone()
    };
    lines_from_words(words)
}

/// The transcript an item keeps: the language when known, and the lines as the API gives them.
#[must_use]
pub fn transcript_of(language: Option<&str>, lines: &[SubtitleLine]) -> Value {
    let mut transcript = json!({
        "lines": lines.iter().map(SubtitleLine::wire).collect::<Vec<WireLine>>(),
    });
    if let Some(language) = language {
        transcript["language"] = Value::from(language);
    }
    transcript
}

/// A caption item. See the module docs.
async fn caption(
    context: &WorkerContext,
    team: TeamId,
    run: &LabRun,
    item: &LabItem,
    model: &CatalogModel,
) -> WorkerResult<Produced> {
    let scratch = Scratch::new(context).await?;
    let (source, _, info) = source_clip(context, &scratch, run).await?;
    let quoted = u32::try_from(run.params["seconds"].as_u64().unwrap_or(1)).unwrap_or(u32::MAX);
    let mut language = text(run, "sourceLanguage");

    let (lines, cost_usd) = if run.params["lines"].is_array() {
        // Edited lines: burned as they are, with no model call.
        let wire: Vec<WireLine> = serde_json::from_value(run.params["lines"].clone())
            .map_err(|_| WorkerError::payload("this run's `lines` are not lines"))?;
        let lines = subtitles::lines_of(&wire, u32::MAX)
            .map_err(|error| WorkerError::payload(error.to_string()))?;
        (lines, 0.0)
    } else {
        if !info.has_audio {
            return Err(WorkerError::payload("the source has no sound to caption"));
        }
        let heard = scratch.path("heard.mp3");
        context
            .clipper
            .extract_audio(&source, &heard)
            .await
            .map_err(clip_error)?;
        let transcript = context
            .lab_models
            .transcribe(&TranscribeCall {
                model: model.id.clone(),
                audio: read(&heard).await?,
                format: "mp3",
                language: language.clone(),
                words: true,
            })
            .await?;
        let charge = Charge {
            receipt: transcript.cost_usd,
            generation: None,
            estimate: caption_usd(model, quoted),
        };
        language = language.or_else(|| transcript.language.clone());
        (heard_lines(&transcript), total(context, &[charge]).await)
    };
    if lines.is_empty() {
        return Err(WorkerError::payload("no speech was heard in the source"));
    }

    let look: SubtitleLook =
        serde_json::from_value(run.params["captions"].clone()).unwrap_or_default();
    let ass = styled_ass(
        &lines,
        &look,
        info.width.unwrap_or(CLIP_WIDTH),
        info.height.unwrap_or(CLIP_HEIGHT),
    )
    .ok_or_else(|| WorkerError::payload("there is nothing to caption"))?;
    let subtitles = scratch.path("captions.ass");
    write(&subtitles, ass.as_bytes()).await?;
    let burned = scratch.path("captioned.mp4");
    context
        .clipper
        .burn(&source, &subtitles, &burned)
        .await
        .map_err(clip_error)?;
    let output = store(
        context,
        team,
        run.workspace_id,
        item.id,
        read(&burned).await?,
        true,
    )
    .await?;
    Ok(Produced {
        outputs: vec![output],
        cost_usd: Some(cost_usd),
        transcript: Some(transcript_of(language.as_deref(), &lines)),
        team_owned: false,
    })
}

/// The video job a remix or face swap item asks for. A video model gets the clip and the picture
/// as references, a length that covers the clip (to the nearest second, at most what was quoted)
/// and the ratio closest to it, with no sound of its own; an edit model works on the clip itself.
#[must_use]
pub fn remake_request(
    run: &LabRun,
    item: &LabItem,
    model: &CatalogModel,
    source: &str,
    info: &ClipInfo,
) -> LabRequest {
    let quoted = u32::try_from(run.params["seconds"].as_u64().unwrap_or(1)).unwrap_or(u32::MAX);
    let pictures = run.params["references"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(LabReference::image);
    let base = LabRequest {
        model: model.id.clone(),
        prompt: run.prompt.clone(),
        tier: Some(item.tier.clone()),
        seed: item.seed.and_then(|seed| u64::try_from(seed).ok()),
        ..LabRequest::default()
    };
    if model.kind != ModelKind::Video {
        return LabRequest {
            source_video_url: Some(source.to_owned()),
            ..base
        };
    }
    let mut references = vec![LabReference {
        kind: ReferenceKind::Video,
        url: source.to_owned(),
    }];
    references.extend(pictures);
    let heard = info.duration_ms.map_or(quoted, |ms| {
        (ms.saturating_add(500) / 1_000).clamp(1, quoted.max(1))
    });
    LabRequest {
        seconds: remix_seconds(model, heard),
        aspect_ratio: info
            .width
            .zip(info.height)
            .and_then(|(width, height)| nearest_ratio(width, height, &model.aspect_ratios))
            .map(str::to_owned),
        audio: Some(false),
        references,
        ..base
    }
}

/// A remix or face swap item. See the module docs.
async fn remake(
    context: &WorkerContext,
    team: TeamId,
    run: &LabRun,
    item: &LabItem,
    model: &CatalogModel,
) -> WorkerResult<Produced> {
    let scratch = Scratch::new(context).await?;
    let (source, url, info) = source_clip(context, &scratch, run).await?;
    let request = remake_request(run, item, model, &url, &info);
    if model.kind == ModelKind::Video && request.seconds.is_none() {
        return Err(WorkerError::payload(
            "the model makes no clip as long as the source",
        ));
    }
    let (clips, cost_usd, team_owned) = video_job(context, team, item, &request).await?;
    let made = clips
        .into_iter()
        .next()
        .ok_or_else(|| WorkerError::payload("the provider returned no clip"))?;
    // A video model's sound is its own: the clip's sound replaces it, and a silent clip stays
    // silent.
    let bytes = if model.kind == ModelKind::Video {
        let raw = scratch.path("made.mp4");
        write(&raw, &made).await?;
        let remade = scratch.path("remade.mp4");
        let clipper = &context.clipper;
        let done = if info.has_audio {
            clipper.replace_audio(&raw, &source, None, &remade).await
        } else {
            clipper.mute(&raw, &remade).await
        };
        done.map_err(clip_error)?;
        read(&remade).await?
    } else {
        made
    };
    let output = store(context, team, run.workspace_id, item.id, bytes, true).await?;
    Ok(Produced {
        outputs: vec![output],
        cost_usd,
        transcript: None,
        team_owned,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::harness::{Harness, job, team, workspace};
    use crate::jobs::JobKind;
    use crate::jobs::lab_item::run as run_item;
    use crate::ports::LabJob;
    use looptake_core::catalog::DEFAULT_TRANSCRIBE_MODEL;
    use looptake_db::lab::{ItemStatus, NewLabItem, NewLabRun};
    use looptake_providers::lab::FAKE_MP4;
    use looptake_providers::{LabTranscript, ProviderError, TranscriptSegment};
    use uuid::Uuid;

    const CLIP: &str = "https://cdn.looptake.com/in/clip.mp4";
    const PICTURE: &str = "https://cdn.looptake.com/in/fox.png";

    /// One run of `kind` with one item on `model` at `tier`; `quote` micro-USD quoted, 1.5 times
    /// held.
    fn seed(
        h: &Harness,
        kind: LabKind,
        model: &str,
        tier: &str,
        params: Value,
        quote: i64,
    ) -> Uuid {
        let run = NewLabRun {
            id: Uuid::from_u128(800),
            workspace_id: workspace(),
            kind,
            prompt: "Make it so.".to_owned(),
            draft: false,
            purpose: looptake_db::lab::PURPOSE_RUN,
            source_item_id: None,
            params,
        }
        .row(h.now());
        let item = LabItem::queued(
            &NewLabItem {
                id: Uuid::from_u128(801),
                run_id: run.id,
                model: model.to_owned(),
                tier: tier.to_owned(),
                seed: Some(9),
                quote_micros: quote,
                reserved_micros: quote * 3 / 2,
                lane: looptake_core::Lane::Metered,
                params: json!({}),
            },
            h.now(),
        );
        let id = item.id;
        h.remote_media.insert(CLIP, FAKE_MP4);
        h.store.seed_lab_item(team(), LabJob { run, item });
        id
    }

    fn lab_job(id: Uuid) -> looptake_db::jobs::Job {
        job(
            JobKind::LabItem,
            Some(team()),
            json!({ "labItemId": id, "release": { "kind": "lab_item", "refId": id } }),
        )
    }

    fn vertical(seconds: u32, has_audio: bool) -> ClipInfo {
        ClipInfo {
            duration_ms: Some(seconds * 1_000),
            has_audio,
            width: Some(720),
            height: Some(1280),
        }
    }

    #[tokio::test]
    async fn a_caption_hears_each_word_burns_the_look_and_keeps_the_transcript() {
        let h = Harness::new();
        h.lab.set_cost(Some(0.002));
        let id = seed(
            &h,
            LabKind::Caption,
            DEFAULT_TRANSCRIBE_MODEL,
            "*",
            json!({
                "sourceVideoUrl": CLIP, "seconds": 150,
                "captions": {
                    "style": "neon", "position": "top", "size": "l",
                    "color": "#ffffff", "accent": "#2ee6ff"
                }
            }),
            10,
        );
        let result = run_item(&h.context, &lab_job(id)).await.expect("captioned");
        assert_eq!(
            result["costMicros"], 2_000,
            "billed from the transcript's receipt"
        );
        let heard = &h.lab.transcriptions()[0];
        assert!(heard.words, "word times were asked for");
        assert_eq!(heard.model, DEFAULT_TRANSCRIBE_MODEL);
        let steps = h.clipper.steps();
        assert_eq!(steps.first().map(String::as_str), Some("inspect"));
        assert_eq!(steps.last().map(String::as_str), Some("burn"));
        let ass = &h.clipper.burned()[0];
        assert!(ass.contains("PlayResX: 1080\nPlayResY: 1920"), "{ass}");
        assert!(
            ass.contains("\\3c&HFFE62E&") && ass.contains("\\an8"),
            "{ass}"
        );
        assert!(ass.contains("Hello there."), "{ass}");
        let row = h.store.lab_item_row(id).expect("row");
        assert_eq!(row.status, ItemStatus::Succeeded);
        assert_eq!(row.outputs[0]["kind"], "video");
        let transcript = row.transcript.expect("kept");
        assert_eq!(transcript["language"], "en");
        assert_eq!(transcript["lines"][0]["text"], "Hello there.");
        assert_eq!(transcript["lines"][0]["start"], 0.2);
        assert_eq!(transcript["lines"][1]["words"][3]["text"], "test.");
    }

    #[tokio::test]
    async fn edited_lines_burn_with_no_model_call_and_charge_nothing() {
        let h = Harness::new();
        let id = seed(
            &h,
            LabKind::Caption,
            DEFAULT_TRANSCRIBE_MODEL,
            "*",
            json!({
                "sourceVideoUrl": CLIP, "seconds": 150, "sourceLanguage": "es",
                "lines": [{ "start": 0.5, "end": 2.0, "text": "Hola a todos" }]
            }),
            0,
        );
        let result = run_item(&h.context, &lab_job(id)).await.expect("burned");
        assert_eq!(result["costMicros"], 0);
        assert!(h.lab.transcriptions().is_empty());
        let ass = &h.clipper.burned()[0];
        assert_eq!(
            ass.matches("Dialogue").count(),
            3,
            "a word at a time: {ass}"
        );
        assert!(ass.contains("Hola a {\\c&H00D4FF&}todos"), "{ass}");
        let row = h.store.lab_item_row(id).expect("row");
        let transcript = row.transcript.expect("the lines burned");
        assert_eq!(transcript["language"], "es");
        assert_eq!(transcript["lines"][0]["text"], "Hola a todos");
    }

    #[tokio::test]
    async fn a_clip_with_no_sound_is_refused_before_any_call() {
        let h = Harness::new();
        h.clipper.set_info(vertical(10, false));
        let id = seed(
            &h,
            LabKind::Caption,
            DEFAULT_TRANSCRIBE_MODEL,
            "*",
            json!({ "sourceVideoUrl": CLIP, "seconds": 10 }),
            1,
        );
        let error = run_item(&h.context, &lab_job(id))
            .await
            .expect_err("silent");
        assert!(!error.is_retriable());
        assert!(error.to_string().contains("no sound"), "{error}");
        assert!(h.lab.transcriptions().is_empty());
    }

    #[test]
    fn a_transcript_without_words_is_cut_from_its_segments() {
        let transcript = LabTranscript {
            text: "One two three. Four five.".to_owned(),
            language: None,
            duration_ms: Some(4_000),
            segments: vec![
                TranscriptSegment {
                    start_ms: 0,
                    end_ms: 1_500,
                    text: "One two three.".to_owned(),
                },
                TranscriptSegment {
                    start_ms: 2_000,
                    end_ms: 3_000,
                    text: "Four five.".to_owned(),
                },
            ],
            words: Vec::new(),
            cost_usd: None,
            team_owned: false,
        };
        let lines = heard_lines(&transcript);
        assert_eq!(lines.len(), 2);
        assert_eq!(lines[0].text, "One two three.");
        assert_eq!(lines[0].words.len(), 3);
        assert_eq!(lines[1].start_ms, 2_000);
        let kept = transcript_of(None, &lines);
        assert!(kept.get("language").is_none());
        assert_eq!(kept["lines"][1]["text"], "Four five.");
    }

    #[tokio::test]
    async fn a_motion_remix_sends_the_clip_and_the_character_and_puts_the_sound_back() {
        let h = Harness::new();
        h.lab.set_cost(Some(0.51));
        h.clipper.set_info(vertical(6, true));
        let id = seed(
            &h,
            LabKind::Remix,
            "alibaba/wan-3.0",
            "480p",
            json!({
                "sourceVideoUrl": CLIP, "seconds": 6, "mode": "motion",
                "references": [PICTURE]
            }),
            600,
        );
        let result = run_item(&h.context, &lab_job(id)).await.expect("remixed");
        // $0.51 plus 20%.
        assert_eq!(result["costMicros"], 510_000);
        let sent = &h.lab.requests()[0];
        assert_eq!(sent.prompt, "Make it so.");
        assert_eq!(sent.seconds, Some(6));
        assert_eq!(sent.aspect_ratio.as_deref(), Some("9:16"));
        assert_eq!(sent.audio, Some(false), "the clip's own sound goes back on");
        assert_eq!(sent.tier.as_deref(), Some("480p"));
        let references: Vec<(ReferenceKind, &str)> = sent
            .references
            .iter()
            .map(|reference| (reference.kind, reference.url.as_str()))
            .collect();
        assert_eq!(
            references,
            [
                (ReferenceKind::Video, CLIP),
                (ReferenceKind::Image, PICTURE)
            ]
        );
        assert!(sent.source_video_url.is_none());
        assert_eq!(h.clipper.steps().last().map(String::as_str), Some("mux"));
        // A 6.04-second clip quoted as 7 asks for 6.
        let row = h.store.lab_item_row(id).expect("row");
        let wan = looptake_core::catalog::Catalog::get()
            .model("alibaba/wan-3.0")
            .expect("in the catalog");
        let seven = NewLabRun {
            id: row.run_id,
            workspace_id: workspace(),
            kind: LabKind::Remix,
            prompt: "Make it so.".to_owned(),
            draft: false,
            purpose: looptake_db::lab::PURPOSE_RUN,
            source_item_id: None,
            params: json!({ "seconds": 7, "references": [PICTURE] }),
        }
        .row(h.now());
        let mut clip = vertical(6, true);
        clip.duration_ms = Some(6_040);
        assert_eq!(
            remake_request(&seven, &row, wan, CLIP, &clip).seconds,
            Some(6)
        );
        clip.duration_ms = None;
        assert_eq!(
            remake_request(&seven, &row, wan, CLIP, &clip).seconds,
            Some(7)
        );
        let row = h.store.lab_item_row(id).expect("row");
        assert_eq!(row.outputs[0]["kind"], "video");
        assert!(row.transcript.is_none());
    }

    #[tokio::test]
    async fn a_swap_on_an_edit_model_works_on_the_clip_itself() {
        let h = Harness::new();
        h.lab.set_cost(Some(0.15));
        h.clipper.set_info(vertical(5, true));
        let id = seed(
            &h,
            LabKind::Remix,
            "black-forest-labs/flux-video-edit",
            "*",
            json!({ "sourceVideoUrl": CLIP, "seconds": 5, "mode": "swap" }),
            150,
        );
        run_item(&h.context, &lab_job(id)).await.expect("swapped");
        let sent = &h.lab.requests()[0];
        assert_eq!(sent.source_video_url.as_deref(), Some(CLIP));
        assert!(sent.references.is_empty() && sent.seconds.is_none());
        assert!(
            !h.clipper.steps().contains(&"mux".to_owned()),
            "an edit model keeps the clip's sound"
        );
    }

    #[tokio::test]
    async fn a_face_swap_of_a_silent_clip_stays_silent() {
        let h = Harness::new();
        h.lab.set_cost(Some(0.68));
        h.clipper.set_info(vertical(8, false));
        let id = seed(
            &h,
            LabKind::Faceswap,
            "alibaba/wan-3.0",
            "480p",
            json!({
                "sourceVideoUrl": CLIP, "seconds": 8, "references": [PICTURE],
                "consent": { "text": looptake_core::lab::FACESWAP_CONSENT, "acceptedAt": "2026-10-29T09:00:00Z" }
            }),
            800,
        );
        let result = run_item(&h.context, &lab_job(id)).await.expect("swapped");
        // $0.68 plus 20%.
        assert_eq!(result["costMicros"], 680_000);
        let sent = &h.lab.requests()[0];
        assert_eq!(sent.seconds, Some(8));
        assert_eq!(sent.references.len(), 2);
        let steps = h.clipper.steps();
        assert!(!steps.contains(&"mux".to_owned()), "{steps:?}");
        assert_eq!(
            steps.last().map(String::as_str),
            Some("mute"),
            "a silent clip stays silent"
        );
    }

    #[tokio::test]
    async fn a_refusal_fails_the_item_with_a_reason_the_caller_can_act_on() {
        let h = Harness::new();
        h.clipper.set_info(vertical(6, true));
        h.lab.push_submit_error(ProviderError::ContentRefused {
            provider: "openrouter",
            reason: looptake_providers::lab::refusal_reason(
                "InputImageSensitiveContentDetected.PrivacyInformation",
            )
            .unwrap_or_default()
            .to_owned(),
        });
        let id = seed(
            &h,
            LabKind::Remix,
            "bytedance/seedance-2.0-mini",
            "480p",
            json!({
                "sourceVideoUrl": CLIP, "seconds": 6, "mode": "motion",
                "references": [PICTURE]
            }),
            400,
        );
        let error = run_item(&h.context, &lab_job(id))
            .await
            .expect_err("refused");
        assert!(!error.is_retriable());
        let row = h.store.lab_item_row(id).expect("row");
        assert_eq!(row.status, ItemStatus::Failed);
        assert!(
            row.error
                .as_deref()
                .is_some_and(|reason| reason.contains("real person")),
            "{:?}",
            row.error
        );
    }

    #[tokio::test]
    async fn a_source_longer_than_its_quote_fails_before_the_model_is_paid() {
        let h = Harness::new();
        h.clipper.set_info(vertical(20, true));
        let id = seed(
            &h,
            LabKind::Remix,
            "alibaba/wan-3.0",
            "480p",
            json!({
                "sourceVideoUrl": CLIP, "seconds": 6, "mode": "motion",
                "references": [PICTURE]
            }),
            600,
        );
        let error = run_item(&h.context, &lab_job(id))
            .await
            .expect_err("too long");
        assert!(error.to_string().contains("20 seconds"), "{error}");
        assert_eq!(h.lab.submitted(), 0);
    }
}
