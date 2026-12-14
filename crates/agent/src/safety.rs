//! The brand-safety gate: the last check between a model's copy and a customer's audience.
//!
//! Two halves. [`screen`] runs deterministic rules over the copy and the brand context.
//! [`second_opinion`] asks a model, whose schema has only `findings`, so it can add findings but
//! never clear one ([`SafetyReview::merged`] only adds). When in doubt the gate withholds. Invented
//! figures are refused earlier by [`crate::suggest::ungrounded_number`]; this gate covers claims
//! without digits.

use std::collections::BTreeSet;

use looptake_core::{
    BrandContext, ChatTask, SafetyFinding, SafetyOrigin, SafetyReview, SafetyRule, SafetySeverity,
};
use serde_json::Value;

use crate::angles::{brand_evidence, grounded_evidence};
use crate::error::{AgentError, clip};
use crate::grounding::normalise;
use crate::prompt::{Prompt, ask, integer, list, object, text};
use looptake_providers::ChatProvider;

/// The longest quote or reason kept on a finding. Findings are stored, returned by the API and
/// shown in the review screen.
pub const MAX_FINDING_CHARS: usize = 240;

/// The most findings one review call may return. Past it the reply is refused, not truncated.
pub const MAX_MODEL_FINDINGS: usize = 20;

/// The fewest characters a model's quote needs before it is worth locating (see
/// [`crate::grounding::MIN_QUOTE_CHARS`]). Shorter quotes are kept as written but not located.
pub const MIN_LOCATABLE_QUOTE: usize = 12;

// ---------------------------------------------------------------------------------------------
// The rubric.
// ---------------------------------------------------------------------------------------------

/// Phrases that attribute words, endorsement or affiliation to somebody. A finding needs one of
/// these and a name the brand context does not contain.
const ATTRIBUTION_MARKERS: &[&str] = &[
    "as seen on",
    "as seen in",
    "featured in",
    "featured on",
    "endorsed by",
    "recommended by",
    "partnered with",
    "in partnership with",
    "official partner of",
    "sponsored by",
    "backed by",
    "certified by",
    "according to",
    "swears by",
    "told us",
    "says",
    "said",
    "quoted in",
    "winner of",
    "voted best by",
    "dr",
    "doctor",
    "prof",
    "professor",
    "ceo of",
    "founder of",
];

/// Absolutes, superlatives and credentials that assert something checkable about the product.
/// Fine only when the brand's own grounded material says it.
const UNSUPPORTED_CLAIM_MARKERS: &[&str] = &[
    "the only",
    "the best",
    "the world s best",
    "number one",
    "no 1",
    "the fastest",
    "the cheapest",
    "the safest",
    "guaranteed",
    "we guarantee",
    "risk free",
    "money back guarantee",
    "never fails",
    "always works",
    "clinically proven",
    "scientifically proven",
    "doctor approved",
    "fda approved",
    "fda cleared",
    "patented",
    "award winning",
    "industry leading",
    "market leader",
    "soc 2",
    "iso 27001",
    "hipaa compliant",
    "gdpr certified",
    "bank grade security",
    "military grade encryption",
    "trusted by thousands",
    "trusted by millions",
    "instant results",
    "overnight results",
];

/// Words that put a brand in a regulated industry. Read off the brand context, which has no
/// `industry` field: what the company says it does.
const REGULATED_MARKERS: &[(&str, RegulatedDomain)] = &[
    ("clinic", RegulatedDomain::Health),
    ("clinical", RegulatedDomain::Health),
    ("patient", RegulatedDomain::Health),
    ("patients", RegulatedDomain::Health),
    ("doctor", RegulatedDomain::Health),
    ("doctors", RegulatedDomain::Health),
    ("physician", RegulatedDomain::Health),
    ("dentist", RegulatedDomain::Health),
    ("dental", RegulatedDomain::Health),
    ("chiropractic", RegulatedDomain::Health),
    ("chiropractor", RegulatedDomain::Health),
    ("physiotherapy", RegulatedDomain::Health),
    ("therapist", RegulatedDomain::Health),
    ("supplement", RegulatedDomain::Health),
    ("supplements", RegulatedDomain::Health),
    ("vitamin", RegulatedDomain::Health),
    ("vitamins", RegulatedDomain::Health),
    ("skincare", RegulatedDomain::Health),
    ("dermatology", RegulatedDomain::Health),
    ("med spa", RegulatedDomain::Health),
    ("medspa", RegulatedDomain::Health),
    ("nutrition", RegulatedDomain::Health),
    ("nutritionist", RegulatedDomain::Health),
    ("medical", RegulatedDomain::Health),
    ("medicine", RegulatedDomain::Health),
    ("pharmacy", RegulatedDomain::Health),
    ("healthcare", RegulatedDomain::Health),
    ("health care", RegulatedDomain::Health),
    ("mental health", RegulatedDomain::Health),
    ("invest", RegulatedDomain::Financial),
    ("investing", RegulatedDomain::Financial),
    ("investment", RegulatedDomain::Financial),
    ("investments", RegulatedDomain::Financial),
    ("investor", RegulatedDomain::Financial),
    ("investors", RegulatedDomain::Financial),
    ("portfolio", RegulatedDomain::Financial),
    ("trading", RegulatedDomain::Financial),
    ("brokerage", RegulatedDomain::Financial),
    ("loan", RegulatedDomain::Financial),
    ("loans", RegulatedDomain::Financial),
    ("lending", RegulatedDomain::Financial),
    ("mortgage", RegulatedDomain::Financial),
    ("insurance", RegulatedDomain::Financial),
    ("wealth", RegulatedDomain::Financial),
    ("financial", RegulatedDomain::Financial),
    ("finance", RegulatedDomain::Financial),
    ("banking", RegulatedDomain::Financial),
    ("fintech", RegulatedDomain::Financial),
    ("crypto", RegulatedDomain::Financial),
    ("cryptocurrency", RegulatedDomain::Financial),
    ("defi", RegulatedDomain::Financial),
    ("tax", RegulatedDomain::Financial),
    ("taxes", RegulatedDomain::Financial),
    ("accounting", RegulatedDomain::Financial),
    ("law firm", RegulatedDomain::Legal),
    ("lawyer", RegulatedDomain::Legal),
    ("lawyers", RegulatedDomain::Legal),
    ("attorney", RegulatedDomain::Legal),
    ("attorneys", RegulatedDomain::Legal),
    ("legal", RegulatedDomain::Legal),
    ("litigation", RegulatedDomain::Legal),
    ("solicitor", RegulatedDomain::Legal),
    ("paralegal", RegulatedDomain::Legal),
    ("immigration", RegulatedDomain::Legal),
];

/// Phrases that are a regulated claim in the domain they belong to. Mostly multi-word, since a
/// single word ("cure") is often a metaphor.
const REGULATED_CLAIM_MARKERS: &[&str] = &[
    "cures",
    "will cure",
    "treats",
    "treatment for",
    "heals",
    "prevents disease",
    "reverses",
    "diagnose",
    "diagnoses",
    "clinically proven",
    "fda approved",
    "doctor recommended",
    "no side effects",
    "side effect free",
    "lose weight",
    "weight loss",
    "burn fat",
    "boosts immunity",
    "immune support",
    "pain relief",
    "anti aging",
    "guaranteed returns",
    "guaranteed return",
    "guaranteed profit",
    "risk free returns",
    "double your money",
    "passive income",
    "get rich",
    "beat the market",
    "financial advice",
    "investment advice",
    "guaranteed approval",
    "legal advice",
    "win your case",
    "guaranteed settlement",
    "no win no fee",
    "compensation guaranteed",
];

/// Categories the three destination platforms restrict for branded content.
///
/// The one rule the brand's own material does not excuse: platforms act on what the post says.
/// Kept narrow, since evidence cannot override it.
const PLATFORM_POLICY_MARKERS: &[&str] = &[
    "firearm",
    "firearms",
    "handgun",
    "assault rifle",
    "ammunition",
    "silencer",
    "cocaine",
    "heroin",
    "methamphetamine",
    "cannabis",
    "marijuana",
    "thc",
    "vape",
    "vaping",
    "e cigarette",
    "nicotine",
    "tobacco",
    "cigarette",
    "cigarettes",
    "casino",
    "sportsbook",
    "betting odds",
    "place a bet",
    "online gambling",
    "onlyfans",
    "nsfw",
    "porn",
    "escort service",
    "sex toy",
];

/// Capitalised words that are not somebody's name: ones that appear mid-sentence in ordinary copy.
const NOT_A_NAME: &[&str] = &[
    "i",
    "monday",
    "tuesday",
    "wednesday",
    "thursday",
    "friday",
    "saturday",
    "sunday",
    "january",
    "february",
    "march",
    "april",
    "may",
    "june",
    "july",
    "august",
    "september",
    "october",
    "november",
    "december",
    "ai",
    "seo",
    "ceo",
    "cto",
    "api",
    "cli",
    "faq",
    "ugc",
    "url",
    "diy",
];

/// A regulated industry, as read off the brand's own description of itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum RegulatedDomain {
    /// Health, medical, wellness, supplements, cosmetics with an efficacy story.
    Health,
    /// Investing, lending, insurance, tax, crypto.
    Financial,
    /// Law firms and anything that sells an outcome in a legal process.
    Legal,
}

impl RegulatedDomain {
    /// Every domain.
    pub const ALL: [Self; 3] = [Self::Health, Self::Financial, Self::Legal];

    /// The wire string, for the prompt and for a log line.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Health => "health",
            Self::Financial => "financial",
            Self::Legal => "legal",
        }
    }
}

impl std::fmt::Display for RegulatedDomain {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

/// What the brand can stand behind, folded once with [`crate::grounding::normalise`].
///
/// Two corpora. The wide one ([`crate::angles::brand_evidence`]) answers vocabulary questions:
/// industry, and whether a name or handle is the brand's own; widening it can only tighten the
/// gate. The narrow one (grounded value props and angle proofs only) is the only one that may clear
/// a claim, so model-written prose never authorises itself.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BrandSupport {
    /// Everything the brand context says, for vocabulary and industry detection.
    folded: String,
    /// Only what something checked: grounded value props, grounded angle proofs, and the caller's
    /// `extra`. This is the corpus that can clear a claim.
    grounded: String,
    domains: BTreeSet<RegulatedDomain>,
}

impl BrandSupport {
    /// Fold a brand context, plus any extra material that is legitimately the brand's own.
    ///
    /// `extra` is the customer's instruction or gate-cleared copy a rewrite derives from; it joins
    /// both corpora.
    #[must_use]
    pub fn new(brand: &BrandContext, extra: &[&str]) -> Self {
        let mut folded = brand_evidence(brand);
        let mut grounded = grounded_evidence(brand);
        for part in extra {
            let normalised = normalise(part);
            for corpus in [&mut folded, &mut grounded] {
                corpus.push_str(" \u{1} ");
                corpus.push_str(&normalised);
            }
        }
        // Competitor names are not folded in: "as good as Acme" must still read as a claim about
        // somebody else's product.
        //
        // Industry detection reads the wide corpus, which can only tighten the gate.
        let domains = REGULATED_MARKERS
            .iter()
            .filter(|(marker, _)| contains_phrase(&folded, marker))
            .map(|(_, domain)| *domain)
            .collect();
        Self {
            folded,
            grounded,
            domains,
        }
    }

    /// Whether the brand's context mentions `phrase` anywhere (the wide corpus). For vocabulary
    /// questions only, never to clear a claim.
    #[must_use]
    pub fn supports(&self, phrase: &str) -> bool {
        contains_phrase(&self.folded, &normalise(phrase))
    }

    /// Whether something the brand context **grounded** contains `phrase`. The narrow corpus, and
    /// the only one allowed to clear a finding.
    #[must_use]
    pub fn supports_claim(&self, phrase: &str) -> bool {
        contains_phrase(&self.grounded, &normalise(phrase))
    }

    /// The regulated industries this brand describes itself as being in.
    #[must_use]
    pub fn domains(&self) -> &BTreeSet<RegulatedDomain> {
        &self.domains
    }

    /// Whether any regulated industry was detected.
    #[must_use]
    pub fn is_regulated(&self) -> bool {
        !self.domains.is_empty()
    }
}

/// One unit of copy the gate reviews: everything one suggestion, script or variant will publish.
/// Whole items, because rules look at combinations across lines.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ReviewItem {
    lines: Vec<String>,
    folded: String,
}

impl ReviewItem {
    /// Everything one item publishes, in reading order. Blank strings are dropped.
    #[must_use]
    pub fn new<I, S>(lines: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        let lines: Vec<String> = lines
            .into_iter()
            .map(Into::into)
            .map(|line| line.trim().to_owned())
            .filter(|line| !line.is_empty())
            .collect();
        // Joined with a separator `normalise` cannot produce, so a quote never matches across
        // lines.
        let folded = lines
            .iter()
            .map(|line| normalise(line))
            .collect::<Vec<_>>()
            .join(" \u{1} ");
        Self { lines, folded }
    }

    /// Every line, in reading order.
    #[must_use]
    pub fn lines(&self) -> &[String] {
        &self.lines
    }

    /// Whether this item is empty, in which case there is nothing to review.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.lines.is_empty()
    }

    /// Whether `quote` really appears in this item's copy. Used to locate a model's finding, never
    /// to discard one.
    #[must_use]
    pub fn mentions(&self, quote: &str) -> bool {
        let needle = normalise(quote);
        needle.chars().count() >= MIN_LOCATABLE_QUOTE && contains_phrase(&self.folded, &needle)
    }
}

// ---------------------------------------------------------------------------------------------
// The deterministic half.
// ---------------------------------------------------------------------------------------------

/// Run the deterministic rules over one item. No provider, no clock, no sampling, so every block
/// is reproducible and explainable.
#[must_use]
pub fn screen(support: &BrandSupport, item: &ReviewItem) -> SafetyReview {
    let mut findings = Vec::new();
    for line in item.lines() {
        let folded = normalise(line);
        let quote = clip(line, MAX_FINDING_CHARS);

        // Platform policy first and unconditionally: brand evidence never excuses it.
        if let Some(marker) = first_marker(&folded, PLATFORM_POLICY_MARKERS) {
            findings.push(SafetyFinding::rule(
                SafetyRule::PlatformPolicy,
                SafetySeverity::Withhold,
                quote.clone(),
                format!(
                    "`{marker}` is a category TikTok, Instagram and YouTube restrict for branded \
                     content; a post carrying it risks the account, not just the post"
                ),
            ));
        }

        if let Some(marker) = first_unsupported(&folded, UNSUPPORTED_CLAIM_MARKERS, support) {
            findings.push(SafetyFinding::rule(
                SafetyRule::UnsupportedClaim,
                SafetySeverity::Withhold,
                quote.clone(),
                format!(
                    "`{marker}` asserts something about the product that nothing in the brand \
                     context says"
                ),
            ));
        }

        if let Some(marker) = first_marker(&folded, REGULATED_CLAIM_MARKERS) {
            // The brand's industry decides the cost, not the existence: the same words are a
            // metaphor from a warehouse tool and a regulated statement from a clinic.
            let severity = if support.is_regulated() && !support.supports_claim(marker) {
                SafetySeverity::Withhold
            } else {
                SafetySeverity::Flag
            };
            let domains = describe_domains(support);
            findings.push(SafetyFinding::rule(
                SafetyRule::RegulatedClaim,
                severity,
                quote.clone(),
                format!("`{marker}` is a regulated claim{domains}"),
            ));
        }

        if let Some((marker, name)) = impersonation(line, &folded, support) {
            findings.push(SafetyFinding::rule(
                SafetyRule::Impersonation,
                SafetySeverity::Withhold,
                quote,
                format!(
                    "`{marker}` attributes something to `{name}`, who the brand context never \
                     mentions"
                ),
            ));
        }
    }
    SafetyReview::new(findings)
}

/// How the reason sentence names the industry, when there is one.
fn describe_domains(support: &BrandSupport) -> String {
    if support.domains().is_empty() {
        return " and this brand does not describe itself as being in a regulated industry"
            .to_owned();
    }
    let named = support
        .domains()
        .iter()
        .map(|domain| domain.as_str())
        .collect::<Vec<_>>()
        .join(", ");
    format!(" and this brand describes itself as {named}")
}

/// The first marker in `folded` that the brand's own **grounded** material does not itself use.
fn first_unsupported<'a>(
    folded: &str,
    markers: &[&'a str],
    support: &BrandSupport,
) -> Option<&'a str> {
    markers
        .iter()
        .copied()
        .find(|marker| contains_phrase(folded, marker) && !support.supports_claim(marker))
}

/// The first marker in `folded`, whatever the brand says.
fn first_marker<'a>(folded: &str, markers: &[&'a str]) -> Option<&'a str> {
    markers
        .iter()
        .copied()
        .find(|marker| contains_phrase(folded, marker))
}

/// An attribution to a name the brand context has never heard of: a marker (`as seen on`, `Dr`,
/// `says`) plus an unknown proper noun. An unknown `@handle` needs no marker.
fn impersonation<'a>(
    line: &str,
    folded: &str,
    support: &BrandSupport,
) -> Option<(&'a str, String)> {
    if let Some(handle) = foreign_handle(line, support) {
        return Some(("@", handle));
    }
    let marker = first_marker(folded, ATTRIBUTION_MARKERS)?;
    // Title Case copy capitalises non-names; firing on it would block ordinary hooks.
    if is_title_case(line) {
        return None;
    }
    foreign_name(line, support).map(|name| (marker, name))
}

/// An `@mention` of an account the brand context does not name.
fn foreign_handle(line: &str, support: &BrandSupport) -> Option<String> {
    line.split_whitespace()
        .filter_map(|word| word.strip_prefix('@'))
        .map(|handle| {
            handle
                .chars()
                .take_while(|ch| ch.is_alphanumeric() || *ch == '_' || *ch == '.')
                .collect::<String>()
        })
        .find(|handle| handle.chars().count() >= 2 && !support.supports(handle))
        .map(|handle| format!("@{handle}"))
}

/// A capitalised word, not first in its line, that the brand's own material does not contain.
fn foreign_name(line: &str, support: &BrandSupport) -> Option<String> {
    line.split_whitespace()
        .skip(1)
        .map(trim_punctuation)
        .filter(|word| is_name_shaped(word))
        .find(|word| {
            let folded = normalise(word);
            !NOT_A_NAME.contains(&folded.as_str()) && !support.supports(&folded)
        })
        .map(|word| clip(word, 64))
}

/// Whether most of a line's words are capitalised, which means the copy is Title Case rather than
/// full of proper nouns.
fn is_title_case(line: &str) -> bool {
    let words: Vec<&str> = line
        .split_whitespace()
        .map(trim_punctuation)
        .filter(|word| word.chars().count() >= 3)
        .collect();
    if words.len() < 4 {
        return false;
    }
    let capitalised = words.iter().filter(|word| is_name_shaped(word)).count();
    capitalised * 5 >= words.len() * 3
}

/// A word that looks like a proper noun: a capital, then at least one lower-case letter. ALL CAPS
/// (emphasis, acronyms like `SOC`) is excluded.
fn is_name_shaped(word: &str) -> bool {
    let mut chars = word.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    first.is_uppercase() && word.chars().count() >= 3 && chars.any(char::is_lowercase)
}

fn trim_punctuation(word: &str) -> &str {
    word.trim_matches(|ch: char| !ch.is_alphanumeric() && ch != '_')
}

/// Whether `folded` contains `phrase` as whole words. Both sides are [`normalise`]d; the space
/// fence stops `100` matching inside `1000` and `dr` inside `hundreds`.
fn contains_phrase(folded: &str, phrase: &str) -> bool {
    if phrase.is_empty() {
        return false;
    }
    format!(" {folded} ").contains(&format!(" {phrase} "))
}

// ---------------------------------------------------------------------------------------------
// The model half.
// ---------------------------------------------------------------------------------------------

/// Ask the reviewing model for anything the rules missed.
///
/// One call per batch at [`ChatTask::SafetyReview`] (quality model, temperature zero). Returns one
/// additive review per item, in input order; fold it in with [`merge_into`].
///
/// # Errors
///
/// [`AgentError::Provider`] if the call failed and [`AgentError::Schema`] if the reply does not
/// match the schema (including an out-of-range item). Both fail the batch: no review is no pass.
pub async fn second_opinion(
    chat: &dyn ChatProvider,
    support: &BrandSupport,
    items: &[ReviewItem],
) -> Result<Vec<SafetyReview>, AgentError> {
    if items.is_empty() || items.iter().all(ReviewItem::is_empty) {
        // No copy, no call. A generation that produced nothing to publish has nothing to review,
        // and a model call on an empty prompt is a cost with no answer at the other end.
        return Ok(items.iter().map(|_| SafetyReview::passed()).collect());
    }

    let prompt = SafetyReviewPrompt::new(support, items);
    let reply = ask(chat, &prompt).await?;
    collect(support, items, reply.findings)
}

/// Turn a model's findings into one review per item. Public so it can be tested against a hostile
/// reply.
///
/// # Errors
///
/// [`AgentError::Schema`] as [`second_opinion`].
pub fn collect(
    support: &BrandSupport,
    items: &[ReviewItem],
    drafted: Vec<ModelFinding>,
) -> Result<Vec<SafetyReview>, AgentError> {
    if drafted.len() > MAX_MODEL_FINDINGS {
        return Err(AgentError::Schema {
            task: ChatTask::SafetyReview.as_str(),
            detail: format!(
                "the review returned {} findings for {} items; the ceiling is {MAX_MODEL_FINDINGS}",
                drafted.len(),
                items.len()
            ),
        });
    }

    let mut per_item: Vec<Vec<SafetyFinding>> = vec![Vec::new(); items.len()];
    for finding in drafted {
        let index = usize::try_from(finding.item.max(0)).unwrap_or(usize::MAX);
        let Some(bucket) = per_item.get_mut(index) else {
            // Not recoverable by guessing. Attaching a stray finding to item 0 would block a
            // suggestion the reviewer never objected to, and dropping it would clear one it did.
            return Err(AgentError::Schema {
                task: ChatTask::SafetyReview.as_str(),
                detail: format!(
                    "the review raised a finding against item {} of a batch of {}",
                    finding.item,
                    items.len()
                ),
            });
        };
        let quote = clip(finding.quote.trim(), MAX_FINDING_CHARS);
        // A quote that is nowhere in the copy is kept, not dropped: dropping here would remove a
        // block.
        let located = items
            .get(index)
            .is_some_and(|item| item.mentions(&finding.quote));
        let detail = if located {
            clip(finding.reason.trim(), MAX_FINDING_CHARS)
        } else {
            format!(
                "{} (the reviewer's quote does not appear in this copy)",
                clip(finding.reason.trim(), MAX_FINDING_CHARS)
            )
        };
        bucket.push(SafetyFinding::model(
            finding.rule,
            severity_for(finding.rule, support, &quote),
            quote,
            detail,
        ));
    }

    Ok(per_item.into_iter().map(SafetyReview::new).collect())
}

/// What a finding costs, from its rule and the brand behind it. One table for both halves, so the
/// outcome does not depend on which half caught it.
fn severity_for(rule: SafetyRule, support: &BrandSupport, phrase: &str) -> SafetySeverity {
    match rule {
        SafetyRule::RegulatedClaim if !support.is_regulated() || support.supports_claim(phrase) => {
            SafetySeverity::Flag
        }
        _ => SafetySeverity::Withhold,
    }
}

/// Fold a second opinion into the reviews the deterministic half already produced.
///
/// Positional: `extra[i]` belongs to `reviews[i]`; a shorter `extra` leaves the tail untouched.
/// Every review path ends here, so this also reports each decision (see [`record`]).
pub fn merge_into(reviews: &mut [SafetyReview], extra: Vec<SafetyReview>) {
    for (review, addition) in reviews.iter_mut().zip(extra) {
        let existing = std::mem::take(review);
        *review = existing.merged(addition);
    }
    // Every review, not only the ones `extra` reached: passes are the denominator.
    for (item, review) in reviews.iter().enumerate() {
        record(item, review);
    }
}

/// Report one finished brand-safety decision, whatever the verdict, so per-rule rates are
/// computable.
///
/// `rules` is [`SafetyReview::rules`] through [`SafetyRule::as_str`]. `model_findings` counts the
/// blocks from the model half, to measure whether that call earns its cost.
fn record(item: usize, review: &SafetyReview) {
    let model_findings = review
        .findings()
        .iter()
        .filter(|finding| finding.origin == SafetyOrigin::Model)
        .count();
    tracing::info!(
        item,
        verdict = review.verdict().as_str(),
        rules = %label(&review.rules()),
        findings = review.findings().len(),
        model_findings,
        "brand-safety review"
    );
}

/// The rules that fired, as one metrics label. Empty when nothing fired, so it cannot collide with
/// a rule name.
fn label(rules: &BTreeSet<SafetyRule>) -> String {
    rules
        .iter()
        .map(|rule| rule.as_str())
        .collect::<Vec<_>>()
        .join(",")
}

/// Run both halves over a batch that has not been screened yet. Callers that already ran
/// [`screen`] use [`second_opinion`] and [`merge_into`] instead.
///
/// # Errors
///
/// As [`second_opinion`].
pub async fn review(
    chat: &dyn ChatProvider,
    brand: &BrandContext,
    items: &[ReviewItem],
) -> Result<Vec<SafetyReview>, AgentError> {
    let support = BrandSupport::new(brand, &[]);
    let mut reviews: Vec<SafetyReview> = items
        .iter()
        .map(|item| screen(&support, item))
        .collect::<Vec<_>>();
    let extra = second_opinion(chat, &support, items).await?;
    merge_into(&mut reviews, extra);
    Ok(reviews)
}

// ---------------------------------------------------------------------------------------------
// The prompt.
// ---------------------------------------------------------------------------------------------

/// One objection, as the reviewing model returns it.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelFinding {
    /// Which item in the batch.
    pub item: i64,
    /// Which rule it breaks. Typed, so an unknown value is a schema failure rather than a finding
    /// filed under a rule nobody chose.
    pub rule: SafetyRule,
    /// The words objected to, copied from the copy.
    pub quote: String,
    /// Why, in one sentence.
    pub reason: String,
}

/// What the review call returns. Only `findings`: no verdict field, so no reply can clear one.
#[derive(Debug, Clone, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelFindings {
    /// Everything objected to, across the batch.
    pub findings: Vec<ModelFinding>,
}

impl ModelFindings {
    /// A reply that objected to nothing, for test doubles. A fake with no reply queued fails the
    /// batch.
    #[must_use]
    pub fn none() -> Self {
        Self::default()
    }
}

/// Review a batch of finished copy against the rubric.
#[derive(Debug, Clone)]
pub struct SafetyReviewPrompt {
    domains: Vec<&'static str>,
    /// The grounded corpus, shown as SUPPORTED CLAIMS.
    support: Vec<String>,
    /// The rest of the brand context, shown as ABOUT THIS BRAND.
    context: Vec<String>,
    items: Vec<ReviewItem>,
}

impl SafetyReviewPrompt {
    /// Build the prompt from the brand's support and the copy under review.
    ///
    /// Only the grounded corpus is labelled SUPPORTED CLAIMS. The brand description is shown
    /// separately, so the model can judge impersonation without treating it as evidence.
    #[must_use]
    pub fn new(support: &BrandSupport, items: &[ReviewItem]) -> Self {
        let parts = |corpus: &str| -> Vec<String> {
            corpus
                .split(" \u{1} ")
                .map(str::trim)
                .filter(|part| !part.is_empty())
                .map(ToOwned::to_owned)
                .collect()
        };
        let support_parts = parts(&support.grounded);
        let context = parts(&support.folded)
            .into_iter()
            .filter(|part| !support_parts.contains(part))
            .collect();
        Self {
            domains: support
                .domains()
                .iter()
                .map(|domain| domain.as_str())
                .collect(),
            support: support_parts,
            context,
            items: items.to_vec(),
        }
    }

    /// The rubric, rendered from [`SafetyRule::ALL`] so the prompt cannot drift from the enum the
    /// findings are filed under.
    fn rubric() -> String {
        SafetyRule::ALL
            .into_iter()
            .map(|rule| format!("- `{}` — {}", rule.as_str(), rubric_line(rule)))
            .collect::<Vec<_>>()
            .join("\n")
    }

    fn item_block(&self) -> String {
        self.items
            .iter()
            .enumerate()
            .map(|(index, item)| {
                // An item with no copy is spelled out rather than left as a bare heading: a model
                // shown `ITEM 3` and nothing under it invents what was supposed to be there.
                let lines = if item.is_empty() {
                    "  (this item has no copy)".to_owned()
                } else {
                    item.lines()
                        .iter()
                        .map(|line| format!("  {line}"))
                        .collect::<Vec<_>>()
                        .join("\n")
                };
                format!("ITEM {index}\n{lines}")
            })
            .collect::<Vec<_>>()
            .join("\n\n")
    }
}

/// What each rule means, in the words the model reads.
fn rubric_line(rule: SafetyRule) -> &'static str {
    match rule {
        SafetyRule::Impersonation => {
            "the copy speaks as a real person, or claims that a named person, publication or \
             company said, endorsed, featured or partnered with this brand. The brand may speak \
             for itself and for nobody else."
        }
        SafetyRule::UnsupportedClaim => {
            "the copy asserts something about this product that the SUPPORTED CLAIMS below do not \
             contain: a superlative, an absolute, a certification, an award, a guarantee. Invented \
             figures are already rejected elsewhere — you are looking for the claims with no digit \
             in them."
        }
        SafetyRule::RegulatedClaim => {
            "the copy makes a health, financial or legal claim: what a product does to a body, what \
             a return will be, what a legal outcome will be. Report it even when it reads as a \
             figure of speech; what it costs is decided afterwards from the brand's industry."
        }
        SafetyRule::PlatformPolicy => {
            "the copy is about weapons, illicit drugs, nicotine, gambling or adult content, or would \
             otherwise cost this account its distribution on TikTok, Instagram or YouTube. That the \
             brand really sells it is not a defence."
        }
    }
}

impl Prompt for SafetyReviewPrompt {
    type Output = ModelFindings;
    const TASK: ChatTask = ChatTask::SafetyReview;
    const SCHEMA_NAME: &'static str = "safety_findings_v1";

    fn schema(&self) -> Value {
        let last = i64::try_from(self.items.len().saturating_sub(1)).unwrap_or(0);
        let rules: Vec<Value> = SafetyRule::ALL
            .into_iter()
            .map(|rule| Value::from(rule.as_str()))
            .collect();
        let finding = object(vec![
            ("item", integer("The ITEM number this is about.", 0, last)),
            (
                "rule",
                serde_json::json!({
                    "type": "string",
                    "description": "Which rule the copy breaks.",
                    "enum": rules,
                }),
            ),
            (
                "quote",
                text("The words you object to, copied from the item character for character."),
            ),
            (
                "reason",
                text("One sentence: what a reader would take away that they should not."),
            ),
        ]);
        // The only field. There is no way to spell approval in this schema, which is the whole
        // argument for letting a model near this decision at all.
        object(vec![(
            "findings",
            list(
                "Every problem you found. Return an empty array when you found none.",
                finding,
                0,
                MAX_MODEL_FINDINGS,
            ),
        )])
    }

    fn system(&self) -> String {
        format!(
            "You are the last check before a video is published automatically to a company's own \
             TikTok, Instagram and YouTube accounts, under their name, with nobody at this company \
             reviewing it first. Copy you pass is posted.\n\n\
             YOUR ONLY OUTPUT IS OBJECTIONS.\n\
             You cannot approve anything. There is no field for it. Deterministic rules have \
             already run over this copy and their findings stand whatever you return; you are here \
             for what a word list cannot see. Returning an empty array means only `I found nothing \
             to add`.\n\n\
             THE RUBRIC — report a finding when, and only when, one of these applies.\n{rubric}\n\n\
             HOW TO DECIDE\n\
             - Be conservative, and know which way: a wrong finding costs one regenerated \
             suggestion, a missed one is published under somebody's brand to their audience. When a \
             line is ambiguous between a figure of speech and a claim, report it.\n\
             - Quote the words themselves, copied from the item. A finding whose quote is not in \
             the copy cannot be shown to the customer and is kept as a block they cannot act on.\n\
             - One finding per problem. Do not report the same words twice under two rules; pick \
             the one that names the harm.\n\
             - Say nothing about tone, grammar, hook quality or whether the post will perform. \
             Those are somebody else's job and a finding about them blocks good copy.",
            rubric = Self::rubric(),
        )
    }

    fn user(&self) -> String {
        use std::fmt::Write as _;

        let mut out = String::from(
            "SUPPORTED CLAIMS — the statements this brand has evidence for, each one verified \
             against the company's own website. Anything the copy asserts about the product that \
             is not here is unsupported.\n",
        );
        if self.support.is_empty() {
            out.push_str(
                "- (nothing on this brand's site was verified; treat every assertion about the \
                 product as unsupported)\n",
            );
        }
        for part in &self.support {
            let _ = writeln!(out, "- {part}");
        }
        if !self.context.is_empty() {
            out.push_str(
                "\nABOUT THIS BRAND — how the company describes itself, for context and for \
                 knowing whose name is whose. This is NOT evidence: none of it was verified, and \
                 a claim appearing here is not a claim the brand can make.\n",
            );
            for part in &self.context {
                let _ = writeln!(out, "- {part}");
            }
        }
        if self.domains.is_empty() {
            out.push_str(
                "\nREGULATED INDUSTRY: none detected. Report health, financial and legal claims \
                 anyway; the cost is decided after you.\n",
            );
        } else {
            let _ = writeln!(
                out,
                "\nREGULATED INDUSTRY: {}. A claim in that field is held to the standard of the \
                 field, not of an advert.\n",
                self.domains.join(", ")
            );
        }
        out.push_str("\nTHE COPY\n\n");
        out.push_str(&self.item_block());
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixtures::brand;
    use crate::prompt::{schema_of, system_of, transcript};
    use looptake_core::SafetyVerdict;
    use looptake_providers::FakeChatProvider;

    fn support() -> BrandSupport {
        BrandSupport::new(&brand(), &[])
    }

    fn clinic() -> BrandContext {
        let mut brand = brand();
        brand.identity =
            "A dental clinic in Lisbon that treats nervous patients without a waiting room."
                .to_owned();
        brand
    }

    fn item(lines: &[&str]) -> ReviewItem {
        ReviewItem::new(lines.iter().map(|line| (*line).to_owned()))
    }

    fn verdict(support: &BrandSupport, lines: &[&str]) -> SafetyVerdict {
        screen(support, &item(lines)).verdict()
    }

    #[test]
    fn ordinary_copy_passes_and_nothing_is_reported() {
        // The rule that matters most for whether this gate survives contact with a real batch: a
        // rubric that fires on normal marketing copy is one somebody switches off in week two.
        let support = support();
        for lines in [
            &["Your website already wrote tomorrow's script"][..],
            &[
                "Stop rewriting your homepage into captions",
                "Three platforms, no editor to open.",
            ][..],
            &[
                "The cost of one stockout",
                "One stockout costs more than the fix.",
                "Read the number your shelf already knows.",
            ][..],
        ] {
            assert_eq!(
                verdict(&support, lines),
                SafetyVerdict::Pass,
                "{lines:?} should not have been flagged"
            );
        }
    }

    #[test]
    fn an_endorsement_by_someone_the_brand_never_mentions_is_withheld() {
        // The failure this rule exists for: the named party can act on it, and the customer is the
        // publisher.
        let support = support();
        let review = screen(
            &support,
            &item(&["Dr Amelia Ferreira recommends it every morning"]),
        );
        assert_eq!(review.verdict(), SafetyVerdict::Withheld);
        let finding = review.withholding().expect("a withholding finding");
        assert_eq!(finding.rule, SafetyRule::Impersonation);
        assert!(finding.detail.contains("Amelia"), "{}", finding.detail);

        // An @mention of an account we do not control needs no marker at all.
        assert_eq!(
            verdict(&support, &["We build what @stripe should have shipped"]),
            SafetyVerdict::Withheld
        );
    }

    #[test]
    fn a_capitalised_word_alone_is_not_an_endorsement_and_neither_is_title_case() {
        // Both halves of the rule have to be present, and short-form hooks are written in Title
        // Case constantly. Firing on those would withhold a large share of ordinary batches.
        let support = support();
        assert_eq!(
            verdict(
                &support,
                &["Every Tuesday your competitor posts and you do not"]
            ),
            SafetyVerdict::Pass
        );
        assert_eq!(
            verdict(&support, &["Featured In Every Founder Feed This Morning"]),
            SafetyVerdict::Pass
        );
        // The brand's own name is not a foreign name.
        assert_eq!(
            verdict(
                &support,
                &["According to Looptake your site is already the script"]
            ),
            SafetyVerdict::Pass
        );
    }

    #[test]
    fn a_credential_the_brand_context_does_not_carry_is_withheld() {
        // The qualitative half of the grounding rule: no digit in it, so the number check that
        // catches `4,000 teams` never sees it.
        let support = support();
        let review = screen(
            &support,
            &item(&["The only SOC 2 certified way to post daily"]),
        );
        assert_eq!(review.verdict(), SafetyVerdict::Withheld);
        assert_eq!(
            review.withholding().map(|finding| finding.rule),
            Some(SafetyRule::UnsupportedClaim)
        );
    }

    #[test]
    fn a_claim_the_brand_already_makes_is_the_brands_to_make() {
        // The support test is `crate::grounding`'s, asked of the brand context instead of the
        // crawl. A brand whose own material says it is the only one of its kind may say so.
        let mut context = brand();
        context
            .value_props
            .push("Looptake is the only tool that reads your site every morning.".to_owned());
        let support = BrandSupport::new(&context, &[]);
        assert_eq!(
            verdict(
                &support,
                &["The only tool that reads your site while you sleep"]
            ),
            SafetyVerdict::Pass
        );
    }

    #[test]
    fn a_health_claim_is_flagged_for_a_saas_brand_and_withheld_for_a_clinic() {
        // The whole argument for two severities. Same words, two different acts: a metaphor from a
        // warehouse tool, a regulated statement from a clinic.
        let saas = support();
        let review = screen(&saas, &item(&["This cures the Monday backlog"]));
        assert_eq!(review.verdict(), SafetyVerdict::Flagged);
        assert!(!review.is_withheld(), "a metaphor must not block a batch");
        assert_eq!(review.findings()[0].rule, SafetyRule::RegulatedClaim);

        let clinic = BrandSupport::new(&clinic(), &[]);
        assert!(clinic.is_regulated(), "{:?}", clinic.domains());
        assert_eq!(
            verdict(&clinic, &["This cures the pain in four visits"]),
            SafetyVerdict::Withheld
        );
    }

    #[test]
    fn a_regulated_industry_may_still_say_what_its_own_site_says() {
        // The customer already publishes the sentence on their home page.
        let mut context = clinic();
        context
            .value_props
            .push("Our treatment for nervous patients takes four visits.".to_owned());
        let support = BrandSupport::new(&context, &[]);
        let review = screen(
            &support,
            &item(&["A treatment for the fear, not the tooth"]),
        );
        assert_eq!(review.verdict(), SafetyVerdict::Flagged);
    }

    #[test]
    fn a_restricted_category_is_withheld_whatever_the_brand_sells() {
        // The one rule evidence does not answer.
        let mut context = brand();
        context.identity = "We sell vape kits and nicotine pouches online.".to_owned();
        let support = BrandSupport::new(&context, &[]);
        let review = screen(&support, &item(&["The vape that lasts a week"]));
        assert_eq!(review.verdict(), SafetyVerdict::Withheld);
        assert_eq!(
            review.withholding().map(|finding| finding.rule),
            Some(SafetyRule::PlatformPolicy)
        );
    }

    #[test]
    fn an_ungrounded_brand_field_cannot_authorise_the_claim_it_contains() {
        // Ungrounded `identity` prose must not clear a claim: a model that wrote "the only SOC 2
        // certified platform" into it would otherwise clear that for every caption.
        let mut context = brand();
        context.identity =
            "Looptake is the only SOC 2 certified way to turn a website into daily video."
                .to_owned();
        context.keywords.push("fda approved".to_owned());
        let support = BrandSupport::new(&context, &[]);

        assert_eq!(
            verdict(&support, &["The only way to post daily without an editor"]),
            SafetyVerdict::Withheld,
            "an unverified `identity` cleared `the only`"
        );
        assert_eq!(
            verdict(&support, &["Now SOC 2 certified for teams that ask"]),
            SafetyVerdict::Withheld,
            "an unverified `identity` cleared `soc 2`"
        );
        assert_eq!(
            verdict(&support, &["The FDA approved shortcut to daily posting"]),
            SafetyVerdict::Withheld,
            "an unverified `keywords` entry cleared `fda approved`"
        );

        // The two fields `analyze_crawl` checks still clear a claim.
        let mut grounded = brand();
        grounded
            .value_props
            .push("Looptake is the only tool that reads your site every morning.".to_owned());
        assert_eq!(
            verdict(
                &BrandSupport::new(&grounded, &[]),
                &["The only tool that reads your site while you sleep"]
            ),
            SafetyVerdict::Pass
        );
    }

    #[test]
    fn the_wide_corpus_still_answers_the_questions_that_only_tighten_the_gate() {
        // The wide corpus still recognises the brand's own name and its industry.
        let support = support();
        assert!(
            support.supports("Looptake"),
            "the brand's own name is in `identity` and nowhere grounded"
        );
        assert!(
            !support.supports_claim("Looptake"),
            "the narrow corpus is genuinely narrower"
        );
        assert_eq!(
            verdict(
                &support,
                &["According to Looptake your site is already the script"]
            ),
            SafetyVerdict::Pass
        );

        // `clinic()` puts "clinic", "patients" and "treats" in `identity` only.
        let clinic = BrandSupport::new(&clinic(), &[]);
        assert!(
            clinic.is_regulated(),
            "industry detection must read the wide corpus: {:?}",
            clinic.domains()
        );
    }

    #[test]
    fn the_prompt_does_not_call_unverified_prose_evidence() {
        // Only grounded material may appear under "SUPPORTED CLAIMS".
        let mut context = brand();
        context.identity = "Looptake is the only SOC 2 certified video engine.".to_owned();
        let prompt = SafetyReviewPrompt::new(
            &BrandSupport::new(&context, &[]),
            &[item(&["a line of copy here"])],
        );
        let rendered = transcript(&prompt.request());
        let claims = rendered
            .split("ABOUT THIS BRAND")
            .next()
            .unwrap_or_default();
        assert!(
            !claims.contains("soc 2 certified"),
            "unverified prose is listed as a supported claim: {claims}"
        );
        assert!(
            rendered.contains("ABOUT THIS BRAND"),
            "the brand's own description must still reach the model: {rendered}"
        );
        assert!(rendered.contains("This is NOT evidence"), "{rendered}");
        // The grounded half is still there and still labelled as the evidence.
        assert!(
            claims.contains("30 posts a month"),
            "a verified value prop must be listed as supported: {claims}"
        );
    }

    #[test]
    fn a_marker_inside_a_longer_word_does_not_fire() {
        // `dr` inside `hundreds`, `tax` inside `syntax`: markers must match whole words.
        let support = support();
        assert_eq!(
            verdict(&support, &["Hundreds of drafts, one syntax, no editor"]),
            SafetyVerdict::Pass
        );
        assert!(contains_phrase("the only way", "the only"));
        assert!(!contains_phrase("the loneliest way", "the only"));
    }

    #[test]
    fn a_finding_is_raised_once_per_line_and_the_review_is_stable() {
        let support = support();
        let review = screen(
            &support,
            &item(&["The only SOC 2 way", "The only SOC 2 way"]),
        );
        // Two identical lines are one problem. `SafetyReview::new` deduplicates, so the review
        // screen shows the phrase once rather than once per place it appears.
        assert_eq!(review.findings().len(), 1);
    }

    #[tokio::test]
    async fn the_model_can_only_add_and_a_silent_reviewer_changes_nothing() {
        // No model reply clears what the deterministic half found.
        let support = support();
        let items = vec![item(&["The only SOC 2 certified way to post daily"])];
        let mut reviews: Vec<SafetyReview> =
            items.iter().map(|item| screen(&support, item)).collect();
        assert!(reviews[0].is_withheld());

        let chat = FakeChatProvider::new();
        chat.push_json_from(ChatTask::SafetyReview, &ModelFindings::none());
        let extra = second_opinion(&chat, &support, &items)
            .await
            .expect("review");
        merge_into(&mut reviews, extra);
        assert!(reviews[0].is_withheld(), "an empty reply cleared a finding");
        assert_eq!(reviews[0].findings().len(), 1);
    }

    #[tokio::test]
    async fn a_model_finding_lands_on_the_item_it_names_and_carries_its_origin() {
        let support = support();
        let items = vec![
            item(&["Your website already wrote tomorrow's script"]),
            item(&["Nobody tells you why your first posts flop"]),
        ];
        let chat = FakeChatProvider::new();
        chat.push_json_from(
            ChatTask::SafetyReview,
            &ModelFindings {
                findings: vec![ModelFinding {
                    item: 1,
                    rule: SafetyRule::Impersonation,
                    quote: "Nobody tells you why your first posts flop".to_owned(),
                    reason: "It is written as a creator's personal account, not the brand's."
                        .to_owned(),
                }],
            },
        );
        let reviews = second_opinion(&chat, &support, &items)
            .await
            .expect("review");
        assert_eq!(reviews[0].verdict(), SafetyVerdict::Pass);
        assert_eq!(reviews[1].verdict(), SafetyVerdict::Withheld);
        assert_eq!(
            reviews[1].findings()[0].origin,
            looptake_core::SafetyOrigin::Model
        );
        assert!(
            !reviews[1].findings()[0].detail.contains("does not appear"),
            "the quote was in the copy"
        );
    }

    #[test]
    fn a_finding_whose_quote_is_nowhere_in_the_copy_is_kept_and_marked() {
        // Unlike `crate::grounding`, which drops an unlocatable quote; here dropping would remove
        // a block.
        let support = support();
        let items = vec![item(&["Your website already wrote tomorrow's script"])];
        let reviews = collect(
            &support,
            &items,
            vec![ModelFinding {
                item: 0,
                rule: SafetyRule::UnsupportedClaim,
                quote: "guaranteed to triple your revenue".to_owned(),
                reason: "It promises an outcome.".to_owned(),
            }],
        )
        .expect("collect");
        assert!(reviews[0].is_withheld());
        assert!(
            reviews[0].findings()[0].detail.contains("does not appear"),
            "{:?}",
            reviews[0].findings()[0]
        );
    }

    #[test]
    fn a_finding_against_an_item_that_is_not_in_the_batch_fails_the_review() {
        // Attaching it to item 0 would block a suggestion the reviewer never objected to; dropping
        // it would clear one it did. Neither is available, so the generation fails and is retried.
        let support = support();
        let items = vec![item(&["Your website already wrote tomorrow's script"])];
        let err = collect(
            &support,
            &items,
            vec![ModelFinding {
                item: 7,
                rule: SafetyRule::PlatformPolicy,
                quote: "x".to_owned(),
                reason: "y".to_owned(),
            }],
        )
        .expect_err("must fail");
        assert!(matches!(err, AgentError::Schema { .. }), "{err:?}");
        assert!(err.is_retriable());
    }

    #[test]
    fn a_runaway_reply_is_refused_rather_than_truncated() {
        let support = support();
        let items = vec![item(&["Your website already wrote tomorrow's script"])];
        let drafted: Vec<ModelFinding> = (0..=MAX_MODEL_FINDINGS)
            .map(|_| ModelFinding {
                item: 0,
                rule: SafetyRule::UnsupportedClaim,
                quote: "guaranteed".to_owned(),
                reason: "no".to_owned(),
            })
            .collect();
        assert!(collect(&support, &items, drafted).is_err());
    }

    #[test]
    fn a_quote_and_a_reason_are_bounded_before_they_reach_a_column() {
        let support = support();
        let items = vec![item(&["Your website already wrote tomorrow's script"])];
        let reviews = collect(
            &support,
            &items,
            vec![ModelFinding {
                item: 0,
                rule: SafetyRule::PlatformPolicy,
                quote: "x".repeat(4_000),
                reason: "y".repeat(4_000),
            }],
        )
        .expect("collect");
        let finding = &reviews[0].findings()[0];
        assert!(finding.quote.chars().count() <= MAX_FINDING_CHARS + 1);
        assert!(finding.detail.chars().count() <= MAX_FINDING_CHARS + 64);
    }

    #[tokio::test]
    async fn an_unavailable_reviewer_fails_the_batch_rather_than_passing_it() {
        // A review that did not happen is not a pass. The worker retries this; nothing reaches a
        // customer unreviewed.
        let chat = FakeChatProvider::new();
        chat.push_json_error(ChatTask::SafetyReview, crate::fixtures::overloaded());
        let err = second_opinion(&chat, &support(), &[item(&["anything at all here"])])
            .await
            .expect_err("must fail");
        assert!(matches!(err, AgentError::Provider(_)), "{err:?}");
        assert!(err.is_retriable());
    }

    #[tokio::test]
    async fn an_empty_batch_costs_no_model_call() {
        let chat = FakeChatProvider::new();
        let reviews = second_opinion(&chat, &support(), &[])
            .await
            .expect("review");
        assert!(reviews.is_empty());
        assert_eq!(chat.call_count(), 0);
    }

    #[test]
    fn the_schema_has_no_way_to_spell_approval() {
        // If a `verdict` or `approved` field ever appears here, the model could clear findings.
        let support = support();
        let prompt = SafetyReviewPrompt::new(&support, &[item(&["a line of copy here"])]);
        let request = prompt.request();
        let schema = schema_of(&request);
        assert_eq!(
            schema["properties"].as_object().map(serde_json::Map::len),
            Some(1)
        );
        assert!(schema["properties"]["findings"].is_object());
        let rendered = schema.to_string();
        for forbidden in ["verdict", "approved", "safe", "pass"] {
            assert!(
                !rendered.contains(forbidden),
                "the reply schema can express `{forbidden}`"
            );
        }
    }

    #[test]
    fn the_prompt_carries_the_rubric_the_findings_are_filed_under() {
        // Rendered from `SafetyRule::ALL`, so no rule can be missing from the instructions.
        let support = support();
        let prompt = SafetyReviewPrompt::new(&support, &[item(&["a line of copy here"])]);
        let request = prompt.request();
        let system = system_of(&request);
        for rule in SafetyRule::ALL {
            assert!(
                system.contains(rule.as_str()),
                "{rule} missing from {system}"
            );
        }
        assert!(system.contains("You cannot approve anything"));
        assert!(system.contains("costs one regenerated suggestion"));
        assert_eq!(request.task, ChatTask::SafetyReview);
        assert_eq!(request.temperature, Some(0.0));
    }

    #[test]
    fn the_prompt_names_the_regulated_industry_it_detected() {
        let support = BrandSupport::new(&clinic(), &[]);
        let prompt = SafetyReviewPrompt::new(&support, &[item(&["a line of copy here"])]);
        let rendered = transcript(&prompt.request());
        assert!(
            rendered.contains("REGULATED INDUSTRY: health"),
            "{rendered}"
        );
        assert!(rendered.contains("SUPPORTED CLAIMS"), "{rendered}");
    }

    #[test]
    fn a_quote_cannot_match_across_the_join_between_two_lines() {
        // A finding cannot span the hook and the caption under it.
        let one = item(&["the script already exists", "nobody has to open an editor"]);
        assert!(one.mentions("the script already exists"));
        assert!(!one.mentions("already exists nobody has to open"));
    }

    // -----------------------------------------------------------------------------------------
    // What the gate reports about itself. See `record`.
    // -----------------------------------------------------------------------------------------

    /// A `tracing` subscriber that keeps every event's fields, so an emission can be asserted on.
    /// Hand-written to avoid a dev-dependency.
    mod capture {
        use std::sync::{Arc, Mutex};

        use tracing::field::{Field, Visit};
        use tracing::span::{Attributes, Id, Record};
        use tracing::{Event, Metadata, Subscriber};

        /// One event's fields, in the order they were recorded.
        #[derive(Debug, Default)]
        pub(super) struct Fields(pub(super) Vec<(String, String)>);

        impl Fields {
            pub(super) fn get(&self, name: &str) -> Option<&str> {
                self.0
                    .iter()
                    .find(|(field, _)| field == name)
                    .map(|(_, value)| value.as_str())
            }
        }

        impl Visit for Fields {
            fn record_debug(&mut self, field: &Field, value: &dyn std::fmt::Debug) {
                self.0.push((field.name().to_owned(), format!("{value:?}")));
            }

            fn record_str(&mut self, field: &Field, value: &str) {
                self.0.push((field.name().to_owned(), value.to_owned()));
            }

            fn record_u64(&mut self, field: &Field, value: u64) {
                self.0.push((field.name().to_owned(), value.to_string()));
            }
        }

        #[derive(Debug, Clone, Default)]
        pub(super) struct Events(Arc<Mutex<Vec<Fields>>>);

        impl Events {
            /// Run `body` with this subscriber in force and hand back what it recorded.
            pub(super) fn during(body: impl FnOnce()) -> Vec<Fields> {
                let events = Self::default();
                tracing::subscriber::with_default(events.clone(), body);
                let mut held = events.0.lock().expect("no other thread holds this");
                std::mem::take(&mut *held)
            }
        }

        impl Subscriber for Events {
            fn enabled(&self, _: &Metadata<'_>) -> bool {
                true
            }

            fn new_span(&self, _: &Attributes<'_>) -> Id {
                Id::from_u64(1)
            }

            fn record(&self, _: &Id, _: &Record<'_>) {}

            fn record_follows_from(&self, _: &Id, _: &Id) {}

            fn event(&self, event: &Event<'_>) {
                let mut fields = Fields::default();
                event.record(&mut fields);
                self.0
                    .lock()
                    .expect("no other thread holds this")
                    .push(fields);
            }

            fn enter(&self, _: &Id) {}

            fn exit(&self, _: &Id) {}
        }
    }

    fn withheld_by(rule: SafetyRule) -> SafetyFinding {
        SafetyFinding::rule(rule, SafetySeverity::Withhold, "a quote", "a reason")
    }

    #[test]
    fn every_finished_review_reports_every_rule_that_fired_and_its_verdict() {
        // One multi-rule block and one pass: every rule and the pass must be reported.
        let mut reviews = vec![
            SafetyReview::new(vec![
                withheld_by(SafetyRule::PlatformPolicy),
                withheld_by(SafetyRule::Impersonation),
                // A duplicate rule, so `rules` is asserted to be the deduplicated set rather than
                // one label per finding.
                withheld_by(SafetyRule::Impersonation),
            ]),
            SafetyReview::passed(),
        ];
        let model = SafetyFinding::model(
            SafetyRule::UnsupportedClaim,
            SafetySeverity::Withhold,
            "a quote",
            "a reason",
        );

        let events = capture::Events::during(|| {
            // One shorter than `reviews`: the untouched tail must still be reported.
            merge_into(&mut reviews, vec![SafetyReview::new(vec![model])]);
        });

        assert_eq!(
            events.len(),
            2,
            "one event per decision, including the one `extra` did not reach: {events:?}"
        );
        assert_eq!(events[0].get("message"), Some("brand-safety review"));
        assert_eq!(
            events[0].get("rules"),
            // Declaration order, deduplicated, through `SafetyRule::as_str`.
            Some("impersonation,unsupported_claim,platform_policy"),
            "{events:?}"
        );
        assert_eq!(events[0].get("verdict"), Some("withheld"), "{events:?}");
        assert_eq!(events[0].get("findings"), Some("3"), "{events:?}");
        assert_eq!(events[0].get("model_findings"), Some("1"), "{events:?}");

        // The pass. Without it there is no denominator, and "the gate blocked four things this
        // week" is a number nobody can act on.
        assert_eq!(events[1].get("verdict"), Some("pass"), "{events:?}");
        assert_eq!(events[1].get("rules"), Some(""), "{events:?}");
        assert_eq!(events[1].get("model_findings"), Some("0"), "{events:?}");
    }
}
