//! A/B hook variants: the same video, opened several different ways.
//!
//! `POST /generations/{id}/variants`: one suggestion in, two to [`MAX_VARIANTS`] out, each with a
//! rewritten hook and an otherwise identical deck (timeline and durations included), so a result
//! measures the writing only. Variants pass the same number, duplicate, deck and brand-safety
//! checks as the original; only the original's gate-cleared copy counts as evidence.
//!
//! Every arm's hook then gets [`check_copy`]. The arms with a hard finding go back in one more call
//! (`HookVariantsRepairPrompt`) and each rewrite that passes the same checks and reads better
//! replaces its arm (`crate::repair`); the test keeps its arm count and order.

use looptake_core::deck::Deck;
use looptake_core::{BrandContext, Format};
use looptake_render::compose::HOOK_BOX_ID;
use serde_json::Value;

use crate::error::{AgentError, clip};
use crate::grounding::normalise;
use crate::hooks::{HookScore, score};
use crate::prompt::{GROUNDING_RULE, HOUSE_STYLE, Prompt, ask, list, object, text};
use crate::repair::{self, Grade};
use crate::safety::{BrandSupport, ReviewItem, merge_into, screen, second_opinion};
use crate::scripts::lint::{Field, Language, Lint, OwnWords, Shown, check_copy};
use crate::suggest::{Suggestion, evidence_numbers, ungrounded_number};
use looptake_core::{ChatTask, SafetyReview};
use looptake_providers::ChatProvider;

/// The most variants one call produces. More arms split the traffic too thin to separate them.
pub const MAX_VARIANTS: usize = 5;

/// The fewest variants worth generating. One "variant" is a rewrite, not a test.
pub const MIN_VARIANTS: usize = 2;

/// One alternative opening.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Variant {
    /// The rewritten hook. This is the only thing that differs from the original.
    pub caption: String,
    /// What hypothesis this arm tests, for the results screen.
    pub tests: String,
    /// The hook score of the rewrite.
    pub score: HookScore,
    /// The original deck with only its hook box changed.
    pub deck: Deck,
    /// What the brand-safety gate found in the rewrite. Per arm, so one bad arm does not withhold
    /// the others.
    pub review: SafetyReview,
}

impl Variant {
    /// The 0–100 stored on the generation row.
    #[must_use]
    pub const fn total_score(&self) -> u8 {
        self.score.total
    }

    /// Whether the brand-safety gate bars this arm from being accepted.
    #[must_use]
    pub const fn is_withheld(&self) -> bool {
        self.review.is_withheld()
    }

    /// The copy the safety gate reads for this arm: only the rewritten hook. The rest is the
    /// original's and was reviewed already; re-reviewing would repeat its findings per arm.
    #[must_use]
    pub fn review_item(&self) -> ReviewItem {
        ReviewItem::new([self.caption.clone()])
    }

    /// What [`check_copy`] finds in the rewritten hook, the only copy an arm adds. Not `tests`,
    /// which is for the results screen and never published.
    fn lint(&self, language: Language, own: &OwnWords) -> Lint {
        let hook = Shown {
            field: Field::Sentences,
            text: &self.caption,
        };
        check_copy(&[hook], language, own)
    }
}

/// Swap the text of the box every layout reserves for the hook. The timeline is untouched.
/// Re-validates, because the deck may come from a client-edited database column.
///
/// # Errors
///
/// [`AgentError::Invalid`] if the replacement is blank, [`AgentError::NoHookBox`] if the deck has no
/// box under [`HOOK_BOX_ID`] (not composed by [`looptake_render::compose`]), or
/// [`AgentError::Deck`] if the result does not validate.
pub fn replace_hook(deck: &Deck, hook: &str) -> Result<Deck, AgentError> {
    let hook = hook.split_whitespace().collect::<Vec<_>>().join(" ");
    if hook.is_empty() {
        return Err(AgentError::Invalid("a variant needs a hook"));
    }

    let mut out = deck.clone();
    let mut replaced = false;
    for slide in &mut out.slides {
        for text_box in &mut slide.boxes {
            if text_box.id == HOOK_BOX_ID {
                text_box.text.clone_from(&hook);
                replaced = true;
            }
        }
    }
    if !replaced {
        return Err(AgentError::NoHookBox);
    }
    out.validate()?;
    Ok(out)
}

/// Write `count` alternative hooks for one suggestion.
///
/// One [`ChatTask::HookVariants`] call writes the arms, one more repairs them when an arm has a
/// hard [`check_copy`] finding (`repair_arms`), and one [`ChatTask::SafetyReview`] call reviews the
/// result. All go through `chat`, so a caller that wraps it in a
/// [`looptake_providers::Metered`] bills the repair too. The repair call never fails the request.
///
/// # Errors
///
/// [`AgentError::Invalid`] if `count` is outside [`MIN_VARIANTS`]..=[`MAX_VARIANTS`],
/// [`AgentError::Provider`] or [`AgentError::Schema`] from the model, [`AgentError::WrongCount`] if the
/// reply is the wrong length, [`AgentError::DuplicateHook`] if a variant repeats the original or
/// another variant, [`AgentError::UngroundedClaim`] if one invents a figure, or
/// [`AgentError::NoHookBox`] if the suggestion's deck has no hook to replace.
pub async fn generate_variants(
    chat: &dyn ChatProvider,
    brand: &BrandContext,
    suggestion: &Suggestion,
    count: usize,
) -> Result<Vec<Variant>, AgentError> {
    if !(MIN_VARIANTS..=MAX_VARIANTS).contains(&count) {
        return Err(AgentError::Invalid("variants must be between 2 and 5"));
    }
    // Checked before the call, so no model call is paid for a deck that cannot take a variant.
    if !has_hook_box(&suggestion.deck) {
        return Err(AgentError::NoHookBox);
    }

    let prompt = HookVariantsPrompt::new(brand, suggestion, count);
    let mut drafts = ask(chat, &prompt).await?.variants;
    let mut out = assemble(brand, suggestion, count, drafts.clone())?;
    repair_arms(chat, brand, suggestion, &prompt, &mut drafts, &mut out).await;

    // As `crate::suggest::generate_for_slots`: `assemble` ran the deterministic half, this adds the
    // model's, and a failure here fails the call rather than returning arms nothing reviewed.
    let items: Vec<ReviewItem> = out.iter().map(Variant::review_item).collect();
    let extra = second_opinion(chat, &support_for(brand, suggestion), &items).await?;
    let mut reviews: Vec<SafetyReview> = out
        .iter_mut()
        .map(|variant| std::mem::take(&mut variant.review))
        .collect();
    merge_into(&mut reviews, extra);
    for (variant, review) in out.iter_mut().zip(reviews) {
        variant.review = review;
    }
    Ok(out)
}

/// Send every arm with a hard [`check_copy`] finding back in one call, and keep each rewrite that
/// still differs from the original and from every other arm and reads better ([`crate::repair`]).
///
/// No call when nothing failed. Never fails the request: the arms in hand already passed every
/// gate, so a provider error or an unusable reply keeps them. `drafts[i]` is what `out[i]` was
/// built from.
async fn repair_arms(
    chat: &dyn ChatProvider,
    brand: &BrandContext,
    suggestion: &Suggestion,
    prompt: &HookVariantsPrompt,
    drafts: &mut [VariantDraft],
    out: &mut Vec<Variant>,
) {
    let own = OwnWords::of(brand);
    // The original's copy is in the arms' language and long enough to read it from.
    let text: Vec<&str> = suggestion
        .shown()
        .into_iter()
        .map(|piece| piece.text)
        .chain(out.iter().map(|variant| variant.caption.as_str()))
        .collect();
    let language = Language::of(&text.join(" "));
    let lints: Vec<Lint> = out
        .iter()
        .map(|variant| variant.lint(language, &own))
        .collect();
    let failing = repair::failing(&lints);
    if failing.is_empty() {
        return;
    }

    let fix = HookVariantsRepairPrompt::new(prompt, out, &lints, &failing);
    let asked = fix.asked();
    let reply = match ask(chat, &fix).await {
        Ok(reply) => reply,
        Err(error) => {
            tracing::warn!(%error, "a hook variant repair failed; keeping the arms as written");
            return;
        }
    };
    let rewrites = reply.variants.into_iter().map(|arm| {
        let draft = VariantDraft {
            hook: arm.hook,
            tests: arm.tests,
        };
        (arm.arm, draft)
    });
    let Some(rewrites) = repair::matched(rewrites, &asked) else {
        tracing::warn!("a hook variant repair named an arm it was not sent, or one twice");
        return;
    };
    let count = drafts.len();
    let kept = repair::keep_better(
        drafts,
        out,
        rewrites,
        |trial| assemble(brand, suggestion, count, trial),
        |variant| Grade {
            lint: variant.lint(language, &own),
            verdict: variant.review.verdict(),
        },
    );
    tracing::info!(failing = failing.len(), kept, "hook variant copy repair");
}

/// What a variant of `suggestion` may stand behind: the brand, plus the parts of the suggestion the
/// gate cleared.
///
/// A withheld suggestion contributes nothing; one with findings contributes only unquoted lines.
/// Otherwise a blocked claim becomes evidence for its own rewrites. The verdict is recomputed here
/// (brand only) and merged with the caller's, because callers may carry `SafetyReview::passed()`.
/// [`SafetyReview::merged`] only adds, so a real caller review can only make this stricter.
fn support_for(brand: &BrandContext, suggestion: &Suggestion) -> BrandSupport {
    BrandSupport::new(brand, &vouched_copy(brand, suggestion))
}

/// The original's own lines that the gate looked at and did not object to. One list for both
/// [`support_for`] (claims) and [`crate::suggest::evidence_numbers`] (numbers).
fn vouched_copy<'a>(brand: &BrandContext, suggestion: &'a Suggestion) -> Vec<&'a str> {
    let review = screen(&BrandSupport::new(brand, &[]), &suggestion.review_item())
        .merged(suggestion.review.clone());
    if review.is_withheld() {
        return Vec::new();
    }
    let mut extra: Vec<&str> = vec![
        suggestion.caption.as_str(),
        suggestion.post_caption.as_str(),
    ];
    extra.extend(
        suggestion
            .lines
            .iter()
            .flat_map(|line| [line.label.as_str(), line.text.as_str()]),
    );
    extra.retain(|line| !objected_to(&review, line));
    extra
}

/// Whether any finding on `review` is about `line`. Containment both ways: [`crate::safety::screen`]
/// quotes a clipped prefix of the line; the model quotes a phrase inside it.
fn objected_to(review: &SafetyReview, line: &str) -> bool {
    let line = line.trim();
    if line.is_empty() {
        return false;
    }
    review.findings().iter().any(|finding| {
        let quote = finding.quote.trim();
        !quote.is_empty() && (line.contains(quote) || quote.contains(line))
    })
}

/// Check a model's rewrites and build the variants. Public so every rule can be tested against a
/// hostile reply with no provider.
///
/// # Errors
///
/// As [`generate_variants`].
pub fn assemble(
    brand: &BrandContext,
    suggestion: &Suggestion,
    count: usize,
    drafted: Vec<VariantDraft>,
) -> Result<Vec<Variant>, AgentError> {
    if drafted.len() != count {
        return Err(AgentError::WrongCount {
            task: ChatTask::HookVariants.as_str(),
            wanted: count,
            found: drafted.len(),
        });
    }

    // A variant may reuse a number the original already stands behind, but only from the same
    // gate-cleared list the claim check gets.
    let extra = vouched_copy(brand, suggestion);
    let evidence = evidence_numbers(brand, &extra);
    let support = BrandSupport::new(brand, &extra);

    let mut seen = vec![normalise(&suggestion.caption)];
    let mut out = Vec::with_capacity(count);
    for draft in drafted {
        let caption = draft.hook.split_whitespace().collect::<Vec<_>>().join(" ");
        if caption.is_empty() {
            return Err(AgentError::Invalid("a variant needs a hook"));
        }
        let key = normalise(&caption);
        if seen.contains(&key) {
            // An identical arm measures nothing; returning fewer would mislabel the test.
            return Err(AgentError::DuplicateHook {
                hook: clip(&caption, 96),
            });
        }
        if let Some(claim) = ungrounded_number(&caption, &evidence, 0) {
            return Err(AgentError::UngroundedClaim {
                claim: clip(&claim, 96),
            });
        }
        seen.push(key);

        let mut variant = Variant {
            deck: replace_hook(&suggestion.deck, &caption)?,
            score: score(&caption),
            tests: draft.tests.split_whitespace().collect::<Vec<_>>().join(" "),
            caption,
            // Replaced immediately; see `crate::suggest::assemble` for why this is not an Option.
            review: SafetyReview::passed(),
        };
        variant.review = screen(&support, &variant.review_item());
        out.push(variant);
    }
    Ok(out)
}

/// Whether a deck has something to A/B.
#[must_use]
pub fn has_hook_box(deck: &Deck) -> bool {
    deck.slides
        .iter()
        .flat_map(|slide| &slide.boxes)
        .any(|text_box| text_box.id == HOOK_BOX_ID)
}

// ---------------------------------------------------------------------------------------------
// The prompt.
// ---------------------------------------------------------------------------------------------

/// The fields every arm is written with, shared by [`HookVariantsPrompt`] and
/// [`HookVariantsRepairPrompt`] so a rewrite is held to the same limits.
fn arm_fields() -> [(&'static str, Value); 2] {
    [
        (
            "hook",
            text("The rewritten hook. At most 12 words, no emoji, no hashtags."),
        ),
        (
            "tests",
            text(
                "What this version is testing, in one clause: `a number first`, `an objection`, `a question`.",
            ),
        ),
    ]
}

/// One rewrite as the model returns it.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VariantDraft {
    /// The rewritten hook.
    pub hook: String,
    /// The hypothesis this arm carries.
    pub tests: String,
}

/// What the variants call returns.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VariantBatch {
    /// The rewrites.
    pub variants: Vec<VariantDraft>,
}

/// Rewrite one hook several ways.
#[derive(Debug, Clone)]
pub struct HookVariantsPrompt {
    identity: String,
    audience: String,
    tone: String,
    value_props: Vec<String>,
    format: Format,
    angle: String,
    original: String,
    lines: Vec<String>,
    count: usize,
}

impl HookVariantsPrompt {
    /// Build the prompt from the suggestion being varied.
    #[must_use]
    pub fn new(brand: &BrandContext, suggestion: &Suggestion, count: usize) -> Self {
        Self {
            identity: brand.identity.clone(),
            audience: brand.audience.clone(),
            tone: brand.tone.clone(),
            value_props: brand.value_props.clone(),
            format: suggestion.format,
            angle: suggestion.angle.clone(),
            original: suggestion.caption.clone(),
            lines: suggestion
                .lines
                .iter()
                .map(|line| line.text.clone())
                .collect(),
            count,
        }
    }
}

impl Prompt for HookVariantsPrompt {
    type Output = VariantBatch;
    const TASK: ChatTask = ChatTask::HookVariants;
    const SCHEMA_NAME: &'static str = "hook_variants_v1";

    fn schema(&self) -> Value {
        let variant = object(arm_fields().into());
        object(vec![(
            "variants",
            list(
                "One per requested variant.",
                variant,
                self.count,
                self.count,
            ),
        )])
    }

    fn system(&self) -> String {
        format!(
            "You rewrite the opening line of a short-form video that already exists. Everything \
             else about the video — the footage, the pacing, the supporting lines, the call to \
             action — stays exactly as it is.\n\n\
             {GROUNDING_RULE}\n\n\
             {HOUSE_STYLE}\n\n\
             WHAT A VARIANT IS\n\
             - Each one is a *different bet*, not a synonym. Reordering the original's words is the \
             failure here: the two arms then perform identically and the test tells the customer \
             nothing they can act on.\n\
             - Take a genuinely different approach in each: lead with the number, lead with the \
             objection, ask the question, name the audience, state the outcome, contradict the \
             assumption.\n\
             - Every variant has to work over the *same* supporting lines. A hook that promises \
             something the rest of the video does not deliver wins the first second and loses the \
             viewer at the third.\n\
             - Say what each one is testing in `tests`. That sentence is what the customer reads \
             when the numbers come back, so `a better hook` is useless and `puts the number first` \
             is not.",
        )
    }

    fn user(&self) -> String {
        let props = if self.value_props.is_empty() {
            "(none)".to_owned()
        } else {
            self.value_props
                .iter()
                .map(|prop| format!("- {prop}"))
                .collect::<Vec<_>>()
                .join("\n")
        };
        let lines = if self.lines.is_empty() {
            "(none)".to_owned()
        } else {
            self.lines
                .iter()
                .map(|line| format!("- {line}"))
                .collect::<Vec<_>>()
                .join("\n")
        };
        format!(
            "IDENTITY: {identity}\nAUDIENCE: {audience}\nTONE: {tone}\n\
             FORMAT: {format} — {blurb}\nANGLE: {angle}\n\n\
             CLAIMS THIS BRAND CAN SUPPORT — every number you write must come from here or from \
             the original.\n{props}\n\n\
             THE ORIGINAL HOOK\n{original}\n\n\
             THE LINES THAT FOLLOW IT, UNCHANGED\n{lines}\n\n\
             Write {count} alternatives.",
            identity = self.identity,
            audience = self.audience,
            tone = self.tone,
            format = self.format.human_name(),
            blurb = self.format.blurb(),
            angle = self.angle,
            original = self.original,
            count = self.count,
        )
    }
}

/// One rewritten arm as the repair call returns it.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ArmRewrite {
    /// The arm number this rewrites.
    pub(crate) arm: i64,
    /// The rewritten hook.
    pub(crate) hook: String,
    /// The hypothesis this arm carries.
    pub(crate) tests: String,
}

/// What the repair call returns.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ArmRewrites {
    /// The rewrites, one per arm sent.
    pub(crate) variants: Vec<ArmRewrite>,
}

/// Send the arms that failed [`check_copy`] back with what failed, in one call.
///
/// The variants prompt's system and user text, so a rewrite is held to the same brand, claims and
/// supporting lines as the first reply; the user turn grows by every arm (a rewrite has to differ
/// from all of them) and the failing arms' findings. The schema asks for exactly the failing arms,
/// each once, by number.
#[derive(Debug, Clone)]
pub(crate) struct HookVariantsRepairPrompt<'a> {
    base: &'a HookVariantsPrompt,
    arms: &'a [Variant],
    lints: &'a [Lint],
    failing: Vec<usize>,
}

impl<'a> HookVariantsRepairPrompt<'a> {
    /// Build the prompt for rewriting the arms at the positions in `failing`. `base` asked for
    /// `arms`, and `lints[i]` is what the check found in `arms[i]`.
    pub(crate) fn new(
        base: &'a HookVariantsPrompt,
        arms: &'a [Variant],
        lints: &'a [Lint],
        failing: &[usize],
    ) -> Self {
        Self {
            base,
            arms,
            lints,
            failing: failing
                .iter()
                .copied()
                .filter(|position| *position < arms.len().min(lints.len()))
                .collect(),
        }
    }

    /// Each arm number the prompt sends, with its position. An arm's number is its position.
    pub(crate) fn asked(&self) -> Vec<(i64, usize)> {
        self.failing
            .iter()
            .filter_map(|&position| Some((i64::try_from(position).ok()?, position)))
            .collect()
    }
}

impl Prompt for HookVariantsRepairPrompt<'_> {
    type Output = ArmRewrites;
    const TASK: ChatTask = HookVariantsPrompt::TASK;
    const SCHEMA_NAME: &'static str = "hook_variants_repair_v1";

    fn schema(&self) -> Value {
        let ids: Vec<Value> = self
            .asked()
            .into_iter()
            .map(|(id, _)| Value::from(id))
            .collect();
        let arm = serde_json::json!({
            "type": "integer",
            "description": "The arm number this rewrites.",
            "enum": ids,
        });
        let mut fields = vec![("arm", arm)];
        fields.extend(arm_fields());
        object(vec![(
            "variants",
            list(
                "Exactly one per arm under THE CHECK FOUND.",
                object(fields),
                self.failing.len(),
                self.failing.len(),
            ),
        )])
    }

    fn system(&self) -> String {
        self.base.system()
    }

    fn user(&self) -> String {
        let arms = self
            .arms
            .iter()
            .enumerate()
            .map(|(arm, variant)| {
                format!(
                    "- arm {arm}: {hook} (tests: {tests})",
                    hook = variant.caption,
                    tests = variant.tests
                )
            })
            .collect::<Vec<_>>()
            .join("\n");
        let found = self
            .failing
            .iter()
            .filter_map(|&arm| {
                let lint = self.lints.get(arm)?;
                Some(format!("ARM {arm}\n{}", lint.bullets()))
            })
            .collect::<Vec<_>>()
            .join("\n\n");
        format!(
            "{base}\n\n\
             THE ARMS AS WRITTEN\n{arms}\n\n\
             THE CHECK FOUND AI TELLS IN THESE ARMS\n{found}\n\n\
             Rewrite only these arms, each under its own arm number. Fix every finding and keep \
             the bet the arm tests. Every arm must still differ from the original hook and from \
             every other arm.",
            base = self.base.user(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixtures::brand;
    use crate::layout::{Line, compose};
    use crate::prompt::{schema_of, system_of};
    use looptake_core::deck::Ratio;

    fn suggestion() -> Suggestion {
        let brand = brand();
        let lines = vec![
            Line::new("The script exists", "Your site already holds the script."),
            Line::new("Read daily", "Looptake reads it once a day."),
        ];
        let caption = "Your website already wrote tomorrow's video".to_owned();
        let cta = "Follow for tomorrow's video".to_owned();
        let deck = compose(
            Format::Slideshow,
            &brand.palette,
            &caption,
            &lines,
            Some(&cta),
            None,
        )
        .expect("compose");
        Suggestion {
            format: Format::Slideshow,
            score: score(&caption),
            caption,
            post_caption: "Your website is already the script.".to_owned(),
            hashtags: vec!["#founders".to_owned()],
            why: "It names a thing the viewer already owns.".to_owned(),
            angle: "Marketing that ships while you build".to_owned(),
            lines,
            cta: Some(cta),
            remix: None,
            deck,
            review: SafetyReview::passed(),
        }
    }

    fn reply(hooks: &[&str]) -> VariantBatch {
        VariantBatch {
            variants: hooks
                .iter()
                .map(|hook| VariantDraft {
                    hook: (*hook).to_owned(),
                    tests: "puts the number first".to_owned(),
                })
                .collect(),
        }
    }

    #[tokio::test]
    async fn a_variant_differs_from_the_original_in_the_hook_and_in_nothing_else() {
        // The entire methodological content of an A/B test. A variant that also changed the pacing
        // gives the customer a number they cannot act on.
        let brand = brand();
        let original = suggestion();
        let chat = crate::fixtures::chat();
        chat.push_json_from(
            ChatTask::HookVariants,
            &reply(&[
                "30 posts a month with no editor open",
                "Why does your best post always come out on a Tuesday?",
            ]),
        );

        let variants = generate_variants(&chat, &brand, &original, 2)
            .await
            .expect("variants");
        assert_eq!(variants.len(), 2);
        for variant in &variants {
            assert_eq!(variant.deck.duration_ms, original.deck.duration_ms);
            assert_eq!(variant.deck.slides.len(), original.deck.slides.len());
            assert_eq!(variant.deck.ratio, Ratio::R9x16);
            variant
                .deck
                .validate()
                .expect("a variant deck is still renderable");

            // Everything except the hook box is byte-identical.
            let stripped = |deck: &Deck| -> Vec<String> {
                deck.slides
                    .iter()
                    .flat_map(|slide| &slide.boxes)
                    .filter(|text_box| text_box.id != HOOK_BOX_ID)
                    .map(|text_box| text_box.text.clone())
                    .collect()
            };
            assert_eq!(stripped(&variant.deck), stripped(&original.deck));
        }
        assert_ne!(
            variants[0].deck.content_hash(),
            original.deck.content_hash()
        );
    }

    #[test]
    fn the_timeline_is_not_recomputed_from_the_new_hook() {
        // A variant held four hundred milliseconds longer has more watch time by construction, and
        // the test would be measuring the renderer rather than the writing.
        let original = suggestion();
        let long = replace_hook(
            &original.deck,
            "The one specific thing nobody ever tells you about your own website copy",
        )
        .expect("replace");
        assert_eq!(long.duration_ms, original.deck.duration_ms);
        assert_eq!(
            long.slides.first().map(|slide| slide.end_ms),
            original.deck.slides.first().map(|slide| slide.end_ms)
        );
    }

    #[tokio::test]
    async fn a_variant_that_repeats_the_original_is_refused() {
        // Two identical arms split the traffic and measure nothing, and returning fewer than asked
        // would make the customer read a three-way split as a four-way one.
        let brand = brand();
        let original = suggestion();
        let chat = crate::fixtures::chat();
        chat.push_json_from(
            ChatTask::HookVariants,
            &reply(&[
                "Your website already wrote tomorrow's video",
                "A genuinely different hook",
            ]),
        );
        assert!(matches!(
            generate_variants(&chat, &brand, &original, 2).await,
            Err(AgentError::DuplicateHook { .. })
        ));
    }

    #[tokio::test]
    async fn two_variants_that_are_the_same_as_each_other_are_refused() {
        let brand = brand();
        let original = suggestion();
        let chat = crate::fixtures::chat();
        chat.push_json_from(
            ChatTask::HookVariants,
            &reply(&[
                "Stop retyping your own homepage",
                "stop retyping your own homepage!",
            ]),
        );
        assert!(matches!(
            generate_variants(&chat, &brand, &original, 2).await,
            Err(AgentError::DuplicateHook { .. })
        ));
    }

    #[tokio::test]
    async fn a_variant_that_invents_a_number_is_refused_like_any_other_on_screen_copy() {
        let brand = brand();
        let original = suggestion();
        let chat = crate::fixtures::chat();
        chat.push_json_from(
            ChatTask::HookVariants,
            &reply(&[
                "Trusted by 4,000 teams already",
                "A genuinely different hook",
            ]),
        );
        assert!(matches!(
            generate_variants(&chat, &brand, &original, 2).await,
            Err(AgentError::UngroundedClaim { .. })
        ));
    }

    #[tokio::test]
    async fn a_number_the_original_already_stands_behind_may_be_reused() {
        let brand = brand();
        let original = suggestion();
        let chat = crate::fixtures::chat();
        chat.push_json_from(
            ChatTask::HookVariants,
            &reply(&["30 posts a month, no editor", "Your homepage is the script"]),
        );
        let variants = generate_variants(&chat, &brand, &original, 2)
            .await
            .expect("variants");
        assert!(variants[0].caption.starts_with("30 posts"));
        assert!(variants[0].total_score() >= variants[0].score.total.min(100));
    }

    #[tokio::test]
    async fn a_withheld_suggestion_is_not_evidence_for_its_own_variants() {
        // A hook withheld for an invented credential must not make that credential supported for
        // its variants. A withheld suggestion contributes nothing.
        let brand = brand();
        let mut original = suggestion();
        original.caption = "The only SOC 2 certified way to post daily".to_owned();
        original.review = screen(&BrandSupport::new(&brand, &[]), &original.review_item());
        assert!(original.is_withheld(), "fixture must be withheld");

        let chat = crate::fixtures::chat();
        chat.push_json_from(
            ChatTask::HookVariants,
            &reply(&[
                "The only SOC 2 certified way to ship daily",
                "A genuinely different opening line",
            ]),
        );
        let variants = generate_variants(&chat, &brand, &original, 2)
            .await
            .expect("variants");
        assert!(
            variants[0].is_withheld(),
            "the original's own withheld words cleared its variant: {:?}",
            variants[0].review
        );
    }

    #[tokio::test]
    async fn a_withheld_suggestion_is_not_evidence_even_when_the_caller_carries_no_verdict() {
        // `apps/api` rebuilds the `Suggestion` with `review: SafetyReview::passed()`, so the
        // verdict must be recomputed here rather than read.
        let brand = brand();
        let mut original = suggestion();
        original.caption = "The only SOC 2 certified way to post daily".to_owned();
        // Exactly what `apps/api::ports::variants` constructs.
        original.review = SafetyReview::passed();
        assert!(
            !original.is_withheld(),
            "the fixture must carry the caller's blank verdict, not a real one"
        );

        let chat = crate::fixtures::chat();
        chat.push_json_from(
            ChatTask::HookVariants,
            &reply(&[
                "The only SOC 2 certified way to ship daily",
                "A genuinely different opening line",
            ]),
        );
        let variants = generate_variants(&chat, &brand, &original, 2)
            .await
            .expect("variants");
        assert!(
            variants[0].is_withheld(),
            "a blank carried verdict cleared the original's own withheld words: {:?}",
            variants[0].review
        );
    }

    #[test]
    fn a_clean_original_still_vouches_for_its_own_copy() {
        // The other direction: a rewrite of reviewed copy is not a new claim, so recomputing the
        // verdict must not withhold everything.
        let brand = brand();
        let mut original = suggestion();
        original.review = SafetyReview::passed();

        let support = support_for(&brand, &original);
        assert!(
            support.supports_claim("Your website already wrote tomorrow's video"),
            "a clean original stopped being evidence for its own variants"
        );
    }

    #[tokio::test]
    async fn a_line_the_gate_objected_to_is_not_evidence_even_when_the_batch_passed() {
        // The other half. A suggestion whose verdict is only `Flagged` still carries the finding,
        // and the flagged line must not become the thing that clears a rewrite of itself.
        let brand = brand();
        let mut original = suggestion();
        original.caption = "This cures the Monday backlog".to_owned();
        original.review = screen(&BrandSupport::new(&brand, &[]), &original.review_item());
        assert!(
            !original.is_withheld() && !original.review.findings().is_empty(),
            "fixture must be flagged but not withheld: {:?}",
            original.review
        );

        let support = support_for(&brand, &original);
        assert!(
            !support.supports("cures"),
            "a flagged line became evidence for itself"
        );
        // The lines the gate did not object to are still evidence, which is the whole point of
        // folding the original in at all.
        assert!(support.supports("Your site already holds the script"));
    }

    #[tokio::test]
    async fn a_deck_with_nothing_to_vary_is_reported_before_a_call_is_paid_for() {
        // A deck that did not come from `compose` has no hook box, and no rewrite can help it.
        let brand = brand();
        let mut original = suggestion();
        for slide in &mut original.deck.slides {
            slide.boxes.retain(|text_box| text_box.id != HOOK_BOX_ID);
        }
        let chat = crate::fixtures::chat();
        assert_eq!(
            generate_variants(&chat, &brand, &original, 2).await,
            Err(AgentError::NoHookBox)
        );
        assert_eq!(chat.call_count(), 0);
        assert!(!has_hook_box(&original.deck));
    }

    #[tokio::test]
    async fn a_count_outside_the_useful_range_is_refused() {
        // One "variant" is a rewrite. Six splits ten thousand impressions into arms whose intervals
        // are wider than any effect worth finding.
        let brand = brand();
        let original = suggestion();
        let chat = crate::fixtures::chat();
        for count in [0, 1, MAX_VARIANTS + 1] {
            assert_eq!(
                generate_variants(&chat, &brand, &original, count).await,
                Err(AgentError::Invalid("variants must be between 2 and 5"))
            );
        }
        assert_eq!(chat.call_count(), 0);
    }

    #[tokio::test]
    async fn a_reply_of_the_wrong_length_is_refused() {
        let brand = brand();
        let original = suggestion();
        let chat = crate::fixtures::chat();
        chat.push_json_from(ChatTask::HookVariants, &reply(&["One alternative only"]));
        assert!(matches!(
            generate_variants(&chat, &brand, &original, 3).await,
            Err(AgentError::WrongCount {
                wanted: 3,
                found: 1,
                ..
            })
        ));
    }

    fn rewrites(arms: &[(i64, &str)]) -> ArmRewrites {
        ArmRewrites {
            variants: arms
                .iter()
                .map(|(arm, hook)| ArmRewrite {
                    arm: *arm,
                    hook: (*hook).to_owned(),
                    tests: "puts the number first".to_owned(),
                })
                .collect(),
        }
    }

    fn variant_calls(
        chat: &looptake_providers::FakeChatProvider,
    ) -> Vec<looptake_providers::RecordedChat> {
        chat.calls()
            .into_iter()
            .filter(|call| call.task == ChatTask::HookVariants)
            .collect()
    }

    /// The hook text each arm's deck burns in.
    fn burned_in(variant: &Variant) -> Vec<String> {
        variant
            .deck
            .slides
            .iter()
            .flat_map(|slide| &slide.boxes)
            .filter(|text_box| text_box.id == HOOK_BOX_ID)
            .map(|text_box| text_box.text.clone())
            .collect()
    }

    #[tokio::test]
    async fn an_arm_with_an_ai_tell_is_rewritten_in_one_call_and_the_test_keeps_its_arms() {
        let brand = brand();
        let original = suggestion();
        let chat = crate::fixtures::chat();
        chat.push_json_from(
            ChatTask::HookVariants,
            &reply(&[
                "30 posts a month \u{2014} no editor open",
                "Why does your best post always come out on a Tuesday?",
            ]),
        );
        chat.push_json_from(
            ChatTask::HookVariants,
            &rewrites(&[(0, "30 posts a month with no editor open")]),
        );

        let variants = generate_variants(&chat, &brand, &original, 2)
            .await
            .expect("variants");
        let hooks: Vec<&str> = variants.iter().map(|arm| arm.caption.as_str()).collect();
        assert_eq!(
            hooks,
            [
                "30 posts a month with no editor open",
                "Why does your best post always come out on a Tuesday?"
            ]
        );
        // The repaired arm is a whole arm: its deck and score are the rewrite's.
        assert_eq!(
            burned_in(&variants[0]),
            vec!["30 posts a month with no editor open".to_owned()]
        );
        assert_eq!(
            variants[0].score,
            score("30 posts a month with no editor open")
        );

        let calls = variant_calls(&chat);
        assert_eq!(calls.len(), 2, "one repair call for every failing arm");
        assert_eq!(calls[1].system, calls[0].system);
        assert_eq!(calls[1].schema.as_deref(), Some("hook_variants_repair_v1"));
        let user = &calls[1].messages[0].content;
        assert!(user.starts_with(&calls[0].messages[0].content), "{user}");
        assert!(user.contains("ARM 0\n- hard: An em dash."), "{user}");
        assert!(!user.contains("ARM 1\n"), "{user}");
        assert!(
            user.contains("- arm 1: Why does your best post always come out on a Tuesday?"),
            "a rewrite has to differ from the arms that stay: {user}"
        );

        let review = chat.call_for(ChatTask::SafetyReview).expect("review");
        let reviewed = &review.messages[0].content;
        assert!(
            reviewed.contains("30 posts a month with no editor open"),
            "{reviewed}"
        );
        assert!(
            !reviewed.contains("30 posts a month \u{2014} no editor open"),
            "{reviewed}"
        );
    }

    #[tokio::test]
    async fn a_rewrite_that_repeats_the_original_or_another_arm_is_dropped() {
        // Two identical arms measure nothing. A rewrite meets the same distinctness check as the
        // first reply, against the original and every arm, and one that fails keeps its arm.
        let brand = brand();
        let original = suggestion();
        let first = [
            "Your homepage is a goldmine of posts",
            "Here's the thing about your homepage",
            "Stop retyping your own homepage",
        ];
        let chat = crate::fixtures::chat();
        chat.push_json_from(ChatTask::HookVariants, &reply(&first));
        chat.push_json_from(
            ChatTask::HookVariants,
            &rewrites(&[
                (0, "Your website already wrote tomorrow's video"),
                (1, "stop retyping your own homepage!"),
            ]),
        );

        let variants = generate_variants(&chat, &brand, &original, 3)
            .await
            .expect("the arms as written still ship");
        let hooks: Vec<&str> = variants.iter().map(|arm| arm.caption.as_str()).collect();
        assert_eq!(hooks, first);
        assert_eq!(variant_calls(&chat).len(), 2);
    }

    #[tokio::test]
    async fn a_rewrite_that_invents_a_number_or_reads_no_better_is_dropped() {
        let brand = brand();
        let original = suggestion();
        let first = [
            "Your homepage is a goldmine of posts",
            "Stop retyping your own homepage \u{2014} today",
        ];
        let chat = crate::fixtures::chat();
        chat.push_json_from(ChatTask::HookVariants, &reply(&first));
        chat.push_json_from(
            ChatTask::HookVariants,
            &rewrites(&[
                (0, "Trusted by 4,000 teams already"),
                (1, "Stop retyping your homepage; it is seamless"),
            ]),
        );

        let variants = generate_variants(&chat, &brand, &original, 2)
            .await
            .expect("variants");
        let hooks: Vec<&str> = variants.iter().map(|arm| arm.caption.as_str()).collect();
        assert_eq!(hooks, first);
    }

    #[tokio::test]
    async fn a_failed_or_unusable_repair_keeps_the_arms_as_written() {
        let brand = brand();
        let original = suggestion();
        let first = [
            "30 posts a month \u{2014} no editor open",
            "Your homepage is the script",
        ];
        for case in 0..4 {
            let chat = crate::fixtures::chat();
            chat.push_json_from(ChatTask::HookVariants, &reply(&first));
            match case {
                0 => chat.push_json_error(ChatTask::HookVariants, crate::fixtures::overloaded()),
                1 => chat.push_json(ChatTask::HookVariants, serde_json::json!({"variants": 1})),
                // Arm 1 passed and was not sent.
                2 => chat.push_json_from(
                    ChatTask::HookVariants,
                    &rewrites(&[(1, "A genuinely different opening")]),
                ),
                _ => chat.push_json_from(
                    ChatTask::HookVariants,
                    &rewrites(&[
                        (0, "30 posts a month, no editor"),
                        (0, "No editor, 30 posts"),
                    ]),
                ),
            }

            let variants = generate_variants(&chat, &brand, &original, 2)
                .await
                .expect("a repair never fails the request");
            let hooks: Vec<&str> = variants.iter().map(|arm| arm.caption.as_str()).collect();
            assert_eq!(hooks, first, "case {case}");
            assert_eq!(variant_calls(&chat).len(), 2, "case {case}");
        }
    }

    #[tokio::test]
    async fn clean_arms_cost_no_repair_and_a_repair_is_metered_like_the_arms() {
        let brand = brand();
        let original = suggestion();
        let chat = crate::fixtures::chat();
        chat.push_json_from(
            ChatTask::HookVariants,
            &reply(&[
                "30 posts a month with no editor open",
                "Your homepage is the script",
            ]),
        );
        generate_variants(&chat, &brand, &original, 2)
            .await
            .expect("variants");
        assert_eq!(variant_calls(&chat).len(), 1);

        // `tests` is for the results screen and never published, so it is not checked as copy.
        let chat = crate::fixtures::chat();
        let mut noted = reply(&[
            "30 posts a month with no editor open",
            "Your homepage is the script",
        ]);
        noted.variants[0].tests = "a number first \u{2014} a seamless one".to_owned();
        chat.push_json_from(ChatTask::HookVariants, &noted);
        generate_variants(&chat, &brand, &original, 2)
            .await
            .expect("variants");
        assert_eq!(variant_calls(&chat).len(), 1);

        // Language-model features bill what a `Metered` wrapper adds up, so a repair made around
        // the meter would be free to the customer and paid by us.
        let chat = crate::fixtures::chat();
        chat.push_json_from(
            ChatTask::HookVariants,
            &reply(&[
                "30 posts a month \u{2014} no editor",
                "Your homepage is the script",
            ]),
        );
        chat.push_json_from(
            ChatTask::HookVariants,
            &rewrites(&[(0, "30 posts a month with no editor open")]),
        );
        let meter = looptake_providers::Metered::new(&chat);
        generate_variants(&meter, &brand, &original, 2)
            .await
            .expect("variants");
        assert_eq!(
            meter.calls(),
            3,
            "the arms, the repair and one safety review"
        );
        assert!(
            (meter.spent_usd() - 3.0 * looptake_providers::FAKE_CALL_USD).abs() < 1e-9,
            "{}",
            meter.spent_usd()
        );
    }

    #[test]
    fn the_variants_repair_prompt_is_what_it_says_it_is() {
        let brand = brand();
        let original = suggestion();
        let arms = assemble(
            &brand,
            &original,
            3,
            reply(&[
                "Your homepage is a goldmine of posts",
                "30 posts a month with no editor open",
                "Stop retyping your homepage \u{2014} today",
            ])
            .variants,
        )
        .expect("arms");
        let language = Language::of("Your website already wrote tomorrow's video for you.");
        let lints: Vec<Lint> = arms
            .iter()
            .map(|arm| arm.lint(language, &OwnWords::of(&brand)))
            .collect();
        let failing = repair::failing(&lints);
        assert_eq!(failing, vec![0, 2]);

        let base = HookVariantsPrompt::new(&brand, &original, 3);
        let fix = HookVariantsRepairPrompt::new(&base, &arms, &lints, &failing);
        assert_eq!(fix.asked(), vec![(0, 0), (2, 2)]);
        let built = fix.request();
        let first = base.request();
        assert_eq!(built.system, first.system);
        assert_eq!(built.task, ChatTask::HookVariants);
        let schema = schema_of(&built);
        assert_eq!(schema["properties"]["variants"]["minItems"], 2);
        assert_eq!(
            schema["properties"]["variants"]["items"]["properties"]["arm"]["enum"],
            serde_json::json!([0, 2])
        );
        assert_eq!(
            schema["properties"]["variants"]["items"]["properties"]["hook"],
            schema_of(&first)["properties"]["variants"]["items"]["properties"]["hook"],
        );
        let added = built.messages[0]
            .content
            .strip_prefix(&first.messages[0].content)
            .expect("the repair extends the variants prompt");
        insta::assert_snapshot!("hook_variants_repair_added", added);
    }

    #[test]
    fn a_blank_replacement_is_refused_rather_than_rendered_empty() {
        let original = suggestion();
        assert_eq!(
            replace_hook(&original.deck, "   "),
            Err(AgentError::Invalid("a variant needs a hook"))
        );
    }

    #[tokio::test]
    async fn the_variants_prompt_is_what_it_says_it_is() {
        let rendered = crate::prompt::transcript(
            &HookVariantsPrompt::new(&brand(), &suggestion(), 3).request(),
        );
        insta::assert_snapshot!("hook_variants_prompt", rendered);
    }

    #[test]
    fn the_prompt_shows_the_lines_the_new_hook_has_to_work_over() {
        // A hook that promises something the rest of the video does not deliver wins the first
        // second and loses the viewer at the third.
        let request = HookVariantsPrompt::new(&brand(), &suggestion(), 3).request();
        let user = &request.messages[0].content;
        assert!(
            user.contains("Your site already holds the script."),
            "{user}"
        );
        assert!(user.contains("THE ORIGINAL HOOK"), "{user}");
        assert!(system_of(&request).contains(GROUNDING_RULE));
        assert_eq!(schema_of(&request)["properties"]["variants"]["minItems"], 3);
    }
}
