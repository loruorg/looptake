//! Scene edits: the customer's own scenes become a suggestion, with no model call.
//!
//! Scene 1 is the hook and the rest are lines. The original format is kept when its layout shows
//! every scene as written; otherwise each scene gets its own frame.

use looptake_core::safety::SafetyReview;
use looptake_core::{Format, Palette};
use looptake_render::compose::{Options, scenes};

use crate::create::{VideoLength, viral_score};
use crate::error::AgentError;
use crate::hooks::score;
use crate::layout::{Line, compose, lines_wanted, theme_for};
use crate::suggest::Suggestion;

/// Most scenes in one edit, the hook included.
pub const MAX_SCENES: usize = scenes::MAX_SCENES + 1;

/// Longest scene, in characters.
pub const MAX_SCENE_CHARS: usize = 200;

/// What an edit is built from.
#[derive(Debug, Clone)]
pub struct SceneEdit<'a> {
    /// The original content's format.
    pub format: Format,
    pub palette: &'a Palette,
    /// The scenes, hook first.
    pub scenes: &'a [String],
    /// The original lines. A scene whose text matches one keeps its label.
    pub original: &'a [Line],
    /// The original call to action. Scenes are the hook and the lines, so an edit keeps it.
    pub cta: Option<&'a str>,
    pub post_caption: &'a str,
    pub hashtags: &'a [String],
    pub angle: &'a str,
    pub length: VideoLength,
}

/// The edit as a suggestion, and its viral score.
///
/// # Errors
///
/// [`AgentError::Invalid`] for no scenes, too many, or one that is blank or too long;
/// [`AgentError::Compose`] when even one frame per scene cannot be composed.
pub fn scene_suggestion(edit: &SceneEdit<'_>) -> Result<(Suggestion, u8), AgentError> {
    let cleaned: Vec<String> = edit
        .scenes
        .iter()
        .map(|scene| scene.split_whitespace().collect::<Vec<_>>().join(" "))
        .collect();
    if cleaned.is_empty() || cleaned.len() > MAX_SCENES {
        return Err(AgentError::Invalid("an edit needs 1 to 12 scenes"));
    }
    if cleaned
        .iter()
        .any(|scene| scene.is_empty() || scene.chars().count() > MAX_SCENE_CHARS)
    {
        return Err(AgentError::Invalid("each scene needs 1 to 200 characters"));
    }
    let hook = cleaned[0].clone();
    let lines: Vec<Line> = cleaned[1..]
        .iter()
        .map(|text| {
            let label = edit
                .original
                .iter()
                .find(|line| line.text.trim() == text)
                .map_or_else(|| short_label(text), |line| line.label.clone());
            Line::new(label, text.clone())
        })
        .collect();

    let cta = edit.cta.map(str::to_owned);
    let (format, deck) = if let Some(deck) = keep_format(edit, &hook, &lines) {
        (edit.format, deck)
    } else {
        let theme = theme_for(edit.palette)?;
        let input = scenes::Input {
            cta: cta.clone(),
            ..scenes::Input::new(&hook, lines.iter().map(|line| line.text.clone()))
        };
        let deck = scenes::compose(&input, &theme, &Options::for_format(Format::WallOfText))?;
        (Format::WallOfText, deck)
    };
    let hook_score = score(&hook);
    let fit = if format == edit.format { 100 } else { 80 };
    let viral = viral_score(&hook_score, fit, edit.length);
    let suggestion = Suggestion {
        format,
        caption: hook,
        post_caption: edit.post_caption.to_owned(),
        hashtags: edit.hashtags.to_vec(),
        why: "Scenes edited by hand.".to_owned(),
        angle: edit.angle.to_owned(),
        score: hook_score,
        lines,
        cta,
        remix: None,
        deck,
        review: SafetyReview::passed(),
    };
    Ok((suggestion, viral))
}

/// The original format's deck, when its layout shows every scene as written.
fn keep_format(
    edit: &SceneEdit<'_>,
    hook: &str,
    lines: &[Line],
) -> Option<looptake_core::deck::Deck> {
    let format = edit.format;
    // Grid shows labels only and a stat video reads the first label as a number.
    if matches!(format, Format::Grid2x2 | Format::StatVideo) {
        return None;
    }
    let (min, max) = lines_wanted(format);
    if !(min..=max).contains(&lines.len()) {
        return None;
    }
    compose(format, edit.palette, hook, lines, edit.cta, None).ok()
}

/// The first three words, for layouts that title each line.
fn short_label(text: &str) -> String {
    text.split_whitespace()
        .take(3)
        .collect::<Vec<_>>()
        .join(" ")
        .trim_end_matches(['.', ',', '!', '?', ':', ';'])
        .to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn edit<'a>(format: Format, scenes: &'a [String], palette: &'a Palette) -> SceneEdit<'a> {
        SceneEdit {
            format,
            palette,
            scenes,
            original: &[],
            cta: None,
            post_caption: "Cold brew at home.",
            hashtags: &[],
            angle: "Cold brew",
            length: VideoLength::S30,
        }
    }

    fn scenes(count: usize) -> Vec<String> {
        (0..count)
            .map(|i| format!("Scene number {i} says one thing"))
            .collect()
    }

    #[test]
    fn a_fitting_list_keeps_the_format() {
        let palette = Palette::default();
        let given = scenes(4);
        let (s, viral) =
            scene_suggestion(&edit(Format::Listicle, &given, &palette)).expect("suggestion");
        assert_eq!(s.format, Format::Listicle);
        assert_eq!(s.caption, given[0]);
        assert_eq!(s.lines.len(), 3);
        assert!(viral <= 100);
        assert_eq!(
            crate::create::narration(&s),
            given
                .iter()
                .map(|t| format!("{t}."))
                .collect::<Vec<_>>()
                .join(" ")
        );
    }

    #[test]
    fn twelve_scenes_get_a_frame_each() {
        let palette = Palette::default();
        let given = scenes(12);
        let (s, _) =
            scene_suggestion(&edit(Format::Listicle, &given, &palette)).expect("suggestion");
        assert_eq!(s.format, Format::WallOfText);
        assert_eq!(s.deck.slides.len(), 12);
    }

    #[test]
    fn an_edit_keeps_the_call_to_action_on_its_end_beat_and_in_its_voice() {
        let palette = Palette::default();
        for count in [4, 12] {
            let given = scenes(count);
            let (s, _) = scene_suggestion(&SceneEdit {
                cta: Some("Follow for part two"),
                ..edit(Format::Listicle, &given, &palette)
            })
            .expect("suggestion");
            let end = s.deck.slides.last().expect("slides");
            assert_eq!(end.boxes[0].text, "Follow for\npart two", "{count} scenes");
            assert!(crate::create::narration(&s).ends_with("Follow for part two."));
        }
    }

    #[test]
    fn bad_scenes_are_refused() {
        let palette = Palette::default();
        for given in [
            Vec::new(),
            scenes(13),
            vec![" ".to_owned()],
            vec!["x".repeat(201)],
        ] {
            assert!(scene_suggestion(&edit(Format::Listicle, &given, &palette)).is_err());
        }
    }
}
