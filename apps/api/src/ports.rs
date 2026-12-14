//! The ports that are not storage: generation, and the free tools' media work.
//!
//! Ports let handlers be tested without a model or `ffmpeg`. Object storage and social platforms
//! are not ports here: `looptake-storage` and `looptake-providers` already ship fakes behind their
//! own traits.

use looptake_core::{BrandContext, Deck, Format, Platform};

/// What a batch of suggestions is written from.
///
/// Borrowed: the brand context is read out of storage just before and is not this call's to keep.
#[derive(Debug)]
pub struct SuggestBrief<'a> {
    /// 1..=10, already validated against `api-spec.ts`'s published bounds.
    pub count: usize,
    /// Pin every suggestion to one format, or let the mix be chosen from the brand.
    pub format: Option<Format>,
    pub brand: &'a BrandContext,
    /// The customer's steer for this batch, if they gave one.
    pub prompt: Option<&'a str>,
    /// Where these will be published, which tightens the caption limits. Empty means all three.
    pub platforms: &'a [Platform],
}

/// What a set of A/B hook variants is written from.
///
/// The columns of a stored generation, not an `looptake_agent::Suggestion`: the database does not
/// keep the hook score or beats, and the API must not invent them.
#[derive(Debug)]
pub struct VariantBrief<'a> {
    /// 2..=5, already validated.
    pub count: usize,
    pub brand: &'a BrandContext,
    pub format: Format,
    /// The on-screen hook being rewritten.
    pub caption: &'a str,
    /// The platform body, carried over unchanged.
    pub post_caption: &'a str,
    pub hashtags: &'a [String],
    pub angle: Option<&'a str>,
    /// The deck whose hook box each variant replaces.
    pub deck: &'a Deck,
}

/// A port's answer and what its model calls cost, so the handler can bill it.
#[derive(Debug, Clone, PartialEq)]
pub struct Billed<T> {
    pub value: T,
    /// The provider's receipts, in USD.
    pub receipt_usd: f64,
    /// Model calls that answered. Zero bills nothing.
    pub calls: u32,
}

impl<T> Billed<T> {
    /// `value`, with what `meter` saw.
    #[must_use]
    pub fn metered(value: T, meter: &looptake_providers::Metered<'_>) -> Self {
        Self {
            value,
            receipt_usd: meter.spent_usd(),
            calls: meter.calls(),
        }
    }
}

/// The generation pipeline, as a port.
#[async_trait::async_trait]
pub trait Suggester: Send + Sync + std::fmt::Debug {
    /// Write a batch of suggestions. Synchronous: `POST /generations` returns the finished work.
    async fn suggest(
        &self,
        brief: SuggestBrief<'_>,
    ) -> Result<Billed<Vec<looptake_agent::Suggestion>>, looptake_agent::AgentError>;

    /// Rewrite the hook and keep everything else.
    async fn variants(
        &self,
        brief: VariantBrief<'_>,
    ) -> Result<Billed<Vec<looptake_agent::Variant>>, looptake_agent::AgentError>;

    /// A brand context read from a prompt, for a workspace that has none.
    async fn prompt_brand(
        &self,
        prompt: &str,
        workspace: looptake_core::WorkspaceId,
    ) -> Result<Billed<BrandContext>, looptake_agent::AgentError>;
}

/// What an audio extraction produced. Mirrors the shape `AudioExtract.tsx` parses.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExtractedAudio {
    /// Where to download it. Short-lived.
    pub audio_url: String,
    pub filename: String,
    pub duration_ms: i64,
    pub bytes: i64,
    /// How long the URL stays good, which the page renders as "expires in".
    pub expires_in_seconds: i64,
    /// The source's own title, when the page it was pulled from carried one.
    pub title: Option<String>,
}

/// Why an extraction did not produce a file.
///
/// Everything else is [`Self::Failed`], whose cause is logged and never returned: the tool is
/// unauthenticated.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ExtractError {
    /// The URL is not one this tool accepts: a host it does not serve, a scheme it cannot fetch.
    #[error("that link is not one this tool can read")]
    Unsupported,
    /// The source exists and carries no audio track we can extract.
    #[error("that post has no audio to extract")]
    NoAudio,
    /// Anything else.
    #[error("the extraction failed")]
    Failed,
}

/// Pulling the audio track out of a public short-form post.
///
/// A port because the real implementation needs `ffmpeg`, which must not be a dependency of the
/// API's test suite.
#[async_trait::async_trait]
pub trait AudioExtractor: Send + Sync + std::fmt::Debug {
    async fn extract(&self, url: &str, platform: Platform) -> Result<ExtractedAudio, ExtractError>;
}

/// The real generation pipeline: `looptake-agent` over a chat provider.
pub struct AgentSuggester {
    chat: std::sync::Arc<dyn looptake_providers::ChatProvider>,
    clock: std::sync::Arc<dyn looptake_core::Clock>,
}

impl std::fmt::Debug for AgentSuggester {
    /// Hand-written: neither `Clock` nor `ChatProvider` is `Debug`, so the API key is never printed.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AgentSuggester")
            .field("chat", &self.chat.name())
            .finish_non_exhaustive()
    }
}

impl AgentSuggester {
    #[must_use]
    pub const fn new(
        chat: std::sync::Arc<dyn looptake_providers::ChatProvider>,
        clock: std::sync::Arc<dyn looptake_core::Clock>,
    ) -> Self {
        Self { chat, clock }
    }
}

#[async_trait::async_trait]
impl Suggester for AgentSuggester {
    async fn suggest(
        &self,
        brief: SuggestBrief<'_>,
    ) -> Result<Billed<Vec<looptake_agent::Suggestion>>, looptake_agent::AgentError> {
        let meter = looptake_providers::Metered::new(self.chat.as_ref());
        // `refresh_angles` falls back to the brand's own angles when the model call fails, so a provider
        // outage degrades the batch instead of failing it.
        let angles = looptake_agent::refresh_angles(
            &meter,
            brief.brand,
            &[],
            self.clock.now(),
            brief.count.max(1),
        )
        .await?;

        let mut request = looptake_agent::SuggestionRequest::new(brief.count, brief.brand, &angles);
        if let Some(format) = brief.format {
            request = request.format(format);
        }
        if let Some(prompt) = brief.prompt {
            request = request.prompt(prompt);
        }
        request = request.platforms(brief.platforms);
        let suggestions = looptake_agent::generate(&meter, &request).await?;
        Ok(Billed::metered(suggestions, &meter))
    }

    async fn variants(
        &self,
        brief: VariantBrief<'_>,
    ) -> Result<Billed<Vec<looptake_agent::Variant>>, looptake_agent::AgentError> {
        let meter = looptake_providers::Metered::new(self.chat.as_ref());
        // `lines` is empty: a variant rewrites only the hook, and the deck is carried over whole.
        let suggestion = looptake_agent::Suggestion {
            format: brief.format,
            caption: brief.caption.to_owned(),
            post_caption: brief.post_caption.to_owned(),
            hashtags: brief.hashtags.to_vec(),
            why: String::new(),
            angle: brief.angle.unwrap_or_default().to_owned(),
            score: looptake_agent::score(brief.caption),
            lines: Vec::new(),
            // Like the lines: a variant rewrites only the hook, so the end beat rides in the deck.
            cta: None,
            remix: None,
            deck: brief.deck.clone(),
            // The source's review is not carried over: `generate_variants` reviews each new hook itself.
            review: looptake_core::SafetyReview::passed(),
        };
        let variants =
            looptake_agent::generate_variants(&meter, brief.brand, &suggestion, brief.count)
                .await?;
        Ok(Billed::metered(variants, &meter))
    }

    async fn prompt_brand(
        &self,
        prompt: &str,
        workspace: looptake_core::WorkspaceId,
    ) -> Result<Billed<BrandContext>, looptake_agent::AgentError> {
        let meter = looptake_providers::Metered::new(self.chat.as_ref());
        let brief = looptake_agent::create::write_brief(
            &meter,
            &looptake_agent::create::BriefPrompt {
                prompt,
                language: "en",
                length: looptake_agent::VideoLength::S30,
                brand: None,
                structure: None,
            },
        )
        .await?;
        let brand = looptake_agent::create::brand_for(&brief, None, workspace, self.clock.now());
        Ok(Billed::metered(brand, &meter))
    }
}

/// The [`AudioExtractor`] a production binary carries until an encoder is deployed beside it.
///
/// Refuses every extraction with [`ExtractError::Failed`] ("try again in a moment"). A deployment
/// with the encoder replaces this in `main`.
#[derive(Debug, Clone, Copy)]
pub struct UnavailableExtractor;

#[async_trait::async_trait]
impl AudioExtractor for UnavailableExtractor {
    async fn extract(
        &self,
        _url: &str,
        _platform: Platform,
    ) -> Result<ExtractedAudio, ExtractError> {
        Err(ExtractError::Failed)
    }
}

#[cfg(any(test, feature = "testing"))]
mod fakes {
    //! Deterministic stand-ins.
    //!
    //! They produce plausible output, so a handler that drops its results fails the tests.

    use looptake_core::{Deck, Format, Platform};

    use super::{
        AudioExtractor, ExtractError, ExtractedAudio, SuggestBrief, Suggester, VariantBrief,
    };

    /// A [`Suggester`] that writes the same batch every time.
    #[derive(Debug, Default)]
    pub struct FakeSuggester {
        /// When set, every call fails with it. Used by the test that asserts a failed generation
        /// does not consume a quota unit.
        pub failure: Option<&'static str>,
        /// When set, every suggestion comes back withheld by the brand-safety gate under this
        /// The double does not reproduce `looptake_agent::safety`; it tests what the API does with the
        /// answer.
        pub withheld: Option<looptake_core::SafetyRule>,
    }

    impl FakeSuggester {
        #[must_use]
        pub const fn failing(reason: &'static str) -> Self {
            Self {
                failure: Some(reason),
                withheld: None,
            }
        }

        /// A suggester whose every suggestion the safety gate withheld.
        #[must_use]
        pub const fn withholding(rule: looptake_core::SafetyRule) -> Self {
            Self {
                failure: None,
                withheld: Some(rule),
            }
        }

        /// `value` as one model call that cost [`looptake_providers::FAKE_CALL_USD`].
        fn billed<T>(value: T) -> super::Billed<T> {
            super::Billed {
                value,
                receipt_usd: looptake_providers::FAKE_CALL_USD,
                calls: 1,
            }
        }

        /// The review every fake suggestion carries.
        fn review(&self) -> looptake_core::SafetyReview {
            match self.withheld {
                None => looptake_core::SafetyReview::passed(),
                Some(rule) => {
                    looptake_core::SafetyReview::new(vec![looptake_core::SafetyFinding::rule(
                        rule,
                        looptake_core::SafetySeverity::Withhold,
                        "Hook number 0 for a brand that ships",
                        "the fixture withholds every suggestion",
                    )])
                }
            }
        }

        /// The deck every fake suggestion carries.
        ///
        /// Built through `looptake_agent::compose`, so it is validated by the same code as the real
        /// pipeline.
        fn deck(format: Format, caption: &str) -> Result<Deck, looptake_agent::AgentError> {
            let lines = vec![
                looptake_agent::Line::new("The cost", "One stockout costs more than the fix."),
                looptake_agent::Line::new("The fix", "Three numbers, one reorder point."),
                looptake_agent::Line::new("The result", "The shelf stays full."),
                looptake_agent::Line::new("The catch", "You have to run it weekly."),
            ];
            looptake_agent::compose(
                format,
                &looptake_core::Palette::default(),
                caption,
                &lines,
                None,
                None,
            )
        }
    }

    #[async_trait::async_trait]
    impl Suggester for FakeSuggester {
        async fn suggest(
            &self,
            brief: SuggestBrief<'_>,
        ) -> Result<super::Billed<Vec<looptake_agent::Suggestion>>, looptake_agent::AgentError>
        {
            if let Some(reason) = self.failure {
                return Err(looptake_agent::AgentError::Invalid(reason));
            }
            let format = brief.format.unwrap_or(Format::WallOfText);
            let mut out = Vec::with_capacity(brief.count);
            for index in 0..brief.count {
                let caption = format!("Hook number {index} for a brand that ships");
                out.push(looptake_agent::Suggestion {
                    format,
                    post_caption: "The line under the hook.".to_owned(),
                    hashtags: vec!["#looptake".to_owned()],
                    why: "It answers the objection the pricing page raises.".to_owned(),
                    angle: "The cost of doing nothing".to_owned(),
                    score: looptake_agent::score(&caption),
                    lines: Vec::new(),
                    cta: None,
                    remix: None,
                    deck: Self::deck(format, &caption)?,
                    caption,
                    // The real engine reviews every suggestion before it returns one.
                    review: self.review(),
                });
            }
            Ok(Self::billed(out))
        }

        async fn variants(
            &self,
            brief: VariantBrief<'_>,
        ) -> Result<super::Billed<Vec<looptake_agent::Variant>>, looptake_agent::AgentError>
        {
            if let Some(reason) = self.failure {
                return Err(looptake_agent::AgentError::Invalid(reason));
            }
            Ok(Self::billed(
                (0..brief.count)
                    .map(|index| {
                        let caption = format!("Variant {index}: the same claim, said colder");
                        looptake_agent::Variant {
                            score: looptake_agent::score(&caption),
                            caption,
                            tests: "Whether the number belongs in the first three words".to_owned(),
                            deck: brief.deck.clone(),
                            review: self.review(),
                        }
                    })
                    .collect(),
            ))
        }

        async fn prompt_brand(
            &self,
            prompt: &str,
            workspace: looptake_core::WorkspaceId,
        ) -> Result<super::Billed<looptake_core::BrandContext>, looptake_agent::AgentError>
        {
            if let Some(reason) = self.failure {
                return Err(looptake_agent::AgentError::Invalid(reason));
            }
            Ok(Self::billed(looptake_core::BrandContext {
                workspace_id: workspace,
                identity: prompt.to_owned(),
                audience: "People scrolling short-form video".to_owned(),
                tone: "Direct and plain".to_owned(),
                value_props: vec![prompt.to_owned()],
                content_angles: vec![looptake_core::ContentAngle {
                    title: prompt.to_owned(),
                    premise: prompt.to_owned(),
                    proof: prompt.to_owned(),
                    audience_pain: prompt.to_owned(),
                }],
                keywords: Vec::new(),
                competitors: Vec::new(),
                palette: looptake_core::Palette::default(),
                logo_url: None,
                source_url: "https://looptake.com/create".to_owned(),
                refreshed_at: chrono::DateTime::UNIX_EPOCH,
            }))
        }
    }

    /// An [`AudioExtractor`] that answers without touching the network.
    #[derive(Debug, Default)]
    pub struct FakeAudioExtractor {
        pub failure: Option<ExtractError>,
    }

    impl FakeAudioExtractor {
        #[must_use]
        pub const fn failing(error: ExtractError) -> Self {
            Self {
                failure: Some(error),
            }
        }
    }

    #[async_trait::async_trait]
    impl AudioExtractor for FakeAudioExtractor {
        async fn extract(
            &self,
            url: &str,
            platform: Platform,
        ) -> Result<ExtractedAudio, ExtractError> {
            if let Some(error) = self.failure.clone() {
                return Err(error);
            }
            Ok(ExtractedAudio {
                audio_url: format!("https://cdn.looptake.test/{}/audio.mp3", platform.as_str()),
                filename: format!("{}-audio.mp3", platform.as_str()),
                duration_ms: 31_000,
                bytes: 496_128,
                expires_in_seconds: 900,
                title: Some(format!("Extracted from {url}")),
            })
        }
    }
}

#[cfg(any(test, feature = "testing"))]
pub use fakes::{FakeAudioExtractor, FakeSuggester};
