//! The content pipeline: a website in, a batch of ready-to-post suggestions out.
//!
//! Reads a site, derives a [`BrandContext`](looptake_core::BrandContext), mines and ranks angles,
//! scores hooks, writes scripts, plans automation batches, and composes each suggestion into a
//! valid [`Deck`](looptake_core::Deck). Model and site access go through `looptake_providers`
//! traits (with deterministic fakes); every model call is a typed [`Prompt`]. [`GROUNDING_RULE`]
//! is in every prompt over crawled text and is verified after each call, not trusted.

pub mod angles;
pub mod automation;
pub mod brand;
pub mod brief;
pub mod broll;
pub mod clips;
pub mod create;
pub mod director;
pub mod edit;
pub mod elements;
pub mod error;
pub mod grounding;
pub mod hooks;
pub mod lab;
pub mod layout;
pub mod presets;
pub mod prompt;
pub mod remix;
mod repair;
pub mod safety;
pub mod scripts;
pub mod suggest;
pub mod trends;
pub mod variants;

pub use angles::{
    ANGLE_REUSE_WINDOW_DAYS, AngleMiningPrompt, AngleOrigin, RankedAngle, UsedAngle, mine_angles,
    refresh_angles, select_angles,
};
pub use automation::{
    AutomationBatch, AutomationPlan, MAX_PLANNED_POSTS, PlannedPost, ScheduledSlot,
};
pub use brand::{
    BrandAnalysis, BrandDraft, BrandExtractionPrompt, GroundedClaim, analyze_crawl, analyze_site,
};
pub use create::{
    CreatePlan, CreateRequest, MAX_PROMPT_CHARS, MAX_VIDEOS, PROMPT_FORMATS, PromptBrief,
    VideoLength, narration, viral_score,
};
pub use error::AgentError;
pub use grounding::{MIN_QUOTE_CHARS, SiteEvidence, normalise, sentences};
pub use hooks::{HookBand, HookScore, HookSignal, score};
pub use layout::{
    Line, TIERS, compose, composition_for, lines_wanted, lines_wanted_across, options_for,
    theme_for,
};
pub use prompt::{GROUNDING_RULE, HOUSE_STYLE, Prompt, ask, transcript};
pub use safety::{
    BrandSupport, MAX_FINDING_CHARS, MAX_MODEL_FINDINGS, ModelFinding, ModelFindings,
    RegulatedDomain, ReviewItem, SafetyReviewPrompt, merge_into, review, screen, second_opinion,
};
pub use scripts::lint::{Lint, LintFinding, LintKind};
pub use scripts::{
    Beat, MAX_REWRITES, MAX_SCRIPT_MS, MIN_SCRIPT_MS, Script, ScriptBeat, ScriptPrompt,
    ScriptRewritePrompt, ScriptShape, WORDS_PER_SECOND_MILLI, shape_for, word_target, write_script,
};
pub use suggest::{
    MAX_BATCH, MIN_BATCH_AVERAGE, Slot, Suggestion, SuggestionBatchPrompt, SuggestionRequest,
    generate,
};
pub use trends::{RankedTrend, RefreshReport, RemixInstruction, TrendLibrary, remix};
pub use variants::{HookVariantsPrompt, MAX_VARIANTS, Variant, generate_variants, replace_hook};

/// Shared test material: one brand context and one hook pool for every module's tests, so a
/// cross-module failure is reproducible in each module.
#[cfg(test)]
pub(crate) mod fixtures {
    use chrono::{DateTime, Utc};
    use looptake_core::{
        BrandContext, ContentAngle, Palette, Platform, SeededEntropy, Trend, TrendId, TrendKind,
        WorkspaceId,
    };

    use looptake_core::ChatTask;
    use looptake_providers::{FakeChatProvider, ProviderError};

    use crate::layout::Line;
    use crate::suggest::{SuggestionBatch, SuggestionDraft};
    use crate::trends::RankedTrend;

    /// An RFC 3339 instant.
    ///
    /// # Panics
    ///
    /// If `rfc3339` is not an instant (a test bug).
    pub(crate) fn at(rfc3339: &str) -> DateTime<Utc> {
        DateTime::parse_from_rfc3339(rfc3339)
            .expect("a valid instant")
            .with_timezone(&Utc)
    }

    fn angle(title: &str, premise: &str, proof: &str, pain: &str) -> ContentAngle {
        ContentAngle {
            title: title.to_owned(),
            premise: premise.to_owned(),
            proof: proof.to_owned(),
            audience_pain: pain.to_owned(),
        }
    }

    /// A brand context that passes `BrandContext::validate`, with two distinct angles.
    pub(crate) fn brand() -> BrandContext {
        BrandContext {
            workspace_id: WorkspaceId::nil(),
            identity: "Looptake turns a website into a daily short-form video engine.".to_owned(),
            audience: "Founders who ship faster than they market.".to_owned(),
            tone: "Direct, short sentences, second person, no hype.".to_owned(),
            value_props: vec![
                "Customers publish 30 posts a month without touching a timeline.".to_owned(),
                "Setup takes under four minutes from pasting a URL.".to_owned(),
            ],
            content_angles: vec![
                angle(
                    "Marketing that ships while you build",
                    "Founders postpone marketing because it needs a person, not another tool.",
                    "Customers publish 30 posts a month without touching a timeline.",
                    "The product is done and nobody has heard of it.",
                ),
                angle(
                    "Your website already wrote the script",
                    "The positioning work is already done and sitting on the home page.",
                    "Setup takes under four minutes.",
                    "Every content tool starts with a blank page.",
                ),
            ],
            keywords: vec![
                "short-form video".to_owned(),
                "tiktok automation".to_owned(),
            ],
            competitors: vec!["clipforge".to_owned()],
            palette: Palette::looptake(),
            logo_url: None,
            source_url: "https://looptake.com".to_owned(),
            refreshed_at: at("2026-08-01T00:00:00Z"),
        }
    }

    /// The same brand with four angles, for the tests that need a rotation to rotate.
    pub(crate) fn rich_brand() -> BrandContext {
        let mut brand = brand();
        brand.content_angles.push(angle(
            "The editor you never open",
            "The cost of marketing is the tool, not the idea.",
            "Customers publish 30 posts a month without touching a timeline.",
            "Opening a timeline costs an afternoon.",
        ));
        brand.content_angles.push(angle(
            "Your competitor posted twice today",
            "The gap is visible from outside your company.",
            "Setup takes under four minutes from pasting a URL.",
            "Their feed is full and yours is not.",
        ));
        brand
    }

    /// Hooks that each clear [`crate::hooks::FAIR_FLOOR`] and none of which collide.
    ///
    /// Tests build batches from prefixes, so every entry must pass on its own. Entries differ in
    /// their first four content words (the `hook_key` duplicate check), and every claim-shaped
    /// number is grounded in [`brand`]'s evidence (30 posts a month, under four minutes).
    pub(crate) const HOOKS: [&str; 20] = [
        "Your homepage already wrote 30 days of video without you",
        "Nobody tells you why your first posts flop",
        "Stop rewriting your homepage into captions",
        "Why does your best post always land on a Tuesday?",
        "Stop paying an editor to retype the 30 posts your site wrote",
        "The reason your feed stalls after week two",
        "Most founders postpone marketing until your first 30 days are gone",
        "What happens when you never open an editor again",
        "Your competitor posted 30 times before you finished the spreadsheet",
        "Here is why your launch went quiet",
        "Stop guessing which hook your audience actually keeps",
        "The biggest mistake founders make with their launch week",
        "Never start from a blank page. Your site holds 30 days of script",
        "Turns out your pricing page is a script",
        "Before you hire a marketer, read your own homepage",
        "Everyone gets short-form wrong in the same way",
        "You still have 30 days of posts on your pricing page",
        "What if your about page became a video",
        "The truth about posting every single day",
        "Steal the 30 day routine your checkout page wrote without you",
    ];

    /// One drafted suggestion using the hook at `hook_index`, answering slot `slot`.
    pub(crate) fn draft(slot: usize, hook_index: usize) -> SuggestionDraft {
        SuggestionDraft {
            slot: i64::try_from(slot).unwrap_or(0),
            hook: HOOKS[hook_index % HOOKS.len()].to_owned(),
            lines: vec![
                Line::new("The script exists", "Your site already holds the script."),
                Line::new("Read daily", "Looptake reads it once a day."),
                Line::new("Three platforms", "Three platforms, no editor to open."),
            ],
            post_caption:
                "Your website is already the script for tomorrow's video. Looptake reads \
                           it once a day and posts it for you."
                    .to_owned(),
            hashtags: vec!["shortform".to_owned(), "#founders".to_owned()],
            why: "It names a thing the viewer already owns and withholds what happens next."
                .to_owned(),
            cta: "Follow for tomorrow's video".to_owned(),
        }
    }

    /// A batch answering slots `0..range.len()` with the hooks at `range`.
    pub(crate) fn hooks_batch(range: std::ops::Range<usize>) -> SuggestionBatch {
        SuggestionBatch {
            items: range
                .enumerate()
                .map(|(slot, hook)| draft(slot, hook))
                .collect(),
        }
    }

    /// How many clean safety reviews [`chat`] queues: one per batch; the longest test runs three.
    const QUEUED_REVIEWS: usize = 8;

    /// A fake model whose brand-safety reviewer objects to nothing.
    ///
    /// The gate calls [`ChatTask::SafetyReview`] once per batch, and an empty queue answers with a
    /// placeholder that fails to parse (correctly failing the gate).
    pub(crate) fn chat() -> FakeChatProvider {
        let chat = FakeChatProvider::new();
        clean_reviews(&chat, QUEUED_REVIEWS);
        chat
    }

    /// Queue `count` safety reviews that found nothing.
    pub(crate) fn clean_reviews(chat: &FakeChatProvider, count: usize) {
        for _ in 0..count {
            chat.push_json_from(
                ChatTask::SafetyReview,
                &crate::safety::ModelFindings::none(),
            );
        }
    }

    /// How many calls the fake recorded for `task`. The safety gate adds its own call, so tests
    /// count per task.
    pub(crate) fn calls_for(chat: &FakeChatProvider, task: ChatTask) -> usize {
        chat.calls().iter().filter(|call| call.task == task).count()
    }

    /// A scripted model that answers one batch call with `count` distinct suggestions.
    pub(crate) fn chat_returning(count: usize) -> FakeChatProvider {
        let chat = chat();
        chat.push_json_from(ChatTask::CaptionBatch, &hooks_batch(0..count));
        chat
    }

    /// The provider failure every "the model was busy" test uses; it must stay retriable.
    pub(crate) fn overloaded() -> ProviderError {
        ProviderError::Unavailable {
            provider: "fake-chat",
            status: 529,
            message: "overloaded".to_owned(),
        }
    }

    /// Two trends, for the remix rotation.
    pub(crate) fn two_trends() -> Vec<RankedTrend> {
        [
            ("a quiet piano loop", TrendKind::Sound),
            ("text-first cold open", TrendKind::Format),
        ]
        .into_iter()
        .enumerate()
        .map(|(index, (title, kind))| RankedTrend {
            trend: Trend {
                id: TrendId::generate(&SeededEntropy::for_tests(index as u64 + 1)),
                platform: Platform::TikTok,
                kind,
                title: title.to_owned(),
                metric: 100_000,
                observed_at: at("2026-08-12T09:00:00Z"),
            },
            score: 90,
            age_days: 0,
        })
        .collect()
    }
}
