//! `ranking`: a tier list.
//!
//! The hook, then the board: the tier column is on screen from the board's first frame, and each
//! row lands in its tier on its own beat, lighting the tier up in the accent. Rows keep their
//! places (best at the top) whatever order they arrive in, so a voice-over that counts up from
//! the bottom tier reveals them bottom first once anchored. Badges are fixed-width plates so
//! labels share one left edge.

use looptake_core::deck::{Align, Deck, Media, Rect, TextBox, TextStyle};

use super::{
    ABOVE_CAPTIONS, CUT, ComposeError, DISSOLVE, DeckBuilder, ENTER_HOOK, ENTER_ITEM, ENTER_STAT,
    HOOK_BOX_ID, Options, SECOND_BEAT_MS, Theme, boxed, call_to_action, cta_rect, inset_rect,
    read_ms, required, stack,
};

/// Fewest rows that read as a ranking rather than as a comparison.
pub const MIN_ROWS: usize = 3;

/// Most rows: six bands still hold a two-line label at a readable size.
pub const MAX_ROWS: usize = 6;

/// Longest a tier name may be, in characters.
///
/// Longer names would widen the badge plate into the row.
pub const MAX_TIER_CHARS: usize = 4;

/// Width of the badge column, as a fraction of the content rectangle.
const BADGE_W: f64 = 0.19;

/// Gap between the badge column and the label column.
const COLUMN_GAP: f64 = 0.05;

/// Top of the row stack, as a fraction of the content rectangle.
const ROWS_TOP: f64 = 0.0;

/// Type size of a row's badge and label, which share it: in points at 1080.
const ROW_SIZE: f64 = 88.0;

/// How much of its band a row fills.
const BAND_FILL: f64 = 0.84;

/// One placed entry: a tier and the thing in it.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Row {
    /// The tier name, at most [`MAX_TIER_CHARS`] characters.
    pub tier: String,
    /// What has been placed in it.
    pub label: String,
}

impl Row {
    /// A row from its tier and its label.
    #[must_use]
    pub fn new(tier: impl Into<String>, label: impl Into<String>) -> Self {
        Self {
            tier: tier.into(),
            label: label.into(),
        }
    }
}

/// The copy a ranking is built from.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Input {
    /// The opening claim, which names what is being ranked.
    pub hook: String,
    /// The rows, best first.
    pub rows: Vec<Row>,
    /// The call to action the piece closes on, alone on its own end beat ([`super::CTA_BOX_ID`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cta: Option<String>,
}

impl Input {
    /// A ranking from a hook and its rows.
    #[must_use]
    pub fn new(hook: impl Into<String>, rows: impl IntoIterator<Item = Row>) -> Self {
        Self {
            hook: hook.into(),
            rows: rows.into_iter().collect(),
            cta: None,
        }
    }
}

/// The band row `index` of `count` occupies, as `(badge, label)` rects.
fn row_rects(count: usize, index: usize) -> (Rect, Rect) {
    #[allow(clippy::cast_precision_loss)] // Both are bounded by MAX_ROWS.
    let (n, i) = (count.max(1) as f64, index as f64);
    let band = (ABOVE_CAPTIONS - ROWS_TOP) / n;
    let y = ROWS_TOP + band * i;
    let h = band * BAND_FILL;
    (
        inset_rect(0.0, y, BADGE_W, h),
        inset_rect(BADGE_W + COLUMN_GAP, y, 1.0 - BADGE_W - COLUMN_GAP, h),
    )
}

/// Compose a ranking.
///
/// # Errors
///
/// [`ComposeError::MissingCopy`] for a blank hook, tier or label, [`ComposeError::TooFew`] /
/// [`ComposeError::TooMany`] outside [`MIN_ROWS`]..=[`MAX_ROWS`], and [`ComposeError::TooMany`] on
/// `rows[].tier` for a tier name longer than [`MAX_TIER_CHARS`].
pub fn compose(input: &Input, theme: &Theme, options: &Options) -> Result<Deck, ComposeError> {
    let cta = call_to_action(input.cta.as_ref())?;
    let hook = required("hook", &input.hook)?;
    if input.rows.len() < MIN_ROWS {
        return Err(ComposeError::TooFew {
            field: "rows",
            min: MIN_ROWS,
            found: input.rows.len(),
        });
    }
    if input.rows.len() > MAX_ROWS {
        return Err(ComposeError::TooMany {
            field: "rows",
            max: MAX_ROWS,
            found: input.rows.len(),
        });
    }

    let rows: Vec<(String, String)> = input
        .rows
        .iter()
        .map(|row| {
            let tier = required("rows[].tier", &row.tier)?;
            let chars = tier.chars().count();
            if chars > MAX_TIER_CHARS {
                return Err(ComposeError::TooMany {
                    field: "rows[].tier",
                    max: MAX_TIER_CHARS,
                    found: chars,
                });
            }
            Ok((tier, required("rows[].label", &row.label)?))
        })
        .collect::<Result<_, ComposeError>>()?;

    let mut builder = DeckBuilder::new();
    builder.push(
        read_ms(&hook),
        Media::None,
        vec![boxed(
            HOOK_BOX_ID,
            &hook,
            stack(0.0, ABOVE_CAPTIONS),
            theme.hook(),
            ENTER_HOOK,
        )],
        DISSOLVE,
    );

    let badge = TextStyle {
        align: Align::Center,
        size_pt: ROW_SIZE,
        ..theme.item()
    };
    // An empty tier: the letter on a raised plate, quiet, so the board reads as a board before a
    // single row has landed.
    let slot_style = TextStyle {
        color: crate::color::to_hex(theme.muted),
        background: Some(crate::color::to_hex(theme.raised)),
        pad_px: 22.0,
        radius_px: 16.0,
        shadow: None,
        ..badge.clone()
    };
    let tier_style = theme.accented(badge);
    // As large as the badge and as heavy as the hook: the row is what the viewer argues with.
    let label_style = TextStyle {
        align: Align::Left,
        size_pt: ROW_SIZE,
        line_height: 1.04,
        ..theme.hook()
    };

    let total = rows.len();
    let mut boxes: Vec<TextBox> = Vec::with_capacity(total * 3);
    for (index, (tier, _)) in rows.iter().enumerate() {
        let (badge_rect, _) = row_rects(total, index);
        boxes.push(boxed(
            format!("slot-{index}"),
            tier,
            badge_rect,
            slot_style.clone(),
            ENTER_ITEM,
        ));
    }
    // Best first, one beat each, the board's own beat before the first.
    let mut at = SECOND_BEAT_MS;
    for (index, (tier, label)) in rows.iter().enumerate() {
        let (badge_rect, label_rect) = row_rects(total, index);
        boxes.push(boxed(
            format!("tier-{index}"),
            tier,
            badge_rect,
            tier_style.clone(),
            ENTER_STAT.at(at),
        ));
        boxes.push(boxed(
            format!("row-{index}"),
            label,
            label_rect,
            label_style.clone(),
            ENTER_ITEM.at(at),
        ));
        at = at.saturating_add(read_ms(label));
    }
    builder.push_beats(at, Media::None, boxes, CUT);

    builder.end_on(cta, theme, cta_rect());
    builder.finish(theme, options)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn input() -> Input {
        Input::new(
            "Every growth channel, ranked",
            [
                Row::new("S", "Short-form video"),
                Row::new("A", "Founder-led posting"),
                Row::new("B", "Cold email"),
                Row::new("C", "Paid search"),
            ],
        )
    }

    fn compose_default(input: &Input) -> Deck {
        compose(input, &Theme::looptake(), &Options::default()).expect("compose")
    }

    fn with_prefix<'a>(deck: &'a Deck, prefix: &str) -> Vec<&'a TextBox> {
        let board = deck.slides.last().expect("a board");
        board
            .boxes
            .iter()
            .filter(|b| b.id.starts_with(prefix))
            .collect()
    }

    #[test]
    fn the_last_frame_carries_the_whole_ranking() {
        // That frame is the one that gets screenshotted into a reply, which is the entire point
        // of a tier list: a viewer cannot disagree with a row they cannot see next to the others.
        let deck = compose_default(&input());
        assert_eq!(deck.slides.len(), 2, "the hook, then one board");
        let tiers: Vec<&str> = with_prefix(&deck, "tier-")
            .iter()
            .map(|b| b.text.as_str())
            .collect();
        let labels: Vec<&str> = with_prefix(&deck, "row-")
            .iter()
            .map(|b| b.text.as_str())
            .collect();
        assert_eq!(tiers, vec!["S", "A", "B", "C"]);
        assert_eq!(
            labels,
            vec![
                "Short-form video",
                "Founder-led posting",
                "Cold email",
                "Paid search"
            ]
        );
    }

    #[test]
    fn the_board_is_on_screen_before_any_row_and_each_row_lands_on_its_own_beat() {
        // The empty tiers carry the frame while the first row is still being said.
        let deck = compose_default(&input());
        for slot in with_prefix(&deck, "slot-") {
            assert_eq!(slot.enter.at_ms, 0, "{}", slot.id);
        }
        let landings: Vec<u32> = with_prefix(&deck, "row-")
            .iter()
            .map(|b| b.enter.at_ms)
            .collect();
        assert!(landings[0] > 0);
        assert!(
            landings.windows(2).all(|pair| pair[0] < pair[1]),
            "{landings:?}"
        );
        let board = deck.slides.last().expect("a board");
        assert!(*landings.last().expect("rows") < board.duration_ms());
        for (tier, row) in with_prefix(&deck, "tier-")
            .iter()
            .zip(with_prefix(&deck, "row-"))
        {
            assert_eq!(
                tier.enter.at_ms, row.enter.at_ms,
                "a row and its tier land together"
            );
        }
    }

    #[test]
    fn a_tier_lights_up_exactly_over_its_empty_slot() {
        // A row's arrival reads as the tier lighting up, not as a second badge beside the first.
        let theme = Theme::looptake();
        let deck = compose_default(&input());
        let accent = crate::color::to_hex(theme.accent);
        for (slot, tier) in with_prefix(&deck, "slot-")
            .iter()
            .zip(with_prefix(&deck, "tier-"))
        {
            assert_eq!(slot.rect, tier.rect);
            assert_eq!(slot.text, tier.text);
            assert_ne!(slot.style.background.as_deref(), Some(accent.as_str()));
            assert_eq!(tier.style.background.as_deref(), Some(accent.as_str()));
        }
        let board = &deck.slides.last().expect("a board").boxes;
        let first_tier = board.iter().position(|b| b.id.starts_with("tier-"));
        let last_slot = board.iter().rposition(|b| b.id.starts_with("slot-"));
        assert!(last_slot < first_tier, "a tier is painted over its slot");
    }

    #[test]
    fn badges_share_a_column_and_labels_share_a_spine() {
        // A ragged left edge down a tier list is the one thing that makes it look homemade.
        let deck = compose_default(&input());
        let badges = with_prefix(&deck, "tier-");
        let labels = with_prefix(&deck, "row-");
        for badge in &badges {
            assert!((badge.rect.x - badges[0].rect.x).abs() < 1e-9);
            assert!(
                (badge.rect.w - badges[0].rect.w).abs() < 1e-9,
                "fixed-width badges"
            );
            assert_eq!(badge.style.align, Align::Center);
        }
        for label in &labels {
            assert!((label.rect.x - labels[0].rect.x).abs() < 1e-9);
            assert_eq!(label.style.align, Align::Left);
        }
        assert!(
            badges[0].rect.x + badges[0].rect.w <= labels[0].rect.x,
            "the badge column must not run into the labels"
        );
    }

    #[test]
    fn every_row_is_at_full_ink_because_rows_do_not_change_once_they_land() {
        let theme = Theme::looptake();
        let deck = compose_default(&input());
        let ink = crate::color::to_hex(theme.ink);
        for label in with_prefix(&deck, "row-") {
            assert_eq!(label.style.color, ink);
        }
    }

    #[test]
    fn rows_never_overlap_at_any_row_count() {
        for count in MIN_ROWS..=MAX_ROWS {
            let rows: Vec<Row> = (0..count)
                .map(|i| Row::new("S", format!("channel {i}")))
                .collect();
            let deck = compose_default(&Input::new("hook", rows));
            let labels = with_prefix(&deck, "row-");
            for pair in labels.windows(2) {
                assert!(
                    pair[0].rect.y + pair[0].rect.h <= pair[1].rect.y,
                    "count {count}: {:?} overlaps {:?}",
                    pair[0].rect,
                    pair[1].rect
                );
            }
        }
    }

    #[test]
    fn a_tier_name_long_enough_to_eat_its_own_row_is_refused() {
        // The badge plate is a fixed fraction of the frame, so long tier names are refused.
        let long = Input::new(
            "hook",
            [
                Row::new("Absolutely essential", "a"),
                Row::new("A", "b"),
                Row::new("B", "c"),
            ],
        );
        assert_eq!(
            compose(&long, &Theme::looptake(), &Options::default()),
            Err(ComposeError::TooMany {
                field: "rows[].tier",
                max: MAX_TIER_CHARS,
                found: 20
            })
        );
    }

    #[test]
    fn a_row_missing_either_half_is_refused() {
        let blank = Input::new(
            "hook",
            [Row::new("S", "a"), Row::new("", "b"), Row::new("B", "c")],
        );
        assert_eq!(
            compose(&blank, &Theme::looptake(), &Options::default()),
            Err(ComposeError::MissingCopy {
                field: "rows[].tier"
            })
        );
        let two = Input::new("hook", [Row::new("S", "a"), Row::new("A", "b")]);
        assert_eq!(
            compose(&two, &Theme::looptake(), &Options::default()),
            Err(ComposeError::TooFew {
                field: "rows",
                min: MIN_ROWS,
                found: 2
            })
        );
    }
}
