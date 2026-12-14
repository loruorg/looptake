//! B-roll: one or two short generated cutaways behind a composed video's motion graphics.
//!
//! [`windows`] is the pure half. From the voice-over's word timings it lists the sentences a
//! cutaway may sit on: never the hook (the first sentence and the opening [`HOOK_MS`]), never the
//! call to action (the last sentence, or one that asks the viewer to act), each window
//! [`MIN_WINDOW_MS`] to [`MAX_WINDOW_MS`] long and starting just before its sentence.
//!
//! [`BrollPrompt`] is the one model call. It picks the sentences that describe something concrete
//! and filmable (an action, a place, a product in use) and describes the shot for each. Footage
//! that contradicts or adds to the voice is worse than none, so it may pick nothing. [`select`]
//! then keeps only picks that are listed windows, spaced [`MIN_GAP_MS`] apart and never on
//! neighbouring sentences, whose prompt clears the safety gate's rules, and writes the house
//! constraints (camera, depth of field, exposure, no text or logos) into every prompt itself, so a
//! reply that forgets one cannot drop it.

use std::fmt::Write as _;

use looptake_core::speech::WordTiming;
use looptake_core::{ChatTask, Palette};
use looptake_providers::ChatProvider;
use looptake_render::compose::anchor::LEAD_MS;
use serde_json::Value;

use crate::error::{AgentError, clip};
use crate::prompt::{GROUNDING_RULE, Prompt, ask, integer, list, object, text};
use crate::safety::{BrandSupport, ReviewItem, screen};

/// The most cutaways one video carries. More reads as a stock-footage reel, not a branded video.
pub const MAX_CUTAWAYS: usize = 2;

/// The opening that is never cut away from: the hook has to be read, and frame 0 is the cover.
pub const HOOK_MS: u32 = 2_000;

/// The shortest cutaway. Under two seconds a shot reads as a glitch.
pub const MIN_WINDOW_MS: u32 = 2_000;

/// The longest cutaway. Longer, the text over it competes with the footage for too long.
pub const MAX_WINDOW_MS: u32 = 4_000;

/// The least time between two cutaways, so they never play back to back: the graphics hold the
/// frame for at least this long between them.
pub const MIN_GAP_MS: u32 = 2_000;

/// The longest scene description kept from a reply. Video models read short prompts best.
const MAX_SCENE_CHARS: usize = 360;

/// The longest lighting description kept from a reply.
const MAX_LIGHT_CHARS: usize = 140;

/// The camera moves a cutaway may use: slow, so the shot reads as footage and not as an effect.
pub const CAMERA_MOVES: [&str; 4] = [
    "slow push-in",
    "slow pull-back",
    "slow lateral dolly",
    "slow pan",
];

/// Words that make a sentence a call to action rather than something to film.
const CTA_MARKERS: [&str; 14] = [
    "follow",
    "subscribe",
    "link in",
    "in bio",
    "comment",
    "save this",
    "share this",
    "sign up",
    "download",
    "visit",
    "click",
    "tap",
    "shop now",
    "order now",
];

/// A sentence a cutaway may sit on, and the stretch of the deck it would cover.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Window {
    /// The sentence's position in the voice-over, from zero.
    pub sentence: usize,
    /// What is said.
    pub text: String,
    /// First instant covered, in milliseconds of the voice-over.
    pub start_ms: u32,
    /// End, exclusive.
    pub end_ms: u32,
}

/// A chosen cutaway: its window and the prompt its clip is generated from.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Cutaway {
    /// The sentence's position in the voice-over.
    pub sentence: usize,
    /// First instant covered, in milliseconds of the voice-over.
    pub start_ms: u32,
    /// End, exclusive.
    pub end_ms: u32,
    /// The full video prompt.
    pub prompt: String,
}

/// The sentences of a voice-over, as word ranges.
fn sentences(words: &[WordTiming]) -> Vec<std::ops::Range<usize>> {
    let mut out = Vec::new();
    let mut start = 0;
    for (index, word) in words.iter().enumerate() {
        if word.ends_sentence() {
            out.push(start..index + 1);
            start = index + 1;
        }
    }
    if start < words.len() {
        out.push(start..words.len());
    }
    out
}

/// Whether a sentence asks the viewer to do something.
fn is_call_to_action(text: &str) -> bool {
    let folded = format!(" {} ", text.to_lowercase());
    CTA_MARKERS.iter().any(|marker| {
        folded
            .match_indices(marker)
            .any(|(at, _)| !folded[..at].ends_with(char::is_alphanumeric))
    })
}

/// The windows a cutaway may sit on, in order. See the module header for the rules.
#[must_use]
pub fn windows(words: &[WordTiming]) -> Vec<Window> {
    let spans = sentences(words);
    let Some(last) = spans.len().checked_sub(1) else {
        return Vec::new();
    };
    // Nothing may run into the call to action, or past the last word.
    let limit = spans
        .get(last)
        .and_then(|span| words.get(span.start))
        .map_or(0, |word| word.start_ms.saturating_sub(LEAD_MS));
    let mut out = Vec::new();
    for (sentence, span) in spans.iter().enumerate() {
        if sentence == 0 || sentence == last {
            continue;
        }
        let Some((first, final_word)) = words.get(span.start).zip(words.get(span.end - 1)) else {
            continue;
        };
        let text = words[span.clone()]
            .iter()
            .map(|word| word.text.as_str())
            .collect::<Vec<_>>()
            .join(" ");
        if is_call_to_action(&text) {
            continue;
        }
        let start_ms = first.start_ms.saturating_sub(LEAD_MS);
        if start_ms < HOOK_MS {
            continue;
        }
        let end_ms = final_word
            .end_ms
            .clamp(start_ms + MIN_WINDOW_MS, start_ms + MAX_WINDOW_MS)
            .min(limit);
        if end_ms.saturating_sub(start_ms) < MIN_WINDOW_MS {
            continue;
        }
        out.push(Window {
            sentence,
            text,
            start_ms,
            end_ms,
        });
    }
    out
}

/// What [`plan`] works from.
#[derive(Debug, Clone)]
pub struct BrollRequest<'a> {
    /// The voice-over's word timings.
    pub words: &'a [WordTiming],
    /// How many cutaways the customer asked for, at most [`MAX_CUTAWAYS`].
    pub wanted: usize,
    /// What the brand is, in a line, so the footage shows its world.
    pub identity: &'a str,
    /// The brand colours the lighting is keyed to.
    pub palette: &'a Palette,
    /// What the footage may show, for the safety gate's rules: the brand and the cleared copy.
    pub support: &'a BrandSupport,
}

/// The model's picks.
#[derive(Debug, Clone, PartialEq, Eq, serde::Deserialize)]
pub struct Picks {
    /// Best first.
    pub cutaways: Vec<Pick>,
}

/// One pick.
#[derive(Debug, Clone, PartialEq, Eq, serde::Deserialize)]
pub struct Pick {
    /// The window's sentence number.
    pub sentence: usize,
    /// What the camera sees: the subject, the setting and the one action.
    pub scene: String,
    /// One of [`CAMERA_MOVES`].
    pub camera: String,
    /// The light, in words, keyed to the brand colours.
    pub light: String,
}

/// Choose the filmable sentences and describe their shots.
#[derive(Debug, Clone)]
pub struct BrollPrompt<'a> {
    pub windows: &'a [Window],
    pub wanted: usize,
    pub identity: &'a str,
    pub palette: &'a Palette,
}

impl Prompt for BrollPrompt<'_> {
    type Output = Picks;
    const TASK: ChatTask = ChatTask::BrollPlanning;
    const SCHEMA_NAME: &'static str = "broll_picks_v1";

    fn schema(&self) -> Value {
        let last = self.windows.iter().map(|w| w.sentence).max().unwrap_or(0);
        let pick = object(vec![
            (
                "sentence",
                integer(
                    "The number of the sentence the cutaway plays under.",
                    0,
                    i64::try_from(last).unwrap_or(i64::MAX),
                ),
            ),
            (
                "scene",
                text(
                    "What the camera sees, in one or two plain sentences: the subject, the \
                     setting and the one action the sentence describes.",
                ),
            ),
            (
                "camera",
                serde_json::json!({
                    "type": "string",
                    "description": "The camera move.",
                    "enum": CAMERA_MOVES,
                }),
            ),
            (
                "light",
                text("The lighting in words, keyed to the brand colours. Dark overall."),
            ),
        ]);
        object(vec![(
            "cutaways",
            list(
                "The sentences worth filming, best first. Empty when none is.",
                pick,
                0,
                self.wanted,
            ),
        )])
    }

    fn system(&self) -> String {
        format!(
            "You choose B-roll for a short vertical video. B-roll is a few seconds of real-looking \
             footage shown behind the on-screen text while the voice says one sentence.\n\n\
             RULES\n\
             - Choose at most {wanted} of the numbered sentences. Choose only a sentence that \
             describes something concrete a camera can film: a physical action, a place, or a \
             product being used. Never a statistic, a claim, an opinion, a question, a promise or \
             an abstract idea.\n\
             - The footage shows what the sentence says and nothing more. Footage that \
             contradicts or adds to the voice is worse than none. If no sentence is concrete and \
             filmable, return an empty list.\n\
             - Never choose two neighbouring sentences.\n\
             - The scene has no readable text, signs, screens with words, logos or brand names, \
             no faces to camera, nobody presented as a customer or user, no before and after, and \
             no result the voice does not state. People, if any, are hands or seen from behind.\n\
             - The light matches the brand colours given, in words (`warm amber lamps against deep \
             navy shadow`), and is dark overall so white text reads over it.\n\n\
             {GROUNDING_RULE}",
            wanted = self.wanted,
        )
    }

    fn user(&self) -> String {
        let mut out = format!(
            "BRAND\n{}\nColours: ground {}, text {}, accent {}\n\nSENTENCES\n",
            self.identity.trim(),
            self.palette.bg,
            self.palette.fg,
            self.palette.accent,
        );
        for window in self.windows {
            // Writing to a String cannot fail.
            let _ = writeln!(
                out,
                "{}. {} ({:.1} s)",
                window.sentence,
                window.text,
                f64::from(window.end_ms - window.start_ms) / 1_000.0
            );
        }
        out
    }
}

/// The video prompt for a pick: the model's scene, camera and light, and the house constraints,
/// which are written here so no reply can leave one out.
#[must_use]
pub fn video_prompt(pick: &Pick) -> String {
    let camera = CAMERA_MOVES
        .iter()
        .find(|m| **m == pick.camera.trim())
        .copied()
        .unwrap_or(CAMERA_MOVES[0]);
    let scene = clip(pick.scene.trim().trim_end_matches('.'), MAX_SCENE_CHARS);
    let light = clip(pick.light.trim().trim_end_matches('.'), MAX_LIGHT_CHARS);
    format!(
        "{scene}. Camera: {camera}, steady. Shallow depth of field. Lighting: {light}. Low-key \
         exposure with deep shadows, so white text reads over it. Vertical 9:16, realistic \
         footage. No text, no captions, no signs, no logos, no brand names, no watermarks. No \
         faces to camera; nobody presented as a customer."
    )
}

/// Keep the picks that are listed windows, clear the safety rules and are spaced apart, at most
/// `wanted` of them, in time order. Pure, so the rules are tested without a model.
#[must_use]
pub fn select(
    windows: &[Window],
    picks: &[Pick],
    wanted: usize,
    support: &BrandSupport,
) -> Vec<Cutaway> {
    let mut out: Vec<Cutaway> = Vec::new();
    for pick in picks {
        if out.len() >= wanted.min(MAX_CUTAWAYS) {
            break;
        }
        let Some(window) = windows.iter().find(|w| w.sentence == pick.sentence) else {
            continue;
        };
        if pick.scene.trim().is_empty() {
            continue;
        }
        let apart = out.iter().all(|kept| {
            kept.sentence.abs_diff(window.sentence) > 1
                && (kept.end_ms + MIN_GAP_MS <= window.start_ms
                    || window.end_ms + MIN_GAP_MS <= kept.start_ms)
        });
        if !apart {
            continue;
        }
        let prompt = video_prompt(pick);
        if screen(
            support,
            &ReviewItem::new([pick.scene.as_str(), pick.light.as_str()]),
        )
        .is_withheld()
        {
            continue;
        }
        out.push(Cutaway {
            sentence: window.sentence,
            start_ms: window.start_ms,
            end_ms: window.end_ms,
            prompt,
        });
    }
    out.sort_by_key(|cutaway| cutaway.start_ms);
    out
}

/// The cutaways for a voice-over: [`windows`], one [`BrollPrompt`] call, then [`select`]. No call
/// when nothing is wanted or no sentence qualifies.
///
/// # Errors
///
/// [`AgentError`] from the model call.
pub async fn plan(
    chat: &dyn ChatProvider,
    request: &BrollRequest<'_>,
) -> Result<Vec<Cutaway>, AgentError> {
    let wanted = request.wanted.min(MAX_CUTAWAYS);
    let windows = windows(request.words);
    if wanted == 0 || windows.is_empty() {
        return Ok(Vec::new());
    }
    let picks = ask(
        chat,
        &BrollPrompt {
            windows: &windows,
            wanted,
            identity: request.identity,
            palette: request.palette,
        },
    )
    .await?;
    Ok(select(&windows, &picks.cutaways, wanted, request.support))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixtures;
    use crate::prompt::transcript;
    use looptake_providers::FakeChatProvider;

    /// Words at a steady 320 ms each, sentences split on full stops.
    fn spoken(script: &str) -> Vec<WordTiming> {
        script
            .split_whitespace()
            .enumerate()
            .map(|(i, word)| {
                let start = u32::try_from(i).expect("short") * 320;
                WordTiming::new(word, start, start + 300)
            })
            .collect()
    }

    /// A hook (0-2.2 s), three body sentences, and a call to action.
    const SCRIPT: &str = "Stop paying cafe prices for cold brew. \
        Pour coarse ground coffee into a glass jar of cold water. \
        It saves you hundreds every single year. \
        Strain it slowly through a paper filter over a tall glass full of ice. \
        Follow for the recipe card.";

    fn support() -> BrandSupport {
        BrandSupport::new(&fixtures::brand(), &[SCRIPT])
    }

    fn pick(sentence: usize, scene: &str) -> Pick {
        Pick {
            sentence,
            scene: scene.to_owned(),
            camera: "slow push-in".to_owned(),
            light: "warm amber against deep navy shadow".to_owned(),
        }
    }

    #[test]
    fn the_hook_and_the_call_to_action_are_never_windows() {
        let words = spoken(SCRIPT);
        let found = windows(&words);
        let sentences: Vec<usize> = found.iter().map(|w| w.sentence).collect();
        assert_eq!(sentences, vec![1, 2, 3], "not 0, the hook, nor 4, the CTA");
        for window in &found {
            assert!(window.start_ms >= HOOK_MS, "{window:?}");
            let length = window.end_ms - window.start_ms;
            assert!(
                (MIN_WINDOW_MS..=MAX_WINDOW_MS).contains(&length),
                "{window:?}"
            );
        }
        // Sentence 1 starts on word 7 (2.24 s): its cut lands just before the word, and the
        // window ends with its last word.
        assert_eq!(found[0].start_ms, 2_240 - LEAD_MS);
        assert_eq!(found[0].end_ms, 17 * 320 + 300);
        assert_eq!(
            found[2].end_ms,
            found[2].start_ms + MAX_WINDOW_MS,
            "long: capped"
        );
        // Nothing runs into the call to action.
        let cta = words.iter().position(|w| w.text == "Follow").expect("cta");
        assert!(found[2].end_ms <= words[cta].start_ms);
    }

    #[test]
    fn a_short_voice_over_or_one_that_only_asks_for_action_has_no_windows() {
        assert!(windows(&[]).is_empty());
        assert!(windows(&spoken("One line hook. Follow us.")).is_empty());
        let asks = spoken(
            "Here is the hook for you today. Tap the link in bio to see the full list now. \
             Thanks.",
        );
        assert!(windows(&asks).is_empty(), "{:?}", windows(&asks));
    }

    #[test]
    fn picks_are_kept_only_on_windows_spaced_apart_and_in_time_order() {
        let words = spoken(SCRIPT);
        let found = windows(&words);
        let picks = vec![
            pick(
                3,
                "A hand strains cold brew through a paper filter over ice",
            ),
            pick(2, "A wallet on a table"),
            pick(9, "Not a sentence that was offered"),
            pick(1, "Coarse coffee poured into a glass jar of water"),
        ];
        let kept = select(&found, &picks, 2, &support());
        let sentences: Vec<usize> = kept.iter().map(|c| c.sentence).collect();
        // 2 neighbours 3, 9 is not a window; 1 is two sentences from 3 and far enough apart.
        assert_eq!(sentences, vec![1, 3]);
        assert!(kept[0].end_ms + MIN_GAP_MS <= kept[1].start_ms);
        assert_eq!(
            select(&found, &picks, 1, &support()).len(),
            1,
            "no more than asked"
        );
        assert!(
            select(&found, &[], 2, &support()).is_empty(),
            "nothing filmable"
        );
    }

    #[test]
    fn every_prompt_carries_the_house_constraints_whatever_the_reply_said() {
        let mut lazy = pick(1, "Coffee poured into a jar.");
        lazy.camera = "whip pan".to_owned();
        let prompt = video_prompt(&lazy);
        assert!(
            prompt.starts_with("Coffee poured into a jar. Camera: slow push-in"),
            "{prompt}"
        );
        for needle in [
            "Shallow depth of field",
            "Low-key exposure",
            "No text",
            "no logos",
            "nobody presented as a customer",
            "9:16",
        ] {
            assert!(prompt.contains(needle), "{needle}: {prompt}");
        }
    }

    #[test]
    fn a_scene_the_safety_rules_withhold_is_dropped() {
        let found = windows(&spoken(SCRIPT));
        let claim = pick(
            1,
            "A doctor recommends this coffee as clinically proven to cure fatigue",
        );
        assert!(select(&found, &[claim], 2, &support()).is_empty());
    }

    #[test]
    fn the_prompt_matches_its_snapshot() {
        let words = spoken(SCRIPT);
        let found = windows(&words);
        let prompt = BrollPrompt {
            windows: &found,
            wanted: 2,
            identity: "Cold brew kits for home.",
            palette: &Palette::looptake(),
        };
        insta::assert_snapshot!("broll_prompt", transcript(&prompt.request()));
    }

    #[tokio::test]
    async fn nothing_to_film_makes_no_model_call() {
        let chat = FakeChatProvider::new();
        let request = BrollRequest {
            words: &spoken("One line hook. Follow us."),
            wanted: 2,
            identity: "x",
            palette: &Palette::looptake(),
            support: &support(),
        };
        assert!(plan(&chat, &request).await.expect("no call").is_empty());
        assert_eq!(chat.calls().len(), 0);
    }

    #[tokio::test]
    async fn a_plan_asks_once_and_keeps_what_the_rules_allow() {
        let chat = FakeChatProvider::new();
        chat.push_json(
            ChatTask::BrollPlanning,
            serde_json::json!({"cutaways": [
                {"sentence": 1, "scene": "Coarse coffee poured into a glass jar of water",
                 "camera": "slow lateral dolly", "light": "warm amber, navy shadow"},
            ]}),
        );
        let words = spoken(SCRIPT);
        let support = support();
        let request = BrollRequest {
            words: &words,
            wanted: 2,
            identity: "Cold brew kits for home.",
            palette: &Palette::looptake(),
            support: &support,
        };
        let planned = plan(&chat, &request).await.expect("planned");
        assert_eq!(planned.len(), 1);
        assert_eq!(planned[0].sentence, 1);
        assert!(planned[0].prompt.contains("slow lateral dolly"));
        assert_eq!(chat.calls().len(), 1);
    }
}
