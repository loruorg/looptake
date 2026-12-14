//! ComfyUI: a server you run, usually on the same network, running workflow templates.
//!
//! A model here is a [`ComfyTemplate`] an admin added: the workflow in API format, where each of
//! our inputs goes, and which nodes hold the result. A job uploads its pictures
//! (`POST /upload/image`), queues the filled workflow under an id we choose (`POST /prompt`), reads
//! `GET /history/{id}` until it holds the outputs, and fetches each file with `GET /view`. A
//! queued job is cancelled with `POST /queue {delete}`, a running one with `POST /interrupt`.
//! The price is the model's own (0 for your own hardware): ComfyUI reports none.

use std::fmt;
use std::time::Duration;

use async_trait::async_trait;
use bytes::Bytes;
use looptake_core::ProviderKind;
use looptake_core::catalog::CatalogModel;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest as _, Sha256};

use super::adapter::{Adapter, Target};
use super::settings::ComfyTemplate;
use crate::error::{ProviderError, ProviderResult};
use crate::http::HttpTransport;
use crate::lab::{LabImage, LabImages, LabJobState, LabJobStatus, LabRequest, ReferenceKind};
use crate::secret::ApiKey;

const KIND: ProviderKind = ProviderKind::ComfyUi;

/// How long a still may take before the call gives up. A video is polled by the worker instead.
const IMAGE_DEADLINE: Duration = Duration::from_mins(10);
/// The wait between two looks at a running still.
const IMAGE_POLL: Duration = Duration::from_secs(2);

/// A queued workflow: its id and the nodes whose files are the result.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Queued {
    prompt_id: String,
    outputs: Vec<String>,
}

/// One output file, as `/history` names it.
#[derive(Debug, Clone, PartialEq, Eq)]
struct File {
    filename: String,
    subfolder: String,
    kind: String,
}

/// The ComfyUI adapter.
pub struct ComfyUiAdapter {
    transport: HttpTransport,
    media: HttpTransport,
    base_url: String,
    /// A comfy.org key, for workflows with partner nodes. Sent in the prompt's `extra_data`.
    key: Option<ApiKey>,
}

impl fmt::Debug for ComfyUiAdapter {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ComfyUiAdapter")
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

/// The long side of a frame at a tier, in pixels.
fn long_side(tier: Option<&str>, video: bool) -> u32 {
    match tier {
        Some("480p") => 854,
        Some("720p") => 1_280,
        Some("1080p") => 1_920,
        Some("1K") => 1_024,
        Some("2K") => 2_048,
        _ if video => 1_280,
        _ => 1_024,
    }
}

/// Width and height for a `W:H` ratio at `long` pixels, each a multiple of 16.
fn frame(ratio: Option<&str>, long: u32) -> (u32, u32) {
    let (w, h) = ratio
        .and_then(|ratio| ratio.split_once(':'))
        .and_then(|(w, h)| Some((w.parse::<u32>().ok()?, h.parse::<u32>().ok()?)))
        .filter(|(w, h)| *w > 0 && *h > 0)
        .unwrap_or((1, 1));
    let round = |value: u64| u32::try_from((value / 16).max(1) * 16).unwrap_or(16);
    if w >= h {
        (
            round(u64::from(long)),
            round(u64::from(long) * u64::from(h) / u64::from(w)),
        )
    } else {
        (
            round(u64::from(long) * u64::from(w) / u64::from(h)),
            round(u64::from(long)),
        )
    }
}

/// Set `value` at `path` inside `workflow`: a node id, then keys.
fn bind(
    workflow: &mut serde_json::Map<String, Value>,
    path: &[String],
    value: Value,
) -> ProviderResult<()> {
    let (node, keys) = path
        .split_first()
        .ok_or_else(|| malformed("a template binding has no node"))?;
    let mut place = workflow
        .get_mut(node)
        .ok_or_else(|| malformed("a template binding names a missing node"))?;
    let (last, walk) = keys
        .split_last()
        .ok_or_else(|| malformed("a template binding has no field"))?;
    for key in walk {
        place = place
            .get_mut(key)
            .ok_or_else(|| malformed("a template binding names a missing field"))?;
    }
    let object = place
        .as_object_mut()
        .ok_or_else(|| malformed("a template binding points into a value"))?;
    object.insert(last.clone(), value);
    Ok(())
}

impl ComfyUiAdapter {
    #[must_use]
    pub fn new(transport: HttpTransport, base_url: &str, key: Option<ApiKey>) -> Self {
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

    fn url(&self, path: &str) -> String {
        format!("{}{path}", self.base_url)
    }

    async fn get_json(&self, path: &str) -> ProviderResult<Value> {
        let url = self.url(path);
        self.transport
            .send_json(KIND.as_str(), |client| client.get(&url))
            .await
    }

    async fn post_json(&self, path: &str, body: &Value) -> ProviderResult<Value> {
        let url = self.url(path);
        self.transport
            .send_json(KIND.as_str(), |client| client.post(&url).json(body))
            .await
    }

    /// Fetch a picture or clip we were given and upload it; returns the name ComfyUI stores it
    /// under. Only https sources: the server is on our network and must not be pointed at it.
    async fn upload(&self, source: &str) -> ProviderResult<String> {
        if !source.starts_with("https://") {
            return Err(ProviderError::Config(
                "a ComfyUI input must be an https URL",
            ));
        }
        let source = source.to_owned();
        let bytes = self
            .media
            .send(KIND.as_str(), |client| client.get(&source))
            .await?
            .body;
        let name = format!(
            "looptake-{}",
            super::adapter::hex(&Sha256::digest(&bytes)[..8])
        );
        let url = self.url("/upload/image");
        let value: Value = self
            .media
            .send_json(KIND.as_str(), |client| {
                let part = reqwest::multipart::Part::bytes(bytes.to_vec()).file_name(name.clone());
                client.post(&url).multipart(
                    reqwest::multipart::Form::new()
                        .part("image", part)
                        .text("overwrite", "true"),
                )
            })
            .await?;
        value
            .get("name")
            .and_then(Value::as_str)
            .map(str::to_owned)
            .ok_or_else(|| malformed("an upload was stored without a name"))
    }

    /// The template filled with this request, and our id for it.
    async fn workflow(
        &self,
        target: Target<'_>,
        request: &LabRequest,
    ) -> ProviderResult<(Value, ComfyTemplate)> {
        let template = ComfyTemplate::parse(target.template.ok_or(ProviderError::Config(
            "a ComfyUI model needs a workflow template",
        ))?)
        .map_err(ProviderError::Config)?;
        let mut workflow = template.workflow.clone();
        let video = !target.model.kind.is_image();
        let (width, height) = frame(
            request.aspect_ratio.as_deref(),
            long_side(request.tier.as_deref(), video),
        );
        let fps = template.fps.unwrap_or(16);
        let frames = request
            .seconds
            .map(|seconds| seconds * fps + u32::from(template.frames_plus_one));
        let first = match request.first_frame.as_deref().or_else(|| {
            request
                .references
                .iter()
                .find(|reference| reference.kind == ReferenceKind::Image)
                .map(|reference| reference.url.as_str())
        }) {
            Some(url)
                if template.bind.contains_key("first_frame")
                    || template.bind.contains_key("image") =>
            {
                Some(self.upload(url).await?)
            }
            _ => None,
        };
        let clip = match request
            .references
            .iter()
            .find(|reference| reference.kind == ReferenceKind::Video)
        {
            Some(reference) if template.bind.contains_key("video") => {
                Some(self.upload(&reference.url).await?)
            }
            _ => None,
        };
        for (input, path) in &template.bind {
            let value = match input.as_str() {
                "prompt" => Some(Value::from(request.prompt.as_str())),
                "seed" => request.seed.map(Value::from),
                "width" => Some(Value::from(width)),
                "height" => Some(Value::from(height)),
                "frames" => frames.map(Value::from),
                "fps" => Some(Value::from(fps)),
                "first_frame" | "image" => first.clone().map(Value::from),
                "video" => clip.clone().map(Value::from),
                _ => None,
            };
            if let Some(value) = value {
                bind(&mut workflow, path, value)?;
            }
        }
        Ok((Value::Object(workflow), template))
    }

    /// Queue a filled workflow under an id derived from it, so a retried call does not run it twice.
    async fn queue(&self, workflow: &Value, template: &ComfyTemplate) -> ProviderResult<Queued> {
        let digest = Sha256::digest(workflow.to_string().as_bytes());
        let id = uuid::Uuid::from_slice(&digest[..16])
            .map_err(|_| malformed("a prompt id could not be made"))?
            .to_string();
        let mut body = json!({ "prompt": workflow, "client_id": "looptake", "prompt_id": id });
        if let Some(key) = &self.key {
            body["extra_data"] = json!({ "api_key_comfy_org": key.expose() });
        }
        let value = self.post_json("/prompt", &body).await?;
        if let Some(errors) = value
            .get("node_errors")
            .and_then(Value::as_object)
            .filter(|errors| !errors.is_empty())
        {
            tracing::warn!(?errors, "ComfyUI refused a workflow");
            return Err(ProviderError::Rejected {
                provider: KIND.as_str(),
                status: 400,
                code: None,
                message: "the workflow has errors; check the template against this server"
                    .to_owned(),
            });
        }
        let prompt_id = value
            .get("prompt_id")
            .and_then(Value::as_str)
            .unwrap_or(&id)
            .to_owned();
        Ok(Queued {
            prompt_id,
            outputs: template.outputs.clone(),
        })
    }

    /// Where a queued workflow is, and its files once done.
    async fn state(
        &self,
        queued: &Queued,
    ) -> ProviderResult<(LabJobStatus, Vec<File>, Option<String>)> {
        let history = self
            .get_json(&format!("/history/{}", queued.prompt_id))
            .await?;
        let Some(entry) = history.get(&queued.prompt_id) else {
            let queue = self.get_json("/queue").await?;
            let running = queue
                .get("queue_running")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .any(|item| item.get(1).and_then(Value::as_str) == Some(queued.prompt_id.as_str()));
            let status = if running {
                LabJobStatus::Running
            } else {
                LabJobStatus::Queued
            };
            return Ok((status, Vec::new(), None));
        };
        let status = entry.pointer("/status/status_str").and_then(Value::as_str);
        if status == Some("error") {
            let reason = entry
                .pointer("/status/messages")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .find_map(|message| message.get(1)?.get("exception_message")?.as_str())
                .unwrap_or("the workflow failed on the ComfyUI server")
                .to_owned();
            return Ok((LabJobStatus::Failed, Vec::new(), Some(reason)));
        }
        let mut files = Vec::new();
        for node in &queued.outputs {
            let Some(output) = entry.pointer(&format!("/outputs/{node}")) else {
                continue;
            };
            for key in ["videos", "gifs", "images", "audio"] {
                for file in output
                    .get(key)
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                {
                    let text = |field: &str| {
                        file.get(field)
                            .and_then(Value::as_str)
                            .unwrap_or_default()
                            .to_owned()
                    };
                    let filename = text("filename");
                    if !filename.is_empty() {
                        files.push(File {
                            filename,
                            subfolder: text("subfolder"),
                            kind: text("type"),
                        });
                    }
                }
            }
        }
        if files.is_empty() {
            return Ok((LabJobStatus::Running, files, None));
        }
        Ok((LabJobStatus::Succeeded, files, None))
    }

    async fn view(&self, file: &File) -> ProviderResult<Bytes> {
        let query = url::form_urlencoded::Serializer::new(String::new())
            .append_pair("filename", &file.filename)
            .append_pair("subfolder", &file.subfolder)
            .append_pair(
                "type",
                if file.kind.is_empty() {
                    "output"
                } else {
                    &file.kind
                },
            )
            .finish();
        let url = self.url(&format!("/view?{query}"));
        Ok(self
            .media
            .send(KIND.as_str(), |client| client.get(&url))
            .await?
            .body)
    }

    fn queued(job: &str) -> ProviderResult<Queued> {
        serde_json::from_str(job).map_err(|_| malformed("a stored ComfyUI job does not parse"))
    }
}

#[async_trait]
impl Adapter for ComfyUiAdapter {
    fn kind(&self) -> ProviderKind {
        KIND
    }

    /// No catalog model runs here: only the templates an admin added.
    fn upstream(&self, _model: &CatalogModel) -> Option<String> {
        None
    }

    async fn check(&self) -> ProviderResult<()> {
        self.get_json("/system_stats").await.map(|_| ())
    }

    async fn images(&self, target: Target<'_>, request: &LabRequest) -> ProviderResult<LabImages> {
        let (workflow, template) = self.workflow(target, request).await?;
        let queued = self.queue(&workflow, &template).await?;
        let started = tokio::time::Instant::now();
        loop {
            let (status, files, error) = self.state(&queued).await?;
            match status {
                LabJobStatus::Succeeded => {
                    let mut images = Vec::with_capacity(files.len());
                    for file in &files {
                        images.push(LabImage {
                            bytes: self.view(file).await?,
                            media_type: None,
                        });
                    }
                    return Ok(LabImages {
                        images,
                        cost_usd: Some(0.0),
                        team_owned: false,
                    });
                }
                LabJobStatus::Failed => {
                    return Err(ProviderError::ContentRefused {
                        provider: KIND.as_str(),
                        reason: error.unwrap_or_default(),
                    });
                }
                LabJobStatus::Queued | LabJobStatus::Running => {}
            }
            if started.elapsed() > IMAGE_DEADLINE {
                return Err(ProviderError::Timeout {
                    provider: KIND.as_str(),
                    timeout: IMAGE_DEADLINE,
                });
            }
            tokio::time::sleep(IMAGE_POLL).await;
        }
    }

    async fn submit_video(
        &self,
        target: Target<'_>,
        request: &LabRequest,
    ) -> ProviderResult<String> {
        let (workflow, template) = self.workflow(target, request).await?;
        let queued = self.queue(&workflow, &template).await?;
        serde_json::to_string(&queued).map_err(|error| malformed(error.to_string()))
    }

    async fn poll_video(&self, job: &str) -> ProviderResult<LabJobState> {
        let (status, files, error) = self.state(&Self::queued(job)?).await?;
        Ok(LabJobState {
            status,
            outputs: files.len(),
            cost_usd: (status == LabJobStatus::Succeeded).then_some(0.0),
            error,
            team_owned: false,
        })
    }

    async fn download_video(&self, job: &str, index: usize) -> ProviderResult<Bytes> {
        let (_, files, _) = self.state(&Self::queued(job)?).await?;
        let file = files.get(index).ok_or_else(|| ProviderError::NotFound {
            provider: KIND.as_str(),
            resource: format!("output {index}"),
        })?;
        self.view(file).await
    }

    async fn cancel_video(&self, job: &str) -> ProviderResult<()> {
        let queued = Self::queued(job)?;
        self.post_json("/queue", &json!({ "delete": [queued.prompt_id] }))
            .await?;
        let url = self.url("/interrupt");
        self.transport
            .send(KIND.as_str(), |client| {
                client
                    .post(&url)
                    .json(&json!({ "prompt_id": queued.prompt_id }))
            })
            .await
            .map(|_| ())
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use looptake_core::catalog::Catalog;
    use wiremock::matchers::{method, path, path_regex};
    use wiremock::{Mock, MockServer, Request, ResponseTemplate};

    use super::*;
    use crate::lab::{FAKE_MP4, FAKE_PNG};

    fn adapter(server: &MockServer) -> ComfyUiAdapter {
        let entropy: Arc<dyn looptake_core::Entropy> =
            Arc::new(looptake_core::SeededEntropy::for_tests(9));
        let transport = HttpTransport::with_default_client(entropy)
            .expect("client")
            .with_retry(crate::http::RetryPolicy::never());
        ComfyUiAdapter::new(transport, &server.uri(), None)
    }

    fn template() -> Value {
        json!({
            "workflow": {
                "6": { "class_type": "CLIPTextEncode", "inputs": { "text": "" } },
                "5": { "class_type": "EmptyLatentImage", "inputs": { "width": 512, "height": 512 } },
                "9": { "class_type": "SaveImage", "inputs": {} }
            },
            "bind": {
                "prompt": ["6", "inputs", "text"],
                "width": ["5", "inputs", "width"],
                "height": ["5", "inputs", "height"]
            },
            "outputs": ["9"]
        })
    }

    #[test]
    fn a_frame_keeps_the_ratio_in_multiples_of_sixteen() {
        assert_eq!(frame(Some("9:16"), 1_280), (720, 1_280));
        assert_eq!(frame(Some("16:9"), 1_024), (1_024, 576));
        assert_eq!(frame(None, 1_024), (1_024, 1_024));
    }

    #[tokio::test]
    async fn a_still_fills_the_template_queues_it_and_reads_the_file() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/prompt"))
            .respond_with(|request: &Request| {
                let body: Value = request.body_json().expect("json");
                assert_eq!(body["prompt"]["6"]["inputs"]["text"], "a fox");
                assert_eq!(body["prompt"]["5"]["inputs"]["width"], 576);
                assert_eq!(body["prompt"]["5"]["inputs"]["height"], 1_024);
                ResponseTemplate::new(200).set_body_json(json!({
                    "prompt_id": body["prompt_id"], "number": 1, "node_errors": {}
                }))
            })
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path_regex("^/history/.+"))
            .respond_with(|request: &Request| {
                let id = request.url.path().trim_start_matches("/history/").to_owned();
                ResponseTemplate::new(200).set_body_json(json!({ id: {
                    "status": { "status_str": "success", "completed": true },
                    "outputs": { "9": { "images": [{ "filename": "out_0001.png", "subfolder": "", "type": "output" }] } }
                } }))
            })
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/view"))
            .respond_with(ResponseTemplate::new(200).set_body_bytes(FAKE_PNG.to_vec()))
            .mount(&server)
            .await;
        let comfy = adapter(&server);
        let template = template();
        let model = Catalog::get()
            .model("google/gemini-3.1-flash-image")
            .expect("an image model");
        let images = comfy
            .images(
                Target {
                    model,
                    upstream: "flux",
                    template: Some(&template),
                },
                &LabRequest {
                    prompt: "a fox".to_owned(),
                    aspect_ratio: Some("9:16".to_owned()),
                    ..LabRequest::default()
                },
            )
            .await
            .expect("a still");
        assert_eq!(&images.images[0].bytes[..], FAKE_PNG);
        assert_eq!(images.cost_usd, Some(0.0));
    }

    #[tokio::test]
    async fn a_queued_job_polls_as_queued_then_fails_with_the_servers_reason() {
        let server = MockServer::start().await;
        let job = serde_json::to_string(&Queued {
            prompt_id: "p-1".to_owned(),
            outputs: vec!["9".to_owned()],
        })
        .expect("json");
        Mock::given(method("GET"))
            .and(path("/history/p-1"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({})))
            .up_to_n_times(1)
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/queue"))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_json(json!({ "queue_running": [], "queue_pending": [[1, "p-1"]] })),
            )
            .mount(&server)
            .await;
        let comfy = adapter(&server);
        assert_eq!(
            comfy.poll_video(&job).await.expect("polled").status,
            LabJobStatus::Queued
        );
        Mock::given(method("GET"))
            .and(path("/history/p-1"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "p-1": {
                "status": { "status_str": "error", "messages": [["execution_error", { "exception_message": "out of memory" }]] },
                "outputs": {}
            } })))
            .mount(&server)
            .await;
        let failed = comfy.poll_video(&job).await.expect("polled");
        assert_eq!(failed.status, LabJobStatus::Failed);
        assert_eq!(failed.error.as_deref(), Some("out of memory"));
    }

    #[tokio::test]
    async fn a_finished_clip_downloads_and_a_cancel_clears_the_queue() {
        let server = MockServer::start().await;
        let job = serde_json::to_string(&Queued {
            prompt_id: "p-2".to_owned(),
            outputs: vec!["30".to_owned()],
        })
        .expect("json");
        Mock::given(method("GET"))
            .and(path("/history/p-2"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "p-2": {
                "status": { "status_str": "success" },
                "outputs": { "30": { "gifs": [{ "filename": "wan_0001.mp4", "subfolder": "", "type": "output", "format": "video/h264-mp4" }] } }
            } })))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/view"))
            .respond_with(ResponseTemplate::new(200).set_body_bytes(FAKE_MP4.to_vec()))
            .mount(&server)
            .await;
        Mock::given(method("POST"))
            .and(path("/queue"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({})))
            .mount(&server)
            .await;
        Mock::given(method("POST"))
            .and(path("/interrupt"))
            .respond_with(ResponseTemplate::new(200))
            .mount(&server)
            .await;
        let comfy = adapter(&server);
        let state = comfy.poll_video(&job).await.expect("polled");
        assert_eq!((state.status, state.outputs), (LabJobStatus::Succeeded, 1));
        assert_eq!(
            &comfy.download_video(&job, 0).await.expect("bytes")[..],
            FAKE_MP4
        );
        comfy.cancel_video(&job).await.expect("cancelled");
    }

    #[tokio::test]
    async fn a_model_without_a_template_is_a_configuration_error() {
        let server = MockServer::start().await;
        let model = Catalog::get()
            .model("google/gemini-3.1-flash-image")
            .expect("listed");
        let error = adapter(&server)
            .images(
                Target {
                    model,
                    upstream: "x",
                    template: None,
                },
                &LabRequest::default(),
            )
            .await
            .expect_err("no template");
        assert!(matches!(error, ProviderError::Config(_)));
    }
}
