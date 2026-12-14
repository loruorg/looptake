//! Mining content angles, ranking them, and refusing to repeat one this workspace already used.
//!
//! An angle ([`ContentAngle`]) is what a video is about. Novelty is enforced structurally: each
//! angle reduces to a sorted, deduplicated [`fingerprint`], and two angles overlapping by
//! [`NEAR_DUPLICATE_PERCENT`] are the same, so reworded repeats collide. Angles used in the last
//! [`ANGLE_REUSE_WINDOW_DAYS`] are excluded. Ranking ([`rank_score`]) is a fixed integer table,
//! not a model opinion, so it is stable between calls.

use chrono::{DateTime, TimeDelta, Utc};
use looptake_core::{BrandContext, ContentAngle};
use serde_json::Value;

use crate::brand::AngleDraft;
use crate::error::AgentError;
use crate::grounding::{MIN_QUOTE_CHARS, normalise};
use crate::prompt::{GROUNDING_RULE, Prompt, ask, list, object, text};
use looptake_core::ChatTask;
use looptake_providers::ChatProvider;

/// How far back a used angle blocks its own reuse. Matches `BRAND_CONTEXT_MAX_AGE_DAYS`, so an
/// angle becomes eligible again when the brand context is re-derived.
pub const ANGLE_REUSE_WINDOW_DAYS: i64 = 30;

/// Fingerprint overlap, in percent, at which two angles are the same angle. Lower starves the
/// library; higher lets reordered wording through.
pub const NEAR_DUPLICATE_PERCENT: u32 = 60;

/// The most angles one mining call is asked for.
pub const MAX_MINED_ANGLES: usize = 6;

/// Words that say nothing about which angle this is; dropped before fingerprinting.
pub(crate) const STOPWORDS: &[&str] = &[
    "a", "an", "and", "are", "as", "at", "be", "but", "by", "can", "do", "does", "for", "from",
    "get", "has", "have", "how", "in", "is", "it", "its", "make", "more", "most", "no", "not",
    "of", "on", "one", "or", "our", "out", "so", "than", "that", "the", "their", "them", "then",
    "there", "these", "they", "this", "to", "up", "use", "using", "very", "was", "we", "what",
    "when", "which", "while", "who", "why", "will", "with", "you", "your", "yours",
];

/// An angle this workspace has already published: a title and a date, as read off generation rows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UsedAngle {
    /// The angle's title, as it was when it was used.
    pub title: String,
    /// When it was used.
    pub used_at: DateTime<Utc>,
}

impl UsedAngle {
    /// An entry in the reuse history.
    #[must_use]
    pub fn new(title: impl Into<String>, used_at: DateTime<Utc>) -> Self {
        Self {
            title: title.into(),
            used_at,
        }
    }
}

/// Where an angle came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub enum AngleOrigin {
    /// Extracted from the crawl by [`crate::brand`], and therefore quote-grounded.
    Brand,
    /// Proposed by [`mine_angles`] from material that was already grounded.
    Mined,
}

impl AngleOrigin {
    /// The wire string.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Brand => "brand",
            Self::Mined => "mined",
        }
    }
}

impl std::fmt::Display for AngleOrigin {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

/// An angle with its place in the queue.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RankedAngle {
    /// The angle itself.
    pub angle: ContentAngle,
    /// Where it came from.
    pub origin: AngleOrigin,
    /// 0–100. See [`rank_score`].
    pub score: u32,
    /// The identity used for deduplication. Stored so a caller can persist it alongside the
    /// generation and answer "have we said this" without recomputing the same fold differently.
    pub fingerprint: String,
}

/// Reduce a title to the thing that decides whether two angles are the same.
///
/// Content words, lowercased, deduplicated and sorted, so word order does not matter. Falls back
/// to the normalised title when every word is a stopword.
#[must_use]
pub fn fingerprint(title: &str) -> String {
    let flat = normalise(title);
    let mut tokens: Vec<&str> = flat
        .split(' ')
        .filter(|word| !word.is_empty() && !STOPWORDS.contains(word))
        .collect();
    if tokens.is_empty() {
        return flat;
    }
    tokens.sort_unstable();
    tokens.dedup();
    tokens.join(" ")
}

/// How much two fingerprints share, as a percentage of their union (integer Jaccard).
#[must_use]
pub fn overlap_percent(left: &str, right: &str) -> u32 {
    let a: Vec<&str> = left.split(' ').filter(|token| !token.is_empty()).collect();
    let b: Vec<&str> = right.split(' ').filter(|token| !token.is_empty()).collect();
    if a.is_empty() || b.is_empty() {
        return 0;
    }
    let shared = a.iter().filter(|token| b.contains(*token)).count();
    let union = a.len() + b.len() - shared;
    if union == 0 {
        return 0;
    }
    u32::try_from(shared * 100 / union).unwrap_or(100)
}

/// Score an angle 0–100 on how well it will carry a video.
///
/// - **Its title as a hook** (published [`crate::hooks`] scorer), up to 40.
/// - **A number in the proof**, 25 against 8.
/// - **A pain stated at human length**, 15 against 4.
/// - **A premise of usable length**, 10.
/// - **Coming from the crawl** (verified citation), 10.
#[must_use]
pub fn rank_score(angle: &ContentAngle, origin: AngleOrigin) -> u32 {
    let mut points = u32::from(crate::hooks::score(&angle.title).total) * 40 / 100;

    points += if angle.proof.chars().any(|c| c.is_ascii_digit()) {
        25
    } else {
        8
    };

    let pain_words = angle.audience_pain.split_whitespace().count();
    points += if (4..=24).contains(&pain_words) {
        15
    } else {
        4
    };

    let premise_words = angle.premise.split_whitespace().count();
    if (6..=28).contains(&premise_words) {
        points += 10;
    }

    if origin == AngleOrigin::Brand {
        points += 10;
    }

    points.min(100)
}

/// Everything the brand context stands behind, normalised for containment checks. The shared
/// reference corpus for mined-angle citations and for numbers in on-screen copy.
#[must_use]
pub fn brand_evidence(brand: &BrandContext) -> String {
    let mut parts: Vec<String> = vec![brand.identity.clone(), brand.audience.clone()];
    parts.extend(brand.value_props.iter().cloned());
    parts.extend(brand.keywords.iter().cloned());
    for angle in &brand.content_angles {
        parts.push(angle.title.clone());
        parts.push(angle.premise.clone());
        parts.push(angle.proof.clone());
        parts.push(angle.audience_pain.clone());
    }
    fold(&parts)
}

/// The subset of the brand context that something actually checked: value props and angle proofs
/// verified against the crawl.
///
/// Separate from [`brand_evidence`]: only verified text may clear a claim, else model-written prose
/// could authorise itself. See [`crate::safety::BrandSupport`].
#[must_use]
pub fn grounded_evidence(brand: &BrandContext) -> String {
    let mut parts: Vec<String> = brand.value_props.clone();
    parts.extend(brand.content_angles.iter().map(|angle| angle.proof.clone()));
    fold(&parts)
}

/// Normalise every part and join them with the separator [`normalise`] cannot produce, so a phrase
/// can never match across the seam between two of them.
fn fold(parts: &[String]) -> String {
    parts
        .iter()
        .map(|part| normalise(part))
        .collect::<Vec<_>>()
        .join(" \u{1} ")
}

/// Whether `quote` really appears in `corpus`, both already folded by [`normalise`]. Same rule and
/// minimum length as [`crate::grounding::SiteEvidence::supports`].
fn corpus_supports(corpus: &str, quote: &str) -> bool {
    let needle = normalise(quote);
    needle.chars().count() >= MIN_QUOTE_CHARS && corpus.contains(&needle)
}

/// Rank the angles this workspace could post next, freshest first.
///
/// Brand angles go before mined ones, so a verified citation wins a tie. Deduplication runs in the
/// same pass, so which angles count as distinct does not depend on the scoring weights.
///
/// # Errors
///
/// [`AgentError::Invalid`] if `want` is zero, or [`AgentError::NoAngles`] if everything was either
/// incomplete or used too recently.
pub fn select_angles(
    brand: &BrandContext,
    mined: &[ContentAngle],
    history: &[UsedAngle],
    now: DateTime<Utc>,
    want: usize,
) -> Result<Vec<RankedAngle>, AgentError> {
    if want == 0 {
        return Err(AgentError::Invalid(
            "an angle selection needs at least one slot",
        ));
    }

    let cutoff = now
        .checked_sub_signed(TimeDelta::days(ANGLE_REUSE_WINDOW_DAYS))
        .unwrap_or(DateTime::<Utc>::MIN_UTC);
    let recent: Vec<String> = history
        .iter()
        .filter(|used| used.used_at > cutoff)
        .map(|used| fingerprint(&used.title))
        .collect();

    let candidates = brand
        .content_angles
        .iter()
        .map(|angle| (AngleOrigin::Brand, angle))
        .chain(mined.iter().map(|angle| (AngleOrigin::Mined, angle)));

    let mut kept: Vec<RankedAngle> = Vec::new();
    for (origin, angle) in candidates {
        if !angle.is_complete() {
            continue;
        }
        let fingerprint = fingerprint(&angle.title);
        if fingerprint.is_empty() {
            continue;
        }
        if recent
            .iter()
            .any(|used| overlap_percent(&fingerprint, used) >= NEAR_DUPLICATE_PERCENT)
        {
            continue;
        }
        if kept.iter().any(|other| {
            overlap_percent(&other.fingerprint, &fingerprint) >= NEAR_DUPLICATE_PERCENT
        }) {
            continue;
        }
        kept.push(RankedAngle {
            score: rank_score(angle, origin),
            angle: angle.clone(),
            origin,
            fingerprint,
        });
    }

    if kept.is_empty() {
        return Err(AgentError::NoAngles);
    }

    // Fingerprint as the tie-break, not insertion order: two workers planning the same automation
    // must produce the same running order, or the same customer sees a different plan on a retry.
    kept.sort_by(|a, b| {
        b.score
            .cmp(&a.score)
            .then_with(|| a.fingerprint.cmp(&b.fingerprint))
    });
    kept.truncate(want);
    Ok(kept)
}

/// Ask the model for angles the extraction pass did not already find.
///
/// An angle whose citation is not in [`brand_evidence`] is dropped. Returns an empty vector, not
/// an error, when nothing survives: this step is optional enrichment.
///
/// # Errors
///
/// [`AgentError::Provider`] or [`AgentError::Schema`].
pub async fn mine_angles(
    chat: &dyn ChatProvider,
    brand: &BrandContext,
    history: &[UsedAngle],
) -> Result<Vec<ContentAngle>, AgentError> {
    let prompt = AngleMiningPrompt::new(brand, history);
    let draft = ask(chat, &prompt).await?;
    let corpus = brand_evidence(brand);

    let mut out = Vec::new();
    for candidate in draft.angles {
        let angle = ContentAngle {
            title: candidate.title.trim().to_owned(),
            premise: candidate.premise.trim().to_owned(),
            proof: candidate.proof.trim().to_owned(),
            audience_pain: candidate.audience_pain.trim().to_owned(),
        };
        if !angle.is_complete() {
            continue;
        }
        if !corpus_supports(&corpus, &candidate.proof_source)
            && !corpus_supports(&corpus, &angle.proof)
        {
            tracing::debug!(title = %angle.title, "dropping a mined angle whose proof is not in the brand's evidence");
            continue;
        }
        out.push(angle);
        if out.len() >= MAX_MINED_ANGLES {
            break;
        }
    }
    Ok(out)
}

/// Mine, then rank: the whole angle step in one call.
///
/// # Errors
///
/// As [`select_angles`]. A mining failure is traced and swallowed: the brand's own angles suffice.
pub async fn refresh_angles(
    chat: &dyn ChatProvider,
    brand: &BrandContext,
    history: &[UsedAngle],
    now: DateTime<Utc>,
    want: usize,
) -> Result<Vec<RankedAngle>, AgentError> {
    let mined = match mine_angles(chat, brand, history).await {
        Ok(angles) => angles,
        Err(error) => {
            tracing::warn!(%error, "angle mining failed; falling back to the brand's own angles");
            Vec::new()
        }
    };
    select_angles(brand, &mined, history, now, want)
}

// ---------------------------------------------------------------------------------------------
// The prompt.
// ---------------------------------------------------------------------------------------------

/// What the mining call returns.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MinedAngles {
    /// The proposals, each with a citation for its proof.
    pub angles: Vec<AngleDraft>,
}

/// Propose angles beyond the ones extraction already found.
#[derive(Debug, Clone)]
pub struct AngleMiningPrompt {
    identity: String,
    audience: String,
    tone: String,
    value_props: Vec<String>,
    keywords: Vec<String>,
    existing: Vec<String>,
    recent: Vec<String>,
}

impl AngleMiningPrompt {
    /// Build the prompt from a brand context and what has already been posted.
    #[must_use]
    pub fn new(brand: &BrandContext, history: &[UsedAngle]) -> Self {
        Self {
            identity: brand.identity.clone(),
            audience: brand.audience.clone(),
            tone: brand.tone.clone(),
            value_props: brand.value_props.clone(),
            keywords: brand.keywords.clone(),
            existing: brand
                .content_angles
                .iter()
                .map(|angle| angle.title.clone())
                .collect(),
            // Capped: a workspace a year into a daily automation has three hundred of these, and
            // pasting all of them costs more input tokens than the whole rest of the prompt.
            recent: history
                .iter()
                .rev()
                .take(40)
                .map(|used| used.title.clone())
                .collect(),
        }
    }
}

impl Prompt for AngleMiningPrompt {
    type Output = MinedAngles;
    const TASK: ChatTask = ChatTask::AngleMining;
    const SCHEMA_NAME: &'static str = "content_angles_v1";

    fn schema(&self) -> Value {
        let angle = object(vec![
            (
                "title",
                text("The angle in at most 8 words. This becomes the hook."),
            ),
            ("premise", text("The claim this angle makes.")),
            (
                "proof",
                text("The evidence: a number, a named customer, a demonstrable behaviour."),
            ),
            (
                "proofSource",
                text("The supplied claim this proof came from, copied character for character."),
            ),
            (
                "audiencePain",
                text("The problem the viewer already has, in their words."),
            ),
        ]);
        object(vec![(
            "angles",
            list(
                "New angles, most compelling first.",
                angle,
                1,
                MAX_MINED_ANGLES,
            ),
        )])
    }

    fn system(&self) -> String {
        format!(
            "You propose angles for short-form video about one company. An angle is a claim, the \
             evidence behind it, and the problem it speaks to — not a topic and not a title.\n\n\
             {GROUNDING_RULE}\n\n\
             WHAT COUNTS AS A NEW ANGLE\n\
             - It must be different in *substance* from the ones listed as already covered. \
             Rewording one of those is the failure this task exists to avoid: this brand posts \
             every day, and a paraphrase of last Tuesday reaches the same audience that saw last \
             Tuesday.\n\
             - Take a different position on the material: a mistake the audience is making, a \
             comparison, a before-and-after, a specific objection, a thing the audience believes \
             that is wrong.\n\
             - `proof` must be evidence, not a restatement of `premise`. If the only proof you can \
             give is `it saves time`, the angle is not ready and you should return a different one.\n\
             - Return fewer angles rather than padding. Six weak angles produce six weak videos."
        )
    }

    fn user(&self) -> String {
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
        format!(
            "IDENTITY: {identity}\nAUDIENCE: {audience}\nTONE: {tone}\n\n\
             CLAIMS THIS BRAND CAN SUPPORT — your citations must be copied from this list.\n{props}\n\n\
             KEYWORDS: {keywords}\n\n\
             ANGLES ALREADY COVERED — do not return these or a rewording of them.\n{existing}\n\n\
             POSTED IN THE LAST {window} DAYS — do not return these or a rewording of them.\n{recent}",
            identity = self.identity,
            audience = self.audience,
            tone = self.tone,
            props = bullet(&self.value_props),
            keywords = if self.keywords.is_empty() {
                "(none)".to_owned()
            } else {
                self.keywords.join(", ")
            },
            existing = bullet(&self.existing),
            window = ANGLE_REUSE_WINDOW_DAYS,
            recent = bullet(&self.recent),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixtures::{at, brand};
    use crate::prompt::system_of;
    use looptake_providers::FakeChatProvider;

    fn angle(title: &str, proof: &str) -> ContentAngle {
        ContentAngle {
            title: title.to_owned(),
            premise: "Founders postpone marketing because it needs a person, not another tool."
                .to_owned(),
            proof: proof.to_owned(),
            audience_pain: "The product is done and nobody has heard of it.".to_owned(),
        }
    }

    #[test]
    fn reordering_the_same_words_is_the_same_angle() {
        // The evasion a model reaches for when asked for a fresh take on covered material. Sorting
        // the tokens is what makes the two collide; word-for-word comparison never would.
        let a = fingerprint("Marketing that ships while you build");
        let b = fingerprint("Build while your marketing ships");
        assert_eq!(a, b, "`{a}` vs `{b}`");
        assert_eq!(overlap_percent(&a, &b), 100);
    }

    #[test]
    fn two_angles_that_share_only_a_verb_are_not_the_same_angle() {
        // The other side of the threshold. If these collided the library would starve itself and a
        // daily automation would run out of things to say in a week.
        let a = fingerprint("Cut your render queue to 40 seconds");
        let b = fingerprint("Cut your onboarding from a week to an hour");
        assert!(
            overlap_percent(&a, &b) < NEAR_DUPLICATE_PERCENT,
            "{a} / {b}"
        );
    }

    #[test]
    fn stopwords_do_not_make_unrelated_angles_look_alike() {
        let a = fingerprint("The one thing that you are doing with your posts");
        let b = fingerprint("The one thing that you are doing with your pricing");
        assert!(overlap_percent(&a, &b) < 100, "{a} / {b}");
        assert!(!a.contains(" the "), "{a}");
    }

    #[test]
    fn an_angle_used_last_week_is_not_offered_again() {
        // The failure the whole module exists for: a daily automation reposting a paraphrase of
        // Monday to the audience that saw Monday.
        let brand = brand();
        let history = vec![UsedAngle::new(
            "Build while your marketing ships",
            at("2026-08-05T09:00:00Z"),
        )];
        let picked = select_angles(&brand, &[], &history, at("2026-08-12T09:00:00Z"), 5)
            .expect("still has angles");
        assert!(
            !picked
                .iter()
                .any(|ranked| ranked.angle.title.contains("Marketing that ships")),
            "{:?}",
            picked.iter().map(|r| &r.angle.title).collect::<Vec<_>>()
        );
        assert_eq!(picked.len(), 1);
    }

    #[test]
    fn an_angle_used_beyond_the_window_becomes_available_again() {
        // A permanent ban would leave a workspace with three angles unable to post at all by week
        // four, which is worse than repeating one after a month.
        let brand = brand();
        let history = vec![UsedAngle::new(
            "Marketing that ships while you build",
            at("2026-06-01T09:00:00Z"),
        )];
        let picked =
            select_angles(&brand, &[], &history, at("2026-08-12T09:00:00Z"), 5).expect("angles");
        assert_eq!(picked.len(), 2);
    }

    #[test]
    fn every_angle_being_recently_used_is_reported_rather_than_returned_empty() {
        let brand = brand();
        let history = brand
            .content_angles
            .iter()
            .map(|angle| UsedAngle::new(angle.title.clone(), at("2026-08-11T09:00:00Z")))
            .collect::<Vec<_>>();
        assert_eq!(
            select_angles(&brand, &[], &history, at("2026-08-12T09:00:00Z"), 3),
            Err(AgentError::NoAngles)
        );
    }

    #[test]
    fn a_proof_with_a_number_outranks_one_without() {
        // A proof containing a figure is one a viewer can check; one without is an assertion, and
        // the next competitor asserts the same thing.
        let numeric = angle("Ship faster than you market", "Publishes 30 posts a month.");
        let vague = angle("Ship faster than you market", "It saves a lot of time.");
        assert!(
            rank_score(&numeric, AngleOrigin::Brand) > rank_score(&vague, AngleOrigin::Brand),
            "{} vs {}",
            rank_score(&numeric, AngleOrigin::Brand),
            rank_score(&vague, AngleOrigin::Brand)
        );
        assert!(rank_score(&numeric, AngleOrigin::Brand) <= 100);
    }

    #[test]
    fn ranking_is_stable_across_runs_so_two_workers_plan_the_same_batch() {
        let brand = brand();
        let first = select_angles(&brand, &[], &[], at("2026-08-12T09:00:00Z"), 5).expect("angles");
        for _ in 0..5 {
            assert_eq!(
                select_angles(&brand, &[], &[], at("2026-08-12T09:00:00Z"), 5).expect("angles"),
                first
            );
        }
    }

    #[test]
    fn an_incomplete_angle_never_reaches_the_queue() {
        // `BrandContext::validate` refuses the whole context for one, so an incomplete angle in the
        // library would make every generation from it fail with an error about a different field.
        let mut brand = brand();
        brand.content_angles.push(ContentAngle {
            title: "Half an angle".to_owned(),
            premise: "Something".to_owned(),
            proof: String::new(),
            audience_pain: "A pain".to_owned(),
        });
        let picked =
            select_angles(&brand, &[], &[], at("2026-08-12T09:00:00Z"), 9).expect("angles");
        assert!(picked.iter().all(|ranked| ranked.angle.is_complete()));
        assert_eq!(picked.len(), 2);
    }

    #[tokio::test]
    async fn a_mined_angle_whose_proof_is_invented_is_dropped() {
        // The second place a model gets to invent a proof point, and the last one before the claim
        // is on screen under the customer's logo.
        let chat = FakeChatProvider::new();
        chat.push_json_from(
            ChatTask::AngleMining,
            &MinedAngles {
                angles: vec![
                    AngleDraft {
                        title: "The four-minute setup".to_owned(),
                        premise: "Getting started is not the hard part.".to_owned(),
                        proof: "Setup takes under four minutes.".to_owned(),
                        proof_source: "Setup takes under four minutes from pasting a URL."
                            .to_owned(),
                        audience_pain: "Every tool wants a week of onboarding.".to_owned(),
                    },
                    AngleDraft {
                        title: "Trusted by the Fortune 500".to_owned(),
                        premise: "Big companies rely on it.".to_owned(),
                        proof: "Forty of the Fortune 500 publish with it.".to_owned(),
                        proof_source: "Forty of the Fortune 500 publish with Looptake every week."
                            .to_owned(),
                        audience_pain: "Nobody wants to be first.".to_owned(),
                    },
                ],
            },
        );

        let mined = mine_angles(&chat, &brand(), &[]).await.expect("mine");
        assert_eq!(mined.len(), 1);
        assert_eq!(mined[0].title, "The four-minute setup");
    }

    #[tokio::test]
    async fn a_failed_mining_call_does_not_take_the_workspace_offline() {
        // The brand's own angles are enough to generate from. Failing the whole batch because an
        // enrichment call timed out is the wrong trade.
        let chat = FakeChatProvider::new();
        chat.push_json_error(ChatTask::AngleMining, crate::fixtures::overloaded());
        let picked = refresh_angles(&chat, &brand(), &[], at("2026-08-12T09:00:00Z"), 4)
            .await
            .expect("still ranks the brand's own angles");
        assert_eq!(picked.len(), 2);
        assert!(
            picked
                .iter()
                .all(|ranked| ranked.origin == AngleOrigin::Brand)
        );
    }

    #[tokio::test]
    async fn mined_angles_are_ranked_alongside_the_brands_own() {
        let chat = FakeChatProvider::new();
        chat.push_json_from(
            ChatTask::AngleMining,
            &MinedAngles {
                angles: vec![AngleDraft {
                    title: "3 posts your competitor already made".to_owned(),
                    premise: "The gap is visible from outside.".to_owned(),
                    proof: "Customers publish 30 posts a month.".to_owned(),
                    proof_source: "Customers publish 30 posts a month without touching a timeline."
                        .to_owned(),
                    audience_pain: "Their feed is empty and their competitor's is not.".to_owned(),
                }],
            },
        );
        let picked = refresh_angles(&chat, &brand(), &[], at("2026-08-12T09:00:00Z"), 9)
            .await
            .expect("angles");
        assert_eq!(picked.len(), 3);
        assert!(
            picked
                .iter()
                .any(|ranked| ranked.origin == AngleOrigin::Mined)
        );
        assert!(
            picked.windows(2).all(|pair| pair[0].score >= pair[1].score),
            "{:?}",
            picked.iter().map(|r| r.score).collect::<Vec<_>>()
        );
    }

    #[test]
    fn brand_evidence_covers_every_field_a_later_check_will_ask_about() {
        let corpus = brand_evidence(&brand());
        assert!(corpus.contains(&normalise("30 posts a month without touching a timeline")));
        assert!(corpus.contains(&normalise("under four minutes")));
        assert!(corpus.contains(&normalise("tiktok automation")));
    }

    #[test]
    fn the_mining_prompt_is_what_it_says_it_is() {
        let history = vec![UsedAngle::new(
            "Your website already wrote the script",
            at("2026-08-05T09:00:00Z"),
        )];
        let rendered =
            crate::prompt::transcript(&AngleMiningPrompt::new(&brand(), &history).request());
        insta::assert_snapshot!("angle_mining_prompt", rendered);
    }

    #[test]
    fn the_mining_prompt_tells_the_model_what_it_must_not_repeat() {
        // Without this the model proposes the angles the brand already has, all of them are then
        // deduplicated, and the call was paid for and produced nothing.
        let history = vec![UsedAngle::new(
            "Ship marketing while you build",
            at("2026-08-05T09:00:00Z"),
        )];
        let request = AngleMiningPrompt::new(&brand(), &history).request();
        let user = &request.messages[0].content;
        assert!(user.contains("Ship marketing while you build"), "{user}");
        assert!(
            user.contains("Marketing that ships while you build"),
            "{user}"
        );
        assert!(system_of(&request).contains(GROUNDING_RULE));
    }
}
