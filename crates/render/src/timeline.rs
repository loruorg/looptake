//! Turning a [`Deck`] into a frame plan: for frame *n*, which slides are live, how far each box
//! has entered or left, and what the transition is doing.
//!
//! Pure (no fonts, pixels, I/O or clock), so the plan is snapshot-tested. Every animated quantity
//! is an integer (alpha `u8`, whole-pixel offsets, scale, reveal and count in 1024ths, a still's
//! zoom in 65536ths, a clip's frame as a whole frame index). Slide *i*'s transition plays in the
//! first `durMs` of slide *i+1*, so slide lengths stay exact.

use looptake_core::deck::{
    Background, Deck, DeckError, EnterKind, ExitKind, Media, Motion, Ratio, Slide, TransitionKind,
};

use crate::num::powf_det;

/// Fixed-point unit for scale and reveal: 1024 means 1.0.
///
/// A power of two, so halving is exact.
pub const UNIT: u16 = 1024;

/// Fixed-point unit for a still's zoom: 65536 means 1.0.
///
/// Finer than [`UNIT`]: a 1/1024 step of a full-frame still moves its edges a whole pixel, which
/// a slow push-in shows as a judder.
pub const ZOOM_UNIT: u32 = 1 << 16;

/// How much a `pushIn` still grows across its time on screen: 6%, in [`ZOOM_UNIT`]s.
///
/// Enough to read as a camera move over three seconds; more starts to look like a zoom effect.
pub const PUSH_IN_GROWTH: u32 = 3_932;

/// How far a `rise` box travels, as a fraction of the frame height.
///
/// 80px at 1920: visible movement, but the box never starts outside its own rect.
const RISE_FRACTION: f64 = 1.0 / 24.0;

/// The scale a `pop` box starts at.
const POP_START_SCALE: f64 = 0.86;

/// The scale a `settle` box starts at: slightly large, so it reads as landing rather than
/// growing, and small enough that frame 0 still shows the whole text.
const SETTLE_START_SCALE: f64 = 1.06;

/// Overshoot constant for the `pop` easing. The value is the CSS `ease-out-back` default.
const BACK_OVERSHOOT: f64 = 1.701_58;

/// A deck, resolved to a resolution and a frame count.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FramePlan {
    fps: u32,
    frame_count: u32,
    width: u32,
    height: u32,
    duration_us: u64,
    scale_percent: u32,
    slides: Vec<SlideTiming>,
}

/// Everything about one slide's timing that the per-frame maths needs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct SlideTiming {
    start_us: u64,
    end_us: u64,
    /// Length of the transition that brings this slide in, already clamped. Zero for a cut and
    /// for the first slide.
    enter_transition_us: u64,
    enter_transition_kind: TransitionKind,
    /// Where the clip on this slide started playing: the start of the run of consecutive slides
    /// that show the same clip, so it plays on across their edges. The slide's own start for any
    /// other media.
    clip_from_us: u64,
}

/// One slide drawn on one frame.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct SlideLayer {
    /// Index into `deck.slides`.
    pub slide: usize,
    /// Opacity of the whole slide, 0..=255.
    pub alpha: u8,
    /// Horizontal displacement in whole pixels, for a `slide` transition.
    pub offset_x_px: i32,
    /// The slide's boxes, in deck order, which is paint order.
    pub boxes: Vec<BoxState>,
    /// Scale of the slide's still about its centre, in [`ZOOM_UNIT`]s, for a `pushIn` still.
    pub media_zoom: u32,
    /// Which frame of the slide's clip shows, counted at the deck's rate from where the clip
    /// started (see `trimMs`). Zero, and left out of a snapshot, for any other media.
    #[serde(skip_serializing_if = "is_zero")]
    pub media_frame: u32,
}

/// One text box on one frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
pub struct BoxState {
    /// Index into `slide.boxes`.
    pub index: usize,
    /// Combined enter and exit opacity, 0..=255.
    pub alpha: u8,
    /// Vertical displacement in whole pixels, for a `rise` enter. Positive is downward.
    pub offset_y_px: i32,
    /// Scale in 1024ths, for a `pop` enter.
    pub scale_q: u16,
    /// Fraction of the glyphs drawn, in 1024ths, for a `typewriter` enter.
    pub reveal_q: u16,
    /// How far the first number has counted toward its value, in 1024ths, for a `count` enter.
    pub count_q: u16,
}

impl BoxState {
    /// Whether this box would draw nothing at all.
    #[must_use]
    pub const fn is_invisible(&self) -> bool {
        self.alpha == 0 || self.reveal_q == 0
    }
}

/// The complete description of one frame.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct FrameState {
    /// Zero-based frame index.
    pub index: u32,
    /// The instant this frame samples, in microseconds from the start of the deck.
    pub time_us: u64,
    /// Slides to draw, back to front.
    pub layers: Vec<SlideLayer>,
    /// Scale of the deck's background still about its centre, in [`ZOOM_UNIT`]s, for a
    /// `pushIn` background. It grows across the whole deck.
    pub background_zoom: u32,
    /// Which frame of a clip background shows: the deck's frame index, which the renderer loops
    /// over the clip. Zero, and left out of a snapshot, for any other background.
    #[serde(skip_serializing_if = "is_zero")]
    pub background_frame: u32,
}

/// Whether a frame index is zero, which a snapshot leaves out.
#[allow(clippy::trivially_copy_pass_by_ref)] // `skip_serializing_if` passes a reference.
const fn is_zero(value: &u32) -> bool {
    *value == 0
}

impl FramePlan {
    /// Plan a deck at its native resolution.
    ///
    /// # Errors
    ///
    /// Whatever [`Deck::validate`] rejects.
    pub fn new(deck: &Deck) -> Result<Self, DeckError> {
        Self::with_scale(deck, 100)
    }

    /// Plan a deck at a percentage of its native resolution, for previews.
    ///
    /// An integer percentage, so `50` is always exactly half.
    ///
    /// # Errors
    ///
    /// As [`FramePlan::new`].
    pub fn with_scale(deck: &Deck, scale_percent: u32) -> Result<Self, DeckError> {
        deck.validate()?;
        let percent = scale_percent.clamp(1, 100);
        let (native_w, native_h) = deck.ratio.dimensions();
        // Rounded to even pixels: 4:2:0 chroma cannot represent an odd dimension.
        let width = even(native_w * percent / 100);
        let height = even(native_h * percent / 100);

        let mut slides: Vec<SlideTiming> = Vec::with_capacity(deck.slides.len());
        for (i, slide) in deck.slides.iter().enumerate() {
            let previous = i.checked_sub(1).and_then(|p| deck.slides.get(p));
            let mut timing = slide_timing(slide, previous);
            if let (Some(previous), Some(before)) = (previous, slides.last())
                && same_clip(&previous.media, &slide.media)
            {
                timing.clip_from_us = before.clip_from_us;
            }
            slides.push(timing);
        }

        Ok(Self {
            fps: deck.fps,
            frame_count: deck.frame_count().max(1),
            width,
            height,
            duration_us: u64::from(deck.duration_ms) * 1_000,
            scale_percent: percent,
            slides,
        })
    }

    /// Frames per second.
    #[must_use]
    pub const fn fps(&self) -> u32 {
        self.fps
    }

    /// How many frames this plan yields.
    #[must_use]
    pub const fn frame_count(&self) -> u32 {
        self.frame_count
    }

    /// Frame width in pixels.
    #[must_use]
    pub const fn width(&self) -> u32 {
        self.width
    }

    /// Frame height in pixels.
    #[must_use]
    pub const fn height(&self) -> u32 {
        self.height
    }

    /// Deck duration in microseconds.
    #[must_use]
    pub const fn duration_us(&self) -> u64 {
        self.duration_us
    }

    /// The multiplier from a deck's reference geometry to this plan's pixels.
    ///
    /// Multiplies every point or pixel measure in the deck. See
    /// [`crate::fonts::REFERENCE_SHORT_EDGE`].
    #[must_use]
    pub fn scale(&self) -> f64 {
        f64::from(self.width.min(self.height)) / crate::fonts::REFERENCE_SHORT_EDGE
    }

    /// The instant frame `n` samples.
    ///
    /// The instant the frame starts, so frame 0 is exactly t=0.
    #[must_use]
    pub const fn frame_us(&self, n: u32) -> u64 {
        (n as u64) * 1_000_000 / (self.fps as u64)
    }

    /// The complete state of frame `n`.
    ///
    /// Indices past the end clamp to the last frame rather than panic.
    #[must_use]
    pub fn frame(&self, n: u32) -> FrameState {
        let index = n.min(self.frame_count.saturating_sub(1));
        let time_us = self.frame_us(index).min(self.duration_us.saturating_sub(1));

        let mut layers = Vec::new();
        for (i, timing) in self.slides.iter().enumerate() {
            if time_us < timing.start_us || time_us >= timing.end_us {
                continue;
            }
            let into = time_us - timing.start_us;

            // The outgoing slide is held under the incoming one for the length of the transition.
            if into < timing.enter_transition_us && i > 0 {
                let progress = ratio_q(into, timing.enter_transition_us);
                let previous = &self.slides[i - 1];
                let (under_alpha, under_dx, over_alpha, over_dx) =
                    transition_layers(timing.enter_transition_kind, progress, self.width);
                if under_alpha > 0 {
                    layers.push(SlideLayer {
                        slide: i - 1,
                        alpha: under_alpha,
                        offset_x_px: under_dx,
                        boxes: Vec::new(),
                        media_zoom: ZOOM_UNIT,
                        media_frame: 0,
                    });
                }
                let _ = previous;
                layers.push(SlideLayer {
                    slide: i,
                    alpha: over_alpha,
                    offset_x_px: over_dx,
                    boxes: Vec::new(),
                    media_zoom: ZOOM_UNIT,
                    media_frame: 0,
                });
            } else {
                layers.push(SlideLayer {
                    slide: i,
                    alpha: 255,
                    offset_x_px: 0,
                    boxes: Vec::new(),
                    media_zoom: ZOOM_UNIT,
                    media_frame: 0,
                });
            }
        }

        FrameState {
            index,
            time_us,
            layers,
            background_zoom: ZOOM_UNIT,
            background_frame: 0,
        }
    }

    /// Fill in the per-box state and the stills' zoom for a frame (needs the deck's boxes and
    /// media, which the plan does not keep).
    ///
    /// A slide underneath a transition is frozen at its last sampled instant, not animated.
    #[must_use]
    pub fn frame_with_boxes(&self, deck: &Deck, n: u32) -> FrameState {
        let mut state = self.frame(n);
        if let Background::Image {
            motion: Motion::PushIn,
            ..
        } = deck.background
        {
            state.background_zoom =
                push_in(state.time_us, 0, self.last_sample_us(deck.duration_ms));
        }
        if let Background::Clip { .. } = deck.background {
            state.background_frame = state.index;
        }
        let top = state.layers.len().saturating_sub(1);
        for (position, layer) in state.layers.iter_mut().enumerate() {
            let Some(slide) = deck.slides.get(layer.slide) else {
                continue;
            };
            let animate = position == top;
            layer.boxes = (0..slide.boxes.len())
                .map(|index| self.box_state(slide, index, state.time_us, animate))
                .filter(|b| !b.is_invisible())
                .collect();
            if let Media::Image {
                motion: Motion::PushIn,
                ..
            } = slide.media
            {
                let last = self.last_sample_us(slide.end_ms);
                let time_us = if animate { state.time_us } else { last };
                layer.media_zoom = push_in(time_us, u64::from(slide.start_ms) * 1_000, last);
            }
            if let (Media::Clip { .. }, Some(timing)) = (&slide.media, self.slides.get(layer.slide))
            {
                // Frozen under a transition, like the boxes: on its last drawn frame.
                let at = if animate {
                    state.index
                } else {
                    self.first_frame_at(timing.end_us)
                        .saturating_sub(1)
                        .max(self.first_frame_at(timing.start_us))
                };
                layer.media_frame = at.saturating_sub(self.first_frame_at(timing.clip_from_us));
            }
        }
        state
    }

    /// The first frame whose instant is at or after `us`.
    ///
    /// The inverse of [`FramePlan::frame_us`], rounded up, so a slide's first frame is the first
    /// one drawn inside it.
    fn first_frame_at(&self, us: u64) -> u32 {
        let fps = u64::from(self.fps.max(1));
        u32::try_from((us * fps).div_ceil(1_000_000)).unwrap_or(u32::MAX)
    }

    /// The instant of the last frame drawn before `end_ms`.
    ///
    /// Animations that end with their slide are measured against it, so they finish on a frame
    /// that is drawn.
    fn last_sample_us(&self, end_ms: u32) -> u64 {
        let frame_us = 1_000_000 / u64::from(self.fps.max(1));
        (u64::from(end_ms) * 1_000).saturating_sub(frame_us)
    }

    fn box_state(&self, slide: &Slide, index: usize, time_us: u64, animate: bool) -> BoxState {
        let Some(text_box) = slide.boxes.get(index) else {
            return BoxState {
                index,
                alpha: 0,
                offset_y_px: 0,
                scale_q: UNIT,
                reveal_q: UNIT,
                count_q: UNIT,
            };
        };
        // Exits are measured against the last sampled frame, not `end_ms`, so a fade reaches
        // zero on a frame that is drawn.
        let last_sample_us = self.last_sample_us(slide.end_ms);

        // A slide underneath a transition is frozen at its last sampled instant, so a box that
        // faded out stays gone.
        let time_us = if animate { time_us } else { last_sample_us };

        // A delayed box is hidden until its moment, then enters as if its slide began there. The
        // delay is clamped to the slide, so one at or past the end is never drawn.
        let delay_ms = text_box.enter.at_ms.min(slide.duration_ms());
        let start_us = u64::from(slide.start_ms.saturating_add(delay_ms)) * 1_000;
        if time_us < start_us {
            return BoxState {
                index,
                alpha: 0,
                offset_y_px: 0,
                scale_q: UNIT,
                reveal_q: UNIT,
                count_q: UNIT,
            };
        }
        let since_start_us = time_us - start_us;
        let until_end_us = last_sample_us.saturating_sub(time_us);

        let enter_us = clamp_ms(text_box.enter.dur_ms, slide.duration_ms() - delay_ms);
        let exit_us = clamp_ms(text_box.exit.dur_ms, slide.duration_ms());

        let enter_t = if enter_us == 0 {
            UNIT
        } else {
            ratio_q(since_start_us, enter_us)
        };
        let exit_t = if exit_us == 0 {
            UNIT
        } else {
            ratio_q(until_end_us, exit_us)
        };

        let entrance = enter_state(text_box.enter.kind, enter_t, self.height);
        let exit_alpha = match text_box.exit.kind {
            ExitKind::None => UNIT,
            ExitKind::Fade => ease_out_cubic_q(exit_t),
        };

        let alpha = to_alpha(mul_q(entrance.alpha_q, exit_alpha));
        BoxState {
            index,
            alpha,
            offset_y_px: entrance.offset_y_px,
            scale_q: entrance.scale_q,
            reveal_q: entrance.reveal_q,
            count_q: entrance.count_q,
        }
    }

    /// Every frame in order.
    pub fn frames(&self) -> impl Iterator<Item = FrameState> + '_ {
        (0..self.frame_count).map(move |n| self.frame(n))
    }

    /// The frame index a poster image should be cut from.
    ///
    /// A tenth of the way in: past default enter animations, still inside the first slide.
    #[must_use]
    pub const fn poster_frame(&self) -> u32 {
        self.frame_count / 10
    }

    /// The ratio this plan's dimensions came from, for the encoder's metadata.
    #[must_use]
    pub fn ratio(&self) -> Ratio {
        for candidate in Ratio::ALL {
            let (w, h) = candidate.dimensions();
            if u64::from(self.width) * u64::from(h) == u64::from(self.height) * u64::from(w) {
                return candidate;
            }
        }
        Ratio::R9x16
    }

    /// The preview percentage this plan was built at.
    #[must_use]
    pub const fn scale_percent(&self) -> u32 {
        self.scale_percent
    }
}

fn slide_timing(slide: &Slide, previous: Option<&Slide>) -> SlideTiming {
    let (kind, dur_ms) = previous.map_or((TransitionKind::Cut, 0), |p| {
        (p.transition.kind, p.transition.dur_ms)
    });
    // Clamped to both neighbours: a 2000 ms fade between two 500 ms slides would still be running
    // when the slide after next began, and the plan would have three layers stacked.
    let limit = slide
        .duration_ms()
        .min(previous.map_or(0, Slide::duration_ms));
    let clamped = if matches!(kind, TransitionKind::Cut) {
        0
    } else {
        dur_ms.min(limit)
    };
    SlideTiming {
        start_us: u64::from(slide.start_ms) * 1_000,
        end_us: u64::from(slide.end_ms) * 1_000,
        enter_transition_us: u64::from(clamped) * 1_000,
        enter_transition_kind: kind,
        clip_from_us: u64::from(slide.start_ms) * 1_000,
    }
}

/// Whether two slides show the same clip from the same point, so the second plays on from the
/// first rather than starting again.
fn same_clip(a: &Media, b: &Media) -> bool {
    match (a, b) {
        (
            Media::Clip {
                src: a_src,
                trim_ms: a_trim,
                ..
            },
            Media::Clip {
                src: b_src,
                trim_ms: b_trim,
                ..
            },
        ) => a_src == b_src && a_trim == b_trim,
        _ => false,
    }
}

/// `(under_alpha, under_dx, over_alpha, over_dx)` at a point in a transition.
fn transition_layers(kind: TransitionKind, progress: u16, width: u32) -> (u8, i32, u8, i32) {
    match kind {
        TransitionKind::Cut => (0, 0, 255, 0),
        // Linear, not eased. A crossfade whose two halves are eased separately dips in total
        // luminance at the midpoint, which reads as a flash of the background.
        TransitionKind::Fade => (255, 0, to_alpha(progress), 0),
        TransitionKind::Slide => {
            let eased = ease_out_cubic_q(progress);
            #[allow(clippy::cast_possible_truncation, clippy::cast_possible_wrap)]
            let w = width as i32;
            let travelled = mul_i32(w, eased);
            (255, -travelled, 255, w - travelled)
        }
    }
}

/// Where a box's enter animation has got to. Every field is at rest (`UNIT`, `0`) once it ends.
struct Entrance {
    alpha_q: u16,
    offset_y_px: i32,
    scale_q: u16,
    reveal_q: u16,
    count_q: u16,
}

impl Entrance {
    const AT_REST: Self = Self {
        alpha_q: UNIT,
        offset_y_px: 0,
        scale_q: UNIT,
        reveal_q: UNIT,
        count_q: UNIT,
    };
}

/// A box's enter animation at `t` (1024ths of its duration).
fn enter_state(kind: EnterKind, t: u16, height: u32) -> Entrance {
    match kind {
        EnterKind::None => Entrance::AT_REST,
        EnterKind::Fade => Entrance {
            alpha_q: ease_out_cubic_q(t),
            ..Entrance::AT_REST
        },
        EnterKind::Rise => {
            let eased = ease_out_cubic_q(t);
            let distance = (f64::from(height) * RISE_FRACTION).round();
            #[allow(clippy::cast_possible_truncation)]
            let distance = distance as i32;
            Entrance {
                alpha_q: eased,
                offset_y_px: distance - mul_i32(distance, eased),
                ..Entrance::AT_REST
            }
        }
        EnterKind::Pop => {
            let eased = ease_out_back_q(t);
            let start = POP_START_SCALE;
            let scale = start + (1.0 - start) * f64::from(eased) / f64::from(UNIT);
            Entrance {
                alpha_q: ease_out_cubic_q(t),
                scale_q: to_q_over(scale),
                ..Entrance::AT_REST
            }
        }
        // Linear: typing at an eased rate looks like a machine that is running out of energy.
        EnterKind::Typewriter => Entrance {
            reveal_q: t,
            ..Entrance::AT_REST
        },
        // Eased out: the digits race, then slow into the value, so the last frames of the count
        // are readable and the landing is felt. Fully opaque from the first frame, which reads 0.
        EnterKind::Count => Entrance {
            count_q: ease_out_cubic_q(t),
            ..Entrance::AT_REST
        },
        // Opaque throughout, so the first frame already reads; only the scale moves.
        EnterKind::Settle => {
            let eased = f64::from(ease_out_cubic_q(t)) / f64::from(UNIT);
            let scale = SETTLE_START_SCALE + (1.0 - SETTLE_START_SCALE) * eased;
            Entrance {
                scale_q: to_q_over(scale),
                ..Entrance::AT_REST
            }
        }
    }
}

/// The zoom of a `pushIn` still at `time_us`, on screen from `start_us` to `last_us`.
///
/// Linear: an eased push-in stops at the end of each slide, and the stop is what the eye notices.
/// Rounded to nearest, so the last frame drawn (a microsecond short of `last_us`, from the frame
/// clock's rounding) already has the zoom the slide is frozen at under a transition.
fn push_in(time_us: u64, start_us: u64, last_us: u64) -> u32 {
    let span = last_us.saturating_sub(start_us);
    let elapsed = time_us.saturating_sub(start_us).min(span);
    // A slide one frame long has no span to grow across; it shows the full push.
    let grown = (u64::from(PUSH_IN_GROWTH) * elapsed + span / 2)
        .checked_div(span)
        .unwrap_or(u64::from(PUSH_IN_GROWTH));
    ZOOM_UNIT + u32::try_from(grown).unwrap_or(PUSH_IN_GROWTH)
}

/// `1 - (1-t)^3`, on the 1024ths grid.
///
/// Via [`powf_det`], whose integer-exponent path is exact.
fn ease_out_cubic_q(t: u16) -> u16 {
    let x = f64::from(t.min(UNIT)) / f64::from(UNIT);
    to_q(1.0 - powf_det(1.0 - x, 3.0))
}

/// `ease-out-back`: overshoots past 1.0 and settles.
///
/// Peaks around 1.10. Returned through [`to_q_over`], not [`to_q`], so the overshoot survives; only
/// scale uses it (alpha uses [`ease_out_cubic_q`], clamped).
fn ease_out_back_q(t: u16) -> u16 {
    let x = f64::from(t.min(UNIT)) / f64::from(UNIT);
    let c3 = BACK_OVERSHOOT + 1.0;
    let d = x - 1.0;
    let v = 1.0 + c3 * powf_det(d, 3.0) + BACK_OVERSHOOT * powf_det(d, 2.0);
    to_q_over(v)
}

/// Ceiling for a quantity that is allowed to overshoot, in 1024ths.
///
/// Twice full size; bounds the pixel dimensions a scale can produce.
const MAX_OVERSHOOT: u16 = 2 * UNIT;

/// Clamp a fraction into `0..=UNIT`.
#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // Clamped to 0..=UNIT first.
fn to_q(v: f64) -> u16 {
    if v.is_nan() {
        return 0;
    }
    (v * f64::from(UNIT)).round().clamp(0.0, f64::from(UNIT)) as u16
}

/// Clamp a fraction into `0..=MAX_OVERSHOOT`, for the quantities allowed above full size.
#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // Clamped to the ceiling first.
fn to_q_over(v: f64) -> u16 {
    if v.is_nan() {
        return 0;
    }
    (v * f64::from(UNIT))
        .round()
        .clamp(0.0, f64::from(MAX_OVERSHOOT)) as u16
}

/// `numerator / denominator`, on the 1024ths grid, saturating at both ends.
#[allow(clippy::cast_possible_truncation)] // The quotient is clamped to UNIT.
fn ratio_q(numerator: u64, denominator: u64) -> u16 {
    if denominator == 0 {
        return UNIT;
    }
    let q = numerator.saturating_mul(u64::from(UNIT)) / denominator;
    q.min(u64::from(UNIT)) as u16
}

/// Multiply two 1024ths values.
#[allow(clippy::cast_possible_truncation)] // The product is divided back by UNIT.
fn mul_q(a: u16, b: u16) -> u16 {
    ((u32::from(a) * u32::from(b)) / u32::from(UNIT)) as u16
}

/// Scale a pixel count by a 1024ths value, rounding to nearest.
#[allow(clippy::cast_possible_truncation)] // i64 intermediate, result bounded by the input.
fn mul_i32(v: i32, q: u16) -> i32 {
    let unit = i64::from(UNIT);
    let product = i64::from(v) * i64::from(q);
    let rounded = if product >= 0 {
        (product + unit / 2) / unit
    } else {
        -((-product + unit / 2) / unit)
    };
    rounded as i32
}

/// Convert a 1024ths value to 8-bit alpha.
///
/// Rounded, so 1024 maps to exactly 255 and 0 to 0.
#[allow(clippy::cast_possible_truncation)] // Bounded by 255 by construction.
fn to_alpha(q: u16) -> u8 {
    let q = u32::from(q.min(UNIT));
    ((q * 255 + u32::from(UNIT) / 2) / u32::from(UNIT)) as u8
}

fn clamp_ms(dur_ms: u32, slide_ms: u32) -> u64 {
    u64::from(dur_ms.min(slide_ms)) * 1_000
}

const fn even(n: u32) -> u32 {
    let n = if n < 2 { 2 } else { n };
    n - (n % 2)
}

#[cfg(test)]
mod tests {
    use super::*;
    use looptake_core::deck::{Enter, Exit, Media, Rect, Slide, TextBox, TextStyle, Transition};

    fn text_box(id: &str, enter: Enter, exit: Exit) -> TextBox {
        TextBox {
            id: id.to_owned(),
            text: "hook".to_owned(),
            rect: Rect {
                x: 0.08,
                y: 0.2,
                w: 0.84,
                h: 0.3,
            },
            style: TextStyle::default(),
            enter,
            exit,
        }
    }

    fn slide(start: u32, end: u32, transition: Transition, boxes: Vec<TextBox>) -> Slide {
        Slide {
            start_ms: start,
            end_ms: end,
            media: Media::None,
            boxes,
            transition,
        }
    }

    fn deck(slides: Vec<Slide>, duration_ms: u32, fps: u32) -> Deck {
        let mut d = Deck::new(Ratio::R9x16, duration_ms, fps);
        d.slides = slides;
        d
    }

    fn two_slide_deck(kind: TransitionKind, dur_ms: u32) -> Deck {
        deck(
            vec![
                slide(0, 2000, Transition { kind, dur_ms }, vec![]),
                slide(2000, 4000, Transition::default(), vec![]),
            ],
            4000,
            30,
        )
    }

    #[test]
    fn a_box_that_has_faded_out_does_not_come_back_for_the_crossfade() {
        // The outgoing slide is frozen during the crossfade; a box that faded out must not
        // reappear.
        let mut d = two_slide_deck(TransitionKind::Fade, 400);
        d.slides[0].boxes = vec![
            text_box(
                "hook",
                Enter::default(),
                Exit {
                    kind: ExitKind::Fade,
                    dur_ms: 400,
                },
            ),
            text_box("stays", Enter::default(), Exit::default()),
        ];
        let plan = FramePlan::new(&d).expect("valid deck");

        // 2000 ms at 30 fps is frame 60, so frame 59 is the last one slide 0 is on top for.
        let last_on_top = plan.frame_with_boxes(&d, 59);
        let fading = last_on_top.layers[0]
            .boxes
            .iter()
            .find(|b| b.index == 0)
            .map_or(0, |b| b.alpha);
        assert_eq!(
            fading, 0,
            "the exit fade must reach zero while it can be seen"
        );

        // Frames 60..=71 are the crossfade: slide 0 is the layer underneath.
        for n in 60..=71 {
            let state = plan.frame_with_boxes(&d, n);
            let under = state
                .layers
                .iter()
                .find(|layer| layer.slide == 0)
                .expect("the outgoing slide is held under the transition");
            assert!(
                under.boxes.iter().all(|b| b.index != 0),
                "frame {n} resurrected a box that had faded out: {:?}",
                under.boxes
            );
            // The box with no exit is still held, so this is a freeze and not a blanket erase.
            assert!(
                under.boxes.iter().any(|b| b.index == 1 && b.alpha == 255),
                "frame {n} dropped a box that never faded: {:?}",
                under.boxes
            );
        }
    }

    #[test]
    fn a_plan_covers_every_frame_of_the_deck() {
        let d = deck(
            vec![slide(0, 3000, Transition::default(), vec![])],
            3000,
            30,
        );
        let plan = FramePlan::new(&d).expect("valid deck");
        assert_eq!(plan.frame_count(), 90);
        assert_eq!(plan.frame_us(0), 0);
        assert_eq!(plan.frame_us(30), 1_000_000);
        assert_eq!(plan.width(), 1080);
        assert_eq!(plan.height(), 1920);
    }

    #[test]
    fn an_invalid_deck_is_refused_rather_than_planned_around() {
        let mut d = deck(
            vec![slide(0, 3000, Transition::default(), vec![])],
            3000,
            30,
        );
        d.fps = 1;
        assert!(matches!(
            FramePlan::new(&d),
            Err(DeckError::FpsOutOfRange { .. })
        ));
    }

    #[test]
    fn every_frame_has_at_least_one_live_slide() {
        let d = two_slide_deck(TransitionKind::Fade, 400);
        let plan = FramePlan::new(&d).expect("valid deck");
        for frame in plan.frames() {
            assert!(
                !frame.layers.is_empty(),
                "frame {} drew nothing",
                frame.index
            );
        }
    }

    #[test]
    fn a_cut_never_stacks_two_slides() {
        let d = two_slide_deck(TransitionKind::Cut, 400);
        let plan = FramePlan::new(&d).expect("valid deck");
        for frame in plan.frames() {
            assert_eq!(frame.layers.len(), 1, "a cut must show exactly one slide");
        }
    }

    #[test]
    fn a_fade_holds_the_outgoing_slide_under_the_incoming_one() {
        let d = two_slide_deck(TransitionKind::Fade, 400);
        let plan = FramePlan::new(&d).expect("valid deck");
        // 2000 ms in, at 30 fps, is frame 60. The fade runs to 2400 ms, frame 72.
        let mid = plan.frame(66);
        assert_eq!(mid.layers.len(), 2);
        assert_eq!(mid.layers[0].slide, 0);
        assert_eq!(
            mid.layers[0].alpha, 255,
            "the outgoing slide stays opaque underneath"
        );
        assert_eq!(mid.layers[1].slide, 1);
        assert!(mid.layers[1].alpha > 0 && mid.layers[1].alpha < 255);

        let after = plan.frame(80);
        assert_eq!(after.layers.len(), 1);
        assert_eq!(after.layers[0].slide, 1);
    }

    #[test]
    fn a_fade_starts_fully_transparent_and_ends_fully_opaque() {
        let d = two_slide_deck(TransitionKind::Fade, 400);
        let plan = FramePlan::new(&d).expect("valid deck");
        assert_eq!(plan.frame(60).layers[1].alpha, 0);
        // The last frame inside the window is 71; 72 is past it and the layer count drops to one.
        assert_eq!(plan.frame(72).layers.len(), 1);
    }

    #[test]
    fn a_slide_transition_moves_both_layers_and_ends_aligned() {
        let d = two_slide_deck(TransitionKind::Slide, 400);
        let plan = FramePlan::new(&d).expect("valid deck");
        let start = plan.frame(60);
        assert_eq!(start.layers[0].offset_x_px, 0);
        assert_eq!(
            start.layers[1].offset_x_px,
            i32::try_from(plan.width()).expect("fits")
        );
        let mid = plan.frame(66);
        assert!(
            mid.layers[0].offset_x_px < 0,
            "the outgoing slide moves left"
        );
        assert!(
            mid.layers[1].offset_x_px > 0,
            "the incoming slide is still to the right"
        );
        assert_eq!(
            plan.frame(72).layers[0].offset_x_px,
            0,
            "and lands exactly at zero"
        );
    }

    #[test]
    fn a_transition_longer_than_its_slides_is_clamped_not_stacked() {
        let d = deck(
            vec![
                slide(
                    0,
                    500,
                    Transition {
                        kind: TransitionKind::Fade,
                        dur_ms: 4000,
                    },
                    vec![],
                ),
                slide(500, 1000, Transition::default(), vec![]),
            ],
            1000,
            30,
        );
        let plan = FramePlan::new(&d).expect("valid deck");
        for frame in plan.frames() {
            assert!(
                frame.layers.len() <= 2,
                "frame {} stacked {}",
                frame.index,
                frame.layers.len()
            );
        }
    }

    #[test]
    fn a_fade_enter_ramps_a_box_from_transparent_to_opaque() {
        let d = deck(
            vec![slide(
                0,
                2000,
                Transition::default(),
                vec![text_box(
                    "hook",
                    Enter::new(EnterKind::Fade, 500),
                    Exit::default(),
                )],
            )],
            2000,
            30,
        );
        let plan = FramePlan::new(&d).expect("valid deck");
        let at_start = plan.frame_with_boxes(&d, 0);
        assert!(
            at_start.layers[0].boxes.is_empty(),
            "alpha 0 boxes are dropped from the plan"
        );
        let quarter = plan.frame_with_boxes(&d, 4).layers[0].boxes[0].alpha;
        let half = plan.frame_with_boxes(&d, 8).layers[0].boxes[0].alpha;
        let done = plan.frame_with_boxes(&d, 20).layers[0].boxes[0].alpha;
        assert!(quarter < half, "{quarter} !< {half}");
        assert!(half < done);
        assert_eq!(done, 255);
    }

    #[test]
    fn a_rise_enter_starts_displaced_and_lands_at_zero() {
        let d = deck(
            vec![slide(
                0,
                2000,
                Transition::default(),
                vec![text_box(
                    "hook",
                    Enter::new(EnterKind::Rise, 500),
                    Exit::default(),
                )],
            )],
            2000,
            30,
        );
        let plan = FramePlan::new(&d).expect("valid deck");
        let early = plan.frame_with_boxes(&d, 1).layers[0].boxes[0];
        let late = plan.frame_with_boxes(&d, 20).layers[0].boxes[0];
        assert!(
            early.offset_y_px > 0,
            "a rise starts below its resting place"
        );
        assert_eq!(late.offset_y_px, 0);
        assert!(early.offset_y_px <= 80, "1920 / 24 is the whole travel");
    }

    #[test]
    fn a_pop_enter_overshoots_past_full_size() {
        let d = deck(
            vec![slide(
                0,
                2000,
                Transition::default(),
                vec![text_box(
                    "hook",
                    Enter::new(EnterKind::Pop, 600),
                    Exit::default(),
                )],
            )],
            2000,
            30,
        );
        let plan = FramePlan::new(&d).expect("valid deck");
        let scales: Vec<u16> = (0..24)
            .filter_map(|n| {
                plan.frame_with_boxes(&d, n).layers[0]
                    .boxes
                    .first()
                    .map(|b| b.scale_q)
            })
            .collect();
        assert!(
            scales.iter().any(|s| *s > UNIT),
            "ease-out-back must exceed 1.0: {scales:?}"
        );
        assert_eq!(
            *scales.last().expect("frames"),
            UNIT,
            "and settle exactly at 1.0"
        );
    }

    #[test]
    fn a_settle_enter_is_opaque_on_its_first_frame_and_lands_at_full_size() {
        // Frame 0 is the thumbnail and the first thing a muted autoplay shows.
        let d = deck(
            vec![slide(
                0,
                2000,
                Transition::default(),
                vec![text_box(
                    "hook",
                    Enter::new(EnterKind::Settle, 300),
                    Exit::default(),
                )],
            )],
            2000,
            30,
        );
        let plan = FramePlan::new(&d).expect("valid deck");
        let first = plan.frame_with_boxes(&d, 0).layers[0].boxes[0];
        assert_eq!(first.alpha, 255);
        assert!(first.scale_q > UNIT, "it starts slightly large");
        let later = plan.frame_with_boxes(&d, 12).layers[0].boxes[0];
        assert_eq!((later.alpha, later.scale_q), (255, UNIT));
    }

    #[test]
    fn a_delayed_box_is_hidden_until_its_moment_and_then_runs_its_whole_entrance() {
        let enter = Enter::new(EnterKind::Fade, 300);
        let d = deck(
            vec![slide(
                1000,
                3000,
                Transition::default(),
                vec![
                    text_box("now", enter, Exit::default()),
                    text_box("later", enter.at(1000), Exit::default()),
                ],
            )],
            3000,
            30,
        );
        let mut d = d;
        d.slides
            .insert(0, slide(0, 1000, Transition::default(), vec![]));
        let plan = FramePlan::new(&d).expect("valid deck");
        let shown = |n: u32| -> Vec<(usize, u8)> {
            plan.frame_with_boxes(&d, n).layers[0]
                .boxes
                .iter()
                .map(|b| (b.index, b.alpha))
                .collect()
        };
        // 30 fps: frame 30 is the slide's start, frame 60 is 1000 ms into it.
        assert!(
            shown(59).iter().all(|(index, _)| *index == 0),
            "{:?}",
            shown(59)
        );
        assert_eq!(
            shown(60),
            vec![(0, 255)],
            "frame 60 is the delayed fade's alpha 0"
        );
        let fading = shown(64);
        assert_eq!(fading.len(), 2);
        assert!(fading[1].1 > 0 && fading[1].1 < 255, "{fading:?}");
        assert_eq!(shown(75), vec![(0, 255), (1, 255)]);
    }

    #[test]
    fn a_delay_past_the_end_of_its_slide_hides_the_box_and_nothing_else() {
        let d = deck(
            vec![slide(
                0,
                2000,
                Transition::default(),
                vec![text_box(
                    "never",
                    Enter::new(EnterKind::None, 0).at(5000),
                    Exit::default(),
                )],
            )],
            2000,
            30,
        );
        let plan = FramePlan::new(&d).expect("valid deck");
        for n in 0..60 {
            assert!(plan.frame_with_boxes(&d, n).layers[0].boxes.is_empty());
        }
    }

    #[test]
    fn a_typewriter_enter_reveals_linearly_and_hides_nothing_at_the_end() {
        let d = deck(
            vec![slide(
                0,
                2000,
                Transition::default(),
                vec![text_box(
                    "hook",
                    Enter::new(EnterKind::Typewriter, 1000),
                    Exit::default(),
                )],
            )],
            2000,
            30,
        );
        let plan = FramePlan::new(&d).expect("valid deck");
        let quarter = plan.frame_with_boxes(&d, 8).layers[0].boxes[0];
        let half = plan.frame_with_boxes(&d, 15).layers[0].boxes[0];
        assert_eq!(quarter.alpha, 255, "typewriter does not fade, it reveals");
        // Linear: twice the time is within a frame of twice the reveal.
        assert!(
            half.reveal_q.abs_diff(quarter.reveal_q * 2) < 80,
            "{half:?} {quarter:?}"
        );
        assert_eq!(
            plan.frame_with_boxes(&d, 40).layers[0].boxes[0].reveal_q,
            UNIT
        );
    }

    #[test]
    fn a_count_enter_races_then_slows_into_its_value_and_lands_on_it() {
        let d = deck(
            vec![slide(
                0,
                3000,
                Transition::default(),
                vec![text_box(
                    "hook",
                    Enter::new(EnterKind::Count, 1200),
                    Exit::default(),
                )],
            )],
            3000,
            30,
        );
        let plan = FramePlan::new(&d).expect("valid deck");
        let counts: Vec<u16> = (0..40)
            .map(|n| plan.frame_with_boxes(&d, n).layers[0].boxes[0].count_q)
            .collect();
        assert_eq!(counts[0], 0, "the first frame reads zero");
        assert!(counts.windows(2).all(|w| w[0] <= w[1]), "{counts:?}");
        // Ease out: the first tenth of the time covers far more than a tenth of the value.
        assert!(counts[4] > UNIT / 4, "{counts:?}");
        assert_eq!(counts[36], UNIT, "lands exactly on the value at 1.2 s");
        let first = plan.frame_with_boxes(&d, 0).layers[0].boxes[0];
        assert_eq!(first.alpha, 255, "a count does not fade, it counts");
        assert_eq!((first.scale_q, first.reveal_q), (UNIT, UNIT));
    }

    #[test]
    fn a_pushed_in_still_grows_six_percent_across_its_slide_and_a_held_one_does_not() {
        let still = |motion| Media::Image {
            src: "s".to_owned(),
            fit: looptake_core::deck::Fit::Cover,
            motion,
        };
        let mut d = two_slide_deck(TransitionKind::Fade, 400);
        d.slides[0].media = still(Motion::PushIn);
        d.slides[1].media = still(Motion::None);
        let plan = FramePlan::new(&d).expect("valid deck");
        let zoom = |n: u32| plan.frame_with_boxes(&d, n).layers[0].media_zoom;
        assert_eq!(zoom(0), ZOOM_UNIT, "starts at full size");
        assert_eq!(zoom(59), ZOOM_UNIT + PUSH_IN_GROWTH, "ends 6% larger");
        // Linear: halfway through the slide is halfway through the growth, within a step.
        assert!(zoom(30).abs_diff(ZOOM_UNIT + PUSH_IN_GROWTH / 2) < 80);
        assert!((1..60).all(|n| zoom(n) >= zoom(n - 1)));
        // Under the crossfade the outgoing still is frozen where it stopped, not restarted.
        let during = plan.frame_with_boxes(&d, 63);
        assert_eq!(during.layers[0].media_zoom, ZOOM_UNIT + PUSH_IN_GROWTH);
        assert_eq!(during.layers[1].media_zoom, ZOOM_UNIT, "a held still holds");
        assert_eq!(during.background_zoom, ZOOM_UNIT);

        d.background = Background::Image {
            src: "s".to_owned(),
            motion: Motion::PushIn,
        };
        let plan = FramePlan::new(&d).expect("valid deck");
        let background = |n: u32| plan.frame_with_boxes(&d, n).background_zoom;
        assert_eq!(background(0), ZOOM_UNIT);
        assert!(
            background(60).abs_diff(ZOOM_UNIT + PUSH_IN_GROWTH / 2) < 80,
            "across the deck"
        );
        assert_eq!(background(119), ZOOM_UNIT + PUSH_IN_GROWTH);
    }

    fn clip(src: &str, trim_ms: u32) -> Media {
        Media::Clip {
            src: src.to_owned(),
            fit: looptake_core::deck::Fit::Cover,
            trim_ms,
            scrim: 0,
        }
    }

    #[test]
    fn a_clip_counts_frames_from_its_slide_and_freezes_under_the_next_one() {
        let mut d = two_slide_deck(TransitionKind::Fade, 400);
        d.slides[0].media = clip("a.mp4", 0);
        d.slides[1].media = clip("b.mp4", 0);
        let plan = FramePlan::new(&d).expect("valid deck");
        let frame = |n: u32, layer: usize| plan.frame_with_boxes(&d, n).layers[layer].media_frame;
        assert_eq!((frame(0, 0), frame(1, 0), frame(59, 0)), (0, 1, 59));
        // Frame 63 is inside the crossfade: the outgoing clip holds its last frame and the
        // incoming one is on its fourth.
        assert_eq!(frame(63, 0), 59, "frozen where it stopped");
        assert_eq!(frame(63, 1), 3);
        assert_eq!(frame(60, 1), 0, "a clip starts on its slide's first frame");
        assert_eq!(plan.frame_with_boxes(&d, 63).background_frame, 0);
    }

    #[test]
    fn the_same_clip_on_consecutive_slides_plays_on_across_their_edge() {
        // A cutaway split around a slide edge, or a presenter under every slide, is one take.
        let mut d = two_slide_deck(TransitionKind::Cut, 0);
        d.slides[0].media = clip("a.mp4", 500);
        d.slides[1].media = clip("a.mp4", 500);
        let plan = FramePlan::new(&d).expect("valid deck");
        assert_eq!(plan.frame_with_boxes(&d, 60).layers[0].media_frame, 60);

        // A different start is a different shot, which starts again.
        d.slides[1].media = clip("a.mp4", 0);
        let plan = FramePlan::new(&d).expect("valid deck");
        assert_eq!(plan.frame_with_boxes(&d, 60).layers[0].media_frame, 0);
    }

    #[test]
    fn a_clip_frame_is_a_whole_frame_count_at_any_rate() {
        // 1050 ms at 24 fps falls between frames 25 and 26: the slide's first frame is 26.
        let mut d = deck(
            vec![
                slide(0, 1050, Transition::default(), vec![]),
                slide(1050, 3000, Transition::default(), vec![]),
            ],
            3000,
            24,
        );
        d.slides[1].media = clip("a.mp4", 0);
        d.background = Background::Clip {
            src: "bg.mp4".to_owned(),
            trim_ms: 0,
        };
        let plan = FramePlan::new(&d).expect("valid deck");
        assert_eq!(plan.frame_with_boxes(&d, 25).layers[0].slide, 0);
        assert_eq!(plan.frame_with_boxes(&d, 26).layers[0].media_frame, 0);
        assert_eq!(plan.frame_with_boxes(&d, 71).layers[0].media_frame, 45);
        assert_eq!(plan.frame_with_boxes(&d, 71).background_frame, 71);
    }

    #[test]
    fn an_exit_fade_takes_a_box_back_to_transparent_before_the_slide_ends() {
        let d = deck(
            vec![slide(
                0,
                2000,
                Transition::default(),
                vec![text_box(
                    "hook",
                    Enter::default(),
                    Exit {
                        kind: ExitKind::Fade,
                        dur_ms: 400,
                    },
                )],
            )],
            2000,
            30,
        );
        let plan = FramePlan::new(&d).expect("valid deck");
        assert_eq!(plan.frame_with_boxes(&d, 30).layers[0].boxes[0].alpha, 255);
        let near_end = plan.frame_with_boxes(&d, 57).layers[0].boxes[0].alpha;
        assert!(
            near_end < 255 && near_end > 0,
            "mid-exit alpha was {near_end}"
        );
        assert!(plan.frame_with_boxes(&d, 59).layers[0].boxes.is_empty());
    }

    #[test]
    fn boxes_on_a_slide_that_is_fading_out_are_frozen() {
        let d = deck(
            vec![
                slide(
                    0,
                    2000,
                    Transition {
                        kind: TransitionKind::Fade,
                        dur_ms: 400,
                    },
                    vec![text_box(
                        "hook",
                        Enter::new(EnterKind::Typewriter, 400),
                        Exit::default(),
                    )],
                ),
                slide(2000, 4000, Transition::default(), vec![]),
            ],
            4000,
            30,
        );
        let plan = FramePlan::new(&d).expect("valid deck");
        let during = plan.frame_with_boxes(&d, 63);
        assert_eq!(during.layers.len(), 2);
        let under = &during.layers[0].boxes[0];
        assert_eq!(under.reveal_q, UNIT, "the outgoing slide must not re-type");
        assert_eq!(under.alpha, 255);
    }

    #[test]
    fn the_plan_is_identical_when_built_twice() {
        let d = two_slide_deck(TransitionKind::Fade, 400);
        let a = FramePlan::new(&d).expect("valid");
        let b = FramePlan::new(&d).expect("valid");
        assert_eq!(a, b);
        let frames_a: Vec<FrameState> = a.frames().collect();
        let frames_b: Vec<FrameState> = b.frames().collect();
        assert_eq!(frames_a, frames_b);
    }

    /// The deck the frame-plan snapshot is taken from.
    ///
    /// Small (24 frames) but covers a crossfade, `rise`, `pop`, `typewriter`, `count`, a `fade`
    /// exit and a `pushIn` still frozen under the crossfade.
    fn snapshot_deck() -> Deck {
        let mut d = deck(
            vec![
                slide(
                    0,
                    500,
                    Transition {
                        kind: TransitionKind::Fade,
                        dur_ms: 200,
                    },
                    vec![
                        text_box("hook", Enter::new(EnterKind::Rise, 240), Exit::default()),
                        text_box(
                            "sub",
                            Enter::new(EnterKind::Typewriter, 300),
                            Exit {
                                kind: ExitKind::Fade,
                                dur_ms: 160,
                            },
                        ),
                    ],
                ),
                slide(
                    500,
                    1000,
                    Transition::default(),
                    vec![
                        text_box("cta", Enter::new(EnterKind::Pop, 320), Exit::default()),
                        text_box("figure", Enter::new(EnterKind::Count, 400), Exit::default()),
                    ],
                ),
            ],
            1000,
            24,
        );
        d.slides[0].media = Media::Image {
            src: "still".to_owned(),
            fit: looptake_core::deck::Fit::Cover,
            motion: Motion::PushIn,
        };
        d
    }

    #[test]
    fn the_frame_plan_matches_its_snapshot() {
        // The plan as readable text: a change to easing or transition timing shows as a diff.
        // Complements the frame-hash determinism tests.
        let d = snapshot_deck();
        let plan = FramePlan::new(&d).expect("valid deck");
        let frames: Vec<FrameState> = (0..plan.frame_count())
            .map(|n| plan.frame_with_boxes(&d, n))
            .collect();

        assert_eq!(frames.len(), 24, "1000 ms at 24 fps");
        insta::assert_json_snapshot!("frame_plan", frames);
    }

    #[test]
    fn a_preview_scale_halves_the_pixels_and_keeps_them_even() {
        let d = two_slide_deck(TransitionKind::Cut, 0);
        let plan = FramePlan::with_scale(&d, 50).expect("valid");
        assert_eq!((plan.width(), plan.height()), (540, 960));
        // Exact: 540/1080 is a power of two, and this factor scales every size in the deck.
        #[allow(clippy::float_cmp)]
        {
            assert_eq!(plan.scale(), 0.5);
        }
        // 33% of 1080 is 356.4; the plan must not hand an odd number to a 4:2:0 encoder.
        let odd = FramePlan::with_scale(&d, 33).expect("valid");
        assert_eq!(odd.width() % 2, 0);
        assert_eq!(odd.height() % 2, 0);
    }

    #[test]
    fn a_frame_index_past_the_end_clamps_instead_of_panicking() {
        let d = two_slide_deck(TransitionKind::Cut, 0);
        let plan = FramePlan::new(&d).expect("valid");
        let last = plan.frame(plan.frame_count() - 1);
        assert_eq!(plan.frame(u32::MAX), last);
    }

    #[test]
    fn the_poster_frame_is_past_the_opening_animation_and_inside_the_deck() {
        let d = two_slide_deck(TransitionKind::Fade, 400);
        let plan = FramePlan::new(&d).expect("valid");
        let poster = plan.poster_frame();
        assert!(poster > 0);
        assert!(poster < plan.frame_count());
    }

    #[test]
    fn easing_is_monotonic_and_hits_both_endpoints() {
        assert_eq!(ease_out_cubic_q(0), 0);
        assert_eq!(ease_out_cubic_q(UNIT), UNIT);
        let mut previous = 0;
        for t in 0..=UNIT {
            let v = ease_out_cubic_q(t);
            assert!(v >= previous, "ease-out-cubic dipped at t={t}");
            previous = v;
        }
    }

    #[test]
    fn alpha_conversion_pins_the_two_values_that_matter() {
        assert_eq!(to_alpha(0), 0);
        assert_eq!(to_alpha(UNIT), 255);
        assert_eq!(to_alpha(UNIT / 2), 128);
    }

    #[test]
    fn the_ratio_survives_the_round_trip_through_pixel_dimensions() {
        for ratio in Ratio::ALL {
            let d = Deck::new(ratio, 2000, 30);
            let plan = FramePlan::new(&d).expect("valid");
            assert_eq!(plan.ratio(), ratio);
        }
    }
}
