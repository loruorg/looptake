//! Turning a brand context into a batch of ready-to-post suggestions (`POST /generations` and
//! automation batches). One model call writes `count` items; the rest is deterministic Rust.
//!
//! Rust, not the model, picks each slot's format ([`format_for_slot`]) and angle, and checks
//! caption and hashtag limits, duplicate hooks, deck validity, and that every claim-shaped number
//! is grounded in brand evidence or the prompt. A batch below [`MIN_BATCH_AVERAGE`] is refused.
//!
//! Every item's copy then gets [`check_copy`]. The items with a hard finding go back in one more
//! call (`SuggestionRepairPrompt`) and each rewrite that passes the same checks and reads better
//! replaces its item (`crate::repair`); the batch keeps its size and its slot order.

use std::collections::{BTreeMap, BTreeSet};

use looptake_core::deck::Deck;
use looptake_core::{BrandContext, ContentAngle, Format, Platform};
use serde_json::Value;

use crate::angles::{RankedAngle, STOPWORDS};
use crate::error::{AgentError, clip};
use crate::grounding::normalise;
use crate::hooks::{FAIR_FLOOR, HookScore, score};
use crate::layout::{Line, copy_note, lines_wanted_across};
use crate::prompt::{GROUNDING_RULE, HOUSE_STYLE, Prompt, ask, integer, list, object, text};
use crate::repair::{self, Grade};
use crate::safety::{BrandSupport, ReviewItem, merge_into, screen, second_opinion};
use crate::scripts::lint::{Field, Language, Lint, OwnWords, Shown, check_copy};
use crate::trends::{RankedTrend, RemixInstruction, remix};
use looptake_core::{ChatTask, SafetyReview};
use looptake_providers::ChatProvider;
use looptake_render::compose::MAX_CTA_CHARS;

/// The most suggestions one call may ask for.
///
/// Also as many as one reply holds at [`ChatTask::CaptionBatch`]'s token ceiling without truncating.
pub const MAX_BATCH: usize = 10;

/// The hook score a batch's mean must clear.
///
/// [`FAIR_FLOOR`], the same boundary the public scorer draws between "weak" and "publishable".
pub const MIN_BATCH_AVERAGE: u8 = FAIR_FLOOR;

/// How often a slot is given a trend to remix.
///
/// One in three: some trend participation without losing the brand's own identity.
pub const TREND_SLOT_INTERVAL: usize = 3;

/// The format cycle used when the caller does not force one.
///
/// Turbo only: generating is free but rendering a Studio format uses the plan the customer did
/// not choose to spend. Two of each, so a batch of three still has all three.
pub const DEFAULT_MIX: [Format; 6] = [
    Format::WallOfText,
    Format::Slideshow,
    Format::GreenScreen,
    Format::Slideshow,
    Format::WallOfText,
    Format::GreenScreen,
];

/// Units that turn a number into a measurement, and therefore into a claim.
const CLAIM_UNITS: &[&str] = &[
    "x", "ms", "s", "sec", "secs", "second", "seconds", "min", "mins", "minute", "minutes", "hr",
    "hrs", "hour", "hours", "day", "days", "week", "weeks", "month", "months", "year", "years",
    "k", "m", "b", "gb", "mb", "kb", "tb", "fps", "usd", "eur", "gbp", "percent", "pc",
];

/// Spelled numbers that ground their own digits.
///
/// "under four minutes" grounds a caption that says "4 minutes", as the house style asks for digits.
const SPELLED: &[(&str, u64)] = &[
    ("one", 1),
    ("two", 2),
    ("three", 3),
    ("four", 4),
    ("five", 5),
    ("six", 6),
    ("seven", 7),
    ("eight", 8),
    ("nine", 9),
    ("ten", 10),
    ("eleven", 11),
    ("twelve", 12),
    ("fifteen", 15),
    ("twenty", 20),
    ("thirty", 30),
    ("forty", 40),
    ("fifty", 50),
    ("sixty", 60),
    ("seventy", 70),
    ("eighty", 80),
    ("ninety", 90),
    ("hundred", 100),
    ("thousand", 1_000),
    ("million", 1_000_000),
];

/// One finished suggestion, a `Generation` before it has an id.
///
/// Not the wire shape: `apps/api` maps it, and `score` on the wire is [`Suggestion::total_score`].
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Suggestion {
    /// Which format this renders as.
    pub format: Format,
    /// The on-screen hook. This is `Generation.caption`.
    pub caption: String,
    /// The platform body, without hashtags. This is `Generation.post_caption`.
    pub post_caption: String,
    /// Hashtags, normalised and capped to the tightest selected platform's limit.
    pub hashtags: Vec<String>,
    /// Why this will work, for the review screen.
    pub why: String,
    /// The angle it argues.
    pub angle: String,
    /// The full hook score. `score.total` is the 0–100 stored on the generation row.
    pub score: HookScore,
    /// The supporting beats, each a short label and the sentence it introduces. Which half
    /// reaches the frame is the format's business — see [`crate::layout`].
    pub lines: Vec<Line>,
    /// The call to action the piece closes on: the deck's end beat, and the last thing the voice
    /// says ([`crate::narration`]). `None` when the model wrote none.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cta: Option<String>,
    /// The trend this remixes, when the slot was given one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub remix: Option<RemixInstruction>,
    /// A deck that has already passed [`Deck::validate`].
    pub deck: Deck,
    /// What the brand-safety gate found.
    ///
    /// Not optional, so an unreviewed suggestion cannot exist. [`assemble`] fills the deterministic
    /// rules; [`generate_for_slots`] adds the model's review. See [`crate::safety`].
    pub review: SafetyReview,
}

impl Suggestion {
    /// The 0–100 stored on the generation row.
    #[must_use]
    pub const fn total_score(&self) -> u8 {
        self.score.total
    }

    /// Whether the brand-safety gate bars this from being accepted.
    ///
    /// A withheld suggestion is still returned and stored, with its reason, so the customer sees
    /// the rule instead of a short batch.
    #[must_use]
    pub const fn is_withheld(&self) -> bool {
        self.review.is_withheld()
    }

    /// Everything this suggestion will publish, as the safety gate reads it.
    ///
    /// Both halves of every beat, and the hashtags: [`Self::post_body`] publishes them, and every
    /// safety rule applies to a tag as to a sentence. The number check does not cover hashtags
    /// (`#top10` is not a product claim); see [`assemble`].
    #[must_use]
    pub fn review_item(&self) -> ReviewItem {
        ReviewItem::new(
            std::iter::once(self.caption.clone())
                .chain(
                    self.lines
                        .iter()
                        .flat_map(|line| [line.label.clone(), line.text.clone()]),
                )
                .chain(self.cta.clone())
                .chain(std::iter::once(self.post_caption.clone()))
                .chain(self.hashtags.iter().map(|tag| hashtag_words(tag))),
        )
    }

    /// Everything this suggestion shows a viewer, in reading order, as [`check_copy`] reads it:
    /// the hook, both halves of every beat, the call to action and the post caption.
    ///
    /// Not the hashtags, which are tags rather than sentences, and not `why`, which is for the
    /// review screen and never published.
    pub(crate) fn shown(&self) -> Vec<Shown<'_>> {
        let sentences = |text| Shown {
            field: Field::Sentences,
            text,
        };
        let mut out = vec![sentences(self.caption.as_str())];
        for line in &self.lines {
            out.push(Shown {
                field: Field::Label,
                text: &line.label,
            });
            out.push(sentences(&line.text));
        }
        if let Some(cta) = &self.cta {
            out.push(Shown {
                field: Field::CallToAction,
                text: cta,
            });
        }
        out.push(sentences(&self.post_caption));
        out
    }

    /// What [`check_copy`] finds in [`Self::shown`].
    fn lint(&self, language: Language, own: &OwnWords) -> Lint {
        check_copy(&self.shown(), language, own)
    }

    /// What actually goes in the platform's caption field: the body, then the hashtags.
    ///
    /// Assembled, not stored, so both halves stay separately editable.
    #[must_use]
    pub fn post_body(&self) -> String {
        if self.hashtags.is_empty() {
            return self.post_caption.clone();
        }
        format!("{}\n\n{}", self.post_caption, self.hashtags.join(" "))
    }
}

/// A hashtag as the words it is made of, so the rubric's phrases can match it.
///
/// `#FDAApproved` becomes `FDA Approved`, `#no_side_effects` becomes `no side effects`, `#soc2`
/// becomes `soc 2`, so multi-word safety markers match. A flat lower-case tag (`#fdaapproved`)
/// stays one token; only single-word markers match it.
fn hashtag_words(tag: &str) -> String {
    let mut out = String::with_capacity(tag.len() + 4);
    let mut previous: Option<char> = None;
    for ch in tag.trim_start_matches('#').chars() {
        if ch == '_' || ch == '-' {
            out.push(' ');
            previous = None;
            continue;
        }
        if let Some(prior) = previous {
            // A boundary is lower-case or digit followed by a capital (`vapeLife`), or any switch
            // between letters and digits (`soc2`). Acronyms are handled in the second pass.
            let camel = ch.is_uppercase() && (prior.is_lowercase() || prior.is_numeric());
            let digit_switch = ch.is_numeric() != prior.is_numeric();
            if camel || digit_switch {
                out.push(' ');
            }
        }
        out.push(ch);
        previous = Some(ch);
    }
    // Second pass for `FDAApproved`: a capital that starts a lower-case run after another capital
    // starts a new word. Needs the next character, so it is a separate pass.
    let chars: Vec<char> = out.chars().collect();
    let mut split = String::with_capacity(chars.len() + 2);
    for (index, ch) in chars.iter().enumerate() {
        if index > 0
            && ch.is_uppercase()
            && chars[index - 1].is_uppercase()
            && chars.get(index + 1).is_some_and(|next| next.is_lowercase())
        {
            split.push(' ');
        }
        split.push(*ch);
    }
    split
}

/// What to generate.
#[derive(Debug, Clone)]
pub struct SuggestionRequest<'a> {
    /// How many, 1..=[`MAX_BATCH`].
    pub count: usize,
    /// Force every suggestion to one format, or `None` for [`DEFAULT_MIX`].
    pub format: Option<Format>,
    /// The brand. Must pass `BrandContext::validate`.
    pub brand: &'a BrandContext,
    /// The angles to draw from, best first. Usually [`crate::angles::refresh_angles`]' output.
    pub angles: &'a [RankedAngle],
    /// The trend library's current top, best first. May be empty.
    pub trends: &'a [RankedTrend],
    /// The customer's own instruction, if they gave one.
    pub prompt: Option<&'a str>,
    /// Where these will be published. Empty means all three.
    pub platforms: &'a [Platform],
    /// Hooks already used elsewhere in this plan, which this batch must not repeat.
    pub avoid_hooks: &'a [String],
    /// Refuse a batch whose mean hook score is under [`MIN_BATCH_AVERAGE`]. Off for a prompt
    /// video: the customer chose the topic, so the best hook wins whatever its score.
    pub enforce_floor: bool,
}

impl<'a> SuggestionRequest<'a> {
    /// A request with the defaults: mixed formats, every platform, no trend, no extra prompt.
    #[must_use]
    pub fn new(count: usize, brand: &'a BrandContext, angles: &'a [RankedAngle]) -> Self {
        Self {
            count,
            format: None,
            brand,
            angles,
            trends: &[],
            prompt: None,
            platforms: &[],
            enforce_floor: true,
            avoid_hooks: &[],
        }
    }

    /// Force one format.
    #[must_use]
    pub const fn format(mut self, format: Format) -> Self {
        self.format = Some(format);
        self
    }

    /// Offer trends to remix.
    #[must_use]
    pub const fn trends(mut self, trends: &'a [RankedTrend]) -> Self {
        self.trends = trends;
        self
    }

    /// Add the customer's instruction.
    #[must_use]
    pub const fn prompt(mut self, prompt: &'a str) -> Self {
        self.prompt = Some(prompt);
        self
    }

    /// Aim the batch at specific platforms, tightening the caption limits.
    #[must_use]
    pub const fn platforms(mut self, platforms: &'a [Platform]) -> Self {
        self.platforms = platforms;
        self
    }

    /// Forbid hooks used elsewhere in the same plan.
    #[must_use]
    pub const fn avoid_hooks(mut self, hooks: &'a [String]) -> Self {
        self.avoid_hooks = hooks;
        self
    }

    /// The networks this batch is written for, defaulting to [`Platform::NETWORKS`].
    #[must_use]
    pub fn targets(&self) -> &[Platform] {
        if self.platforms.is_empty() {
            &Platform::NETWORKS
        } else {
            self.platforms
        }
    }
}

/// One slot in a batch, before it has words in it.
#[derive(Debug, Clone, PartialEq)]
pub struct Slot {
    /// Position in the batch. The model returns this back so items can be matched to their slot
    /// even when the reply is reordered.
    pub index: usize,
    /// What it renders as.
    pub format: Format,
    /// What it argues.
    pub angle: ContentAngle,
    /// The trend it remixes, if this slot drew one.
    pub remix: Option<RemixInstruction>,
}

/// The format for slot `index` when the caller did not force one.
#[must_use]
pub fn format_for_slot(index: usize) -> Format {
    DEFAULT_MIX[index % DEFAULT_MIX.len()]
}

/// Assign a format, an angle and possibly a trend to every slot.
///
/// Deterministic, so a retried generation can be compared with the one it replaced.
///
/// # Errors
///
/// [`AgentError::Invalid`] if `count` is outside 1..=[`MAX_BATCH`], [`AgentError::Brand`] if the
/// context is not usable, or [`AgentError::NoAngles`] if there is nothing to write about.
pub fn plan_slots(request: &SuggestionRequest<'_>) -> Result<Vec<Slot>, AgentError> {
    if request.count == 0 || request.count > MAX_BATCH {
        return Err(AgentError::Invalid("count must be between 1 and 10"));
    }
    request.brand.validate()?;
    if request.angles.is_empty() {
        return Err(AgentError::NoAngles);
    }

    let mut trend_cursor = 0_usize;
    let mut slots = Vec::with_capacity(request.count);
    for index in 0..request.count {
        let angle = request.angles[index % request.angles.len()].angle.clone();
        let take_trend = index % TREND_SLOT_INTERVAL == 0 && trend_cursor < request.trends.len();
        let instruction = if take_trend {
            let ranked = &request.trends[trend_cursor];
            trend_cursor += 1;
            Some(remix(&ranked.trend, &angle))
        } else {
            None
        };
        slots.push(Slot {
            index,
            format: request.format.unwrap_or_else(|| format_for_slot(index)),
            angle,
            remix: instruction,
        });
    }
    Ok(slots)
}

/// Generate a batch.
///
/// # Errors
///
/// Everything [`plan_slots`] returns, plus [`AgentError::Provider`] / [`AgentError::Schema`] from the
/// model, [`AgentError::WrongCount`] if the reply does not fill every slot exactly once,
/// [`AgentError::DuplicateHook`] if two suggestions open the same way,
/// [`AgentError::UngroundedClaim`] if a figure appears that the brand has no evidence for,
/// [`AgentError::WeakBatch`] if the batch's mean hook score is below [`MIN_BATCH_AVERAGE`],
/// [`AgentError::Publishing`] if a caption cannot be made to fit, and [`AgentError::Compose`] if
/// the copy does not fit the layout its format asked for.
pub async fn generate(
    chat: &dyn ChatProvider,
    request: &SuggestionRequest<'_>,
) -> Result<Vec<Suggestion>, AgentError> {
    let slots = plan_slots(request)?;
    generate_for_slots(chat, request, &slots).await
}

/// Generate against a plan the caller built.
///
/// For [`crate::automation`], which plans across a whole cadence. Slot indices must be
/// `0..slots.len()`.
///
/// One [`ChatTask::CaptionBatch`] call writes the batch, one more repairs it when an item has a
/// hard [`check_copy`] finding (`repair_batch`), and one [`ChatTask::SafetyReview`] call reviews the
/// result. All go through `chat`, so a caller that wraps it in a
/// [`looptake_providers::Metered`] bills the repair too.
///
/// # Errors
///
/// As [`generate`]. The repair call never fails the batch.
pub async fn generate_for_slots(
    chat: &dyn ChatProvider,
    request: &SuggestionRequest<'_>,
    slots: &[Slot],
) -> Result<Vec<Suggestion>, AgentError> {
    if slots.is_empty() || slots.len() > MAX_BATCH {
        return Err(AgentError::Invalid("count must be between 1 and 10"));
    }
    request.brand.validate()?;
    let prompt = SuggestionBatchPrompt::new(request, slots);
    let mut drafts = ask(chat, &prompt).await?.items;
    let mut out = assemble(request, slots, drafts.clone())?;
    // `assemble` matched every slot to exactly one draft, so this puts `drafts[i]` behind `out[i]`.
    drafts.sort_by_key(|draft| {
        slots
            .iter()
            .position(|slot| i64::try_from(slot.index).ok() == Some(draft.slot))
    });
    repair_batch(chat, request, slots, &prompt, &mut drafts, &mut out).await;

    // The model half of the safety gate (`assemble` ran the deterministic rules). A failure fails
    // the generation: no review is not a pass, and `AgentError::Provider` is retriable.
    let items: Vec<ReviewItem> = out.iter().map(Suggestion::review_item).collect();
    let support = support_for(request);
    let extra = second_opinion(chat, &support, &items).await?;
    let mut reviews: Vec<SafetyReview> = out
        .iter_mut()
        .map(|suggestion| std::mem::take(&mut suggestion.review))
        .collect();
    merge_into(&mut reviews, extra);
    for (suggestion, review) in out.iter_mut().zip(reviews) {
        suggestion.review = review;
    }
    Ok(out)
}

/// Send every suggestion with a hard [`check_copy`] finding back in one call, and keep each rewrite
/// that assembles with the rest of the batch and reads better ([`crate::repair`]).
///
/// No call when nothing failed. Never fails the batch: the copy in hand already passed every gate,
/// so a provider error or an unusable reply keeps it. `drafts[i]` is what `out[i]` was built from.
async fn repair_batch(
    chat: &dyn ChatProvider,
    request: &SuggestionRequest<'_>,
    slots: &[Slot],
    prompt: &SuggestionBatchPrompt,
    drafts: &mut [SuggestionDraft],
    out: &mut Vec<Suggestion>,
) {
    let own = own_words(request);
    let text: Vec<&str> = out
        .iter()
        .flat_map(Suggestion::shown)
        .map(|piece| piece.text)
        .collect();
    let language = Language::of(&text.join(" "));
    let lints: Vec<Lint> = out
        .iter()
        .map(|suggestion| suggestion.lint(language, &own))
        .collect();
    let failing = repair::failing(&lints);
    if failing.is_empty() {
        return;
    }

    let fix = SuggestionRepairPrompt::new(prompt, slots, out, &lints, &failing);
    let asked = fix.asked();
    let reply = match ask(chat, &fix).await {
        Ok(reply) => reply,
        Err(error) => {
            tracing::warn!(%error, "a suggestion repair failed; keeping the batch as written");
            return;
        }
    };
    let rewrites = reply.items.into_iter().map(|draft| (draft.slot, draft));
    let Some(rewrites) = repair::matched(rewrites, &asked) else {
        tracing::warn!("a suggestion repair named a slot it was not sent, or one twice");
        return;
    };
    let kept = repair::keep_better(
        drafts,
        out,
        rewrites,
        |trial| assemble(request, slots, trial),
        |suggestion| Grade {
            lint: suggestion.lint(language, &own),
            verdict: suggestion.review.verdict(),
        },
    );
    tracing::info!(failing = failing.len(), kept, "suggestion copy repair");
}

/// The words this request may use however the copy check lists them: the brand's own and the
/// customer's instruction, which [`support_for`] also counts as brand material.
fn own_words(request: &SuggestionRequest<'_>) -> OwnWords {
    let own = OwnWords::of(request.brand);
    match request.prompt {
        Some(prompt) => own.with(prompt),
        None => own,
    }
}

/// What this request's brand can stand behind, for [`crate::safety`].
///
/// The customer's own prompt counts as brand material. Trend titles do not.
fn support_for(request: &SuggestionRequest<'_>) -> BrandSupport {
    let extra: Vec<&str> = request.prompt.into_iter().collect();
    BrandSupport::new(request.brand, &extra)
}

/// Check a model's batch against the plan and build the suggestions.
///
/// Public so every rule can be tested against a hostile reply without a provider.
///
/// # Errors
///
/// As [`generate`].
pub fn assemble(
    request: &SuggestionRequest<'_>,
    slots: &[Slot],
    drafted: Vec<SuggestionDraft>,
) -> Result<Vec<Suggestion>, AgentError> {
    if drafted.len() != slots.len() {
        return Err(AgentError::WrongCount {
            task: ChatTask::CaptionBatch.as_str(),
            wanted: slots.len(),
            found: drafted.len(),
        });
    }

    let mut by_slot: BTreeMap<usize, SuggestionDraft> = BTreeMap::new();
    for item in drafted {
        let index = usize::try_from(item.slot.max(0)).unwrap_or(usize::MAX);
        if index >= slots.len() || by_slot.insert(index, item).is_some() {
            // A repeated or out-of-range slot cannot be matched to the plan; refuse rather than pair
            // a caption with the wrong angle and format.
            return Err(AgentError::WrongCount {
                task: ChatTask::CaptionBatch.as_str(),
                wanted: slots.len(),
                found: by_slot.len(),
            });
        }
    }
    if by_slot.len() != slots.len() {
        return Err(AgentError::WrongCount {
            task: ChatTask::CaptionBatch.as_str(),
            wanted: slots.len(),
            found: by_slot.len(),
        });
    }

    let evidence = numeric_evidence(request);
    let support = support_for(request);
    let mut taken: BTreeSet<String> = request
        .avoid_hooks
        .iter()
        .map(|hook| hook_key(hook))
        .collect();
    let mut out = Vec::with_capacity(slots.len());

    for slot in slots {
        let Some(draft) = by_slot.get(&slot.index) else {
            return Err(AgentError::WrongCount {
                task: ChatTask::CaptionBatch.as_str(),
                wanted: slots.len(),
                found: by_slot.len(),
            });
        };

        let hook = collapse(&draft.hook);
        if hook.is_empty() {
            return Err(AgentError::Invalid("a suggestion needs a hook"));
        }
        let key = hook_key(&hook);
        if !taken.insert(key.clone()) {
            return Err(AgentError::DuplicateHook {
                hook: clip(&hook, 96),
            });
        }

        let lines: Vec<Line> = draft
            .lines
            .iter()
            .map(|line| Line::new(collapse(&line.label), collapse(&line.text)))
            .filter(|line| !line.text.is_empty() || !line.label.is_empty())
            .collect();

        // The count a list hook is allowed to state without evidence: it is describing the video
        // in front of the viewer, not making a claim about the product.
        let self_evident = u64::try_from(lines.len()).unwrap_or(0);
        // Both halves are checked: a label is published as much as a sentence.
        let on_screen =
            std::iter::once(&hook).chain(lines.iter().flat_map(|line| [&line.label, &line.text]));
        for text in on_screen {
            if let Some(claim) = ungrounded_number(text, &evidence, self_evident) {
                return Err(AgentError::UngroundedClaim {
                    claim: clip(&claim, 96),
                });
            }
        }

        let (post_caption, hashtags) =
            fit_post(&draft.post_caption, &draft.hashtags, request.targets())?;
        let cta = call_to_action(&draft.cta);
        for text in std::iter::once(&post_caption).chain(&cta) {
            if let Some(claim) = ungrounded_number(text, &evidence, self_evident) {
                return Err(AgentError::UngroundedClaim {
                    claim: clip(&claim, 96),
                });
            }
        }

        // The one composer for every deck. No media yet; the same call adds it once queued.
        let deck = crate::layout::compose(
            slot.format,
            &request.brand.palette,
            &hook,
            &lines,
            cta.as_deref(),
            None,
        )?;

        let mut suggestion = Suggestion {
            format: slot.format,
            score: score(&hook),
            caption: hook,
            post_caption,
            hashtags,
            why: collapse(&draft.why),
            angle: slot.angle.title.clone(),
            lines,
            cta,
            remix: slot.remix.clone(),
            deck,
            // Replaced on the next line; not optional, so no path returns an unreviewed suggestion.
            review: SafetyReview::passed(),
        };
        suggestion.review = screen(&support, &suggestion.review_item());
        out.push(suggestion);
    }

    let average = mean_score(&out);
    if request.enforce_floor && average < MIN_BATCH_AVERAGE {
        return Err(AgentError::WeakBatch {
            average,
            floor: MIN_BATCH_AVERAGE,
        });
    }
    Ok(out)
}

/// The call to action a draft closes on, or `None` for a blank one or one too long for the end
/// card ([`MAX_CTA_CHARS`]).
///
/// Dropped rather than refused: a batch is not thrown away over its end card, and the post
/// caption still ends with the action.
fn call_to_action(drafted: &str) -> Option<String> {
    let cta = collapse(drafted);
    let chars = cta.chars().count();
    if chars > MAX_CTA_CHARS {
        tracing::debug!(chars, "dropping a call to action too long for the end card");
        return None;
    }
    Some(cta).filter(|cta| !cta.is_empty())
}

/// The batch's mean hook score, rounded half up.
#[must_use]
pub fn mean_score(batch: &[Suggestion]) -> u8 {
    if batch.is_empty() {
        return 0;
    }
    let total: u32 = batch.iter().map(|item| u32::from(item.score.total)).sum();
    let count = u32::try_from(batch.len()).unwrap_or(1);
    u8::try_from((total + count / 2) / count).unwrap_or(100)
}

// ---------------------------------------------------------------------------------------------
// Grounding numbers.
// ---------------------------------------------------------------------------------------------

/// Every number a brand can support, plus any the caller supplies.
///
/// Built from raw strings, not [`crate::angles::brand_evidence`]'s normalised form, which would
/// split `4,000` and accept `4` as evidence. `extra` is the customer's prompt or an already cleared
/// caption. Only `value_props` and angle `proof` count, as in
/// [`crate::angles::grounded_evidence`]: other fields are unverified model prose.
#[must_use]
pub fn evidence_numbers(brand: &BrandContext, extra: &[&str]) -> BTreeSet<String> {
    let mut sources: Vec<&str> = brand.value_props.iter().map(String::as_str).collect();
    sources.extend(
        brand
            .content_angles
            .iter()
            .map(|angle| angle.proof.as_str()),
    );
    sources.extend(extra.iter().copied());

    let mut known = BTreeSet::new();
    for source in sources {
        for token in numbers_in(source) {
            known.insert(token.digits);
        }
        // A site that spells a number out is evidence for its digits: the house style asks for the
        // digit, so without this every correctly rewritten claim would fail the check.
        let flat = normalise(source);
        for word in flat.split(' ') {
            if let Some((_, value)) = SPELLED.iter().find(|(spelled, _)| *spelled == word) {
                known.insert(value.to_string());
            }
        }
    }
    known
}

/// The numbers this request may use: the brand's grounded fields, its angles' proofs, and the
/// customer's own instruction.
///
/// An angle contributes only its `proof`, the one field [`crate::angles::mine_angles`] requires a
/// citation for. Trend titles are excluded, matching [`support_for`].
fn numeric_evidence(request: &SuggestionRequest<'_>) -> BTreeSet<String> {
    let mut extra: Vec<&str> = request
        .angles
        .iter()
        .map(|ranked| ranked.angle.proof.as_str())
        .collect();
    if let Some(prompt) = request.prompt {
        extra.push(prompt);
    }
    evidence_numbers(request.brand, &extra)
}

/// One number found in a string, with whatever makes it a measurement.
#[derive(Debug, Clone, PartialEq, Eq)]
struct NumberToken {
    /// The digits with grouping commas removed, e.g. `4000`.
    digits: String,
    /// The integer part, saturating.
    value: u64,
    /// The unit that immediately follows, lowercased and empty when there is none.
    unit: String,
    /// Whether a currency symbol immediately precedes it.
    currency: bool,
    /// Whether a percent sign immediately follows it.
    percent: bool,
    /// The number and its unit as written, for the error message.
    literal: String,
}

impl NumberToken {
    /// Whether this number is a claim rather than an enumeration.
    ///
    /// A unit, currency, percent, or a value of ten or more; small bare integers describe the video.
    fn is_claim(&self) -> bool {
        self.percent
            || self.currency
            || self.value >= 10
            || CLAIM_UNITS.contains(&self.unit.as_str())
    }
}

/// Scan `text` for numbers.
fn numbers_in(text: &str) -> Vec<NumberToken> {
    let chars: Vec<char> = text.chars().collect();
    let mut out = Vec::new();
    let mut index = 0_usize;

    while index < chars.len() {
        if !chars[index].is_ascii_digit() {
            index += 1;
            continue;
        }
        let start = index;
        let mut digits = String::new();
        let mut integer_part = String::new();
        let mut seen_point = false;
        while index < chars.len() {
            let ch = chars[index];
            if ch.is_ascii_digit() {
                digits.push(ch);
                if !seen_point {
                    integer_part.push(ch);
                }
            } else if (ch == ',' || ch == '.')
                && chars.get(index + 1).is_some_and(char::is_ascii_digit)
            {
                // A grouping comma or a decimal point, but only between digits: the full stop that
                // ends `costs 40.` is punctuation, not part of the number.
                if ch == '.' {
                    if seen_point {
                        break;
                    }
                    seen_point = true;
                    digits.push('.');
                }
            } else {
                break;
            }
            index += 1;
        }

        let currency = start
            .checked_sub(1)
            .and_then(|before| chars.get(before))
            .is_some_and(|ch| matches!(ch, '$' | '\u{20ac}' | '\u{a3}' | '\u{a5}'));
        let percent = chars.get(index).is_some_and(|ch| *ch == '%');

        let mut unit = String::new();
        let mut cursor = index;
        // One optional space, then letters: `40 seconds` and `40ms` are the same claim.
        if chars.get(cursor).is_some_and(|ch| *ch == ' ') {
            cursor += 1;
        }
        while unit.chars().count() < 8 {
            match chars.get(cursor) {
                Some(ch) if ch.is_alphabetic() => {
                    unit.extend(ch.to_lowercase());
                    cursor += 1;
                }
                _ => break,
            }
        }

        let literal: String = chars
            .get(start..cursor)
            .map_or_default(|slice| slice.iter().collect());
        out.push(NumberToken {
            value: integer_part.parse().unwrap_or(u64::MAX),
            digits,
            unit,
            currency,
            percent,
            literal: literal.trim().to_owned(),
        });
    }
    out
}

/// The first claim-shaped number in `text` that nothing supports.
///
/// `self_evident` is the length of the list the copy is introducing: a hook that says "3 things"
/// over three on-screen lines is describing the video, not asserting a fact about the product. Pass
/// zero when there is no list, which is the case for a caption being rewritten on its own.
#[must_use]
pub fn ungrounded_number(
    text: &str,
    evidence: &BTreeSet<String>,
    self_evident: u64,
) -> Option<String> {
    numbers_in(text)
        .into_iter()
        .find(|token| {
            token.is_claim() && token.value != self_evident && !evidence.contains(&token.digits)
        })
        .map(|token| token.literal)
}

// ---------------------------------------------------------------------------------------------
// Fitting a caption to the platforms it is aimed at.
// ---------------------------------------------------------------------------------------------

/// The tightest caption and hashtag limits across `platforms`.
///
/// One caption goes to all of them, so the strictest limit applies.
fn tightest(platforms: &[Platform]) -> (u32, u32) {
    platforms
        .iter()
        .fold((u32::MAX, u32::MAX), |(units, tags), platform| {
            let constraints = platform.constraints();
            (
                units.min(constraints.max_caption_units),
                tags.min(constraints.max_hashtags),
            )
        })
}

/// Normalise the body and hashtags until the assembled caption fits every target platform.
///
/// Hashtags are dropped before the body is cut, to keep the call to action.
fn fit_post(
    body: &str,
    hashtags: &[String],
    platforms: &[Platform],
) -> Result<(String, Vec<String>), AgentError> {
    let (max_units, max_tags) = tightest(platforms);
    let body = collapse_lines(body);

    let mut tags: Vec<String> = Vec::new();
    let mut seen: BTreeSet<String> = BTreeSet::new();
    for raw in hashtags {
        let cleaned: String = raw
            .trim()
            .trim_start_matches('#')
            .chars()
            .filter(|ch| ch.is_alphanumeric() || *ch == '_')
            .collect();
        if cleaned.is_empty() {
            continue;
        }
        if !seen.insert(cleaned.to_lowercase()) {
            continue;
        }
        tags.push(format!("#{cleaned}"));
    }

    // Hashtags the model wrote into the body count against the platform's limit too, and the
    // platform counts them whether or not we meant them as hashtags.
    let in_body = usize::try_from(count_hashtags(&body)).unwrap_or(0);
    let allowance = usize::try_from(max_tags)
        .unwrap_or(usize::MAX)
        .saturating_sub(in_body);
    tags.truncate(allowance);

    let assembled = |body: &str, tags: &[String]| -> String {
        if tags.is_empty() {
            body.to_owned()
        } else {
            format!("{body}\n\n{}", tags.join(" "))
        }
    };

    while units(&assembled(&body, &tags)) > max_units && !tags.is_empty() {
        tags.pop();
    }

    let mut body = body;
    if units(&assembled(&body, &tags)) > max_units {
        let tag_units = units(&assembled("", &tags));
        body = truncate_to_units(&body, max_units.saturating_sub(tag_units));
    }

    let caption = assembled(&body, &tags);
    for platform in platforms {
        platform.validate_caption(&caption)?;
    }
    Ok((body, tags))
}

/// UTF-16 code units, which is what all three platforms count. See `Platform::validate_caption`.
fn units(text: &str) -> u32 {
    u32::try_from(text.encode_utf16().count()).unwrap_or(u32::MAX)
}

/// Cut `text` to at most `max_units`, on a word boundary, marking that it was cut.
fn truncate_to_units(text: &str, max_units: u32) -> String {
    if units(text) <= max_units {
        return text.to_owned();
    }
    // Reserve one unit for the ellipsis that marks a cut.
    let budget = max_units.saturating_sub(1);
    let mut kept = String::new();
    let mut used = 0_u32;
    for ch in text.chars() {
        let width = u32::try_from(ch.len_utf16()).unwrap_or(2);
        if used + width > budget {
            break;
        }
        used += width;
        kept.push(ch);
    }
    let trimmed = kept
        .rfind(char::is_whitespace)
        .map_or(kept.as_str(), |at| &kept[..at]);
    format!("{}\u{2026}", trimmed.trim_end())
}

/// The same rule `Platform::validate_caption` counts by, so the allowance here and the limit there
/// agree about what a hashtag is.
fn count_hashtags(text: &str) -> u32 {
    let mut count = 0_u32;
    let mut boundary = true;
    let mut chars = text.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '#'
            && boundary
            && chars
                .peek()
                .is_some_and(|next| next.is_alphanumeric() || *next == '_')
        {
            count = count.saturating_add(1);
        }
        boundary = ch.is_whitespace();
    }
    count
}

/// Collapse a model's whitespace into single spaces and drop control characters.
///
/// Platforms reject control characters with a generic error that looks transient.
fn collapse(text: &str) -> String {
    text.chars()
        .filter(|ch| !ch.is_control())
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// As [`collapse`], but paragraph breaks survive: a post caption is read, not glanced at.
fn collapse_lines(text: &str) -> String {
    let cleaned: String = text
        .chars()
        .filter(|ch| !ch.is_control() || *ch == '\n')
        .collect();
    cleaned
        .split('\n')
        .map(|line| line.split_whitespace().collect::<Vec<_>>().join(" "))
        .collect::<Vec<_>>()
        .join("\n")
        .trim()
        .to_owned()
}

/// How many content words decide whether two hooks are the same hook.
///
/// The three words a customer reads off each review row, and the three [`crate::hooks`] scores
/// for front-loading. Four lets near-duplicates through.
const HOOK_KEY_WORDS: usize = 3;

/// The identity two hooks are compared on.
///
/// The first [`HOOK_KEY_WORDS`] content words in order: hooks that open the same way are the same
/// hook. Not sorted (unlike angles), since word order changes how a hook reads.
fn hook_key(hook: &str) -> String {
    let flat = normalise(hook);
    let words: Vec<&str> = flat
        .split(' ')
        .filter(|word| !word.is_empty() && !STOPWORDS.contains(word))
        .take(HOOK_KEY_WORDS)
        .collect();
    if words.is_empty() {
        flat
    } else {
        words.join(" ")
    }
}

// ---------------------------------------------------------------------------------------------
// The prompt.
// ---------------------------------------------------------------------------------------------

/// One suggestion as the model returns it.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SuggestionDraft {
    /// Which slot this answers.
    pub slot: i64,
    /// The on-screen hook.
    pub hook: String,
    /// The supporting beats, one per card, pane or wall line.
    pub lines: Vec<Line>,
    /// The platform body, without hashtags.
    pub post_caption: String,
    /// Hashtags, with or without their `#`.
    pub hashtags: Vec<String>,
    /// Why this will work.
    pub why: String,
    /// The call to action the video closes on; blank for none. Defaulted, so a reply recorded
    /// before the field existed still parses.
    #[serde(default)]
    pub cta: String,
}

/// What the batch call returns.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SuggestionBatch {
    /// One per slot.
    pub items: Vec<SuggestionDraft>,
}

/// Write a batch of suggestions against a plan.
#[derive(Debug, Clone)]
pub struct SuggestionBatchPrompt {
    identity: String,
    audience: String,
    tone: String,
    value_props: Vec<String>,
    keywords: Vec<String>,
    instruction: Option<String>,
    slots: Vec<Slot>,
    avoid: Vec<String>,
    max_caption_units: u32,
    max_hashtags: u32,
    platforms: Vec<&'static str>,
    /// The `(min, max)` beats every format in this batch can compose, from
    /// [`crate::layout::lines_wanted_across`].
    lines: (usize, usize),
}

impl SuggestionBatchPrompt {
    /// Build the prompt from a request and its plan.
    #[must_use]
    pub fn new(request: &SuggestionRequest<'_>, slots: &[Slot]) -> Self {
        let (max_caption_units, max_hashtags) = tightest(request.targets());
        Self {
            identity: request.brand.identity.clone(),
            audience: request.brand.audience.clone(),
            tone: request.brand.tone.clone(),
            value_props: request.brand.value_props.clone(),
            keywords: request.brand.keywords.clone(),
            instruction: request
                .prompt
                .map(str::trim)
                .filter(|prompt| !prompt.is_empty())
                .map(ToOwned::to_owned),
            slots: slots.to_vec(),
            avoid: request.avoid_hooks.to_vec(),
            max_caption_units,
            max_hashtags,
            platforms: request
                .targets()
                .iter()
                .map(|platform| platform.human_name())
                .collect(),
            lines: lines_wanted_across(slots.iter().map(|slot| slot.format)),
        }
    }

    fn slot_block(&self) -> String {
        // Infallible into a `String`; see `crate::prompt::transcript` for why the Result is dropped.
        use std::fmt::Write as _;

        self.slots
            .iter()
            .map(|slot| {
                let mut block = format!(
                    "SLOT {index}\n\
                     - format: {format} — {blurb}\n\
                     - beats: {copy}\n\
                     - angle: {title}\n\
                     - premise: {premise}\n\
                     - proof: {proof}\n\
                     - audience pain: {pain}",
                    index = slot.index,
                    format = slot.format.human_name(),
                    blurb = slot.format.blurb(),
                    copy = copy_note(slot.format),
                    title = slot.angle.title,
                    premise = slot.angle.premise,
                    proof = slot.angle.proof,
                    pain = slot.angle.audience_pain,
                );
                if let Some(remix) = &slot.remix {
                    let _ = write!(
                        block,
                        "\n- trend: {title} ({kind} on {platform})\n- staging: {instruction}\n- trend guardrail: {guardrail}",
                        title = remix.trend_title,
                        kind = remix.trend_kind,
                        platform = remix.platform.human_name(),
                        instruction = remix.instruction,
                        guardrail = remix.guardrail,
                    );
                }
                block
            })
            .collect::<Vec<_>>()
            .join("\n\n")
    }

    /// One item's schema, with `slot` as the caller constrains it. Shared with
    /// [`SuggestionRepairPrompt`], so a rewrite is held to the same fields and limits.
    fn item_schema(&self, slot: Value) -> Value {
        // The line count comes from the layouts the batch will compose into (four beats for
        // `grid2x2`, at least three for `listicle`).
        let (min_lines, max_lines) = self.lines;
        object(vec![
            ("slot", slot),
            (
                "hook",
                text("The on-screen hook. At most 12 words, no emoji, no hashtags."),
            ),
            (
                "lines",
                list(
                    "The supporting beats, in order.",
                    object(vec![
                        (
                            "label",
                            text("Two to four words. The card title, pane label or tier entry."),
                        ),
                        ("text", text("One sentence. At most 12 words.")),
                    ]),
                    min_lines,
                    max_lines,
                ),
            ),
            (
                "cta",
                text(
                    "The call to action the video closes on: two to six words, an imperative, no \
                     emoji, no hashtags.",
                ),
            ),
            (
                "postCaption",
                text("The caption body for the platform. No hashtags here; they go in `hashtags`."),
            ),
            (
                "hashtags",
                list(
                    "Hashtags, without the `#`.",
                    text("One tag, no spaces."),
                    0,
                    12,
                ),
            ),
            (
                "why",
                text("One sentence: why this will hold attention for this audience."),
            ),
        ])
    }
}

impl Prompt for SuggestionBatchPrompt {
    type Output = SuggestionBatch;
    const TASK: ChatTask = ChatTask::CaptionBatch;
    const SCHEMA_NAME: &'static str = "suggestion_batch_v1";

    fn schema(&self) -> Value {
        let last = i64::try_from(self.slots.len().saturating_sub(1)).unwrap_or(0);
        let item = self.item_schema(integer("The SLOT number this answers.", 0, last));
        object(vec![(
            "items",
            list(
                "Exactly one per SLOT, in slot order.",
                item,
                self.slots.len(),
                self.slots.len(),
            ),
        )])
    }

    fn system(&self) -> String {
        format!(
            "You write short-form video for one brand. Each item you return becomes a video that is \
             published automatically to that brand's own accounts, under their name, without anyone \
             reviewing it first.\n\n\
             {GROUNDING_RULE}\n\n\
             {HOUSE_STYLE}\n\n\
             THE BATCH\n\
             - Answer every SLOT exactly once and put its number in `slot`. The slot decides the \
             format and the angle; you decide the words. Do not swap an angle onto a different \
             slot because you like it better there.\n\
             - No two hooks in this batch may open the same way. A customer scrolling their review \
             screen reads the first three words of each; three that start alike is one suggestion \
             with three thumbnails.\n\
             - `hook` and `lines` are burned into the frame. Every beat has a `label` — two to \
             four words, the entry point a viewer reads first — and a `text`, the sentence that \
             earns it. Both appear on screen for some formats and only one for others, so neither \
             may carry a claim the other does not support.\n\
             - `cta` is the one action you want the viewer to take. The end card shows it alone, \
             and a voice-over says it last: two to six words they can act on from the feed \
             (`Follow for part two`, `Save this for Sunday`). It does not repeat a beat.\n\
             - `postCaption` is what goes under the video on the platform: it can be longer, it \
             can be a sentence the hook implies, it must not simply repeat the hook, and it ends \
             with the same action as `cta`.\n\
             - Numbers are checked against what this brand can actually evidence. A figure that is \
             not in the material below will be thrown away and the whole batch with it, so use the \
             brand's own numbers or none.",
        )
    }

    fn user(&self) -> String {
        use std::fmt::Write as _;

        let bullet = |items: &[String]| -> String {
            if items.is_empty() {
                "(none)".to_owned()
            } else {
                items
                    .iter()
                    .map(|item| format!("- {item}"))
                    .collect::<Vec<_>>()
                    .join("\n")
            }
        };
        let mut out = format!(
            "IDENTITY: {identity}\nAUDIENCE: {audience}\nTONE: {tone}\n\n\
             CLAIMS THIS BRAND CAN SUPPORT — every number you write must come from here.\n{props}\n\n\
             KEYWORDS: {keywords}\n\n\
             PUBLISHING TO: {platforms}\n\
             - `postCaption` plus hashtags must fit in {units} UTF-16 units.\n\
             - At most {tags} hashtags.\n",
            identity = self.identity,
            audience = self.audience,
            tone = self.tone,
            props = bullet(&self.value_props),
            keywords = if self.keywords.is_empty() {
                "(none)".to_owned()
            } else {
                self.keywords.join(", ")
            },
            platforms = self.platforms.join(", "),
            units = self.max_caption_units,
            tags = self.max_hashtags,
        );

        if let Some(instruction) = &self.instruction {
            let _ = write!(
                out,
                "\nTHE CUSTOMER ASKED FOR THIS SPECIFICALLY — it outranks your own judgement about \
                 what to cover, but not the grounding rule.\n{instruction}\n"
            );
        }

        if !self.avoid.is_empty() {
            let _ = write!(
                out,
                "\nALREADY USED IN THIS PLAN — do not open with any of these or a rewording of \
                 them.\n{}\n",
                bullet(&self.avoid)
            );
        }

        out.push('\n');
        out.push_str(&self.slot_block());
        out
    }
}

/// One item [`SuggestionRepairPrompt`] sends back.
#[derive(Debug, Clone, Copy)]
struct Failing<'a> {
    /// Its slot number, which the rewrite answers under.
    slot: i64,
    /// Where it sits in the batch.
    position: usize,
    /// The copy as written.
    suggestion: &'a Suggestion,
    /// What the check found in it.
    lint: &'a Lint,
}

/// Send the items that failed [`check_copy`] back with what failed, in one call.
///
/// The batch prompt's system and user text, so a rewrite is held to the same slot plan, claims and
/// platform limits as the first reply; the user turn grows by the failing items and their findings.
/// The schema asks for exactly those slots, each once, with the batch's item fields.
#[derive(Debug, Clone)]
pub(crate) struct SuggestionRepairPrompt<'a> {
    base: &'a SuggestionBatchPrompt,
    failing: Vec<Failing<'a>>,
    /// The hooks of the items that stay, which a rewrite must not open like.
    kept: Vec<&'a str>,
}

impl<'a> SuggestionRepairPrompt<'a> {
    /// Build the prompt for rewriting the items of `batch` at the positions in `failing`.
    /// `base` asked for `batch` over `slots`, and `lints[i]` is what the check found in `batch[i]`.
    pub(crate) fn new(
        base: &'a SuggestionBatchPrompt,
        slots: &[Slot],
        batch: &'a [Suggestion],
        lints: &'a [Lint],
        failing: &[usize],
    ) -> Self {
        let mut items = Vec::new();
        let mut kept = Vec::new();
        for (position, (suggestion, lint)) in batch.iter().zip(lints).enumerate() {
            let slot = slots
                .get(position)
                .and_then(|slot| i64::try_from(slot.index).ok());
            match slot.filter(|_| failing.contains(&position)) {
                Some(slot) => items.push(Failing {
                    slot,
                    position,
                    suggestion,
                    lint,
                }),
                None => kept.push(suggestion.caption.as_str()),
            }
        }
        Self {
            base,
            failing: items,
            kept,
        }
    }

    /// Each slot number the prompt sends, with its item's position in the batch.
    pub(crate) fn asked(&self) -> Vec<(i64, usize)> {
        self.failing
            .iter()
            .map(|item| (item.slot, item.position))
            .collect()
    }
}

impl Prompt for SuggestionRepairPrompt<'_> {
    type Output = SuggestionBatch;
    const TASK: ChatTask = SuggestionBatchPrompt::TASK;
    const SCHEMA_NAME: &'static str = "suggestion_repair_v1";

    fn schema(&self) -> Value {
        let ids: Vec<Value> = self
            .failing
            .iter()
            .map(|item| Value::from(item.slot))
            .collect();
        let slot = serde_json::json!({
            "type": "integer",
            "description": "The SLOT number this rewrites.",
            "enum": ids,
        });
        object(vec![(
            "items",
            list(
                "Exactly one per SLOT under THE CHECK FOUND.",
                self.base.item_schema(slot),
                self.failing.len(),
                self.failing.len(),
            ),
        )])
    }

    fn system(&self) -> String {
        self.base.system()
    }

    fn user(&self) -> String {
        let items = self
            .failing
            .iter()
            .map(|item| {
                let suggestion = item.suggestion;
                let lines = suggestion
                    .lines
                    .iter()
                    .map(|line| format!("  - {}: {}", line.label, line.text))
                    .collect::<Vec<_>>()
                    .join("\n");
                let hashtags = if suggestion.hashtags.is_empty() {
                    "(none)".to_owned()
                } else {
                    suggestion.hashtags.join(" ")
                };
                format!(
                    "SLOT {slot} AS WRITTEN\n\
                     - hook: {hook}\n\
                     - lines:\n{lines}\n\
                     - cta: {cta}\n\
                     - postCaption: {post}\n\
                     - hashtags: {hashtags}\n\
                     WHAT THE CHECK FOUND\n{findings}",
                    slot = item.slot,
                    hook = suggestion.caption,
                    cta = suggestion.cta.as_deref().unwrap_or("(none)"),
                    post = suggestion.post_caption,
                    findings = item.lint.bullets(),
                )
            })
            .collect::<Vec<_>>()
            .join("\n\n");
        let mut out = format!(
            "{base}\n\n\
             THE CHECK FOUND AI TELLS IN THESE ITEMS\n\
             Rewrite only these slots. Every other item in the batch stays as it is.\n\n\
             {items}",
            base = self.base.user(),
        );
        if !self.kept.is_empty() {
            out.push_str(
                "\n\nHOOKS THE OTHER ITEMS KEEP. Do not open with any of these or a rewording \
                 of them.",
            );
            for hook in &self.kept {
                out.push_str("\n- ");
                out.push_str(hook);
            }
        }
        out.push_str(
            "\n\nWrite each of these slots again under its own slot number. Fix every finding. \
             Keep the angle, the facts and every word the findings do not name.",
        );
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::angles::select_angles;
    // `HOOKS` is the shared pool, so there is one place that must clear the published scorer.
    use crate::fixtures::{HOOKS, at, brand};
    use crate::hooks::HookBand;
    use crate::prompt::{schema_of, system_of};
    use crate::trends::RankedTrend;
    use looptake_core::{SeededEntropy, TrendId};
    use looptake_core::{Trend, TrendKind};

    fn ranked() -> Vec<RankedAngle> {
        select_angles(&brand(), &[], &[], at("2026-08-12T09:00:00Z"), MAX_BATCH).expect("angles")
    }

    fn draft(slot: usize) -> SuggestionDraft {
        SuggestionDraft {
            slot: i64::try_from(slot).unwrap_or(0),
            hook: HOOKS[slot % HOOKS.len()].to_owned(),
            lines: vec![
                Line::new("The script exists", "Your site already holds the script."),
                Line::new("Read daily", "Looptake reads it once a day."),
                Line::new("Three platforms", "Three platforms, no editor to open."),
            ],
            post_caption:
                "Your website is already the script for tomorrow's video. Looptake reads \
                           it once a day and posts."
                    .to_owned(),
            hashtags: vec!["shortform".to_owned(), "#founders".to_owned()],
            why: "It names a thing the viewer already owns and withholds what happens next."
                .to_owned(),
            cta: "Follow for tomorrow's video".to_owned(),
        }
    }

    fn batch(count: usize) -> SuggestionBatch {
        SuggestionBatch {
            items: (0..count).map(draft).collect(),
        }
    }

    fn trend(kind: TrendKind, title: &str) -> RankedTrend {
        RankedTrend {
            trend: Trend {
                id: TrendId::generate(&SeededEntropy::for_tests(7)),
                platform: Platform::TikTok,
                kind,
                title: title.to_owned(),
                metric: 100_000,
                observed_at: at("2026-08-12T09:00:00Z"),
            },
            score: 90,
            age_days: 0,
        }
    }

    #[tokio::test]
    async fn a_batch_comes_back_with_a_valid_deck_on_every_suggestion() {
        // Composition happens here so an invalid deck cannot reach the database.
        let brand = brand();
        let angles = ranked();
        let chat = crate::fixtures::chat();
        chat.push_json_from(ChatTask::CaptionBatch, &batch(5));
        let out = generate(&chat, &SuggestionRequest::new(5, &brand, &angles))
            .await
            .expect("batch");

        assert_eq!(out.len(), 5);
        for suggestion in &out {
            suggestion
                .deck
                .validate()
                .expect("every suggestion carries a renderable deck");
            assert!(!suggestion.caption.is_empty());
            assert!(!suggestion.why.is_empty());
            assert!(!suggestion.angle.is_empty());
            assert_eq!(suggestion.deck.ratio, suggestion.format.default_ratio());
        }
        assert_eq!(
            crate::fixtures::calls_for(&chat, ChatTask::CaptionBatch),
            1,
            "a batch is one model call, not one per item"
        );
        // And exactly one review of the batch, for the same reason: a gate priced per suggestion
        // is one somebody proposes running on a sample.
        assert_eq!(
            crate::fixtures::calls_for(&chat, ChatTask::SafetyReview),
            1,
            "a batch is one review, not one per item"
        );
        assert!(out.iter().all(|s| !s.is_withheld()));
    }

    #[test]
    fn a_hashtag_is_reviewed_because_a_hashtag_is_published() {
        // The gate must review the hashtags too: `post_body` publishes them.
        let brand = brand();
        let angles = ranked();
        let slots = plan_slots(&SuggestionRequest::new(1, &brand, &angles)).expect("plan");
        let mut item = draft(0);
        item.hashtags = vec!["#founders".to_owned(), "#VapeLife".to_owned()];

        let out = assemble(
            &SuggestionRequest::new(1, &brand, &angles),
            &slots,
            vec![item],
        )
        .expect("assembled");
        let review = &out[0].review;
        assert!(
            review.is_withheld(),
            "a restricted category in a tag passed the gate: {review:?}"
        );
        assert_eq!(
            review.withholding().map(|finding| finding.rule),
            Some(looptake_core::SafetyRule::PlatformPolicy)
        );
        // And the tag really is published, which is what makes the above matter.
        assert!(out[0].post_body().contains("#VapeLife"));
    }

    #[test]
    fn a_hashtag_is_split_into_the_words_the_rubric_reads() {
        // A tag folds to one token otherwise, and most of the rubric's markers are multi-word on
        // purpose — so `#FDAApproved` would match nothing at all.
        assert_eq!(hashtag_words("#FDAApproved"), "FDA Approved");
        assert_eq!(hashtag_words("#vapeLife"), "vape Life");
        assert_eq!(hashtag_words("#no_side_effects"), "no side effects");
        assert_eq!(hashtag_words("#soc2"), "soc 2");
        assert_eq!(hashtag_words("#founders"), "founders");
        // Stated limitation: an already-flat lower-case tag has no boundary to recover.
        assert_eq!(hashtag_words("#fdaapproved"), "fdaapproved");
    }

    #[test]
    fn a_year_in_a_hashtag_is_not_an_ungrounded_claim() {
        // The number check skips tags: `#2026goals` is a year, not a claim.
        let brand = brand();
        let angles = ranked();
        let slots = plan_slots(&SuggestionRequest::new(1, &brand, &angles)).expect("plan");
        let mut item = draft(0);
        item.hashtags = vec!["#2026goals".to_owned(), "#top10".to_owned()];
        let out = assemble(
            &SuggestionRequest::new(1, &brand, &angles),
            &slots,
            vec![item],
        )
        .expect("a year in a tag must not fail the batch");
        assert!(!out[0].is_withheld());
    }

    #[test]
    fn only_the_brand_fields_something_verified_can_clear_a_number() {
        // Only verified fields (`value_props`, angle `proof`) clear a claim; other brand fields are
        // unverified model prose.
        let mut brand = brand();
        brand.identity =
            "Looptake is trusted by 4,000 teams and 92% of them post daily.".to_owned();
        brand.keywords.push("15 minute setup".to_owned());
        brand.content_angles[0].premise = "Founders lose 20 hours a month to marketing.".to_owned();

        let evidence = evidence_numbers(&brand, &[]);
        for invented in ["4000", "92", "15", "20"] {
            assert!(
                !evidence.contains(invented),
                "`{invented}` came from a field nothing verified: {evidence:?}"
            );
        }
        // The grounded fields still clear their own figures.
        assert!(evidence.contains("30"), "{evidence:?}"); // a value prop
        assert!(evidence.contains("4"), "{evidence:?}"); // "under four minutes", spelled

        // And the whole way through: a hook restating the invented figure is refused.
        let angles = ranked();
        let slots = plan_slots(&SuggestionRequest::new(1, &brand, &angles)).expect("plan");
        let mut item = draft(0);
        item.hook = "Trusted by 4,000 teams already".to_owned();
        assert!(matches!(
            assemble(
                &SuggestionRequest::new(1, &brand, &angles),
                &slots,
                vec![item]
            ),
            Err(AgentError::UngroundedClaim { .. })
        ));
    }

    #[test]
    fn a_trend_title_is_not_evidence_for_a_number_about_this_product() {
        // Trend titles are not evidence for this product.
        let brand = brand();
        let angles = ranked();
        let trends = vec![trend(TrendKind::Format, "how I made $12k in 45 days")];
        let request = SuggestionRequest::new(3, &brand, &angles).trends(&trends);

        let evidence = numeric_evidence(&request);
        assert!(!evidence.contains("12"), "{evidence:?}");
        assert!(!evidence.contains("45"), "{evidence:?}");
        // The customer's own instruction is evidence.
        let told = SuggestionRequest::new(3, &brand, &angles)
            .trends(&trends)
            .prompt("we crossed 45 customers this week");
        assert!(numeric_evidence(&told).contains("45"));
    }

    #[test]
    fn an_unforced_batch_of_three_covers_all_three_turbo_formats() {
        // A customer opening ten suggestions that are all walls of text concludes the product has
        // one format.
        let brand = brand();
        let angles = ranked();
        let slots = plan_slots(&SuggestionRequest::new(3, &brand, &angles)).expect("plan");
        let formats: BTreeSet<Format> = slots.iter().map(|slot| slot.format).collect();
        assert_eq!(formats, Format::TURBO.into_iter().collect::<BTreeSet<_>>());
    }

    #[test]
    fn an_unforced_batch_never_proposes_a_format_that_would_use_the_budget() {
        // Generating is free; rendering a Studio format is not, so defaults are Turbo only.
        let brand = brand();
        let angles = ranked();
        let slots = plan_slots(&SuggestionRequest::new(MAX_BATCH, &brand, &angles)).expect("plan");
        assert!(slots.iter().all(|slot| slot.format.is_turbo()), "{slots:?}");
    }

    #[test]
    fn a_forced_format_is_used_for_every_slot() {
        let brand = brand();
        let angles = ranked();
        let request = SuggestionRequest::new(4, &brand, &angles).format(Format::TalkingHead);
        let slots = plan_slots(&request).expect("plan");
        assert!(slots.iter().all(|slot| slot.format == Format::TalkingHead));
    }

    #[test]
    fn angles_are_dealt_round_robin_so_one_angle_does_not_take_the_whole_batch() {
        // A model given five angles and asked for five suggestions writes five variations on the
        // first one.
        let brand = brand();
        let angles = ranked();
        assert_eq!(angles.len(), 2);
        let slots = plan_slots(&SuggestionRequest::new(4, &brand, &angles)).expect("plan");
        let titles: Vec<&str> = slots.iter().map(|slot| slot.angle.title.as_str()).collect();
        assert_eq!(titles[0], titles[2]);
        assert_ne!(titles[0], titles[1]);
    }

    #[test]
    fn one_slot_in_three_remixes_a_trend_and_the_rest_do_not() {
        // A feed that chases every trend has no identity; one that never joins a trend is invisible.
        let brand = brand();
        let angles = ranked();
        let trends = vec![
            trend(TrendKind::Sound, "a quiet piano loop"),
            trend(TrendKind::Format, "text-first cold open"),
        ];
        let request = SuggestionRequest::new(7, &brand, &angles).trends(&trends);
        let slots = plan_slots(&request).expect("plan");
        let remixes: Vec<usize> = slots
            .iter()
            .filter(|slot| slot.remix.is_some())
            .map(|slot| slot.index)
            .collect();
        assert_eq!(
            remixes,
            vec![0, 3],
            "two trends offered, two slots take one"
        );
        assert!(
            slots[0]
                .remix
                .as_ref()
                .is_some_and(|r| r.trend_title == "a quiet piano loop")
        );
    }

    #[tokio::test]
    async fn two_suggestions_that_open_the_same_way_are_refused_rather_than_deduplicated() {
        // A customer who asked for five and silently receives four has been short-changed by a rule
        // they cannot see; one who receives an error retries and gets five.
        let brand = brand();
        let angles = ranked();
        let mut reply = batch(3);
        // Same `hook_key` as slot 0 (`homepage already wrote 30`), different string.
        reply.items[2].hook = "Your homepage already wrote 30 emails this morning".to_owned();
        let chat = crate::fixtures::chat();
        chat.push_json_from(ChatTask::CaptionBatch, &reply);

        let error = generate(&chat, &SuggestionRequest::new(3, &brand, &angles))
            .await
            .expect_err("must refuse");
        assert!(
            matches!(error, AgentError::DuplicateHook { .. }),
            "{error:?}"
        );
        assert!(error.is_retriable());
    }

    #[tokio::test]
    async fn a_hook_already_used_elsewhere_in_the_plan_is_refused() {
        // What stops an automation repeating itself across the chunk boundary, where a per-batch
        // check sees nothing wrong.
        let brand = brand();
        let angles = ranked();
        let used = vec![HOOKS[0].to_owned()];
        let chat = crate::fixtures::chat();
        chat.push_json_from(ChatTask::CaptionBatch, &batch(2));
        let request = SuggestionRequest::new(2, &brand, &angles).avoid_hooks(&used);
        assert!(matches!(
            generate(&chat, &request).await,
            Err(AgentError::DuplicateHook { .. })
        ));
    }

    #[tokio::test]
    async fn a_fabricated_statistic_takes_the_whole_batch_down() {
        // The worst failure this product has. "Trusted by 4,000 teams" reads exactly like something
        // the site said, and it publishes under the customer's logo with nobody in the loop.
        let brand = brand();
        let angles = ranked();
        let mut reply = batch(2);
        reply.items[1].lines[0].text = "Trusted by 4,000 marketing teams.".to_owned();
        let chat = crate::fixtures::chat();
        chat.push_json_from(ChatTask::CaptionBatch, &reply);

        let error = generate(&chat, &SuggestionRequest::new(2, &brand, &angles))
            .await
            .expect_err("must refuse");
        match error {
            AgentError::UngroundedClaim { claim } => assert!(claim.contains("4,000"), "{claim}"),
            other => panic!("expected an ungrounded claim, got {other:?}"),
        }
    }

    #[tokio::test]
    async fn a_number_the_site_spells_out_grounds_the_digit_the_house_style_asks_for() {
        // The house style says put a digit in it. Without the spelled-number table, every correctly
        // rewritten claim would fail the grounding check and the two rules would contradict.
        let brand = brand();
        let angles = ranked();
        let mut reply = batch(1);
        reply.items[0].lines[0].text = "Setup takes 4 minutes.".to_owned();
        let chat = crate::fixtures::chat();
        chat.push_json_from(ChatTask::CaptionBatch, &reply);
        let out = generate(&chat, &SuggestionRequest::new(1, &brand, &angles))
            .await
            .expect("batch");
        assert!(out[0].lines[0].text.contains("4 minutes"));
    }

    #[tokio::test]
    async fn a_count_that_describes_the_video_itself_needs_no_evidence() {
        // `3 things` over three cards describes the video, not the product.
        let brand = brand();
        let angles = ranked();
        let mut reply = batch(1);
        reply.items[0].hook = "3 things your website already wrote".to_owned();
        let chat = crate::fixtures::chat();
        chat.push_json_from(ChatTask::CaptionBatch, &reply);
        let out = generate(&chat, &SuggestionRequest::new(1, &brand, &angles))
            .await
            .expect("batch");
        assert_eq!(out[0].caption, "3 things your website already wrote");
    }

    #[tokio::test]
    async fn a_number_from_the_customers_own_prompt_is_evidence() {
        let brand = brand();
        let angles = ranked();
        let mut reply = batch(1);
        reply.items[0].lines[0].text = "The 2026 launch is next week.".to_owned();
        let chat = crate::fixtures::chat();
        chat.push_json_from(ChatTask::CaptionBatch, &reply);
        let request =
            SuggestionRequest::new(1, &brand, &angles).prompt("Talk about our 2026 launch week.");
        assert!(generate(&chat, &request).await.is_ok());
    }

    #[tokio::test]
    async fn a_forced_format_asks_for_exactly_the_beats_its_layout_can_show() {
        // The schema comes from `layout::lines_wanted`, so a grid is asked for four beats.
        let brand = brand();
        let angles = ranked();
        let request = SuggestionRequest::new(2, &brand, &angles).format(Format::Grid2x2);
        let slots = plan_slots(&request).expect("plan");
        let built = SuggestionBatchPrompt::new(&request, &slots).request();
        let lines = &schema_of(&built)["properties"]["items"]["items"]["properties"]["lines"];
        assert_eq!(lines["minItems"], 4);
        assert_eq!(lines["maxItems"], 4);

        let mut reply = batch(2);
        for item in &mut reply.items {
            item.lines = (1..=4)
                .map(|index| {
                    Line::new(
                        format!("Pane number {index}"),
                        format!("The sentence that pane {index} would carry elsewhere."),
                    )
                })
                .collect();
        }
        let chat = crate::fixtures::chat();
        chat.push_json_from(ChatTask::CaptionBatch, &reply);

        let out = generate(&chat, &request).await.expect("batch");
        for suggestion in &out {
            assert_eq!(suggestion.format, Format::Grid2x2);
            assert_eq!(suggestion.deck.ratio, Format::Grid2x2.default_ratio());
            suggestion.deck.validate().expect("a grid that renders");
        }
    }

    #[tokio::test]
    async fn a_green_screen_suggestion_composes_before_anybody_has_chosen_the_footage() {
        // Green screen is a third of the default mix; the clip is chosen at queue time.
        let brand = brand();
        let angles = ranked();
        let request = SuggestionRequest::new(1, &brand, &angles).format(Format::GreenScreen);
        let chat = crate::fixtures::chat();
        chat.push_json_from(ChatTask::CaptionBatch, &batch(1));

        let out = generate(&chat, &request).await.expect("batch");
        assert!(
            out[0]
                .deck
                .slides
                .iter()
                .all(|slide| slide.media == looptake_core::deck::Media::None),
            "the clip is attached later, not invented here"
        );
        out[0]
            .deck
            .validate()
            .expect("a deck awaiting its footage is still valid");
    }

    #[tokio::test]
    async fn a_reply_that_does_not_fill_every_slot_is_refused() {
        // Silently taking the first n hides a batch that is smaller than the quota unit the
        // customer spent on it.
        let brand = brand();
        let angles = ranked();
        let chat = crate::fixtures::chat();
        chat.push_json_from(ChatTask::CaptionBatch, &batch(2));
        assert!(matches!(
            generate(&chat, &SuggestionRequest::new(3, &brand, &angles)).await,
            Err(AgentError::WrongCount {
                wanted: 3,
                found: 2,
                ..
            })
        ));
    }

    #[tokio::test]
    async fn a_repeated_slot_number_is_refused_rather_than_paired_with_the_wrong_angle() {
        let brand = brand();
        let angles = ranked();
        let mut reply = batch(3);
        reply.items[2].slot = 0;
        let chat = crate::fixtures::chat();
        chat.push_json_from(ChatTask::CaptionBatch, &reply);
        assert!(matches!(
            generate(&chat, &SuggestionRequest::new(3, &brand, &angles)).await,
            Err(AgentError::WrongCount { .. })
        ));
    }

    #[tokio::test]
    async fn items_are_matched_to_slots_by_number_not_by_arrival_order() {
        // Models reorder. Trusting arrival order pairs a caption with another slot's format, which
        // reads as a working batch and is not one.
        let brand = brand();
        let angles = ranked();
        let mut reply = batch(3);
        reply.items.reverse();
        let chat = crate::fixtures::chat();
        chat.push_json_from(ChatTask::CaptionBatch, &reply);
        let out = generate(&chat, &SuggestionRequest::new(3, &brand, &angles))
            .await
            .expect("batch");
        assert_eq!(out[0].caption, HOOKS[0]);
        assert_eq!(out[0].format, format_for_slot(0));
        assert_eq!(out[2].caption, HOOKS[2]);
    }

    #[tokio::test]
    async fn a_batch_of_flat_hooks_is_refused_by_the_scorer_we_publish() {
        // A pipeline that ships batches its own public tool calls unpublishable is indefensible the
        // first time somebody pastes one of our captions into it.
        let brand = brand();
        let angles = ranked();
        let mut reply = batch(2);
        for item in &mut reply.items {
            item.hook = "We are excited to announce our innovative new solution".to_owned();
        }
        reply.items[1].hook = "We announce a seamless revolutionary platform".to_owned();
        let chat = crate::fixtures::chat();
        chat.push_json_from(ChatTask::CaptionBatch, &reply);

        let error = generate(&chat, &SuggestionRequest::new(2, &brand, &angles))
            .await
            .expect_err("must refuse");
        match error {
            AgentError::WeakBatch { average, floor } => {
                assert!(average < floor, "{average} vs {floor}");
                assert_eq!(floor, FAIR_FLOOR);
            }
            other => panic!("expected a weak batch, got {other:?}"),
        }
    }

    #[tokio::test]
    async fn a_caption_too_long_for_the_tightest_platform_is_trimmed_rather_than_rejected() {
        // One caption for all three, so the strictest limit applies.
        let brand = brand();
        let angles = ranked();
        let mut reply = batch(1);
        reply.items[0].post_caption = "word ".repeat(700);
        let chat = crate::fixtures::chat();
        chat.push_json_from(ChatTask::CaptionBatch, &reply);
        let out = generate(&chat, &SuggestionRequest::new(1, &brand, &angles))
            .await
            .expect("batch");

        let body = out[0].post_body();
        for platform in Platform::ALL {
            platform
                .validate_caption(&body)
                .unwrap_or_else(|err| panic!("{platform}: {err}"));
        }
        assert!(
            body.contains('\u{2026}'),
            "a cut caption must say it was cut"
        );
    }

    #[test]
    fn hashtags_are_normalised_deduplicated_and_capped_at_the_tightest_limit() {
        // YouTube stops indexing after fifteen and treats more as spam; Instagram rejects the post
        // outright at thirty-one.
        let raw: Vec<String> = (0..25).map(|i| format!("#Tag{i}")).collect();
        let (_, tags) = fit_post("body", &raw, &Platform::NETWORKS).expect("fit");
        assert_eq!(tags.len(), 15, "YouTube is the tightest of the three");
        assert!(tags.iter().all(|tag| tag.starts_with('#')));

        let (_, deduped) = fit_post(
            "body",
            &[
                "founders".to_owned(),
                "#Founders".to_owned(),
                "  ".to_owned(),
                "a b".to_owned(),
            ],
            &[Platform::TikTok],
        )
        .expect("fit");
        assert_eq!(deduped, vec!["#founders", "#ab"]);
    }

    #[test]
    fn hashtags_the_model_wrote_into_the_body_count_against_the_limit() {
        // The platform counts them whether or not we meant them as hashtags, and the rejection
        // arrives as a generic error that reads like a transient one.
        let body = (0..14)
            .map(|i| format!("#in{i}"))
            .collect::<Vec<_>>()
            .join(" ");
        let extra: Vec<String> = (0..10).map(|i| format!("out{i}")).collect();
        let (_, tags) = fit_post(&body, &extra, &[Platform::YouTube]).expect("fit");
        assert_eq!(
            tags.len(),
            1,
            "fourteen in the body leaves room for one more"
        );
    }

    #[test]
    fn a_control_character_never_reaches_a_platform() {
        // It survives our JSON encoding and is rejected with an error that reads transient, which
        // is then retried forever.
        let (body, _) = fit_post("hook\u{0}line\nsecond", &[], &Platform::NETWORKS).expect("fit");
        assert_eq!(body, "hookline\nsecond");
        assert_eq!(collapse("a\u{0}b   c"), "ab c");
    }

    #[test]
    fn two_hooks_that_open_alike_share_a_key_and_two_that_do_not_do_not() {
        // Word order matters for hooks, so the key is not sorted.
        assert_eq!(
            hook_key("Your website already wrote tomorrow's video"),
            hook_key("your website already wrote next week's video")
        );
        assert_ne!(
            hook_key("You already have the script"),
            hook_key("The script you already have")
        );
    }

    #[test]
    fn a_number_scan_finds_units_currencies_and_grouped_thousands() {
        let found = numbers_in("cut 4,000 posts to $12 in 40ms, up 30%, from 3 steps");
        let digits: Vec<&str> = found.iter().map(|token| token.digits.as_str()).collect();
        assert_eq!(digits, vec!["4000", "12", "40", "30", "3"]);
        assert!(found[0].is_claim(), "4,000 is a claim");
        assert!(found[1].currency && found[1].is_claim());
        assert_eq!(found[2].unit, "ms");
        assert!(found[3].percent);
        assert!(
            !found[4].is_claim(),
            "a bare 3 is an enumeration, not a measurement"
        );
    }

    #[test]
    fn a_full_stop_that_ends_a_sentence_is_not_part_of_the_number() {
        let found = numbers_in("It costs 40. Then it stops.");
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].digits, "40");
    }

    #[test]
    fn generation_is_repeatable_so_a_retry_can_be_compared_with_what_it_replaced() {
        let brand = brand();
        let angles = ranked();
        let request = SuggestionRequest::new(4, &brand, &angles);
        let first = plan_slots(&request).expect("plan");
        for _ in 0..5 {
            assert_eq!(plan_slots(&request).expect("plan"), first);
        }
    }

    #[tokio::test]
    async fn a_count_outside_the_documented_range_never_reaches_the_model() {
        let brand = brand();
        let angles = ranked();
        let chat = crate::fixtures::chat();
        for count in [0, MAX_BATCH + 1] {
            assert_eq!(
                generate(&chat, &SuggestionRequest::new(count, &brand, &angles)).await,
                Err(AgentError::Invalid("count must be between 1 and 10"))
            );
        }
        assert_eq!(chat.call_count(), 0);
    }

    #[tokio::test]
    async fn a_workspace_with_nothing_to_say_is_reported_before_a_call_is_paid_for() {
        let brand = brand();
        let chat = crate::fixtures::chat();
        assert_eq!(
            generate(&chat, &SuggestionRequest::new(3, &brand, &[])).await,
            Err(AgentError::NoAngles)
        );
        assert_eq!(chat.call_count(), 0);
    }

    #[tokio::test]
    async fn every_suggestion_carries_the_score_the_public_tool_would_give_its_hook() {
        let brand = brand();
        let angles = ranked();
        let chat = crate::fixtures::chat();
        chat.push_json_from(ChatTask::CaptionBatch, &batch(3));
        let out = generate(&chat, &SuggestionRequest::new(3, &brand, &angles))
            .await
            .expect("batch");
        for suggestion in &out {
            assert_eq!(suggestion.score, score(&suggestion.caption));
            assert_eq!(suggestion.total_score(), suggestion.score.total);
            assert!(
                suggestion.score.band() >= HookBand::Fair,
                "{:?}",
                suggestion.score
            );
        }
        assert!(mean_score(&out) >= MIN_BATCH_AVERAGE);
    }

    #[tokio::test]
    async fn the_batch_prompt_is_what_it_says_it_is() {
        let brand = brand();
        let angles = ranked();
        let trends = vec![trend(TrendKind::Sound, "a quiet piano loop")];
        let request = SuggestionRequest::new(3, &brand, &angles)
            .trends(&trends)
            .prompt("Lean on the four-minute setup.");
        let slots = plan_slots(&request).expect("plan");
        let rendered =
            crate::prompt::transcript(&SuggestionBatchPrompt::new(&request, &slots).request());
        insta::assert_snapshot!("suggestion_batch_prompt", rendered);
    }

    /// `draft(slot)` with an em dash in its post caption: one hard finding and nothing else.
    fn dashed(slot: usize) -> SuggestionDraft {
        let mut item = draft(slot);
        item.post_caption =
            "Your website is already the script \u{2014} Looptake posts it daily.".to_owned();
        item
    }

    fn items(items: Vec<SuggestionDraft>) -> SuggestionBatch {
        SuggestionBatch { items }
    }

    fn batch_calls(
        chat: &looptake_providers::FakeChatProvider,
    ) -> Vec<looptake_providers::RecordedChat> {
        chat.calls()
            .into_iter()
            .filter(|call| call.task == ChatTask::CaptionBatch)
            .collect()
    }

    #[tokio::test]
    async fn an_item_with_an_ai_tell_is_rewritten_in_one_call_and_keeps_its_slot() {
        let brand = brand();
        let angles = ranked();
        let chat = crate::fixtures::chat();
        chat.push_json_from(
            ChatTask::CaptionBatch,
            &items(vec![draft(0), dashed(1), draft(2)]),
        );
        chat.push_json_from(ChatTask::CaptionBatch, &items(vec![draft(1)]));

        let out = generate(&chat, &SuggestionRequest::new(3, &brand, &angles))
            .await
            .expect("batch");
        let hooks: Vec<&str> = out.iter().map(|item| item.caption.as_str()).collect();
        assert_eq!(hooks, HOOKS[..3], "same size, same order");
        assert_eq!(
            out[1].post_caption,
            draft(1).post_caption,
            "the rewrite is kept"
        );

        let calls = batch_calls(&chat);
        assert_eq!(calls.len(), 2, "one repair call for the whole batch");
        // The same instructions, so the rewrite is held to the same slot plan and limits.
        assert_eq!(calls[1].system, calls[0].system);
        assert_eq!(calls[1].schema.as_deref(), Some("suggestion_repair_v1"));
        let user = &calls[1].messages[0].content;
        assert!(user.starts_with(&calls[0].messages[0].content), "{user}");
        assert!(user.contains("SLOT 1 AS WRITTEN"), "{user}");
        assert!(user.contains("- hard: An em dash."), "{user}");
        assert!(
            !user.contains("SLOT 0 AS WRITTEN"),
            "only failing items go back: {user}"
        );
        assert!(user.contains(&format!("- {}", HOOKS[2])), "{user}");

        // The model half of the safety gate reads the copy that ships, not the copy it replaced.
        let review = chat.call_for(ChatTask::SafetyReview).expect("review");
        let reviewed = &review.messages[0].content;
        assert!(reviewed.contains(&draft(1).post_caption), "{reviewed}");
        assert!(!reviewed.contains(&dashed(1).post_caption), "{reviewed}");
    }

    #[tokio::test]
    async fn the_call_to_action_closes_the_deck_and_is_checked_and_repaired_like_the_copy() {
        let brand = brand();
        let angles = ranked();
        let chat = crate::fixtures::chat();
        let mut tell = draft(1);
        tell.cta = "Follow \u{2014} tomorrow's video writes itself".to_owned();
        let mut blank = draft(2);
        blank.cta = "   ".to_owned();
        chat.push_json_from(
            ChatTask::CaptionBatch,
            &items(vec![draft(0), tell.clone(), blank]),
        );
        chat.push_json_from(ChatTask::CaptionBatch, &items(vec![draft(1)]));

        let out = generate(&chat, &SuggestionRequest::new(3, &brand, &angles))
            .await
            .expect("batch");
        let cta = draft(0).cta;
        assert_eq!(out[0].cta.as_deref(), Some(cta.as_str()));
        let end = out[0].deck.slides.last().expect("slides");
        assert_eq!(end.boxes[0].id, looptake_render::compose::CTA_BOX_ID);
        assert_eq!(end.boxes[0].text.replace('\n', " "), cta);
        assert_eq!(
            out[1].cta.as_deref(),
            Some(cta.as_str()),
            "the rewrite is kept"
        );
        assert_eq!(out[2].cta, None, "a blank action is none");
        assert!(
            out[2]
                .deck
                .slides
                .iter()
                .flat_map(|s| &s.boxes)
                .all(|b| b.id != looptake_render::compose::CTA_BOX_ID)
        );

        let calls = batch_calls(&chat);
        assert_eq!(calls.len(), 2, "the em dash in the action went back");
        let user = &calls[1].messages[0].content;
        assert!(user.contains(&format!("- cta: {}", tell.cta)), "{user}");
        assert!(user.contains("- hard: An em dash."), "{user}");
        let review = chat.call_for(ChatTask::SafetyReview).expect("review");
        assert!(
            review.messages[0].content.contains(&cta),
            "the gate reads the end card"
        );

        // The end card is checked for numbers like everything else on screen.
        let mut invented = draft(0);
        invented.cta = "Join 4,000 teams today".to_owned();
        let slots = plan_slots(&SuggestionRequest::new(1, &brand, &angles)).expect("slots");
        assert!(matches!(
            assemble(
                &SuggestionRequest::new(1, &brand, &angles),
                &slots,
                vec![invented]
            ),
            Err(AgentError::UngroundedClaim { .. })
        ));
        // One too long for the end card is dropped, not the batch.
        let mut long = draft(0);
        long.cta = "Follow us for the rest of the routine and every other routine too".to_owned();
        let kept = assemble(
            &SuggestionRequest::new(1, &brand, &angles),
            &slots,
            vec![long],
        )
        .expect("the batch survives its end card");
        assert_eq!(kept[0].cta, None);
    }

    #[tokio::test]
    async fn a_rewrite_that_fails_a_gate_the_original_passed_is_dropped() {
        // A rewrite meets the batch's own checks again. One that fails any of them leaves its item
        // as written, and the batch still ships whole.
        let brand = brand();
        let angles = ranked();
        let original = items(vec![dashed(0), dashed(1), dashed(2)]);
        let chat = crate::fixtures::chat();
        chat.push_json_from(ChatTask::CaptionBatch, &original);

        let mut invented = draft(0);
        invented.hook = "Trusted by 4,000 teams who never open an editor".to_owned();
        let mut repeated = draft(1);
        repeated.hook = HOOKS[2].to_owned();
        let mut unsafe_claim = draft(2);
        unsafe_claim.hook = "The only SOC 2 certified way to post daily".to_owned();
        chat.push_json_from(
            ChatTask::CaptionBatch,
            &items(vec![invented, repeated, unsafe_claim]),
        );

        let out = generate(&chat, &SuggestionRequest::new(3, &brand, &angles))
            .await
            .expect("the batch as written still ships");
        assert_eq!(out.len(), 3);
        for (suggestion, item) in out.iter().zip(&original.items) {
            assert_eq!(suggestion.caption, item.hook);
            assert_eq!(suggestion.post_caption, item.post_caption);
        }
        assert!(out.iter().all(|suggestion| !suggestion.is_withheld()));
        assert_eq!(batch_calls(&chat).len(), 2);
    }

    #[tokio::test]
    async fn a_failed_or_unusable_repair_keeps_the_batch_as_written() {
        let brand = brand();
        let angles = ranked();
        for case in 0..4 {
            let chat = crate::fixtures::chat();
            chat.push_json_from(ChatTask::CaptionBatch, &items(vec![draft(0), dashed(1)]));
            match case {
                0 => chat.push_json_error(ChatTask::CaptionBatch, crate::fixtures::overloaded()),
                1 => chat.push_json(ChatTask::CaptionBatch, serde_json::json!({"items": 1})),
                // Slot 0 passed and was not sent.
                2 => chat.push_json_from(ChatTask::CaptionBatch, &items(vec![draft(0)])),
                _ => chat.push_json_from(ChatTask::CaptionBatch, &items(vec![draft(1), draft(1)])),
            }

            let out = generate(&chat, &SuggestionRequest::new(2, &brand, &angles))
                .await
                .expect("a repair never fails the batch");
            assert_eq!(out.len(), 2, "case {case}");
            assert_eq!(out[0].post_caption, draft(0).post_caption, "case {case}");
            assert_eq!(out[1].post_caption, dashed(1).post_caption, "case {case}");
            assert_eq!(batch_calls(&chat).len(), 2, "case {case}");
        }
    }

    #[tokio::test]
    async fn a_clean_batch_or_a_word_the_customer_asked_for_costs_no_repair() {
        let brand = brand();
        let angles = ranked();
        let mut item = draft(0);
        item.post_caption = "Your seamless checkout is already the script.".to_owned();

        let chat = crate::fixtures::chat();
        chat.push_json_from(ChatTask::CaptionBatch, &items(vec![item.clone()]));
        let request =
            SuggestionRequest::new(1, &brand, &angles).prompt("Show off our seamless checkout");
        let out = generate(&chat, &request).await.expect("batch");
        assert_eq!(out[0].post_caption, item.post_caption);
        assert_eq!(batch_calls(&chat).len(), 1);

        // Without the instruction the same word is a tell.
        let chat = crate::fixtures::chat();
        chat.push_json_from(ChatTask::CaptionBatch, &items(vec![item]));
        chat.push_json_from(ChatTask::CaptionBatch, &items(vec![draft(0)]));
        generate(&chat, &SuggestionRequest::new(1, &brand, &angles))
            .await
            .expect("batch");
        assert_eq!(batch_calls(&chat).len(), 2);
    }

    #[tokio::test]
    async fn the_hashtags_and_the_review_note_are_not_checked_as_copy() {
        // A tag is a search term, not a sentence, and `why` is for the review screen. Neither is
        // rewritten for the voice rules.
        let brand = brand();
        let angles = ranked();
        let mut item = draft(0);
        item.hashtags = vec!["gamechanger".to_owned()];
        item.why = "It names the viewer's own page \u{2014} and withholds the rest.".to_owned();
        let chat = crate::fixtures::chat();
        chat.push_json_from(ChatTask::CaptionBatch, &items(vec![item]));
        let out = generate(&chat, &SuggestionRequest::new(1, &brand, &angles))
            .await
            .expect("batch");
        assert_eq!(out[0].hashtags, vec!["#gamechanger".to_owned()]);
        assert_eq!(batch_calls(&chat).len(), 1);
    }

    #[tokio::test]
    async fn the_repair_call_is_metered_like_the_batch() {
        // Language-model features bill what a `Metered` wrapper adds up, so a repair made around
        // the meter would be free to the customer and paid by us.
        let brand = brand();
        let angles = ranked();
        let chat = crate::fixtures::chat();
        chat.push_json_from(ChatTask::CaptionBatch, &items(vec![dashed(0)]));
        chat.push_json_from(ChatTask::CaptionBatch, &items(vec![draft(0)]));
        let meter = looptake_providers::Metered::new(&chat);

        generate(&meter, &SuggestionRequest::new(1, &brand, &angles))
            .await
            .expect("batch");
        assert_eq!(
            meter.calls(),
            3,
            "the batch, the repair and one safety review"
        );
        assert!(
            (meter.spent_usd() - 3.0 * looptake_providers::FAKE_CALL_USD).abs() < 1e-9,
            "{}",
            meter.spent_usd()
        );
    }

    #[test]
    fn the_repair_prompt_is_what_it_says_it_is() {
        let brand = brand();
        let angles = ranked();
        let request = SuggestionRequest::new(3, &brand, &angles);
        let slots = plan_slots(&request).expect("plan");
        let batch = assemble(&request, &slots, vec![draft(0), dashed(1), draft(2)]).expect("built");
        let text: Vec<&str> = batch
            .iter()
            .flat_map(Suggestion::shown)
            .map(|piece| piece.text)
            .collect();
        let language = Language::of(&text.join(" "));
        let lints: Vec<Lint> = batch
            .iter()
            .map(|item| item.lint(language, &own_words(&request)))
            .collect();
        let failing = repair::failing(&lints);
        assert_eq!(failing, vec![1]);

        let base = SuggestionBatchPrompt::new(&request, &slots);
        let fix = SuggestionRepairPrompt::new(&base, &slots, &batch, &lints, &failing);
        assert_eq!(fix.asked(), vec![(1, 1)]);
        let built = fix.request();
        let first = base.request();
        assert_eq!(built.system, first.system);
        assert_eq!(built.task, ChatTask::CaptionBatch);
        let schema = schema_of(&built);
        assert_eq!(schema["properties"]["items"]["minItems"], 1);
        assert_eq!(
            schema["properties"]["items"]["items"]["properties"]["slot"]["enum"],
            serde_json::json!([1])
        );
        assert_eq!(
            schema["properties"]["items"]["items"]["properties"]["lines"],
            schema_of(&first)["properties"]["items"]["items"]["properties"]["lines"],
            "a rewrite is held to the batch's layout"
        );
        let added = built.messages[0]
            .content
            .strip_prefix(&first.messages[0].content)
            .expect("the repair extends the batch prompt");
        insta::assert_snapshot!("suggestion_repair_added", added);
    }

    #[test]
    fn the_prompt_carries_the_safety_rules_and_the_real_platform_limits() {
        // The snapshot would also catch this, but as "the snapshot changed" rather than as "the
        // safety rule is gone".
        let brand = brand();
        let angles = ranked();
        let request = SuggestionRequest::new(2, &brand, &angles).platforms(&[Platform::YouTube]);
        let slots = plan_slots(&request).expect("plan");
        let built = SuggestionBatchPrompt::new(&request, &slots).request();
        assert!(system_of(&built).contains(GROUNDING_RULE));
        assert!(system_of(&built).contains("Ban list"));
        assert!(
            built.messages[0].content.contains("5000 UTF-16 units"),
            "{}",
            built.messages[0].content
        );
        assert!(built.messages[0].content.contains("At most 15 hashtags"));
        assert_eq!(schema_of(&built)["properties"]["items"]["minItems"], 2);
        assert_eq!(
            schema_of(&built)["properties"]["items"]["items"]["properties"]["slot"]["maximum"],
            1
        );
    }
}
