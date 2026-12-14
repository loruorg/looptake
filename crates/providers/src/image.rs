//! Text-to-image and image editing.
//!
//! [`crate::gateway::Gateway`] runs it on the image model a route serves. Dimensions come from
//! [`Ratio`], so an image always matches the deck's frame.

use std::fmt;
use std::sync::Mutex;

use async_trait::async_trait;
use looptake_core::{Ratio, UsageKind};
use serde::{Deserialize, Serialize};
use sha2::{Digest as _, Sha256};

use crate::error::{ProviderError, ProviderResult};

/// The most images one call may ask for. Matches `POST /generations`' `count` ceiling.
pub const MAX_IMAGES_PER_REQUEST: u32 = 10;

/// One generated image.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GeneratedImage {
    /// Where the bytes are. Re-hosted by `crates/storage` before display, because vendor URLs
    /// expire.
    pub url: String,
    /// Pixel width.
    pub width: u32,
    /// Pixel height.
    pub height: u32,
    /// The seed actually used, so a customer can reproduce a variant.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seed: Option<u64>,
}

/// Everything one call produced.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImageSet {
    /// The images, in the order the provider returned them.
    pub images: Vec<GeneratedImage>,
    /// The model that produced them; may differ from the request if the gateway substituted.
    pub model: String,
}

impl ImageSet {
    /// What this set uses, in micro-USD, from [`UsageKind::Image`] (the single price source).
    #[must_use]
    pub fn usage_micros(&self) -> i64 {
        UsageKind::Image.cost(u32::try_from(self.images.len()).unwrap_or(u32::MAX))
    }
}

/// A text-to-image request.
#[derive(Debug, Clone, PartialEq)]
pub struct ImageRequest {
    /// The model id, resolved from [`crate::registry::ModelCatalog`].
    pub model: String,
    /// What to draw.
    pub prompt: String,
    /// What to avoid. Optional because several current models ignore it entirely.
    pub negative_prompt: Option<String>,
    /// The frame shape. Becomes the pixel dimensions via [`Ratio::dimensions`].
    pub ratio: Ratio,
    /// How many images.
    pub count: u32,
    /// A seed, for reproducibility. No fixed default, or every customer gets the same image for
    /// the same prompt.
    pub seed: Option<u64>,
}

impl ImageRequest {
    /// A single image in the deck's own ratio.
    #[must_use]
    pub fn new(model: impl Into<String>, prompt: impl Into<String>, ratio: Ratio) -> Self {
        Self {
            model: model.into(),
            prompt: prompt.into(),
            negative_prompt: None,
            ratio,
            count: 1,
            seed: None,
        }
    }

    /// Ask for `count` images.
    #[must_use]
    pub const fn with_count(mut self, count: u32) -> Self {
        self.count = count;
        self
    }

    /// Pin the seed.
    #[must_use]
    pub const fn with_seed(mut self, seed: u64) -> Self {
        self.seed = Some(seed);
        self
    }

    /// Set the negative prompt.
    #[must_use]
    pub fn with_negative_prompt(mut self, negative_prompt: impl Into<String>) -> Self {
        self.negative_prompt = Some(negative_prompt.into());
        self
    }

    /// Check the request before it uses anything.
    pub fn validate(&self) -> ProviderResult<()> {
        if self.model.trim().is_empty() {
            return Err(ProviderError::Config("image request has no model"));
        }
        if self.prompt.trim().is_empty() {
            return Err(ProviderError::Config("image request has an empty prompt"));
        }
        if self.count == 0 || self.count > MAX_IMAGES_PER_REQUEST {
            return Err(ProviderError::Config(
                "image count must be between 1 and 10",
            ));
        }
        Ok(())
    }
}

/// An image-to-image request.
#[derive(Debug, Clone, PartialEq)]
pub struct ImageEditRequest {
    /// The model id.
    pub model: String,
    /// What to change.
    pub prompt: String,
    /// The image being edited, as a URL already in our object store.
    pub image_url: String,
    /// An optional mask; white is edited, black is kept.
    pub mask_url: Option<String>,
    /// How far from the original to travel, `0.0`–`1.0`.
    pub strength: f32,
    /// A seed, for reproducibility.
    pub seed: Option<u64>,
}

impl ImageEditRequest {
    /// An edit at a middling strength.
    #[must_use]
    pub fn new(
        model: impl Into<String>,
        image_url: impl Into<String>,
        prompt: impl Into<String>,
    ) -> Self {
        Self {
            model: model.into(),
            prompt: prompt.into(),
            image_url: image_url.into(),
            mask_url: None,
            strength: 0.6,
            seed: None,
        }
    }

    /// Set the mask.
    #[must_use]
    pub fn with_mask(mut self, mask_url: impl Into<String>) -> Self {
        self.mask_url = Some(mask_url.into());
        self
    }

    /// Set the edit strength.
    #[must_use]
    pub const fn with_strength(mut self, strength: f32) -> Self {
        self.strength = strength;
        self
    }

    /// Check the request before it uses anything.
    pub fn validate(&self) -> ProviderResult<()> {
        if self.model.trim().is_empty() {
            return Err(ProviderError::Config("image edit has no model"));
        }
        if self.image_url.trim().is_empty() {
            return Err(ProviderError::Config("image edit has no source image"));
        }
        if self.prompt.trim().is_empty() {
            return Err(ProviderError::Config("image edit has an empty prompt"));
        }
        if !(0.0..=1.0).contains(&self.strength) {
            return Err(ProviderError::Config(
                "image edit strength must be within 0.0..=1.0",
            ));
        }
        Ok(())
    }
}

/// Still-image generation.
#[async_trait]
pub trait ImageProvider: fmt::Debug + Send + Sync {
    /// The provider's short name.
    fn name(&self) -> &'static str;

    /// Draw something new.
    async fn generate(&self, request: &ImageRequest) -> ProviderResult<ImageSet>;

    /// Change something that exists.
    async fn edit(&self, request: &ImageEditRequest) -> ProviderResult<ImageSet>;
}

// ---------------------------------------------------------------------------------------------
// The deterministic fake.
// ---------------------------------------------------------------------------------------------

/// An in-memory [`ImageProvider`]. URLs derive from a hash of the request, so fixtures are
/// stable across machines and test order.
#[derive(Debug, Default)]
pub struct FakeImageProvider {
    state: Mutex<FakeImageState>,
}

#[derive(Debug, Default)]
struct FakeImageState {
    failures: std::collections::VecDeque<ProviderError>,
    prompts: Vec<String>,
}

impl FakeImageProvider {
    /// An empty fake.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Make the next call fail, so the refund path is testable.
    pub fn push_error(&self, error: ProviderError) {
        self.lock().failures.push_back(error);
    }

    /// Every prompt this fake has been asked for.
    #[must_use]
    pub fn prompts(&self) -> Vec<String> {
        self.lock().prompts.clone()
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, FakeImageState> {
        self.state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    fn take_failure(&self, prompt: &str) -> Option<ProviderError> {
        let mut state = self.lock();
        state.prompts.push(prompt.to_owned());
        state.failures.pop_front()
    }
}

/// A stable 16-hex-character digest of the inputs that make an image what it is.
fn fake_digest(parts: &[&str]) -> String {
    let mut hasher = Sha256::new();
    for part in parts {
        hasher.update(part.as_bytes());
        hasher.update([0]);
    }
    let digest = hasher.finalize();
    hex_prefix(&digest, 8)
}

/// The first `bytes` bytes of a digest, lowercase hex. Shared by all three fakes.
pub(crate) fn hex_prefix(digest: &[u8], bytes: usize) -> String {
    let mut out = String::with_capacity(bytes * 2);
    for byte in digest.iter().take(bytes) {
        out.push(char::from_digit(u32::from(byte >> 4), 16).unwrap_or('0'));
        out.push(char::from_digit(u32::from(byte & 0x0f), 16).unwrap_or('0'));
    }
    out
}

#[async_trait]
impl ImageProvider for FakeImageProvider {
    fn name(&self) -> &'static str {
        "fake-image"
    }

    async fn generate(&self, request: &ImageRequest) -> ProviderResult<ImageSet> {
        request.validate()?;
        if let Some(error) = self.take_failure(&request.prompt) {
            return Err(error);
        }
        let (width, height) = request.ratio.dimensions();
        let images = (0..request.count)
            .map(|index| {
                let digest = fake_digest(&[&request.model, &request.prompt, &index.to_string()]);
                GeneratedImage {
                    url: format!("https://fake.looptake.test/images/{digest}.png"),
                    width,
                    height,
                    seed: request.seed,
                }
            })
            .collect();
        Ok(ImageSet {
            images,
            model: request.model.clone(),
        })
    }

    async fn edit(&self, request: &ImageEditRequest) -> ProviderResult<ImageSet> {
        request.validate()?;
        if let Some(error) = self.take_failure(&request.prompt) {
            return Err(error);
        }
        let digest = fake_digest(&[&request.model, &request.image_url, &request.prompt]);
        Ok(ImageSet {
            images: vec![GeneratedImage {
                url: format!("https://fake.looptake.test/images/{digest}.png"),
                width: 1080,
                height: 1920,
                seed: request.seed,
            }],
            model: request.model.clone(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_request_is_validated_before_it_costs_usage() {
        assert!(ImageRequest::new("m", "", Ratio::R1x1).validate().is_err());
        assert!(
            ImageRequest::new("m", "p", Ratio::R1x1)
                .with_count(0)
                .validate()
                .is_err()
        );
        assert!(
            ImageRequest::new("m", "p", Ratio::R1x1)
                .with_count(11)
                .validate()
                .is_err()
        );
        assert!(
            ImageEditRequest::new("m", "u", "p")
                .with_strength(1.5)
                .validate()
                .is_err()
        );
    }

    #[tokio::test]
    async fn the_fake_is_stable_across_runs_and_distinct_across_prompts() {
        // Deck fixtures embed these URLs, so they must not depend on test order.
        let fake = FakeImageProvider::new();
        let a = fake
            .generate(&ImageRequest::new("m", "sunrise", Ratio::R9x16))
            .await
            .expect("ok");
        let b = fake
            .generate(&ImageRequest::new("m", "sunrise", Ratio::R9x16))
            .await
            .expect("ok");
        let c = fake
            .generate(&ImageRequest::new("m", "sunset", Ratio::R9x16))
            .await
            .expect("ok");

        assert_eq!(a.images[0].url, b.images[0].url);
        assert_ne!(a.images[0].url, c.images[0].url);
        assert_eq!(fake.prompts().len(), 3);
    }

    #[tokio::test]
    async fn the_fake_can_fail_on_demand() {
        let fake = FakeImageProvider::new();
        fake.push_error(ProviderError::ContentRefused {
            provider: "fake-image",
            reason: "policy".to_owned(),
        });
        let error = fake
            .generate(&ImageRequest::new("m", "p", Ratio::R9x16))
            .await
            .expect_err("scripted");
        assert!(error.releases_usage());
        // The next call succeeds again: one queued failure, not a stuck provider.
        assert!(
            fake.generate(&ImageRequest::new("m", "p", Ratio::R9x16))
                .await
                .is_ok()
        );
    }
}
