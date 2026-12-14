//! Writing a spoken script for a Studio format, to a beat structure and a word budget.
//!
//! The beat shape is declared as data ([`ScriptShape`]) and the model fills it in. The word count
//! is computed from the duration at [`WORDS_PER_SECOND_MILLI`] (which must agree with
//! [`looptake_render::compose::MS_PER_WORD`]), not requested, because talking-head video is billed
//! per second. Missing, unknown or repeated beats are refused; scripts pass the brand-safety gate.
//!
//! Every draft is scored by [`lint::check`]. One that fails is sent back with what failed, at most
//! [`MAX_REWRITES`] times, and the best draft is kept.

pub mod lint;

use std::cmp::Reverse;
use std::collections::BTreeSet;

use looptake_core::{BrandContext, ContentAngle, Format};
use serde_json::Value;

use crate::error::{AgentError, clip};
use crate::prompt::{GROUNDING_RULE, HOUSE_STYLE, Prompt, ask, list, object, text};
use crate::safety::{BrandSupport, ReviewItem, merge_into, screen, second_opinion};
use crate::suggest::{evidence_numbers, ungrounded_number};
use lint::{Lint, OwnWords, PASS_SCORE, REHOOK_GAP_MS, Role, Spoken};
use looptake_core::{ChatTask, SafetyReview};
use looptake_providers::ChatProvider;

/// Spoken delivery rate, in thousandths of a word per second (2.6 words per second). Integer so
/// usage and length limits have no platform-dependent rounding.
pub const WORDS_PER_SECOND_MILLI: u32 = 2_600;

/// Shortest script worth writing, in milliseconds.
///
/// Three seconds is TikTok's floor for a publishable video.
pub const MIN_SCRIPT_MS: u32 = 3_000;

/// Longest script this module will write, in milliseconds: three minutes, the tightest of the
/// three platforms' ceilings.
pub const MAX_SCRIPT_MS: u32 = 180_000;

/// How far a finished script may sit from its word target before it is worth reporting. Word count
/// is only a proxy for delivery time.
pub const WORD_TOLERANCE_PERCENT: u32 = 25;

/// How many times a draft that fails [`lint::check`] is sent back. Each rewrite is one more
/// [`ChatTask::ScriptWriting`] call on the customer's bill, and a third pass rarely fixes what two
/// did not.
pub const MAX_REWRITES: usize = 2;

/// How many words fit in `duration_ms` of narration. Computed in `u64` and narrowed once, because
/// an unclamped input can overflow `u32` (overflow checks are on in release).
#[must_use]
pub fn word_target(duration_ms: u32) -> u32 {
    let words = u64::from(duration_ms) * u64::from(WORDS_PER_SECOND_MILLI) / 1_000_000;
    u32::try_from(words).unwrap_or(u32::MAX)
}

/// The word counts a script for `target` words may land on, inclusive: the target less and plus
/// [`WORD_TOLERANCE_PERCENT`].
#[must_use]
pub fn word_band(target: u32) -> (u32, u32) {
    let target = target.max(1);
    let slack = target * WORD_TOLERANCE_PERCENT / 100;
    (target.saturating_sub(slack), target.saturating_add(slack))
}

/// How long `words` words take to say, in milliseconds. The inverse of [`word_target`].
#[must_use]
pub fn spoken_duration_ms(words: u32) -> u32 {
    let ms = u64::from(words) * 1_000_000 / u64::from(WORDS_PER_SECOND_MILLI);
    u32::try_from(ms).unwrap_or(u32::MAX)
}

/// One structural moment in a script.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Beat {
    /// The key the model returns this beat under, and the id it keeps in [`Script::beats`].
    pub id: &'static str,
    /// What this beat has to accomplish. Goes into the prompt verbatim.
    pub purpose: &'static str,
    /// This beat's share of the word budget, in percent. The shares of a shape sum to 100.
    pub share_percent: u32,
}

/// The beat structure of one format.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ScriptShape {
    /// The format this shape is for.
    pub format: Format,
    /// The beats, in delivery order.
    pub beats: &'static [Beat],
    /// One line describing the video, for the prompt.
    pub staging: &'static str,
}

impl ScriptShape {
    /// The beat with this id.
    #[must_use]
    pub fn beat(&self, id: &str) -> Option<&Beat> {
        self.beats.iter().find(|beat| beat.id == id)
    }

    /// How many words each beat should be, given a total.
    ///
    /// Each beat gets its share, truncated, floored at one word; the remainder goes to the widest
    /// beat, not to the call to action. The parts sum to `total_words` for every duration
    /// [`write_script`] accepts.
    #[must_use]
    pub fn word_budget(&self, total_words: u32) -> Vec<(&'static str, u32)> {
        let mut out: Vec<(&'static str, u32)> = self
            .beats
            .iter()
            .map(|beat| (beat.id, (total_words * beat.share_percent / 100).max(1)))
            .collect();

        let assigned: u32 = out.iter().map(|(_, words)| *words).sum();
        let widest = self
            .beats
            .iter()
            .enumerate()
            .max_by_key(|(index, beat)| (beat.share_percent, std::cmp::Reverse(*index)))
            .map_or(0, |(index, _)| index);
        if let Some(entry) = out.get_mut(widest) {
            entry.1 = entry.1.saturating_add(total_words.saturating_sub(assigned));
        }
        out
    }
}

const TALKING_HEAD: &[Beat] = &[
    Beat {
        id: "hook",
        purpose: "Stop the scroll. Say the topic in the first sentence, with a number, a name or a \
                  contrast in it. No run-up.",
        share_percent: 15,
    },
    Beat {
        id: "turn",
        purpose: "Contradict what the viewer assumed, or name the thing they are getting wrong. \
                  Open the question the payoff answers.",
        share_percent: 30,
    },
    Beat {
        id: "payoff",
        purpose: "Deliver the answer with the proof attached, outcome before mechanism. This closes \
                  the loop the hook opened.",
        share_percent: 40,
    },
    Beat {
        id: "cta",
        purpose: "One action, stated once, and the script ends on it. Not `link in bio` unless there \
                  is a link in the bio.",
        share_percent: 15,
    },
];

const INTERVIEW: &[Beat] = &[
    Beat {
        id: "question",
        purpose: "The interviewer asks the question the viewer already has. Blunt, not polite.",
        share_percent: 15,
    },
    Beat {
        id: "answer",
        purpose: "The guest answers in the first sentence, then explains. Never the other way round.",
        share_percent: 35,
    },
    Beat {
        id: "followup",
        purpose: "The interviewer asks one question that pushes on the weakest part of the answer. \
                  The guest answers it with the proof.",
        share_percent: 35,
    },
    Beat {
        id: "cta",
        purpose: "The guest says where to go next, in their own voice rather than as an announcement.",
        share_percent: 15,
    },
];

const LISTICLE: &[Beat] = &[
    Beat {
        id: "hook",
        purpose: "State the count and withhold the contents. The number is the first word.",
        share_percent: 12,
    },
    Beat {
        id: "item1",
        purpose: "The second-best item. Opening with the best one ends the video at item one.",
        share_percent: 22,
    },
    Beat {
        id: "item2",
        purpose: "The least obvious item. This is the one that gets saved. End it on a tease of \
                  the last one.",
        share_percent: 22,
    },
    Beat {
        id: "item3",
        purpose: "The best item, held to the end so the viewer stays for it. It pays off the count \
                  the hook promised.",
        share_percent: 22,
    },
    Beat {
        id: "cta",
        purpose: "One action, tied to the item that just landed.",
        share_percent: 22,
    },
];

const RANKING: &[Beat] = &[
    Beat {
        id: "hook",
        purpose: "Name what is being ranked and by what rule. The rule is what makes the ranking arguable.",
        share_percent: 15,
    },
    Beat {
        id: "bottom",
        purpose: "The lowest tier, and the specific reason it is there. Criticism without a reason is noise.",
        share_percent: 25,
    },
    Beat {
        id: "middle",
        purpose: "The middle tier: what it does well and where it stops.",
        share_percent: 25,
    },
    Beat {
        id: "top",
        purpose: "The top tier, with the evidence. If the brand's own product is here, say so plainly.",
        share_percent: 25,
    },
    Beat {
        id: "cta",
        purpose: "Invite the disagreement. A ranking nobody argues with was not a ranking.",
        share_percent: 10,
    },
];

const ASK_ME_ANYTHING: &[Beat] = &[
    Beat {
        id: "question",
        purpose: "The objection a real buyer raises, in the words they would use, not a softened version.",
        share_percent: 15,
    },
    Beat {
        id: "concession",
        purpose: "Concede the true part of the objection. Answering a fair objection as if it were unfair loses the viewer.",
        share_percent: 25,
    },
    Beat {
        id: "answer",
        purpose: "The answer, with the proof attached. Specific enough that it could be checked.",
        share_percent: 45,
    },
    Beat {
        id: "cta",
        purpose: "One next step for the viewer who is now convinced.",
        share_percent: 15,
    },
];

const PRODUCT_SPOKESPERSON: &[Beat] = &[
    Beat {
        id: "hook",
        purpose: "Hold the product up and say what it is for in one sentence.",
        share_percent: 15,
    },
    Beat {
        id: "demo",
        purpose: "Show it doing the one thing that matters. Describe what the hands are doing, not the feature list.",
        share_percent: 35,
    },
    Beat {
        id: "proof",
        purpose: "The evidence a shop assistant would give: a number, a comparison, a thing you can see.",
        share_percent: 35,
    },
    Beat {
        id: "cta",
        purpose: "Where to get it. One place, said once.",
        share_percent: 15,
    },
];

/// The shape used by every format without a structure of its own: hook, turn, payoff, call to
/// action.
const GENERIC: &[Beat] = &[
    Beat {
        id: "hook",
        purpose: "Stop the scroll. Say the topic in the first sentence, with a number, a name or a \
                  contrast in it.",
        share_percent: 20,
    },
    Beat {
        id: "turn",
        purpose: "Name what the viewer has wrong, or what changed. Contradict something they believe.",
        share_percent: 30,
    },
    Beat {
        id: "payoff",
        purpose: "The answer with the proof attached. This closes the loop the hook opened.",
        share_percent: 35,
    },
    Beat {
        id: "cta",
        purpose: "One action, stated once, in the words a person would use out loud. The script \
                  ends on it.",
        share_percent: 15,
    },
];

/// The beat structure for a format.
#[must_use]
pub fn shape_for(format: Format) -> ScriptShape {
    let (beats, staging) = match format {
        Format::TalkingHead | Format::Ugc | Format::CharacterSwap | Format::CloneVideo => (
            TALKING_HEAD,
            "One presenter, straight to camera, no cutaways. Everything is carried by the voice.",
        ),
        Format::Interview => (
            INTERVIEW,
            "Two people in a two-shot. An interviewer who asks and a guest who answers. Write both.",
        ),
        Format::Listicle => (
            LISTICLE,
            "A numbered countdown with the item titles burned in on screen as they are spoken.",
        ),
        Format::Ranking => (
            RANKING,
            "A tier list built on screen while it is narrated, one entry placed per beat.",
        ),
        Format::AskMeAnything => (
            ASK_ME_ANYTHING,
            "A question card on screen, then the presenter answering it directly.",
        ),
        Format::ProductSpokesperson | Format::GreenScreenMobile | Format::HookDemo => (
            PRODUCT_SPOKESPERSON,
            "A presenter beside the product or the screen, describing what is happening in shot.",
        ),
        _ => (GENERIC, "A single presenter carrying the whole piece."),
    };
    ScriptShape {
        format,
        beats,
        staging,
    }
}

/// One beat, written.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScriptBeat {
    /// Which beat this is. One of [`ScriptShape::beats`].
    pub id: String,
    /// What the presenter says.
    pub text: String,
}

impl ScriptBeat {
    /// How many words it is.
    #[must_use]
    pub fn word_count(&self) -> u32 {
        u32::try_from(self.text.split_whitespace().count()).unwrap_or(u32::MAX)
    }
}

/// A finished script.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Script {
    /// The format it was written for.
    pub format: Format,
    /// The angle it argues.
    pub angle: String,
    /// The duration it was written to fill.
    pub duration_ms: u32,
    /// The word count that duration implies.
    pub word_target: u32,
    /// The beats, in delivery order.
    pub beats: Vec<ScriptBeat>,
    /// What the brand-safety gate found.
    pub review: SafetyReview,
    /// What [`lint::check`] found in the kept draft. Absent on a script stored before scripts were
    /// checked, which is not the same as a clean check.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lint: Option<Lint>,
}

impl Script {
    /// Everything the presenter says, in order.
    #[must_use]
    pub fn spoken_text(&self) -> String {
        self.beats
            .iter()
            .map(|beat| beat.text.as_str())
            .collect::<Vec<_>>()
            .join(" ")
    }

    /// Total words.
    #[must_use]
    pub fn word_count(&self) -> u32 {
        self.beats.iter().map(ScriptBeat::word_count).sum()
    }

    /// How long this will take to deliver.
    #[must_use]
    pub fn estimated_duration_ms(&self) -> u32 {
        spoken_duration_ms(self.word_count())
    }

    /// Whether the script is close enough to its target to bill and publish. Reported, not
    /// enforced.
    #[must_use]
    pub fn fits_target(&self) -> bool {
        let (low, high) = word_band(self.word_target);
        (low..=high).contains(&self.word_count())
    }

    /// The first beat's text, which is the hook.
    #[must_use]
    pub fn hook(&self) -> &str {
        self.beats.first().map_or("", |beat| beat.text.as_str())
    }

    /// The beat with id `cta`, if the shape has one.
    #[must_use]
    pub fn cta(&self) -> Option<&str> {
        self.beats
            .iter()
            .find(|beat| beat.id == "cta")
            .map(|beat| beat.text.as_str())
    }

    /// Whether the brand-safety gate bars this script from being produced.
    #[must_use]
    pub const fn is_withheld(&self) -> bool {
        self.review.is_withheld()
    }

    /// Whether the check found nothing worth a rewrite. A script with no check does not pass.
    #[must_use]
    pub fn passes_lint(&self) -> bool {
        self.lint.as_ref().is_some_and(Lint::passes)
    }

    /// How the rewrite loop orders drafts: one the safety gate withholds last, then by score, then
    /// by fewer hard findings.
    fn rank(&self) -> (bool, u8, Reverse<usize>) {
        let (score, hard) = self
            .lint
            .as_ref()
            .map_or((0, usize::MAX), |lint| (lint.score(), lint.hard_count()));
        (!self.is_withheld(), score, Reverse(hard))
    }

    /// The copy the safety gate reads: every beat, in delivery order.
    #[must_use]
    pub fn review_item(&self) -> ReviewItem {
        ReviewItem::new(self.beats.iter().map(|beat| beat.text.clone()))
    }

    /// The middle beats: everything that is neither the hook nor the call to action. These are the
    /// supporting lines [`looptake_render::compose`] burns in.
    #[must_use]
    pub fn lines(&self) -> Vec<String> {
        self.beats
            .iter()
            .skip(1)
            .filter(|beat| beat.id != "cta")
            .map(|beat| beat.text.clone())
            .collect()
    }
}

/// Write a script for one angle in one format.
///
/// The first draft is checked with [`lint::check`]. While the best draft so far fails, it goes back
/// with its findings ([`ScriptRewritePrompt`]), at most [`MAX_REWRITES`] times. A rewrite passes
/// [`assemble`] like the first draft, and one it refuses is dropped. The best-ranked draft gets the
/// model half of the safety gate, once.
///
/// That is one to `1 + MAX_REWRITES` [`ChatTask::ScriptWriting`] calls and one
/// [`ChatTask::SafetyReview`] call, all through `chat`. Language-model features bill the receipts
/// of a [`looptake_providers::Metered`] wrapper, so a caller that wraps `chat` bills every rewrite.
///
/// # Errors
///
/// [`AgentError::Invalid`] if the duration is outside [`MIN_SCRIPT_MS`]..=[`MAX_SCRIPT_MS`],
/// [`AgentError::Provider`] or [`AgentError::Schema`] if the model failed, or
/// [`AgentError::WrongCount`] if the reply does not carry exactly the shape's beats. Only the first
/// draft and the safety review fail the call: a failed rewrite keeps the draft it was to improve.
pub async fn write_script(
    chat: &dyn ChatProvider,
    brand: &BrandContext,
    angle: &ContentAngle,
    format: Format,
    duration_ms: u32,
) -> Result<Script, AgentError> {
    if !(MIN_SCRIPT_MS..=MAX_SCRIPT_MS).contains(&duration_ms) {
        return Err(AgentError::Invalid(
            "a script must be between 3 and 180 seconds to publish everywhere",
        ));
    }
    let shape = shape_for(format);
    let target = word_target(duration_ms);
    let support = BrandSupport::new(brand, &[]);
    // The angle's `proof` joins the brand's number evidence (as in
    // `crate::suggest::numeric_evidence`). Only the proof: it is the one field
    // `crate::angles::mine_angles` requires a citation for; the rest is unchecked model prose.
    let evidence = evidence_numbers(brand, &[angle.proof.as_str()]);
    let own = OwnWords::of(brand);
    let build = |beats: &[ScriptBeat]| {
        assemble(
            &support,
            &evidence,
            &own,
            shape,
            angle,
            duration_ms,
            target,
            beats,
        )
    };
    let prompt = ScriptPrompt::new(brand, angle, shape, target);
    let draft = ask(chat, &prompt).await?;
    let mut script = build(&draft.beats)?;

    for _ in 0..MAX_REWRITES {
        if script.passes_lint() {
            break;
        }
        let rewrite = ScriptRewritePrompt::new(&prompt, &script);
        match ask(chat, &rewrite)
            .await
            .and_then(|draft| build(&draft.beats))
        {
            Ok(candidate) => {
                // Ties keep the earlier draft: a rewrite that fixes nothing is not progress.
                if candidate.rank() > script.rank() {
                    script = candidate;
                }
            }
            Err(AgentError::Provider(error)) => {
                // The next call would meet the same provider. The draft in hand is valid.
                tracing::warn!(%error, "a script rewrite failed; keeping the best draft");
                break;
            }
            Err(error) => {
                tracing::debug!(%error, "dropping a script rewrite that failed assembly");
            }
        }
    }

    // The model half, as in `crate::suggest::generate_for_slots`. One item, because one script is
    // one thing published.
    let extra = second_opinion(chat, &support, &[script.review_item()]).await?;
    merge_into(std::slice::from_mut(&mut script.review), extra);
    Ok(script)
}

/// Check a draft against its shape and build the script, with its [`lint::check`]. Public so the
/// beat rules can be tested without a provider.
///
/// # Errors
///
/// [`AgentError::WrongCount`] if a beat is missing, repeated, blank or unknown, or
/// [`AgentError::UngroundedClaim`] if a beat states a figure nothing supports.
pub fn assemble(
    support: &BrandSupport,
    evidence: &BTreeSet<String>,
    own: &OwnWords,
    shape: ScriptShape,
    angle: &ContentAngle,
    duration_ms: u32,
    word_target: u32,
    drafted: &[ScriptBeat],
) -> Result<Script, AgentError> {
    let mut beats = Vec::with_capacity(shape.beats.len());
    for beat in shape.beats {
        let matches: Vec<&ScriptBeat> = drafted
            .iter()
            .filter(|written| written.id.trim().eq_ignore_ascii_case(beat.id))
            .collect();
        // Exactly one. Zero is a missing beat; two is a model that split a beat in half, and taking
        // the first would silently drop the other half.
        if matches.len() != 1 {
            return Err(AgentError::WrongCount {
                task: ChatTask::ScriptWriting.as_str(),
                wanted: 1,
                found: matches.len(),
            });
        }
        let text = matches[0]
            .text
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
        if text.is_empty() {
            return Err(AgentError::WrongCount {
                task: ChatTask::ScriptWriting.as_str(),
                wanted: 1,
                found: 0,
            });
        }
        beats.push(ScriptBeat {
            id: beat.id.to_owned(),
            text,
        });
    }

    let mut script = Script {
        format: shape.format,
        angle: angle.title.trim().to_owned(),
        duration_ms,
        word_target,
        beats,
        // Replaced immediately; see `crate::suggest::assemble` for why this is not an Option.
        review: SafetyReview::passed(),
        lint: None,
    };

    // The same number check `crate::suggest::assemble` runs: the safety reviewer is told invented
    // figures are rejected elsewhere, so this is that check for scripts.
    //
    // `self_evident` is the count of supporting beats: "three reasons" over three item beats
    // describes the video, not the product.
    let self_evident = u64::try_from(script.lines().len()).unwrap_or(0);
    for beat in &script.beats {
        if let Some(claim) = ungrounded_number(&beat.text, evidence, self_evident) {
            return Err(AgentError::UngroundedClaim {
                claim: clip(&claim, 96),
            });
        }
    }

    script.review = screen(support, &script.review_item());
    script.lint = Some(lint::check(&spoken(&script.beats), word_target, own));
    Ok(script)
}

/// The beats as [`lint::check`] reads them: the first is the hook ([`Script::hook`]) and `cta` is
/// the call to action ([`Script::cta`]).
fn spoken(beats: &[ScriptBeat]) -> Vec<Spoken<'_>> {
    beats
        .iter()
        .enumerate()
        .map(|(index, beat)| Spoken {
            role: if index == 0 {
                Role::Hook
            } else if beat.id == "cta" {
                Role::CallToAction
            } else {
                Role::Body
            },
            text: &beat.text,
        })
        .collect()
}

// ---------------------------------------------------------------------------------------------
// The prompt.
// ---------------------------------------------------------------------------------------------

/// What the script call returns.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScriptDraft {
    /// The beats, in any order. [`assemble`] puts them back in shape order.
    pub beats: Vec<ScriptBeat>,
}

/// Write a script to a beat structure.
#[derive(Debug, Clone)]
pub struct ScriptPrompt {
    identity: String,
    audience: String,
    tone: String,
    value_props: Vec<String>,
    angle: ContentAngle,
    shape: ScriptShape,
    word_target: u32,
}

impl ScriptPrompt {
    /// Build the prompt.
    #[must_use]
    pub fn new(
        brand: &BrandContext,
        angle: &ContentAngle,
        shape: ScriptShape,
        word_target: u32,
    ) -> Self {
        Self {
            identity: brand.identity.clone(),
            audience: brand.audience.clone(),
            tone: brand.tone.clone(),
            value_props: brand.value_props.clone(),
            angle: angle.clone(),
            shape,
            word_target,
        }
    }
}

impl Prompt for ScriptPrompt {
    type Output = ScriptDraft;
    const TASK: ChatTask = ChatTask::ScriptWriting;
    const SCHEMA_NAME: &'static str = "video_script_v1";

    fn schema(&self) -> Value {
        let ids: Vec<Value> = self
            .shape
            .beats
            .iter()
            .map(|beat| Value::from(beat.id))
            .collect();
        let beat = object(vec![
            (
                "id",
                serde_json::json!({
                    "type": "string",
                    "description": "Which beat this is.",
                    "enum": ids,
                }),
            ),
            (
                "text",
                text("What the presenter says. Words only, no stage directions."),
            ),
        ]);
        object(vec![(
            "beats",
            list(
                "One entry per beat, in delivery order.",
                beat,
                self.shape.beats.len(),
                self.shape.beats.len(),
            ),
        )])
    }

    fn system(&self) -> String {
        format!(
            "You write scripts for short-form video. You write what a person says out loud. No \
             stage directions, no `[pause]`, no scene numbers, no emoji.\n\n\
             {GROUNDING_RULE}\n\n\
             {HOUSE_STYLE}\n\n\
             SPOKEN SCRIPT\n\
             - The hook says the topic in its first sentence and adds a contrast, a specific number \
             or a named thing. Four things kill a hook: a delay before the topic, wording the viewer \
             has to decode, a topic that is not about them, and a line with no spark.\n\
             - Re-hook at least every {rehook} words, which is {rehook_seconds} seconds of speech: a \
             number, a turn, a reveal, a time jump or a tease of what comes next.\n\
             - Pay off the hook's promise before the end. A loop that never closes costs the \
             viewer's trust in the next hook.\n\
             - One call to action, said once. The script ends on its last word, with no outro and no \
             sign-off.\n\
             - Outcome before mechanism: what the viewer gets, then how it works.\n\
             - Explain each technical term the first time it is said, in ten words or fewer.\n\
             - Every line is one a person would say to a friend across a table.\n\n\
             STAGING\n{staging}\n\n\
             LENGTH\n\
             - The whole script is about {target} words. That is {seconds} seconds at the rate a \
             presenter actually speaks. Overrunning is not a style problem: this video is billed \
             per second and rejected by a platform if it runs long.\n\
             - Each beat has its own budget below. Beats are not interchangeable. A hook that \
             borrows the payoff's words is a video with nothing at the end.",
            staging = self.shape.staging,
            target = self.word_target,
            seconds = spoken_duration_ms(self.word_target) / 1_000,
            rehook = word_target(REHOOK_GAP_MS),
            rehook_seconds = REHOOK_GAP_MS / 1_000,
        )
    }

    fn user(&self) -> String {
        let budget = self.shape.word_budget(self.word_target);
        let beats = self
            .shape
            .beats
            .iter()
            .zip(budget.iter())
            .map(|(beat, (_, words))| {
                format!(
                    "- `{id}` (~{words} words): {purpose}",
                    id = beat.id,
                    purpose = beat.purpose
                )
            })
            .collect::<Vec<_>>()
            .join("\n");
        let props = if self.value_props.is_empty() {
            "(none)".to_owned()
        } else {
            self.value_props
                .iter()
                .map(|prop| format!("- {prop}"))
                .collect::<Vec<_>>()
                .join("\n")
        };
        format!(
            "IDENTITY: {identity}\nAUDIENCE: {audience}\nTONE: {tone}\nFORMAT: {format}\n\n\
             ANGLE\n\
             - title: {title}\n\
             - premise: {premise}\n\
             - proof: {proof}\n\
             - audience pain: {pain}\n\n\
             CLAIMS THIS BRAND CAN SUPPORT. You may use these and nothing beyond them.\n{props}\n\n\
             BEATS\n{beats}",
            identity = self.identity,
            audience = self.audience,
            tone = self.tone,
            format = self.shape.format.human_name(),
            title = self.angle.title,
            premise = self.angle.premise,
            proof = self.angle.proof,
            pain = self.angle.audience_pain,
        )
    }
}

/// Send a draft that failed [`lint::check`] back with what failed.
///
/// The same task, schema and system text as the [`ScriptPrompt`] it extends, so the reply parses
/// the same way and the provider's prompt cache still covers the instructions. Only the user turn
/// grows, by the draft and its findings.
#[derive(Debug, Clone)]
pub struct ScriptRewritePrompt<'a> {
    base: &'a ScriptPrompt,
    draft: &'a Script,
}

impl<'a> ScriptRewritePrompt<'a> {
    /// Build the prompt for rewriting `draft`, which `base` asked for.
    #[must_use]
    pub const fn new(base: &'a ScriptPrompt, draft: &'a Script) -> Self {
        Self { base, draft }
    }
}

impl Prompt for ScriptRewritePrompt<'_> {
    type Output = ScriptDraft;
    const TASK: ChatTask = ScriptPrompt::TASK;
    const SCHEMA_NAME: &'static str = ScriptPrompt::SCHEMA_NAME;

    fn schema(&self) -> Value {
        self.base.schema()
    }

    fn system(&self) -> String {
        self.base.system()
    }

    fn user(&self) -> String {
        let beats = self
            .draft
            .beats
            .iter()
            .map(|beat| format!("- `{}`: {}", beat.id, beat.text))
            .collect::<Vec<_>>()
            .join("\n");
        let (score, findings) = self.draft.lint.as_ref().map_or_else(
            || (0, "- (not checked)".to_owned()),
            |lint| (lint.score(), lint.bullets()),
        );
        format!(
            "{base}\n\n\
             YOUR DRAFT\n{beats}\n\n\
             WHAT THE CHECK FOUND\n\
             The draft scored {score} of 100. A pass is {PASS_SCORE} with no hard finding.\n\
             {findings}\n\n\
             Write the whole script again to the same beats and word budgets. Fix every finding. \
             Keep the lines that work and every fact inside the claims above.",
            base = self.base.user(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixtures::brand;
    use crate::prompt::{schema_of, system_of};

    fn angle() -> ContentAngle {
        ContentAngle {
            title: "Marketing that ships while you build".to_owned(),
            premise: "Founders postpone marketing because it needs a person, not another tool."
                .to_owned(),
            proof: "Customers publish 30 posts a month without touching a timeline.".to_owned(),
            audience_pain: "The product is done and nobody has heard of it.".to_owned(),
        }
    }

    fn draft(shape: ScriptShape) -> ScriptDraft {
        ScriptDraft {
            beats: shape
                .beats
                .iter()
                .map(|beat| ScriptBeat {
                    id: beat.id.to_owned(),
                    text: format!("Line for {} with 30 posts behind it.", beat.id),
                })
                .collect(),
        }
    }

    #[test]
    fn the_word_target_is_the_duration_at_the_rate_a_presenter_speaks() {
        // The number that decides how much usage a talking-head video takes and whether it clears
        // a platform's ceiling.
        assert_eq!(word_target(30_000), 78, "30 s at 2.6 words per second");
        assert_eq!(word_target(15_000), 39);
        assert_eq!(word_target(0), 0);
        assert_eq!(word_target(MAX_SCRIPT_MS), 468);
    }

    #[test]
    fn the_rate_agrees_with_the_one_the_composer_holds_slides_at() {
        // A slideshow card and the voice-over reading it drift visibly apart within four slides if
        // these two disagree.
        let from_compose = 1_000_000 / looptake_render::compose::MS_PER_WORD;
        assert!(
            from_compose.abs_diff(WORDS_PER_SECOND_MILLI) < 20,
            "{from_compose} vs {WORDS_PER_SECOND_MILLI}"
        );
    }

    #[test]
    fn duration_and_words_round_trip_within_a_word() {
        for seconds in [3_u32, 8, 15, 30, 60, 180] {
            let ms = seconds * 1_000;
            let words = word_target(ms);
            assert!(
                spoken_duration_ms(words).abs_diff(ms) <= 400,
                "{seconds}s -> {words} words -> {} ms",
                spoken_duration_ms(words)
            );
        }
    }

    #[test]
    fn every_shape_budgets_exactly_one_hundred_percent() {
        // A shape summing to less leaves the script short of the duration it is billed for; more
        // and it overruns the platform limit. Both are silent.
        for format in Format::ALL {
            let shape = shape_for(format);
            let total: u32 = shape.beats.iter().map(|beat| beat.share_percent).sum();
            assert_eq!(total, 100, "{format} budgets {total}%");
            assert!(
                shape.beats.len() >= 4,
                "{format} has too few beats to have a shape"
            );
        }
    }

    #[test]
    fn the_word_budget_adds_up_to_the_target_exactly() {
        // The remainder from integer division has to land somewhere. Spreading it would make the
        // total drift from the duration the customer is billed for.
        for format in Format::ALL {
            let shape = shape_for(format);
            for total in [
                word_target(MIN_SCRIPT_MS),
                40,
                78,
                130,
                word_target(MAX_SCRIPT_MS),
            ] {
                let budget = shape.word_budget(total);
                assert_eq!(
                    budget.iter().map(|(_, words)| *words).sum::<u32>(),
                    total,
                    "{format} at {total}"
                );
                assert!(
                    budget.iter().all(|(_, words)| *words > 0),
                    "{format} at {total}"
                );
            }
        }
    }

    #[test]
    fn the_call_to_action_never_absorbs_the_rounding_error() {
        // The call to action is the last beat with the least room; it must not get the remainder.
        for format in Format::ALL {
            let shape = shape_for(format);
            let Some(cta) = shape.beat("cta") else {
                continue;
            };
            for total in [40_u32, 78, 117, 468] {
                let budget = shape.word_budget(total);
                let assigned = budget
                    .iter()
                    .find(|(id, _)| *id == "cta")
                    .map_or(0, |(_, words)| *words);
                assert!(
                    assigned <= (total * cta.share_percent / 100).max(1),
                    "{format} at {total}: the call to action got {assigned} words"
                );
            }
        }
    }

    #[test]
    fn each_format_with_its_own_structure_gets_it() {
        // The six shaped formats. A listicle written to the talking-head shape has one item.
        assert_eq!(shape_for(Format::Listicle).beats.len(), 5);
        assert!(shape_for(Format::Listicle).beat("item3").is_some());
        assert!(shape_for(Format::Ranking).beat("top").is_some());
        assert!(shape_for(Format::Interview).beat("followup").is_some());
        assert!(
            shape_for(Format::AskMeAnything)
                .beat("concession")
                .is_some()
        );
        assert!(
            shape_for(Format::ProductSpokesperson)
                .beat("demo")
                .is_some()
        );
        assert!(shape_for(Format::TalkingHead).beat("payoff").is_some());
        // And the general case still has the four moments.
        assert_eq!(shape_for(Format::StatVideo).beats.len(), 4);
    }

    #[test]
    fn every_shape_opens_with_something_and_ends_on_a_call_to_action() {
        for format in Format::ALL {
            let shape = shape_for(format);
            assert!(
                shape.beat("cta").is_some(),
                "{format} has no call to action"
            );
            let last = shape.beats.last().map(|beat| beat.id);
            assert_eq!(
                last,
                Some("cta"),
                "{format} does not end on the call to action"
            );
            for beat in shape.beats {
                assert!(
                    beat.purpose.len() > 30,
                    "{format}/{} has no usable purpose",
                    beat.id
                );
            }
        }
    }

    #[tokio::test]
    async fn a_script_comes_back_in_beat_order_however_the_model_ordered_it() {
        // A model that returns the call to action first is common and harmless; a pipeline that
        // trusted the reply's order would put it on screen first.
        let shape = shape_for(Format::TalkingHead);
        let mut reply = draft(shape);
        reply.beats.reverse();
        let chat = crate::fixtures::chat();
        chat.push_json_from(ChatTask::ScriptWriting, &reply);

        let script = write_script(&chat, &brand(), &angle(), Format::TalkingHead, 30_000)
            .await
            .expect("script");
        let ids: Vec<&str> = script.beats.iter().map(|beat| beat.id.as_str()).collect();
        assert_eq!(ids, vec!["hook", "turn", "payoff", "cta"]);
        assert!(script.hook().starts_with("Line for hook"));
        assert_eq!(script.cta(), Some("Line for cta with 30 posts behind it."));
        assert_eq!(
            script.lines().len(),
            2,
            "the hook and the CTA are not supporting lines"
        );
    }

    #[tokio::test]
    async fn only_the_angles_proof_grounds_a_number_in_a_beat() {
        // `mine_angles` checks only the `proof` citation, so a figure invented in a premise must
        // not count as number evidence.
        let shape = shape_for(Format::TalkingHead);
        let mut invented = angle();
        invented.premise = "Founders lose 45 hours a month to marketing.".to_owned();

        let mut reply = draft(shape);
        reply.beats[0].text = "You are losing 45 hours a month to this.".to_owned();
        let chat = crate::fixtures::chat();
        chat.push_json_from(ChatTask::ScriptWriting, &reply);

        let error = write_script(&chat, &brand(), &invented, Format::TalkingHead, 30_000)
            .await
            .expect_err("a premise is not evidence");
        assert!(
            matches!(error, AgentError::UngroundedClaim { .. }),
            "{error:?}"
        );

        // The other direction: beats restating the proof's own `30 posts` are fine.
        let chat = crate::fixtures::chat();
        chat.push_json_from(ChatTask::ScriptWriting, &draft(shape));
        write_script(&chat, &brand(), &invented, Format::TalkingHead, 30_000)
            .await
            .expect("the proof's own figure is still evidence");
    }

    #[tokio::test]
    async fn a_missing_beat_is_refused_rather_than_rendered_short() {
        // A listicle with two items instead of three renders, publishes, and reads as broken only
        // to whoever counts.
        let shape = shape_for(Format::Listicle);
        let mut reply = draft(shape);
        reply.beats.retain(|beat| beat.id != "item2");
        let chat = crate::fixtures::chat();
        chat.push_json_from(ChatTask::ScriptWriting, &reply);

        let error = write_script(&chat, &brand(), &angle(), Format::Listicle, 45_000)
            .await
            .expect_err("must refuse");
        assert!(matches!(error, AgentError::WrongCount { .. }), "{error:?}");
        assert!(
            error.is_retriable(),
            "a re-sample usually returns the whole shape"
        );
    }

    #[tokio::test]
    async fn a_beat_returned_twice_is_refused_because_taking_the_first_drops_half_the_script() {
        let shape = shape_for(Format::TalkingHead);
        let mut reply = draft(shape);
        reply.beats.push(ScriptBeat {
            id: "payoff".to_owned(),
            text: "The other half of the payoff.".to_owned(),
        });
        let chat = crate::fixtures::chat();
        chat.push_json_from(ChatTask::ScriptWriting, &reply);
        assert!(matches!(
            write_script(&chat, &brand(), &angle(), Format::TalkingHead, 30_000).await,
            Err(AgentError::WrongCount { .. })
        ));
    }

    #[tokio::test]
    async fn a_blank_beat_is_refused() {
        let shape = shape_for(Format::TalkingHead);
        let mut reply = draft(shape);
        if let Some(beat) = reply.beats.iter_mut().find(|beat| beat.id == "turn") {
            beat.text = "   ".to_owned();
        }
        let chat = crate::fixtures::chat();
        chat.push_json_from(ChatTask::ScriptWriting, &reply);
        assert!(
            write_script(&chat, &brand(), &angle(), Format::TalkingHead, 30_000)
                .await
                .is_err()
        );
    }

    #[tokio::test]
    async fn a_duration_no_platform_would_accept_is_refused_before_a_call_is_paid_for() {
        let chat = crate::fixtures::chat();
        for duration in [0_u32, 2_999, MAX_SCRIPT_MS + 1] {
            assert!(
                write_script(&chat, &brand(), &angle(), Format::TalkingHead, duration)
                    .await
                    .is_err(),
                "{duration} ms must be refused"
            );
        }
        assert_eq!(
            chat.call_count(),
            0,
            "no model call should have been paid for"
        );
    }

    #[tokio::test]
    async fn a_provider_failure_stays_a_provider_failure() {
        let chat = crate::fixtures::chat();
        chat.push_json_error(ChatTask::ScriptWriting, crate::fixtures::overloaded());
        assert_eq!(
            write_script(&chat, &brand(), &angle(), Format::TalkingHead, 30_000).await,
            Err(AgentError::Provider(crate::fixtures::overloaded()))
        );
    }

    #[tokio::test]
    async fn a_beat_that_invents_a_figure_is_refused_like_any_other_published_copy() {
        // A spoken beat is published under the customer's brand, so it gets the number check.
        let shape = shape_for(Format::TalkingHead);
        let mut drafted = draft(shape);
        drafted.beats[0].text = "We cut support tickets by 43% for 4,000 teams.".to_owned();

        let chat = crate::fixtures::chat();
        chat.push_json_from(ChatTask::ScriptWriting, &drafted);
        let error = write_script(&chat, &brand(), &angle(), Format::TalkingHead, 30_000)
            .await
            .expect_err("an invented figure must not reach a script");
        assert!(
            matches!(error, AgentError::UngroundedClaim { .. }),
            "{error:?}"
        );
    }

    #[tokio::test]
    async fn a_figure_the_brand_stands_behind_may_be_spoken() {
        // The other direction, so the check above is not just "no digits allowed". `30 posts a
        // month` is in the brand context's own value props and in the angle's proof.
        let shape = shape_for(Format::TalkingHead);
        let mut drafted = draft(shape);
        drafted.beats[0].text =
            "You publish 30 posts a month without opening a timeline.".to_owned();

        let chat = crate::fixtures::chat();
        chat.push_json_from(ChatTask::ScriptWriting, &drafted);
        chat.push_json_from(
            ChatTask::SafetyReview,
            &crate::safety::ModelFindings::none(),
        );
        let script = write_script(&chat, &brand(), &angle(), Format::TalkingHead, 30_000)
            .await
            .expect("a grounded figure is the brand's to state");
        assert!(script.hook().contains("30 posts"));
    }

    #[test]
    fn a_script_reports_whether_it_fits_the_duration_it_was_billed_for() {
        // Reported, not enforced.
        let shape = shape_for(Format::TalkingHead);
        let on_target = Script {
            format: Format::TalkingHead,
            angle: "x".to_owned(),
            duration_ms: 30_000,
            word_target: 78,
            beats: vec![ScriptBeat {
                id: "hook".to_owned(),
                text: "word ".repeat(78),
            }],
            review: SafetyReview::passed(),
            lint: None,
        };
        assert!(on_target.fits_target());
        assert_eq!(on_target.word_count(), 78);
        assert!(on_target.estimated_duration_ms().abs_diff(30_000) < 500);

        let overrun = Script {
            beats: vec![ScriptBeat {
                id: "hook".to_owned(),
                text: "word ".repeat(140),
            }],
            ..on_target
        };
        assert!(!overrun.fits_target());
        assert_eq!(shape.beats.len(), 4);
    }

    #[test]
    fn the_script_prompt_is_what_it_says_it_is() {
        let shape = shape_for(Format::Listicle);
        let rendered = crate::prompt::transcript(
            &ScriptPrompt::new(&brand(), &angle(), shape, word_target(45_000)).request(),
        );
        insta::assert_snapshot!("script_prompt_listicle", rendered);
    }

    #[test]
    fn the_prompt_carries_the_word_budget_the_beats_have_to_fit() {
        // Without it the model estimates a duration, and a model's estimate of how long a script
        // takes to say is the number this whole module exists to replace.
        let shape = shape_for(Format::Interview);
        let request = ScriptPrompt::new(&brand(), &angle(), shape, word_target(30_000)).request();
        let user = &request.messages[0].content;
        assert!(user.contains("`followup`"), "{user}");
        assert!(user.contains("words):"), "{user}");
        assert!(system_of(&request).contains(GROUNDING_RULE));
        assert!(system_of(&request).contains("78 words"));
        assert_eq!(schema_of(&request)["properties"]["beats"]["minItems"], 4);
        // The re-hook interval is computed at the same rate as the word target.
        assert!(
            system_of(&request).contains("every 20 words, which is 8 seconds"),
            "{}",
            system_of(&request)
        );
    }

    #[test]
    fn the_script_prompt_does_not_use_the_punctuation_it_bans() {
        // A model copies the style of its instructions. `GROUNDING_RULE` is shared with every
        // prompt and left as it is.
        for format in Format::ALL {
            let request =
                ScriptPrompt::new(&brand(), &angle(), shape_for(format), word_target(30_000))
                    .request();
            let own = system_of(&request).replace(GROUNDING_RULE, "");
            let user = &request.messages[0].content;
            for text in [own.as_str(), user.as_str()] {
                assert!(!text.contains('\u{2014}'), "{format}: {text}");
                assert!(!text.contains(';'), "{format}: {text}");
            }
        }
    }

    use lint::sample::{CTA, HOOK, PAYOFF, TURN};

    /// A talking-head reply with these four beats.
    fn talking_head(hook: &str, turn: &str, payoff: &str, cta: &str) -> ScriptDraft {
        ScriptDraft {
            beats: [
                ("hook", hook),
                ("turn", turn),
                ("payoff", payoff),
                ("cta", cta),
            ]
            .into_iter()
            .map(|(id, text)| ScriptBeat {
                id: id.to_owned(),
                text: text.to_owned(),
            })
            .collect(),
        }
    }

    /// The clean sample with `extra` after the payoff.
    fn with_payoff(extra: &str) -> ScriptDraft {
        talking_head(HOOK, TURN, &format!("{PAYOFF} {extra}"), CTA)
    }

    fn script_calls(
        chat: &looptake_providers::FakeChatProvider,
    ) -> Vec<looptake_providers::RecordedChat> {
        chat.calls()
            .into_iter()
            .filter(|call| call.task == ChatTask::ScriptWriting)
            .collect()
    }

    async fn write(chat: &dyn ChatProvider) -> Result<Script, AgentError> {
        write_script(chat, &brand(), &angle(), Format::TalkingHead, 30_000).await
    }

    #[tokio::test]
    async fn a_clean_first_draft_is_kept_after_one_call() {
        let chat = crate::fixtures::chat();
        chat.push_json_from(
            ChatTask::ScriptWriting,
            &talking_head(HOOK, TURN, PAYOFF, CTA),
        );
        let script = write(&chat).await.expect("script");
        assert_eq!(script.lint.as_ref().map(Lint::score), Some(100));
        assert!(script.passes_lint());
        assert_eq!(script_calls(&chat).len(), 1, "a pass is not rewritten");
    }

    #[tokio::test]
    async fn a_draft_that_fails_the_check_goes_back_with_its_findings() {
        let chat = crate::fixtures::chat();
        chat.push_json_from(
            ChatTask::ScriptWriting,
            &with_payoff("It is seamless \u{2014} and quick."),
        );
        chat.push_json_from(
            ChatTask::ScriptWriting,
            &talking_head(HOOK, TURN, PAYOFF, CTA),
        );

        let script = write(&chat).await.expect("script");
        assert!(script.passes_lint(), "{:?}", script.lint);
        assert_eq!(script.beats[2].text, PAYOFF, "the rewrite is kept");

        let calls = script_calls(&chat);
        assert_eq!(calls.len(), 2);
        // Same instructions and schema, so the reply parses alike and the prompt cache holds.
        assert_eq!(calls[1].system, calls[0].system);
        assert_eq!(calls[1].schema.as_deref(), Some("video_script_v1"));
        let user = &calls[1].messages[0].content;
        assert!(user.starts_with(&calls[0].messages[0].content), "{user}");
        assert!(
            user.contains("It is seamless \u{2014} and quick."),
            "{user}"
        );
        assert!(user.contains("scored 70 of 100"), "{user}");
        assert!(user.contains("- hard: An em dash."), "{user}");
        assert!(
            user.contains("- hard: Banned words: \"seamless\"."),
            "{user}"
        );
    }

    #[tokio::test]
    async fn rewrites_stop_at_the_limit_and_the_best_draft_is_kept() {
        let chat = crate::fixtures::chat();
        let one_hard = with_payoff("It is seamless.");
        for draft in [
            with_payoff("It is seamless \u{2014} and quick."),
            one_hard.clone(),
            with_payoff("It is seamless \u{2014} quick; easy."),
            talking_head(HOOK, TURN, PAYOFF, CTA),
        ] {
            chat.push_json_from(ChatTask::ScriptWriting, &draft);
        }

        let script = write(&chat).await.expect("script");
        let calls = script_calls(&chat);
        assert_eq!(
            calls.len(),
            1 + MAX_REWRITES,
            "the clean fourth reply is never asked for"
        );
        assert_eq!(script.beats[2].text, one_hard.beats[2].text);
        assert_eq!(script.lint.as_ref().map(Lint::score), Some(85));
        assert!(
            !script.passes_lint(),
            "the best of three failing drafts still fails"
        );
        // The second rewrite starts from the best draft so far, not from the latest.
        let last = &calls[2].messages[0].content;
        assert!(last.contains("It is seamless."), "{last}");
        assert!(!last.contains("and quick."), "{last}");
    }

    #[tokio::test]
    async fn a_rewrite_that_invents_a_figure_is_dropped_and_the_loop_goes_on() {
        // A rewrite passes the same number check as the first draft.
        let chat = crate::fixtures::chat();
        chat.push_json_from(ChatTask::ScriptWriting, &with_payoff("It is seamless."));
        chat.push_json_from(
            ChatTask::ScriptWriting,
            &with_payoff("It cut support tickets by 43%."),
        );
        chat.push_json_from(
            ChatTask::ScriptWriting,
            &talking_head(HOOK, TURN, PAYOFF, CTA),
        );

        let script = write(&chat).await.expect("script");
        assert_eq!(script_calls(&chat).len(), 3);
        assert!(script.passes_lint());
        assert!(!script.spoken_text().contains("43%"));
    }

    #[tokio::test]
    async fn a_provider_failure_on_a_rewrite_keeps_the_draft_in_hand() {
        let chat = crate::fixtures::chat();
        chat.push_json_from(ChatTask::ScriptWriting, &with_payoff("It is seamless."));
        chat.push_json_error(ChatTask::ScriptWriting, crate::fixtures::overloaded());

        let script = write(&chat).await.expect("the first draft is valid");
        assert!(script.spoken_text().contains("It is seamless."));
        assert_eq!(
            script_calls(&chat).len(),
            2,
            "no third call into a provider that just failed"
        );
    }

    #[tokio::test]
    async fn every_rewrite_is_metered_like_the_first_draft() {
        // Language-model features bill what a `Metered` wrapper adds up, so a rewrite made around
        // the meter would be free to the customer and paid by us.
        let chat = crate::fixtures::chat();
        chat.push_json_from(ChatTask::ScriptWriting, &with_payoff("It is seamless."));
        chat.push_json_from(
            ChatTask::ScriptWriting,
            &talking_head(HOOK, TURN, PAYOFF, CTA),
        );
        let meter = looptake_providers::Metered::new(&chat);

        write(&meter).await.expect("script");
        assert_eq!(meter.calls(), 3, "two drafts and one safety review");
        assert!(
            (meter.spent_usd() - 3.0 * looptake_providers::FAKE_CALL_USD).abs() < 1e-9,
            "{}",
            meter.spent_usd()
        );
    }

    #[tokio::test]
    async fn the_check_travels_with_the_script_and_an_older_script_reads_back_without_one() {
        let chat = crate::fixtures::chat();
        chat.push_json_from(ChatTask::ScriptWriting, &with_payoff("It is seamless."));
        chat.push_json_error(ChatTask::ScriptWriting, crate::fixtures::overloaded());
        let script = write(&chat).await.expect("script");

        let mut json = serde_json::to_value(&script).expect("serialise");
        assert_eq!(json["lint"]["score"], 85);
        assert_eq!(json["lint"]["findings"][0]["kind"], "bannedWord");
        let back: Script = serde_json::from_value(json.clone()).expect("parse");
        assert_eq!(back, script);

        json.as_object_mut().expect("object").remove("lint");
        let older: Script = serde_json::from_value(json).expect("an older script still parses");
        assert_eq!(older.lint, None);
        assert!(!older.passes_lint(), "no check is not a pass");
    }

    #[test]
    fn the_rewrite_prompt_is_what_it_says_it_is() {
        let shape = shape_for(Format::TalkingHead);
        let brand = brand();
        let draft = with_payoff("It is seamless \u{2014} and quick.");
        let script = assemble(
            &BrandSupport::new(&brand, &[]),
            &evidence_numbers(&brand, &[angle().proof.as_str()]),
            &OwnWords::of(&brand),
            shape,
            &angle(),
            30_000,
            word_target(30_000),
            &draft.beats,
        )
        .expect("assembles");
        let base = ScriptPrompt::new(&brand, &angle(), shape, word_target(30_000));
        let request = ScriptRewritePrompt::new(&base, &script).request();
        let first = base.request();
        assert_eq!(request.system, first.system);
        assert_eq!(request.schema, first.schema);
        assert_eq!(request.task, ChatTask::ScriptWriting);
        let added = request.messages[0]
            .content
            .strip_prefix(&first.messages[0].content)
            .expect("the rewrite extends the first prompt");
        insta::assert_snapshot!("script_rewrite_added", added);
    }
}
