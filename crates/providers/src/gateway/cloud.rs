//! Looptake Cloud: a self-hosted instance runs jobs on a Cloud team's plan, with a Cloud API key.
//!
//! A job is a Lab run on the Cloud's API v1: `POST /lab/runs` with one model, then
//! `GET /lab/runs/{id}` until its item ends, then its output files. Every catalog model the Cloud
//! serves runs here; `GET /models?available=true` says which, so a model only the Cloud has
//! (its pooled contracts) shows on the instance too. The Cloud plan's budget and its unlimited
//! lanes apply there; this instance records no cost. Inputs must be URLs the Cloud can read.

use std::fmt;
use std::time::Duration;

use async_trait::async_trait;
use bytes::Bytes;
use looptake_core::catalog::{CatalogModel, ModelKind};
use looptake_core::{Capability, ProviderKind};
use serde_json::{Value, json};

use super::adapter::{Adapter, LiveModels, Target};
use crate::error::{ProviderError, ProviderResult};
use crate::http::HttpTransport;
use crate::lab::{LabImage, LabImages, LabJobState, LabJobStatus, LabRequest, ReferenceKind};
use crate::lab_audio::{LabAudio, MusicCall, SpeechCall};
use crate::secret::ApiKey;

const KIND: ProviderKind = ProviderKind::LooptakeCloud;

/// How long a still, a voice or a track may take before the call gives up.
const WAIT_DEADLINE: Duration = Duration::from_mins(10);

/// The Looptake Cloud adapter.
pub struct CloudAdapter {
    transport: HttpTransport,
    media: HttpTransport,
    base_url: String,
    key: ApiKey,
}

impl fmt::Debug for CloudAdapter {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CloudAdapter")
            .field("base_url", &self.base_url)
            .finish_non_exhaustive()
    }
}

fn malformed(detail: impl Into<String>) -> ProviderError {
    ProviderError::Malformed {
        provider: KIND.as_str(),
        detail: detail.into(),
    }
}

/// The Lab run a request is, on the Cloud.
fn run(model: &CatalogModel, upstream: &str, request: &LabRequest) -> Value {
    let mut body = json!({
        "kind": model.kind.as_str(),
        "prompt": request.prompt,
        "models": [upstream],
    });
    let mut set = |key: &str, value: Option<Value>| {
        if let Some(value) = value {
            body[key] = value;
        }
    };
    set("tier", request.tier.clone().map(Value::from));
    set("seconds", request.seconds.map(Value::from));
    set("aspectRatio", request.aspect_ratio.clone().map(Value::from));
    set("audio", request.audio.map(Value::from));
    set("count", request.count.map(Value::from));
    set("seed", request.seed.map(Value::from));
    set("firstFrame", request.first_frame.clone().map(Value::from));
    set("lastFrame", request.last_frame.clone().map(Value::from));
    set(
        "sourceVideoUrl",
        request.source_video_url.clone().map(Value::from),
    );
    let references: Vec<&str> = request
        .references
        .iter()
        .filter(|reference| reference.kind != ReferenceKind::Video)
        .map(|reference| reference.url.as_str())
        .collect();
    if !references.is_empty() {
        body["references"] = json!(references);
    }
    body
}

impl CloudAdapter {
    #[must_use]
    pub fn new(transport: HttpTransport, base_url: &str, key: ApiKey) -> Self {
        Self {
            media: transport
                .clone()
                .with_max_response_bytes(crate::media::MAX_MEDIA_BYTES)
                .with_timeout(crate::openrouter::MEDIA_TIMEOUT),
            transport,
            base_url: base_url.trim_end_matches('/').to_owned(),
            key,
        }
    }

    async fn get(&self, path: &str) -> ProviderResult<Value> {
        let url = format!("{}{path}", self.base_url);
        self.transport
            .send_json(KIND.as_str(), |client| {
                client.get(&url).bearer_auth(self.key.expose())
            })
            .await
    }

    /// Start a run. The `Idempotency-Key` is the body's digest, so a retried call starts no
    /// second run on the Cloud.
    async fn start(&self, body: &Value) -> ProviderResult<String> {
        use sha2::{Digest as _, Sha256};
        let digest = super::adapter::hex(&Sha256::digest(body.to_string().as_bytes())[..16]);
        let url = format!("{}/lab/runs", self.base_url);
        let value: Value = self
            .transport
            .send_json(KIND.as_str(), |client| {
                client
                    .post(&url)
                    .bearer_auth(self.key.expose())
                    .header("idempotency-key", format!("looptake-{digest}"))
                    .json(body)
            })
            .await?;
        value
            .pointer("/data/id")
            .and_then(Value::as_str)
            .map(str::to_owned)
            .ok_or_else(|| malformed("the run was accepted without an id"))
    }

    /// The run's one item.
    async fn item(&self, run: &str) -> ProviderResult<Value> {
        let value = self.get(&format!("/lab/runs/{run}")).await?;
        value
            .pointer("/data/items/0")
            .cloned()
            .ok_or_else(|| malformed("the run has no item"))
    }

    async fn file(&self, url: &str) -> ProviderResult<Bytes> {
        let url = url.to_owned();
        Ok(self
            .media
            .send(KIND.as_str(), |client| client.get(&url))
            .await?
            .body)
    }

    /// Wait for a run's item to end, and fetch its files.
    async fn finished(&self, body: &Value) -> ProviderResult<(Vec<Bytes>, Option<f64>)> {
        let run = self.start(body).await?;
        let started = tokio::time::Instant::now();
        loop {
            let state = state(&self.item(&run).await?)?;
            match state.status {
                LabJobStatus::Succeeded => {
                    let item = self.item(&run).await?;
                    let mut files = Vec::new();
                    for url in urls(&item) {
                        files.push(self.file(&url).await?);
                    }
                    return Ok((files, state.cost_usd));
                }
                LabJobStatus::Failed => {
                    return Err(ProviderError::ContentRefused {
                        provider: KIND.as_str(),
                        reason: state.error.unwrap_or_default(),
                    });
                }
                LabJobStatus::Queued | LabJobStatus::Running => {}
            }
            if started.elapsed() > WAIT_DEADLINE {
                return Err(ProviderError::Timeout {
                    provider: KIND.as_str(),
                    timeout: WAIT_DEADLINE,
                });
            }
            tokio::time::sleep(Duration::from_secs(3)).await;
        }
    }
}

fn urls(item: &Value) -> Vec<String> {
    item.get("outputs")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|output| output.get("url").and_then(Value::as_str).map(str::to_owned))
        .collect()
}

fn state(item: &Value) -> ProviderResult<LabJobState> {
    let status = match item
        .get("status")
        .and_then(Value::as_str)
        .unwrap_or_default()
    {
        "queued" => LabJobStatus::Queued,
        "running" => LabJobStatus::Running,
        "succeeded" => LabJobStatus::Succeeded,
        "failed" => LabJobStatus::Failed,
        other => return Err(malformed(format!("unknown item status `{other}`"))),
    };
    Ok(LabJobState {
        status,
        outputs: urls(item).len(),
        cost_usd: item.get("providerUsd").and_then(Value::as_f64),
        error: item.get("error").and_then(Value::as_str).map(str::to_owned),
        team_owned: false,
    })
}

#[async_trait]
impl Adapter for CloudAdapter {
    fn kind(&self) -> ProviderKind {
        KIND
    }

    /// The Cloud runs the catalog by its own ids; its model list says which it serves now.
    fn upstream(&self, model: &CatalogModel) -> Option<String> {
        (model.kind != ModelKind::Transcription).then(|| model.id.clone())
    }

    async fn check(&self) -> ProviderResult<()> {
        self.get("/me").await.map(|_| ())
    }

    async fn live_models(&self) -> ProviderResult<LiveModels> {
        let value = self.get("/models?available=true").await?;
        let mut by_capability: std::collections::BTreeMap<Capability, Vec<String>> =
            std::collections::BTreeMap::new();
        for model in value
            .pointer("/data/models")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            let (Some(id), Some(kind)) = (
                model.get("id").and_then(Value::as_str),
                model
                    .get("kind")
                    .and_then(Value::as_str)
                    .and_then(|kind| kind.parse::<ModelKind>().ok()),
            ) else {
                continue;
            };
            by_capability
                .entry(Capability::of(kind))
                .or_default()
                .push(id.to_owned());
        }
        let mut live = LiveModels::default();
        for capability in [
            Capability::Image,
            Capability::Video,
            Capability::Speech,
            Capability::Music,
        ] {
            live.insert(
                capability,
                by_capability.remove(&capability).unwrap_or_default(),
            );
        }
        Ok(live)
    }

    async fn images(&self, target: Target<'_>, request: &LabRequest) -> ProviderResult<LabImages> {
        let (files, cost) = self
            .finished(&run(target.model, target.upstream, request))
            .await?;
        Ok(LabImages {
            images: files
                .into_iter()
                .map(|bytes| LabImage {
                    bytes,
                    media_type: None,
                })
                .collect(),
            cost_usd: cost,
            team_owned: false,
        })
    }

    async fn submit_video(
        &self,
        target: Target<'_>,
        request: &LabRequest,
    ) -> ProviderResult<String> {
        self.start(&run(target.model, target.upstream, request))
            .await
    }

    async fn poll_video(&self, job: &str) -> ProviderResult<LabJobState> {
        state(&self.item(job).await?)
    }

    async fn download_video(&self, job: &str, index: usize) -> ProviderResult<Bytes> {
        let url = urls(&self.item(job).await?)
            .into_iter()
            .nth(index)
            .ok_or_else(|| ProviderError::NotFound {
                provider: KIND.as_str(),
                resource: format!("output {index}"),
            })?;
        self.file(&url).await
    }

    async fn speak(&self, target: Target<'_>, call: &SpeechCall) -> ProviderResult<LabAudio> {
        if !call.turns.is_empty() || call.sample.is_some() {
            return Err(ProviderError::Unsupported {
                provider: KIND.as_str(),
                capability: "several voices or a cloned voice",
            });
        }
        let mut body =
            json!({ "kind": "speech", "prompt": call.text, "models": [target.upstream] });
        if let Some(voice) = &call.voice {
            body["voice"] = Value::from(voice.as_str());
        }
        if let Some(instructions) = &call.instructions {
            body["instructions"] = Value::from(instructions.as_str());
        }
        let (files, cost) = self.finished(&body).await?;
        Ok(LabAudio {
            bytes: files
                .into_iter()
                .next()
                .ok_or_else(|| malformed("the speech run has no audio"))?,
            pcm_rate: None,
            generation_id: None,
            cost_usd: cost,
            words: Vec::new(),
            team_owned: false,
        })
    }

    async fn compose_music(
        &self,
        target: Target<'_>,
        call: &MusicCall,
    ) -> ProviderResult<LabAudio> {
        let mut body =
            json!({ "kind": "music", "prompt": call.prompt, "models": [target.upstream] });
        if let Some(seed) = call.seed {
            body["seed"] = Value::from(seed);
        }
        let (files, cost) = self.finished(&body).await?;
        Ok(LabAudio {
            bytes: files
                .into_iter()
                .next()
                .ok_or_else(|| malformed("the music run has no audio"))?,
            pcm_rate: None,
            generation_id: None,
            cost_usd: cost,
            words: Vec::new(),
            team_owned: false,
        })
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use looptake_core::catalog::Catalog;
    use wiremock::matchers::{header, header_exists, method, path, query_param};
    use wiremock::{Mock, MockServer, Request, ResponseTemplate};

    use super::*;
    use crate::lab::FAKE_MP4;

    fn adapter(server: &MockServer) -> CloudAdapter {
        let entropy: Arc<dyn looptake_core::Entropy> =
            Arc::new(looptake_core::SeededEntropy::for_tests(11));
        let transport = HttpTransport::with_default_client(entropy)
            .expect("client")
            .with_retry(crate::http::RetryPolicy::never());
        CloudAdapter::new(
            transport,
            &server.uri(),
            ApiKey::new("lt_live_test").expect("key"),
        )
    }

    #[tokio::test]
    async fn a_clip_runs_as_a_cloud_lab_run() {
        let server = MockServer::start().await;
        let base = server.uri();
        Mock::given(method("POST"))
            .and(path("/lab/runs"))
            .and(header("authorization", "Bearer lt_live_test"))
            .and(header_exists("idempotency-key"))
            .respond_with(|request: &Request| {
                let body: Value = request.body_json().expect("json");
                assert_eq!(body["kind"], "video");
                assert_eq!(body["models"][0], "bytedance/seedance-2.0-mini");
                assert_eq!(body["seconds"], 5);
                ResponseTemplate::new(202)
                    .set_body_json(json!({ "success": true, "data": { "id": "run-1" } }))
            })
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/lab/runs/run-1"))
            .respond_with(ResponseTemplate::new(200).set_body_json(
                json!({ "success": true, "data": { "items": [{
                "status": "succeeded", "providerUsd": 0.378,
                "outputs": [{ "url": format!("{base}/media/a.mp4"), "kind": "video" }]
            }] } }),
            ))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/media/a.mp4"))
            .respond_with(ResponseTemplate::new(200).set_body_bytes(FAKE_MP4.to_vec()))
            .mount(&server)
            .await;
        let cloud = adapter(&server);
        let mini = Catalog::get()
            .model("bytedance/seedance-2.0-mini")
            .expect("listed");
        let job = cloud
            .submit_video(
                Target {
                    model: mini,
                    upstream: &mini.id,
                    template: None,
                },
                &LabRequest {
                    prompt: "a fox".to_owned(),
                    seconds: Some(5),
                    ..LabRequest::default()
                },
            )
            .await
            .expect("started");
        let state = cloud.poll_video(&job).await.expect("polled");
        assert_eq!((state.status, state.outputs), (LabJobStatus::Succeeded, 1));
        assert_eq!(
            &cloud.download_video(&job, 0).await.expect("bytes")[..],
            FAKE_MP4
        );
    }

    #[tokio::test]
    async fn the_cloud_model_list_decides_what_runs_there() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/models"))
            .and(query_param("available", "true"))
            .respond_with(ResponseTemplate::new(200).set_body_json(
                json!({ "success": true, "data": { "models": [
                { "id": "bytedance/seedance-2.0", "kind": "video" },
                { "id": "elevenlabs/eleven-v4", "kind": "speech" }
            ] } }),
            ))
            .mount(&server)
            .await;
        let live = adapter(&server).live_models().await.expect("listed");
        assert!(live.serves(Capability::Video, "bytedance/seedance-2.0"));
        assert!(!live.serves(Capability::Video, "google/veo-3.1"));
        assert!(live.serves(Capability::Speech, "elevenlabs/eleven-v4"));
        assert!(!live.serves(Capability::Image, "openai/gpt-image-2"));
    }

    #[tokio::test]
    async fn a_failed_item_is_a_failed_job_and_a_bad_key_falls_over() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/lab/runs/run-2"))
            .respond_with(ResponseTemplate::new(200).set_body_json(
                json!({ "success": true, "data": { "items": [{
                "status": "failed", "error": "the model refused this prompt", "outputs": []
            }] } }),
            ))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/me"))
            .respond_with(ResponseTemplate::new(401))
            .mount(&server)
            .await;
        let cloud = adapter(&server);
        let failed = cloud.poll_video("run-2").await.expect("polled");
        assert_eq!(failed.status, LabJobStatus::Failed);
        assert!(super::super::fails_over(
            &cloud.check().await.expect_err("refused")
        ));
    }
}
