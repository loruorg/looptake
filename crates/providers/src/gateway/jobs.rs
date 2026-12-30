//! [`Gateway`]: the router as every port the worker and the API call.
//!
//! One value per team scope. It resolves a model to routes, runs the call with fallback, keeps
//! the connection on every job reference it hands out, and marks each answer that ran on a
//! team's own key. The older ports (image, video, speech, music, transcription) are translated
//! into the Lab's calls here, so every model runs through one path.

use std::sync::Arc;

use async_trait::async_trait;
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use bytes::Bytes;
use looptake_core::catalog::{CatalogModel, DEFAULT_VIDEO_TIER, ModelKind};
use looptake_core::{ChatRequest, ModelRole, Ratio, TeamId, VideoStatus};

use super::handle::JobHandle;
use super::router::{NO_ROUTE, Route, Router, first_ok};
use crate::chat::{ChatCompletion, ChatProvider, JsonCompletion};
use crate::error::{ProviderError, ProviderResult};
use crate::image::{GeneratedImage, ImageEditRequest, ImageProvider, ImageRequest, ImageSet};
use crate::lab::{
    LabImages, LabJobState, LabJobStatus, LabProvider, LabReference, LabRequest, ReferenceKind,
};
use crate::lab_audio::{
    LabAudio, LabTranscript, LabTranslation, MusicCall, SpeechCall, TranscribeCall, TranslateCall,
    read_translation, translate_request, wav_from_pcm16,
};
use crate::music::MusicProvider;
use crate::openrouter::estimate_word_timings;
use crate::speech::{SpeechOutput, SpeechProvider, SpeechRequest, Voice};
use crate::transcribe::{TranscribeRequest, Transcriber, Transcript};
use crate::trends::TrendReading;
use crate::video::{
    ProviderJobId, VideoJobSpec, VideoJobState, VideoOutput, VideoOutputKind, VideoProvider,
};

/// The name failures and rows record this path under.
pub const GATEWAY: &str = "gateway";

/// What a motion clone asks the model to do with the face and the clip.
const MOTION_CLONE_PROMPT: &str = "Replace the person in the reference video with the person in \
the reference image. Keep the motion, the camera, the timing and the background.";

/// An output a job holds at the provider: fetched with our key through the job's connection.
const OUTPUT_SCHEME: &str = "looptake-output:";

/// Spoken words a second, for a clip length when the provider gave no timings.
const WORDS_PER_SECOND: f64 = 2.6;

/// The model a role runs on, for the calls that name a model.
pub trait ModelChoice: Send + Sync + std::fmt::Debug {
    /// `None`: nothing can run this role.
    fn model_for(&self, role: ModelRole) -> Option<String>;
}

/// Each role's first preferred model, for tests and fakes.
#[derive(Debug, Clone, Copy, Default)]
pub struct PreferredModels;

impl ModelChoice for PreferredModels {
    fn model_for(&self, role: ModelRole) -> Option<String> {
        role.preferred().first().map(|model| (*model).to_owned())
    }
}

/// The router, seen from one team (or from no team, for instance-wide work).
#[derive(Debug, Clone)]
pub struct Gateway {
    router: Arc<Router>,
    team: Option<TeamId>,
}

impl Gateway {
    #[must_use]
    pub const fn new(router: Arc<Router>, team: Option<TeamId>) -> Self {
        Self { router, team }
    }

    /// The router behind this view.
    #[must_use]
    pub const fn router(&self) -> &Arc<Router> {
        &self.router
    }

    /// The routes for a model, or why there are none.
    fn routes(&self, model: &str) -> ProviderResult<Vec<Route>> {
        if self.router.model(model).is_none() {
            return Err(ProviderError::Config("the model is not in the catalog"));
        }
        let routes = self.router.routes(model, self.team);
        if routes.is_empty() {
            return Err(NO_ROUTE);
        }
        Ok(routes)
    }

    fn model(&self, role: ModelRole) -> ProviderResult<Arc<CatalogModel>> {
        self.model_for(role)
            .and_then(|id| self.router.model(&id))
            .ok_or(NO_ROUTE)
    }

    fn owner(&self, stored: &str) -> ProviderResult<(JobHandle, super::Connection)> {
        let handle = JobHandle::parse(stored);
        let connection = self.router.owner(&handle)?;
        Ok((handle, connection))
    }

    /// Readings of what is trending on `platform`, from the first connection with web search.
    ///
    /// # Errors
    ///
    /// [`ProviderError::Unsupported`] when no connection searches the web.
    pub async fn trends(&self, platform: &str) -> ProviderResult<Vec<TrendReading>> {
        let model = self
            .model_for(ModelRole::ChatFast)
            .unwrap_or_else(|| ModelRole::ChatFast.preferred()[0].to_owned());
        let searchers: Vec<_> = self
            .router
            .connections()
            .into_iter()
            .filter(|connection| connection.enabled && connection.scope.reaches(self.team))
            .collect();
        for connection in &searchers {
            match connection.adapter.web_search(&model, platform).await {
                Err(ProviderError::Unsupported { .. }) => {}
                other => return other,
            }
        }
        Err(ProviderError::Unsupported {
            provider: GATEWAY,
            capability: "web search",
        })
    }

    /// The video job a studio spec runs as.
    fn video_request(&self, spec: &VideoJobSpec) -> ProviderResult<LabRequest> {
        let (role, request) = match spec {
            VideoJobSpec::TextToClip {
                prompt,
                ratio,
                duration_s,
            } => (
                ModelRole::Video,
                LabRequest {
                    prompt: prompt.clone(),
                    aspect_ratio: Some(ratio.as_str().to_owned()),
                    seconds: Some(*duration_s),
                    audio: Some(false),
                    ..LabRequest::default()
                },
            ),
            VideoJobSpec::TalkingHead {
                image_url, script, ..
            } => (
                ModelRole::Avatar,
                LabRequest {
                    prompt: script.clone(),
                    aspect_ratio: Some(Ratio::R9x16.as_str().to_owned()),
                    references: vec![LabReference::image(image_url)],
                    ..LabRequest::default()
                },
            ),
            VideoJobSpec::MotionClone {
                image_url,
                driving_video_url,
                duration_s,
            } => (
                ModelRole::MotionClone,
                LabRequest {
                    prompt: MOTION_CLONE_PROMPT.to_owned(),
                    seconds: Some(*duration_s),
                    audio: Some(false),
                    references: vec![
                        LabReference {
                            kind: ReferenceKind::Video,
                            url: driving_video_url.clone(),
                        },
                        LabReference::image(image_url),
                    ],
                    source_video_url: Some(driving_video_url.clone()),
                    ..LabRequest::default()
                },
            ),
            VideoJobSpec::Stitch { .. } => {
                return Err(ProviderError::Unsupported {
                    provider: GATEWAY,
                    capability: "joining clips, which the worker does itself",
                });
            }
        };
        let model = self.model(role)?;
        Ok(fitted(&model, request))
    }
}

/// A request shaped to what `model` takes: its id, a tier it prices, a length it makes, a frame
/// it lists, and the source clip only for an edit.
fn fitted(model: &CatalogModel, mut request: LabRequest) -> LabRequest {
    request.model.clone_from(&model.id);
    request.tier = Some(if model.has_tier(DEFAULT_VIDEO_TIER) {
        DEFAULT_VIDEO_TIER.to_owned()
    } else {
        model.default_tier().to_owned()
    });
    request.seconds = request
        .seconds
        .and_then(|wanted| snap(&model.durations, wanted));
    if request
        .aspect_ratio
        .as_ref()
        .is_some_and(|ratio| !model.aspect_ratios.contains(ratio))
    {
        request.aspect_ratio = None;
    }
    if matches!(model.kind, ModelKind::Edit | ModelKind::Upscale) {
        request
            .references
            .retain(|reference| reference.kind == ReferenceKind::Image);
    } else {
        request.source_video_url = None;
    }
    request
}

/// The shortest length the model makes that covers `wanted`, else its longest. Any length when it
/// lists none.
fn snap(durations: &[u32], wanted: u32) -> Option<u32> {
    if durations.is_empty() {
        return Some(wanted);
    }
    let mut sorted = durations.to_vec();
    sorted.sort_unstable();
    sorted
        .iter()
        .copied()
        .find(|seconds| *seconds >= wanted)
        .or_else(|| sorted.last().copied())
}

impl ModelChoice for Gateway {
    fn model_for(&self, role: ModelRole) -> Option<String> {
        self.router.model_for(role, self.team)
    }
}

#[async_trait]
impl ChatProvider for Gateway {
    fn name(&self) -> &'static str {
        GATEWAY
    }

    async fn complete(&self, request: &ChatRequest) -> ProviderResult<ChatCompletion> {
        let model = self
            .model_for(ModelRole::for_task(request.task))
            .ok_or(NO_ROUTE)?;
        let routes = self.router.chat_routes(&model, self.team);
        let call = first_ok(&routes, |route| async move {
            let chat = route.connection.adapter.chat().ok_or(NO_ROUTE)?;
            chat.complete(&route.upstream, request).await
        });
        let traces = &self.router.traces;
        let (reply, _) = traces
            .call(request.task, call, |(reply, _)| (&reply.model, reply.usage))
            .await?;
        Ok(reply)
    }

    async fn complete_json(&self, request: &ChatRequest) -> ProviderResult<JsonCompletion> {
        let model = self
            .model_for(ModelRole::for_task(request.task))
            .ok_or(NO_ROUTE)?;
        let routes = self.router.chat_routes(&model, self.team);
        let call = first_ok(&routes, |route| async move {
            let chat = route.connection.adapter.chat().ok_or(NO_ROUTE)?;
            chat.complete_json(&route.upstream, request).await
        });
        let traces = &self.router.traces;
        let (reply, _) = traces
            .call(request.task, call, |(reply, _)| (&reply.model, reply.usage))
            .await?;
        Ok(reply)
    }
}

#[async_trait]
impl LabProvider for Gateway {
    fn name(&self) -> &'static str {
        GATEWAY
    }

    async fn generate_images(&self, request: &LabRequest) -> ProviderResult<LabImages> {
        let routes = self.routes(&request.model)?;
        let (mut images, route) = first_ok(&routes, |route| {
            route.connection.adapter.images(route.target(), request)
        })
        .await?;
        images.team_owned = route.connection.team_owned();
        Ok(images)
    }

    async fn submit_video(&self, request: &LabRequest) -> ProviderResult<ProviderJobId> {
        let routes = self.routes(&request.model)?;
        let (job, route) = first_ok(&routes, |route| {
            route
                .connection
                .adapter
                .submit_video(route.target(), request)
        })
        .await?;
        Ok(JobHandle::on(route.connection.id, job).to_job_id())
    }

    async fn poll_video(&self, id: &ProviderJobId) -> ProviderResult<LabJobState> {
        let (handle, connection) = self.owner(id.as_str())?;
        let mut state = connection.adapter.poll_video(handle.job()).await?;
        state.team_owned = connection.team_owned();
        Ok(state)
    }

    async fn download_video(&self, id: &ProviderJobId, index: usize) -> ProviderResult<Bytes> {
        let (handle, connection) = self.owner(id.as_str())?;
        connection.adapter.download_video(handle.job(), index).await
    }

    async fn speak(&self, call: &SpeechCall) -> ProviderResult<LabAudio> {
        let routes = self.routes(&call.model)?;
        let (audio, route) = first_ok(&routes, |route| {
            route.connection.adapter.speak(route.target(), call)
        })
        .await?;
        Ok(owned(audio, route))
    }

    async fn transcribe(&self, call: &TranscribeCall) -> ProviderResult<LabTranscript> {
        let routes = self.routes(&call.model)?;
        let (mut transcript, route) = first_ok(&routes, |route| {
            route.connection.adapter.transcribe(route.target(), call)
        })
        .await?;
        transcript.team_owned = route.connection.team_owned();
        Ok(transcript)
    }

    async fn compose_music(&self, call: &MusicCall) -> ProviderResult<LabAudio> {
        let routes = self.routes(&call.model)?;
        let (audio, route) = first_ok(&routes, |route| {
            route.connection.adapter.compose_music(route.target(), call)
        })
        .await?;
        Ok(owned(audio, route))
    }

    async fn translate(&self, call: &TranslateCall) -> ProviderResult<LabTranslation> {
        let routes = self.router.chat_routes(&call.model, self.team);
        let request = translate_request(call);
        let request = &request;
        let (reply, route) = first_ok(&routes, |route| async move {
            let chat = route.connection.adapter.chat().ok_or(NO_ROUTE)?;
            chat.complete_json(&route.upstream, request).await
        })
        .await?;
        Ok(LabTranslation {
            lines: read_translation(&reply.value, call.lines.len())?,
            cost_usd: (reply.usage.cost_usd > 0.0).then_some(reply.usage.cost_usd),
            team_owned: route.connection.team_owned(),
        })
    }

    async fn generation_cost(&self, id: &str) -> ProviderResult<Option<f64>> {
        let (handle, connection) = self.owner(id)?;
        connection.adapter.generation_cost(handle.job()).await
    }
}

/// An audio answer with its generation id tied to the connection, and its payer marked.
fn owned(mut audio: LabAudio, route: &Route) -> LabAudio {
    audio.generation_id = audio
        .generation_id
        .map(|id| JobHandle::on(route.connection.id, id).to_string());
    audio.team_owned = route.connection.team_owned();
    audio
}

fn data_url(media_type: &str, bytes: &[u8]) -> String {
    format!("data:{media_type};base64,{}", STANDARD.encode(bytes))
}

#[async_trait]
impl ImageProvider for Gateway {
    fn name(&self) -> &'static str {
        GATEWAY
    }

    async fn generate(&self, request: &ImageRequest) -> ProviderResult<ImageSet> {
        request.validate()?;
        let mut prompt = request.prompt.clone();
        if let Some(negative) = &request.negative_prompt {
            prompt.push_str("\nAvoid: ");
            prompt.push_str(negative);
        }
        let lab = LabRequest {
            model: request.model.clone(),
            prompt,
            aspect_ratio: Some(request.ratio.as_str().to_owned()),
            count: Some(request.count),
            seed: request.seed,
            ..LabRequest::default()
        };
        let images = self.generate_images(&lab).await?;
        Ok(image_set(
            &images,
            request.ratio,
            request.seed,
            &request.model,
        ))
    }

    async fn edit(&self, request: &ImageEditRequest) -> ProviderResult<ImageSet> {
        request.validate()?;
        let lab = LabRequest {
            model: request.model.clone(),
            prompt: request.prompt.clone(),
            aspect_ratio: Some(Ratio::R9x16.as_str().to_owned()),
            seed: request.seed,
            references: vec![LabReference::image(&request.image_url)],
            ..LabRequest::default()
        };
        let images = self.generate_images(&lab).await?;
        Ok(image_set(
            &images,
            Ratio::R9x16,
            request.seed,
            &request.model,
        ))
    }
}

fn image_set(images: &LabImages, ratio: Ratio, seed: Option<u64>, model: &str) -> ImageSet {
    let (width, height) = ratio.dimensions();
    ImageSet {
        images: images
            .images
            .iter()
            .map(|image| GeneratedImage {
                url: data_url(
                    image.media_type.as_deref().unwrap_or("image/png"),
                    &image.bytes,
                ),
                width,
                height,
                seed,
            })
            .collect(),
        model: model.to_owned(),
    }
}

#[async_trait]
impl VideoProvider for Gateway {
    fn name(&self) -> &'static str {
        GATEWAY
    }

    async fn submit(&self, spec: &VideoJobSpec) -> ProviderResult<ProviderJobId> {
        spec.validate()?;
        let request = self.video_request(spec)?;
        self.submit_video(&request).await
    }

    async fn poll(&self, id: &ProviderJobId) -> ProviderResult<VideoJobState> {
        let state = self.poll_video(id).await?;
        let (status, progress_percent) = match state.status {
            LabJobStatus::Queued => (VideoStatus::Queued, 0),
            LabJobStatus::Running => (VideoStatus::Processing, 50),
            LabJobStatus::Succeeded => (VideoStatus::Ready, 100),
            LabJobStatus::Failed => (VideoStatus::Failed, 0),
        };
        Ok(VideoJobState {
            id: id.clone(),
            status,
            progress_percent,
            outputs: (0..state.outputs)
                .map(|index| VideoOutput {
                    kind: VideoOutputKind::Video,
                    url: format!("{OUTPUT_SCHEME}{index}:{id}"),
                    duration_ms: None,
                })
                .collect(),
            error: state.error,
        })
    }

    async fn cancel(&self, id: &ProviderJobId) -> ProviderResult<()> {
        let (handle, connection) = self.owner(id.as_str())?;
        connection.adapter.cancel_video(handle.job()).await
    }

    async fn fetch_output(&self, url: &str) -> ProviderResult<Option<Bytes>> {
        let Some((index, id)) = url
            .strip_prefix(OUTPUT_SCHEME)
            .and_then(|rest| rest.split_once(':'))
        else {
            return Ok(None);
        };
        let index = index
            .parse::<usize>()
            .map_err(|_| ProviderError::Malformed {
                provider: GATEWAY,
                detail: "an output reference has no index".to_owned(),
            })?;
        self.download_video(&ProviderJobId::new(id), index)
            .await
            .map(Some)
    }
}

#[async_trait]
impl SpeechProvider for Gateway {
    fn name(&self) -> &'static str {
        GATEWAY
    }

    /// A voice-over with each word's time. A provider that cannot time words still speaks; its
    /// words are spread over the clip by length.
    async fn synthesize(&self, request: &SpeechRequest) -> ProviderResult<SpeechOutput> {
        request.validate()?;
        let model = self
            .router
            .model(&request.model)
            .ok_or(ProviderError::Config("the model is not in the catalog"))?;
        let voice = if model.has_voice(&request.voice_id) {
            Some(request.voice_id.clone())
        } else {
            model.default_voice().map(str::to_owned)
        };
        let pace = ((request.speed - 1.0).abs() >= 0.05)
            .then(|| format!("Speak at {:.1}x normal pace.", request.speed));
        let mut call = SpeechCall {
            model: model.id.clone(),
            text: request.text.clone(),
            voice: voice.clone(),
            instructions: pace,
            language: Some(request.language.clone()),
            words: true,
            ..SpeechCall::default()
        };
        let audio = match self.speak(&call).await {
            // The route cannot time words: speak without, and spread them.
            Err(ProviderError::Rejected { .. }) => {
                call.words = false;
                self.speak(&call).await?
            }
            other => other?,
        };
        let output = voice_over(&audio, &request.text, voice.as_deref(), &model.id)?;
        output.validate()?;
        Ok(output)
    }

    async fn voices(&self) -> ProviderResult<Vec<Voice>> {
        let model = self.model(ModelRole::Speech)?;
        Ok(model
            .voices
            .iter()
            .flatten()
            .map(|id| Voice {
                id: id.clone(),
                name: id.clone(),
                language: "en-US".to_owned(),
                tags: Vec::new(),
            })
            .collect())
    }
}

/// A speech answer as a voice-over: WAV for raw PCM, its length, and timings.
fn voice_over(
    audio: &LabAudio,
    text: &str,
    voice: Option<&str>,
    model: &str,
) -> ProviderResult<SpeechOutput> {
    let (audio_url, measured) = match audio.pcm_rate {
        Some(rate) => {
            let samples = u64::try_from(audio.bytes.len() / 2).unwrap_or(u64::MAX);
            let ms = u32::try_from(samples * 1_000 / u64::from(rate.max(1))).unwrap_or(u32::MAX);
            (
                data_url("audio/wav", &wav_from_pcm16(&audio.bytes, rate)),
                Some(ms),
            )
        }
        None => (data_url("audio/mpeg", &audio.bytes), None),
    };
    let timed_end = audio.words.last().map(|word| word.end_ms);
    let duration_ms = measured
        .or_else(|| timed_end.map(|end| end.saturating_add(250)))
        .unwrap_or_else(|| estimated_ms(text));
    if duration_ms == 0 {
        return Err(ProviderError::Malformed {
            provider: GATEWAY,
            detail: "the clip has zero duration".to_owned(),
        });
    }
    let words = if audio.words.is_empty() {
        estimate_word_timings(text, duration_ms)
    } else {
        audio
            .words
            .iter()
            .filter(|word| word.end_ms <= duration_ms)
            .cloned()
            .collect()
    };
    Ok(SpeechOutput {
        audio_url,
        duration_ms,
        words,
        voice_id: voice.unwrap_or_default().to_owned(),
        model: model.to_owned(),
    })
}

/// How long `text` takes to say, from its word count.
fn estimated_ms(text: &str) -> u32 {
    let words = text.split_whitespace().count();
    #[expect(
        clippy::cast_precision_loss,
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "a script is far below 2^52 words, and the result is clamped to u32"
    )]
    let ms = (words as f64 / WORDS_PER_SECOND * 1_000.0).clamp(0.0, f64::from(u32::MAX)) as u32;
    ms
}

#[async_trait]
impl MusicProvider for Gateway {
    async fn compose(&self, mood: &str) -> ProviderResult<Vec<u8>> {
        let model = self.model(ModelRole::Music)?;
        let audio = self
            .compose_music(&MusicCall {
                model: model.id.clone(),
                prompt: format!(
                    "Instrumental background music for a short vertical video. No vocals, no \
                     lyrics. Steady energy that sits under a voice-over. Mood: {mood}"
                ),
                seed: None,
            })
            .await?;
        Ok(audio.bytes.to_vec())
    }
}

#[async_trait]
impl Transcriber for Gateway {
    async fn transcribe(&self, request: &TranscribeRequest) -> ProviderResult<Transcript> {
        let model = self.model(ModelRole::Transcription)?;
        let format = if request.format.eq_ignore_ascii_case("wav") {
            "wav"
        } else {
            "mp3"
        };
        let heard = LabProvider::transcribe(
            self,
            &TranscribeCall {
                model: model.id.clone(),
                audio: Bytes::from(request.audio.clone()),
                format,
                language: request.language.clone(),
                words: false,
            },
        )
        .await?;
        let limit = if request.duration_ms == 0 {
            u32::MAX
        } else {
            request.duration_ms
        };
        let segments = heard
            .segments
            .into_iter()
            .filter_map(|mut segment| {
                segment.end_ms = segment.end_ms.min(limit);
                (segment.end_ms > segment.start_ms).then_some(segment)
            })
            .collect::<Vec<_>>();
        if segments.is_empty() {
            return Err(ProviderError::Malformed {
                provider: GATEWAY,
                detail: "the transcript has no timed speech".to_owned(),
            });
        }
        Ok(Transcript {
            segments,
            language: heard.language,
            model: model.id.clone(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use looptake_core::catalog::Catalog;

    #[test]
    fn a_length_snaps_to_one_the_model_makes() {
        assert_eq!(snap(&[4, 6, 8], 5), Some(6));
        assert_eq!(snap(&[4, 6, 8], 15), Some(8));
        assert_eq!(snap(&[], 15), Some(15));
    }

    #[test]
    fn a_request_is_fitted_to_its_model() {
        let veo = Catalog::get().model("google/veo-3.1").expect("listed");
        let fitted = fitted(
            veo,
            LabRequest {
                seconds: Some(5),
                aspect_ratio: Some("1:1".to_owned()),
                source_video_url: Some("https://cdn.looptake.com/a.mp4".to_owned()),
                ..LabRequest::default()
            },
        );
        assert_eq!(fitted.model, "google/veo-3.1");
        assert_eq!(fitted.tier.as_deref(), Some("720p"));
        assert!(veo.durations.contains(&fitted.seconds.expect("a length")));
        assert_eq!(fitted.aspect_ratio, None, "veo makes no square clip");
        assert_eq!(
            fitted.source_video_url, None,
            "a video model takes no source"
        );
    }

    #[test]
    fn a_voice_over_without_timings_spreads_the_words() {
        let audio = LabAudio {
            bytes: Bytes::from(vec![0; 48_000]),
            pcm_rate: Some(24_000),
            generation_id: None,
            cost_usd: None,
            words: Vec::new(),
            team_owned: false,
        };
        let output = voice_over(&audio, "Hello there friend.", Some("sarah"), "m").expect("a clip");
        assert_eq!(output.duration_ms, 1_000);
        assert_eq!(output.words.len(), 3);
        assert!(output.audio_url.starts_with("data:audio/wav;base64,"));
        output.validate().expect("timings the renderer accepts");
    }
}
