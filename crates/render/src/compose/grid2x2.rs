//! `grid2x2`: four options on screen at once, so a single view compares them.
//!
//! The only 1:1 format: four cells in 9:16 are too narrow to read. Cells appear one at a time and
//! stay, so the last slide shows all four. The newest cell is on the accent; the rest are plated.

use looptake_core::deck::{Align, Deck, Media, Rect, TextBox, TextStyle};

use super::{
    CUT, ComposeError, DISSOLVE, DeckBuilder, ENTER_HOOK, ENTER_ITEM, ENTER_NONE, HOOK_BOX_ID,
    Options, Theme, boxed, call_to_action, cta_rect, inset_rect, list, read_ms, read_ms_all,
    required, stack,
};

/// The grid is 2x2, so it takes exactly four panes.
///
/// A three-pane grid reads as a missing asset.
pub const PANES: usize = 4;

/// Width and height of a cell, as a fraction of the content rectangle.
const CELL: f64 = 0.48;

/// Where the second column and second row start. The 0.04 difference from [`CELL`] is the gutter.
const SECOND: f64 = 0.52;

/// Height of the numeral strip at the top of each cell.
const NUMERAL_H: f64 = 0.10;

/// The copy a grid is built from.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Input {
    /// The opening claim, naming what the four are variations of.
    pub hook: String,
    /// Exactly [`PANES`] panes, in reading order: top left, top right, bottom left, bottom right.
    pub panes: Vec<String>,
    /// The call to action the piece closes on, alone on its own end beat ([`super::CTA_BOX_ID`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cta: Option<String>,
}

impl Input {
    /// A grid from a hook and its four panes.
    #[must_use]
    pub fn new(hook: impl Into<String>, panes: impl IntoIterator<Item = String>) -> Self {
        Self {
            hook: hook.into(),
            panes: panes.into_iter().collect(),
            cta: None,
        }
    }
}

/// The `(numeral, body)` rects of cell `index`, in reading order.
fn cell_rects(index: usize) -> (Rect, Rect) {
    let x = if index.is_multiple_of(2) { 0.0 } else { SECOND };
    let y = if index < 2 { 0.0 } else { SECOND };
    (
        inset_rect(x, y, CELL, NUMERAL_H),
        inset_rect(x, y + NUMERAL_H + 0.02, CELL, CELL - NUMERAL_H - 0.02),
    )
}

/// Compose a 2x2 grid.
///
/// # Errors
///
/// [`ComposeError::MissingCopy`] for a blank hook, and [`ComposeError::TooFew`] /
/// [`ComposeError::TooMany`] for anything other than exactly [`PANES`] panes.
pub fn compose(input: &Input, theme: &Theme, options: &Options) -> Result<Deck, ComposeError> {
    let cta = call_to_action(input.cta.as_ref())?;
    let hook = required("hook", &input.hook)?;
    let panes = list("panes", &input.panes, PANES, PANES)?;

    let mut builder = DeckBuilder::new();
    builder.push(
        read_ms(&hook),
        Media::None,
        vec![boxed(
            HOOK_BOX_ID,
            &hook,
            stack(0.14, 0.50),
            theme.hook(),
            ENTER_HOOK,
        )],
        DISSOLVE,
    );

    let centred = TextStyle {
        align: Align::Center,
        ..theme.item()
    };
    let live = theme.accented(centred.clone());
    let past = theme.plated(theme.dimmed(centred));
    let numeral = TextStyle {
        align: Align::Center,
        ..theme.label()
    };
    let numeral_past = theme.dimmed(numeral.clone());

    for revealed in 1..=panes.len() {
        let mut boxes: Vec<TextBox> = Vec::with_capacity(revealed * 2);
        for (index, text) in panes[..revealed].iter().enumerate() {
            let newest = index + 1 == revealed;
            let (numeral_rect, body_rect) = cell_rects(index);
            boxes.push(boxed(
                format!("num-{index}"),
                format!("{:02}", index + 1),
                numeral_rect,
                if newest {
                    numeral.clone()
                } else {
                    numeral_past.clone()
                },
                ENTER_NONE,
            ));
            boxes.push(boxed(
                format!("pane-{index}"),
                text,
                body_rect,
                if newest { live.clone() } else { past.clone() },
                if newest { ENTER_ITEM } else { ENTER_NONE },
            ));
        }
        let newest = panes.get(revealed - 1).map_or("", String::as_str);
        // The last cell is held long enough to read all four, because the complete grid is the
        // frame this format exists to produce and it arrives with the last cut.
        let hold = if revealed == panes.len() {
            read_ms_all(panes.iter().map(String::as_str))
        } else {
            read_ms(newest)
        };
        builder.push(hold, Media::None, boxes, CUT);
    }

    builder.end_on(cta, theme, cta_rect());
    builder.finish(theme, options)
}

#[cfg(test)]
mod tests {
    use super::*;
    use looptake_core::Format;
    use looptake_core::deck::Ratio;

    fn input() -> Input {
        Input::new(
            "One brief, four videos",
            [
                "Hook first".to_owned(),
                "Proof second".to_owned(),
                "Objection third".to_owned(),
                "Call to action".to_owned(),
            ],
        )
    }

    fn compose_default(input: &Input) -> Deck {
        compose(
            input,
            &Theme::looptake(),
            &Options::for_format(Format::Grid2x2),
        )
        .expect("compose")
    }

    #[test]
    fn the_last_frame_holds_all_four_panes_at_once() {
        // That frame is the format's whole promise: a single view that compares options instead
        // of describing them.
        let deck = compose_default(&input());
        let last = deck.slides.last().expect("a last slide");
        let panes: Vec<&str> = last
            .boxes
            .iter()
            .skip(1)
            .step_by(2)
            .map(|b| b.text.as_str())
            .collect();
        assert_eq!(
            panes,
            vec![
                "Hook first",
                "Proof second",
                "Objection third",
                "Call to action"
            ]
        );
    }

    #[test]
    fn the_four_cells_form_an_actual_grid_that_does_not_overlap() {
        let deck = compose_default(&input());
        let last = deck.slides.last().expect("a last slide");
        let cells: Vec<Rect> = last
            .boxes
            .iter()
            .skip(1)
            .step_by(2)
            .map(|b| b.rect)
            .collect();
        // Two columns, two rows.
        assert!(
            (cells[0].x - cells[2].x).abs() < 1e-9,
            "column one shares an x"
        );
        assert!(
            (cells[1].x - cells[3].x).abs() < 1e-9,
            "column two shares an x"
        );
        assert!((cells[0].y - cells[1].y).abs() < 1e-9, "row one shares a y");
        assert!((cells[2].y - cells[3].y).abs() < 1e-9, "row two shares a y");
        assert!(
            cells[0].x + cells[0].w <= cells[1].x,
            "a gutter between the columns"
        );
        assert!(
            cells[0].y + cells[0].h <= cells[2].y,
            "a gutter between the rows"
        );
    }

    #[test]
    fn a_numeral_sits_above_each_cell_without_touching_its_text() {
        let deck = compose_default(&input());
        let last = deck.slides.last().expect("a last slide");
        let numerals: Vec<&str> = last
            .boxes
            .iter()
            .step_by(2)
            .map(|b| b.text.as_str())
            .collect();
        assert_eq!(numerals, vec!["01", "02", "03", "04"]);
        for pair in last.boxes.chunks(2) {
            let (numeral, body) = (pair[0].rect, pair[1].rect);
            assert!(
                numeral.y + numeral.h <= body.y,
                "{numeral:?} runs into {body:?}"
            );
            assert!(
                (numeral.x - body.x).abs() < 1e-9,
                "they share the cell's left edge"
            );
        }
    }

    #[test]
    fn exactly_one_cell_is_accented_on_every_frame() {
        // The accent is what carries the eye through the reveal. Two accented cells means the
        // viewer has to decide which one is new, which is a decision they will not make.
        let theme = Theme::looptake();
        let deck = compose_default(&input());
        let accent = crate::color::to_hex(theme.accent);
        for (index, slide) in deck.slides.iter().enumerate().skip(1) {
            let accented = slide
                .boxes
                .iter()
                .filter(|b| b.style.background.as_deref() == Some(accent.as_str()))
                .count();
            assert_eq!(accented, 1, "slide {index} has {accented} accented cells");
        }
    }

    #[test]
    fn a_cell_keeps_its_place_from_the_frame_it_appears_on() {
        let deck = compose_default(&input());
        let first_cell = deck.slides[1].boxes[1].rect;
        let last = deck.slides.last().expect("a last slide");
        assert_eq!(last.boxes[1].rect, first_cell);
    }

    #[test]
    fn three_panes_are_refused_because_a_2x2_with_a_hole_reads_as_a_missing_asset() {
        let three = Input::new("hook", (0..3).map(|i| format!("pane {i}")));
        assert_eq!(
            compose(
                &three,
                &Theme::looptake(),
                &Options::for_format(Format::Grid2x2)
            ),
            Err(ComposeError::TooFew {
                field: "panes",
                min: PANES,
                found: 3
            })
        );
        let five = Input::new("hook", (0..5).map(|i| format!("pane {i}")));
        assert_eq!(
            compose(
                &five,
                &Theme::looptake(),
                &Options::for_format(Format::Grid2x2)
            ),
            Err(ComposeError::TooMany {
                field: "panes",
                max: PANES,
                found: 5
            })
        );
    }

    #[test]
    fn the_grid_composes_into_the_square_frame_its_format_asks_for() {
        // Four cells in 9:16 are each about 470x760 at 1080, which sets three words per line.
        let deck = compose_default(&input());
        assert_eq!(deck.ratio, Ratio::R1x1);
        assert_eq!(Format::Grid2x2.default_ratio(), Ratio::R1x1);
    }
}
