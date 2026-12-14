//! BytePlus `ModelArk`: Seedance video and Seedream images, at `ByteDance`'s own price.
//!
//! Video is a task: `POST /contents/generations/tasks` with a `content` list (the prompt, then
//! each picture, clip or recording with its role), polled at `GET .../tasks/{id}` until
//! `succeeded`, `failed`, `cancelled` or `expired`; a queued task is cancelled with `DELETE`.
//! Images answer `POST /images/generations` at once. The charge is metered: a video's output
//! tokens at the route's rate (a second of video at a tier is `W x H x 24 / 1024` tokens), an
//! image call's `generated_images` at the rate per image.

use std::fmt;

use async_trait::async_trait;
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use bytes::Bytes;
use looptake_core::ProviderKind;
use looptake_core::catalog::{CatalogModel, ModelKind};
use serde_json::{Value, json};

use super::adapter::{Adapter, Target};
use crate::error::{ProviderError, ProviderResult};
use crate::http::HttpTransport;
use crate::lab::{
    LabImage, LabImages, LabJobState, LabJobStatus, LabRequest, ReferenceKind, refusal_reason,
};
use crate::secret::ApiKey;

const KIND: ProviderKind = ProviderKind::ModelArk;

/// Catalog ids and ModelArk's model ids.
const MODELS: [(&str, &str); 9] = [
    ("bytedance/seedance-2.0", "dreamina-seedance-2-0-260128"),
    (
        "bytedance/seedance-2.0-fast",
        "dreamina-seedance-2-0-fast-260128",
    ),
    (
        "bytedance/seedance-2.0-mini",
        "dreamina-seedance-2-0-mini-260615",
    ),
    ("bytedance/seedance-2.5", "dreamina-seedance-2-5-260628"),
    ("bytedance/seedance-1-5-pro", "seedance-1-5-pro-251215"),
    ("bytedance-seed/seedream-4.5", "seedream-4-5-251128"),
    (
        "bytedance-seed/seedream-5-0-pro",
        "dola-seedream-5-0-pro-260628",
    ),
    (
        "bytedance-seed/seedream-5-0-lite",
        "seedream-5-0-lite-260128",
    ),
    (
        "bytedance-seed/seedream-5-0-flash",
        "dola-seedream-5-0-flash-260915",
    ),
];

/// Output tokens a second of video costs at a tier: width x height x 24 frames / 1024.
fn tokens_per_second(tier: &str) -> Option<f64> {
    let (width, height) = match tier {
        "480p" => (854.0, 480.0),
        "720p" => (1_280.0, 720.0),
        "1080p" => (1_920.0, 1_080.0),
        "4k" | "4K" => (3_840.0, 2_160.0),
        _ => return None,
    };
    Some(width * height * 24.0 / 1_024.0)
}

/// The ModelArk adapter.
pub struct ModelArkAdapter {
    transport: HttpTransport,
    media: HttpTransport,
    base_url: String,
    key: ApiKey,
}

impl fmt::Debug for ModelArkAdapter {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ModelArkAdapter")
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

/// A refusal of an input, in words the customer can act on.
fn refused(error: ProviderError) -> ProviderError {
    match error {
        ProviderError::Rejected { ref message, .. } if refusal_reason(message).is_some() => {
            ProviderError::ContentRefused {
                provider: KIND.as_str(),
                reason: refusal_reason(message).unwrap_or_default().to_owned(),
            }
        }
        other => other,
    }
}

/// A video task's body: the prompt and each input with its role.
fn task(model: &CatalogModel, upstream: &str, request: &LabRequest) -> Value {
    let mut content = vec![json!({ "type": "text", "text": request.prompt })];
    let mut picture = |url: &str, role: &str| {
        content.push(json!({ "type": "image_url", "image_url": { "url": url }, "role": role }));
    };
    if let Some(url) = &request.first_frame {
        picture(url, "first_frame");
    }
    if let Some(url) = &request.last_frame {
        picture(url, "last_frame");
    }
    for reference in &request.references {
        let (kind, role) = match reference.kind {
            ReferenceKind::Image => ("image_url", "reference_image"),
            ReferenceKind::Video => ("video_url", "reference_video"),
            ReferenceKind::Audio => ("audio_url", "reference_audio"),
        };
        let mut part = json!({ "type": kind, "role": role });
        part[kind] = json!({ "url": reference.url });
        content.push(part);
    }
    let tier = request
        .tier
        .as_deref()
        .unwrap_or_else(|| model.default_tier());
    let mut body = json!({
        "model": upstream,
        "content": content,
        "resolution": tier,
        "ratio": request.aspect_ratio.as_deref().unwrap_or("adaptive"),
        "duration": request.seconds.map_or(-1, i64::from),
        "generate_audio": model.audio && request.audio.unwrap_or(true),
        "watermark": false,
    });
    if let Some(seed) = request.seed {
        body["seed"] = Value::from(seed);
    }
    body
}

impl ModelArkAdapter {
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

    async fn call(
        &self,
        method: reqwest::Method,
        path: &str,
        body: Option<&Value>,
    ) -> ProviderResult<Value> {
        let url = format!("{}{path}", self.base_url);
        let transport = if body.is_some() {
            &self.media
        } else {
            &self.transport
        };
        transport
            .send_json(KIND.as_str(), |client| {
                let request = client
                    .request(method.clone(), &url)
                    .bearer_auth(self.key.expose());
                match body {
                    Some(body) => request.json(body),
                    None => request,
                }
            })
            .await
            .map_err(refused)
    }

    /// A task, and its model's rate for the metered charge.
    async fn task(&self, job: &str) -> ProviderResult<Value> {
        let (id, _) = job.split_once('|').unwrap_or((job, ""));
        self.call(
            reqwest::Method::GET,
            &format!("/contents/generations/tasks/{id}"),
            None,
        )
        .await
    }
}

#[async_trait]
impl Adapter for ModelArkAdapter {
    fn kind(&self) -> ProviderKind {
        KIND
    }

    fn upstream(&self, model: &CatalogModel) -> Option<String> {
        MODELS
            .iter()
            .find(|(id, _)| *id == model.id)
            .map(|(_, upstream)| (*upstream).to_owned())
    }

    async fn check(&self) -> ProviderResult<()> {
        self.call(
            reqwest::Method::GET,
            "/contents/generations/tasks?page_size=1",
            None,
        )
        .await
        .map(|_| ())
    }

    async fn images(&self, target: Target<'_>, request: &LabRequest) -> ProviderResult<LabImages> {
        let pictures: Vec<&str> = request
            .references
            .iter()
            .filter(|reference| reference.kind == ReferenceKind::Image)
            .map(|reference| reference.url.as_str())
            .collect();
        let tier = request
            .tier
            .as_deref()
            .unwrap_or_else(|| target.model.default_tier());
        let mut body = json!({
            "model": target.upstream,
            "prompt": request.prompt,
            "size": tier,
            "response_format": "b64_json",
            "watermark": false,
        });
        if !pictures.is_empty() {
            body["image"] = json!(pictures);
        }
        if let Some(seed) = request.seed {
            body["seed"] = Value::from(seed);
        }
        let mut images = Vec::new();
        let mut generated = 0.0;
        // One image a call, as most Seedream versions answer.
        for _ in 0..request.count.unwrap_or(1).max(1) {
            let value = self
                .call(reqwest::Method::POST, "/images/generations", Some(&body))
                .await?;
            generated += value
                .pointer("/usage/generated_images")
                .and_then(Value::as_f64)
                .unwrap_or(0.0);
            for item in value
                .get("data")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
            {
                if let Some(encoded) = item.get("b64_json").and_then(Value::as_str) {
                    images.push(LabImage {
                        bytes: Bytes::from(STANDARD.decode(encoded.trim()).map_err(|error| {
                            malformed(format!("an image was not base64: {error}"))
                        })?),
                        media_type: None,
                    });
                }
            }
        }
        if images.is_empty() {
            return Err(ProviderError::ContentRefused {
                provider: KIND.as_str(),
                reason: "the model returned no image for this prompt".to_owned(),
            });
        }
        Ok(LabImages {
            images,
            cost_usd: Some(generated * target.model.rate(tier, false)),
            team_owned: false,
        })
    }

    /// The job is `<task id>|<per-second rate>|<tier>`, so the poll can meter the tokens.
    async fn submit_video(
        &self,
        target: Target<'_>,
        request: &LabRequest,
    ) -> ProviderResult<String> {
        if !matches!(target.model.kind, ModelKind::Video) {
            return Err(ProviderError::Unsupported {
                provider: KIND.as_str(),
                capability: "edit, upscale and avatar models",
            });
        }
        let value = self
            .call(
                reqwest::Method::POST,
                "/contents/generations/tasks",
                Some(&task(target.model, target.upstream, request)),
            )
            .await?;
        let id = value
            .get("id")
            .and_then(Value::as_str)
            .filter(|id| !id.is_empty())
            .ok_or_else(|| malformed("the task was accepted without an id"))?;
        let tier = request
            .tier
            .as_deref()
            .unwrap_or_else(|| target.model.default_tier());
        let rate = target
            .model
            .rate(tier, target.model.audio && request.audio.unwrap_or(true));
        Ok(format!("{id}|{rate}|{tier}"))
    }

    async fn poll_video(&self, job: &str) -> ProviderResult<LabJobState> {
        let value = self.task(job).await?;
        let mut parts = job.split('|');
        let _ = parts.next();
        let rate: Option<f64> = parts.next().and_then(|rate| rate.parse().ok());
        let tier = parts.next().unwrap_or("720p");
        let state = |status, outputs, cost_usd, error| LabJobState {
            status,
            outputs,
            cost_usd,
            error,
            team_owned: false,
        };
        let status = value
            .get("status")
            .and_then(Value::as_str)
            .unwrap_or_default();
        Ok(match status {
            "queued" => state(LabJobStatus::Queued, 0, None, None),
            "running" => state(LabJobStatus::Running, 0, None, None),
            "succeeded" => {
                if value
                    .pointer("/content/video_url")
                    .and_then(Value::as_str)
                    .is_none()
                {
                    return Err(malformed("a finished task has no video"));
                }
                let tokens = value
                    .pointer("/usage/completion_tokens")
                    .and_then(Value::as_f64);
                let cost = tokens
                    .zip(rate)
                    .zip(tokens_per_second(tier))
                    .map(|((tokens, rate), per_second)| tokens / per_second * rate);
                state(LabJobStatus::Succeeded, 1, cost, None)
            }
            "failed" | "cancelled" | "expired" => {
                let message = value
                    .pointer("/error/message")
                    .and_then(Value::as_str)
                    .map_or_else(|| format!("the task was {status}"), str::to_owned);
                let reason = refusal_reason(&message).map_or(message, str::to_owned);
                state(LabJobStatus::Failed, 0, None, Some(reason))
            }
            other => return Err(malformed(format!("unknown task status `{other}`"))),
        })
    }

    async fn download_video(&self, job: &str, index: usize) -> ProviderResult<Bytes> {
        let value = self.task(job).await?;
        let url = value
            .pointer("/content/video_url")
            .and_then(Value::as_str)
            .filter(|_| index == 0)
            .ok_or_else(|| ProviderError::NotFound {
                provider: KIND.as_str(),
                resource: format!("output {index}"),
            })?
            .to_owned();
        Ok(self
            .media
            .send(KIND.as_str(), |client| client.get(&url))
            .await?
            .body)
    }

    async fn cancel_video(&self, job: &str) -> ProviderResult<()> {
        let (id, _) = job.split_once('|').unwrap_or((job, ""));
        let url = format!("{}/contents/generations/tasks/{id}", self.base_url);
        match self
            .transport
            .send(KIND.as_str(), |client| {
                client.delete(&url).bearer_auth(self.key.expose())
            })
            .await
        {
            // Only a queued task can be cancelled; a running one finishes and is paid.
            Ok(_) | Err(ProviderError::Rejected { .. }) => Ok(()),
            Err(error) => Err(error),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use looptake_core::catalog::Catalog;
    use wiremock::matchers::{header, method, path};
    use wiremock::{Mock, MockServer, Request, ResponseTemplate};

    use super::*;
    use crate::lab::{FAKE_MP4, FAKE_PNG, LabReference};

    fn adapter(server: &MockServer) -> ModelArkAdapter {
        let entropy: Arc<dyn looptake_core::Entropy> =
            Arc::new(looptake_core::SeededEntropy::for_tests(7));
        let transport = HttpTransport::with_default_client(entropy)
            .expect("client")
            .with_retry(crate::http::RetryPolicy::never());
        ModelArkAdapter::new(
            transport,
            &server.uri(),
            ApiKey::new("ark-test").expect("key"),
        )
    }

    #[tokio::test]
    async fn a_seedance_task_carries_roles_and_is_metered_from_its_tokens() {
        let server = MockServer::start().await;
        let base = server.uri();
        Mock::given(method("POST"))
            .and(path("/contents/generations/tasks"))
            .and(header("authorization", "Bearer ark-test"))
            .respond_with(|request: &Request| {
                let body: Value = request.body_json().expect("json");
                assert_eq!(body["model"], "dreamina-seedance-2-0-mini-260615");
                assert_eq!(body["content"][1]["role"], "first_frame");
                assert_eq!(body["content"][2]["role"], "reference_video");
                assert_eq!(body["watermark"], false);
                assert_eq!(body["duration"], 5);
                ResponseTemplate::new(200).set_body_json(json!({ "id": "cgt-1" }))
            })
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/contents/generations/tasks/cgt-1"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "id": "cgt-1", "status": "succeeded",
                "content": { "video_url": format!("{base}/out.mp4") },
                "usage": { "completion_tokens": 108_000 }
            })))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/out.mp4"))
            .respond_with(ResponseTemplate::new(200).set_body_bytes(FAKE_MP4.to_vec()))
            .mount(&server)
            .await;
        let ark = adapter(&server);
        let mini = Catalog::get()
            .model("bytedance/seedance-2.0-mini")
            .expect("listed");
        let upstream = ark.upstream(mini).expect("served");
        let job = ark
            .submit_video(
                Target {
                    model: mini,
                    upstream: &upstream,
                    template: None,
                },
                &LabRequest {
                    model: mini.id.clone(),
                    prompt: "a fox".to_owned(),
                    tier: Some("720p".to_owned()),
                    seconds: Some(5),
                    audio: Some(false),
                    first_frame: Some("https://cdn.looptake.com/a.png".to_owned()),
                    references: vec![LabReference {
                        kind: ReferenceKind::Video,
                        url: "https://cdn.looptake.com/a.mp4".to_owned(),
                    }],
                    ..LabRequest::default()
                },
            )
            .await
            .expect("submitted");
        let state = ark.poll_video(&job).await.expect("polled");
        assert_eq!(state.status, LabJobStatus::Succeeded);
        // 108,000 tokens at 21,600 a second is 5 seconds at $0.0756.
        assert!((state.cost_usd.expect("metered") - 5.0 * 0.0756).abs() < 1e-9);
        assert_eq!(
            &ark.download_video(&job, 0).await.expect("bytes")[..],
            FAKE_MP4
        );
    }

    #[tokio::test]
    async fn a_refused_task_fails_with_a_reason_and_a_seedream_image_is_decoded() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/contents/generations/tasks/cgt-2"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "status": "failed",
                "error": { "code": "InputImageSensitiveContentDetected.PrivacyInformation", "message": "may contain real person" }
            })))
            .mount(&server)
            .await;
        Mock::given(method("POST"))
            .and(path("/images/generations"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "data": [{ "b64_json": STANDARD.encode(FAKE_PNG) }],
                "usage": { "generated_images": 1 }
            })))
            .mount(&server)
            .await;
        let ark = adapter(&server);
        let failed = ark.poll_video("cgt-2|0.0756|720p").await.expect("polled");
        assert_eq!(failed.status, LabJobStatus::Failed);
        assert!(
            failed
                .error
                .as_deref()
                .is_some_and(|reason| reason.contains("real person"))
        );

        let seedream = Catalog::get()
            .model("bytedance-seed/seedream-4.5")
            .expect("listed");
        let images = ark
            .images(
                Target {
                    model: seedream,
                    upstream: "seedream-4-5-251128",
                    template: None,
                },
                &LabRequest {
                    prompt: "a fox".to_owned(),
                    ..LabRequest::default()
                },
            )
            .await
            .expect("an image");
        assert_eq!(&images.images[0].bytes[..], FAKE_PNG);
        assert!((images.cost_usd.expect("metered") - 0.04).abs() < 1e-12);
    }
}
