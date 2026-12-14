//! Compositing one frame: background, slide media, text boxes in deck order, captions, watermark.
//!
//! Layout and static tiles are computed once in [`FrameRenderer::new`]; per frame is compositing
//! and, for clip media, one decoded frame per clip ([`crate::footage`]). Pixels are premultiplied sRGB (`tiny-skia`'s layout) and the frame is always opaque. A
//! layer mid-transition is drawn on a scratch pixmap and blended once, so it fades as a unit.

use std::collections::BTreeMap;
use std::sync::Arc;

use looptake_core::deck::{
    Align, Background, CaptionStyle, Deck, Fit, FontFamily, Media, Rect, Shadow, TextStyle,
    TextTransform,
};
use parking_lot::Mutex;
use tiny_skia::{
    BlendMode, Color, FilterQuality, GradientStop, LinearGradient, Paint, Pattern, Pixmap,
    PixmapPaint, Point, SpreadMode, Transform,
};

use crate::assets::MediaCache;
use crate::captions::{CaptionCue, CueWord};
use crate::color::{Rgba, parse_hex};
use crate::fonts::FontSet;
use crate::footage::{ClipFrame, Footage, FootageDecoder, NO_FOOTAGE, Overrun, draw_clip_frame};
use crate::num::{cos_det, radians, sin_det, wrap_degrees};
use crate::text::{
    LaidGlyph, LaidLine, PxRect, REVEAL_FULL, TextLayout, TextTile, layout, render_tile,
};
use crate::timeline::{BoxState, FramePlan, SlideLayer, UNIT, ZOOM_UNIT};

/// The horizontal inset of the caption band, normalised.
///
/// The compose layer's body column, so captions share a left edge with the text above.
pub const CAPTION_INSET: f64 = 0.08;

/// The height of the caption band, normalised.
///
/// Two lines plus plate. Text is centred in it, so cues of one or two lines share a centre line.
pub const CAPTION_BAND_HEIGHT: f64 = 0.18;

/// How many tiles are kept before the cache is dropped wholesale.
///
/// A typewriter reveal or a count makes a tile per frame. Frames render in order, so clearing all
/// at the cap drops only entries that will not be needed again.
const TILE_CACHE_CAPACITY: usize = 96;

/// How captions are drawn. Not part of the deck, because the deck chooses *whether* and *where*.
///
/// The deck carries `enabled`, `style` and `position`; typography is a house decision, identical
/// across all videos.
#[derive(Debug, Clone, PartialEq)]
pub struct CaptionDesign {
    /// The style every caption word is drawn in.
    pub base: TextStyle,
    /// The style the word currently being spoken is drawn in, for `karaoke`.
    pub active: TextStyle,
    /// Horizontal inset of the band.
    pub inset: f64,
    /// Height of the band.
    pub band_height: f64,
}

impl CaptionDesign {
    /// The house caption look: heavy display type, white on a dark plate, positive-green
    /// highlight.
    ///
    /// A plate, not just a stroke, so captions stay legible over bright media.
    #[must_use]
    pub fn house() -> Self {
        let base = TextStyle {
            font: FontFamily::Display,
            size_pt: 52.0,
            weight: 800,
            line_height: 1.12,
            align: Align::Center,
            color: "#ffffff".to_owned(),
            stroke: Some("#000000".to_owned()),
            stroke_width: 3.0,
            background: Some("#0a0a0ce0".to_owned()),
            pad_px: 22.0,
            radius_px: 18.0,
            transform: TextTransform::None,
            shadow: Some(Shadow {
                dx: 0.0,
                dy: 4.0,
                blur: 14.0,
                color: "#00000099".to_owned(),
            }),
        };
        Self {
            active: TextStyle {
                color: "#00e5a0".to_owned(),
                background: None,
                pad_px: 0.0,
                radius_px: 0.0,
                ..base.clone()
            },
            base,
            inset: CAPTION_INSET,
            band_height: CAPTION_BAND_HEIGHT,
        }
    }

    /// Recolour the highlight, for a brand whose accent is the one thing a viewer should track.
    #[must_use]
    pub fn with_highlight(mut self, hex: impl Into<String>) -> Self {
        self.active.color = hex.into();
        self
    }

    /// This design with a deck's brand overrides on top. Read from the deck so the look is
    /// part of the content hash.
    #[must_use]
    pub fn for_captions(mut self, captions: &looptake_core::Captions) -> Self {
        if let Some(fill) = &captions.fill {
            self.base.color.clone_from(fill);
        }
        if let Some(stroke) = &captions.stroke {
            self.base.stroke = Some(stroke.clone());
            self.active.stroke = Some(stroke.clone());
        }
        if let Some(font) = captions.font {
            self.base.font = font;
            self.active.font = font;
        }
        match &captions.highlight {
            Some(highlight) => self.with_highlight(highlight.clone()),
            None => self,
        }
    }
}

impl Default for CaptionDesign {
    fn default() -> Self {
        Self::house()
    }
}

/// How the corner mark is drawn.
///
/// Top left: the bottom 18% and right 14% are covered by platform overlays.
#[derive(Debug, Clone, PartialEq)]
pub struct WatermarkDesign {
    /// The style it is drawn in.
    pub style: TextStyle,
    /// Where it sits, normalised.
    pub rect: Rect,
}

impl WatermarkDesign {
    /// The house mark: small mono, half-opacity white, top left.
    #[must_use]
    pub fn house() -> Self {
        Self {
            style: TextStyle {
                font: FontFamily::Mono,
                size_pt: 24.0,
                weight: 500,
                line_height: 1.0,
                align: Align::Left,
                color: "#ffffffa6".to_owned(),
                stroke: None,
                stroke_width: 0.0,
                background: None,
                pad_px: 0.0,
                radius_px: 0.0,
                transform: TextTransform::None,
                shadow: Some(Shadow {
                    dx: 0.0,
                    dy: 2.0,
                    blur: 8.0,
                    color: "#000000b3".to_owned(),
                }),
            },
            rect: Rect {
                x: 0.06,
                y: 0.035,
                w: 0.5,
                h: 0.05,
            },
        }
    }
}

impl Default for WatermarkDesign {
    fn default() -> Self {
        Self::house()
    }
}

/// Which tile a cache entry holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum TileKey {
    /// A text box on a slide, at a reveal step and a count step.
    Box {
        slide: usize,
        index: usize,
        reveal: u16,
        count: u16,
    },
    /// A caption cue with the active word left out, so the highlight can be drawn over the gap.
    CaptionBase { cue: usize, active: u32 },
    /// Just the active word of a caption cue.
    CaptionActive { cue: usize, active: u32 },
    /// The corner mark, which never changes.
    Watermark,
}

/// A box, laid out. Layout does not depend on time, so this is computed once per render.
struct BoxArt {
    layout: TextLayout,
    style: TextStyle,
}

/// A caption cue, laid out.
struct CueArt {
    layout: TextLayout,
    /// True when the layout's lines are exactly the cue's lines. Otherwise the per-word highlight
    /// would land on the wrong word, so it is not drawn.
    lines_match: bool,
}

/// Everything needed to draw any frame of one deck.
pub struct FrameRenderer<'a> {
    deck: &'a Deck,
    plan: &'a FramePlan,
    fonts: &'a FontSet,
    media: &'a MediaCache,
    cues: &'a [CaptionCue],
    caption_design: CaptionDesign,
    watermark_design: WatermarkDesign,
    scale: f64,
    boxes: Vec<Vec<BoxArt>>,
    cue_art: Vec<CueArt>,
    background: Rgba,
    tiles: Mutex<BTreeMap<TileKey, Option<Arc<TextTile>>>>,
    footage: Footage<'a>,
    mark: Option<crate::mark::Mark>,
}

impl std::fmt::Debug for FrameRenderer<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FrameRenderer")
            .field("width", &self.plan.width())
            .field("height", &self.plan.height())
            .field("frames", &self.plan.frame_count())
            .field("slides", &self.boxes.len())
            .field("cues", &self.cues.len())
            .finish()
    }
}

impl<'a> FrameRenderer<'a> {
    /// Prepare a renderer: lay out every box and every caption cue.
    ///
    /// The deck must be the one the plan was built from; callers get both from
    /// [`crate::render_deck`].
    #[must_use]
    pub fn new(
        deck: &'a Deck,
        plan: &'a FramePlan,
        fonts: &'a FontSet,
        media: &'a MediaCache,
        cues: &'a [CaptionCue],
    ) -> Self {
        Self::with_design(
            deck,
            plan,
            fonts,
            media,
            cues,
            CaptionDesign::house(),
            WatermarkDesign::house(),
        )
    }

    /// As [`FrameRenderer::new`], with caption and watermark typography supplied.
    #[must_use]
    pub fn with_design(
        deck: &'a Deck,
        plan: &'a FramePlan,
        fonts: &'a FontSet,
        media: &'a MediaCache,
        cues: &'a [CaptionCue],
        caption_design: CaptionDesign,
        watermark_design: WatermarkDesign,
    ) -> Self {
        let (width, height) = (plan.width(), plan.height());
        let scale = plan.scale();

        let boxes = deck
            .slides
            .iter()
            .map(|slide| {
                slide
                    .boxes
                    .iter()
                    .map(|text_box| {
                        let rect = PxRect::from_deck(text_box.rect, width, height);
                        BoxArt {
                            layout: layout(fonts, &text_box.text, &text_box.style, rect, scale),
                            style: text_box.style.clone(),
                        }
                    })
                    .collect()
            })
            .collect();

        let band = caption_rect(deck.captions.position, &caption_design, width, height);
        let cue_art = cues
            .iter()
            .map(|cue| {
                let text = cue.text();
                let laid = layout(fonts, &text, &caption_design.base, band, scale);
                let lines_match = laid.lines.len() == cue.lines.len()
                    && laid
                        .lines
                        .iter()
                        .zip(&cue.lines)
                        .all(|(laid_line, cue_line)| laid_line.text == cue_line.text);
                CueArt {
                    layout: laid,
                    lines_match,
                }
            })
            .collect();

        let background = background_colour(deck);

        Self {
            deck,
            plan,
            fonts,
            media,
            cues,
            caption_design,
            watermark_design,
            scale,
            boxes,
            cue_art,
            background,
            tiles: Mutex::new(BTreeMap::new()),
            footage: Footage::new(&NO_FOOTAGE, width, height, plan.fps()),
            mark: None,
        }
    }

    /// Draw the "Made with Looptake" mark on every frame. See [`crate::mark`].
    #[must_use]
    pub fn with_mark(mut self, mark: Option<crate::mark::Mark>) -> Self {
        self.mark = mark;
        self
    }

    /// Draw clip media with frames from `decoder`. Without one, clips draw nothing and are
    /// reported in [`FrameRenderer::footage_warnings`].
    #[must_use]
    pub fn with_footage(mut self, decoder: &'a dyn FootageDecoder) -> Self {
        self.footage = Footage::new(decoder, self.width(), self.height(), self.plan.fps());
        self
    }

    /// The clips that could not be drawn, one line each. Known only after the frames that show
    /// them were drawn.
    #[must_use]
    pub fn footage_warnings(&self) -> Vec<String> {
        self.footage.warnings()
    }

    /// Frame width in pixels.
    #[must_use]
    pub const fn width(&self) -> u32 {
        self.plan.width()
    }

    /// Frame height in pixels.
    #[must_use]
    pub const fn height(&self) -> u32 {
        self.plan.height()
    }

    /// How many frames there are.
    #[must_use]
    pub const fn frame_count(&self) -> u32 {
        self.plan.frame_count()
    }

    /// Whether any box's text had to be clipped because it would not fit even at the auto-fit
    /// floor. Reported by the render so the generation that produced the copy can be flagged.
    #[must_use]
    pub fn overflowing_boxes(&self) -> Vec<String> {
        let mut out = Vec::new();
        for (slide_index, slide) in self.deck.slides.iter().enumerate() {
            for (box_index, text_box) in slide.boxes.iter().enumerate() {
                let overflows = self
                    .boxes
                    .get(slide_index)
                    .and_then(|s| s.get(box_index))
                    .is_some_and(|art| art.layout.overflows);
                if overflows {
                    out.push(format!(
                        "slide {slide_index}, box `{}`: the text does not fit its rect even at the minimum size",
                        text_box.id
                    ));
                }
            }
        }
        out
    }

    /// Compose frame `n`.
    ///
    /// # Errors
    ///
    /// [`crate::RenderError::Allocation`] when a pixel buffer cannot be allocated. Nothing else
    /// can fail: missing images draw the background and `Deck::validate` rejects bad colours.
    pub fn render(&self, n: u32) -> Result<Pixmap, crate::RenderError> {
        let mut frame = self.new_pixmap()?;
        let state = self.plan.frame_with_boxes(self.deck, n);
        self.draw_background(&mut frame, state.background_zoom, state.background_frame);

        for layer in &state.layers {
            self.draw_layer(&mut frame, layer)?;
        }

        #[allow(clippy::cast_possible_truncation)] // Deck duration is bounded by ten minutes.
        let ms = (state.time_us / 1_000) as u32;
        self.draw_overlays(&mut frame, ms);
        if self.deck.captions.enabled {
            self.draw_captions(&mut frame, ms);
        }
        if self.deck.watermark.enabled {
            self.draw_watermark(&mut frame);
        }
        if let Some(mark) = &self.mark {
            mark.draw(&mut frame);
        }
        Ok(frame)
    }

    /// Compose frame `n` into straight-alpha RGBA bytes, for an encoder.
    ///
    /// Unpremultiplied, as ffmpeg's `rgba` is straight alpha. An identity for opaque frames.
    ///
    /// # Errors
    ///
    /// As [`FrameRenderer::render`].
    pub fn render_rgba(&self, n: u32, out: &mut Vec<u8>) -> Result<(), crate::RenderError> {
        let frame = self.render(n)?;
        out.clear();
        out.reserve(frame.data().len());
        for px in frame.pixels() {
            let a = px.alpha();
            if a == 0 {
                out.extend_from_slice(&[0, 0, 0, 0]);
            } else if a == 255 {
                out.extend_from_slice(&[px.red(), px.green(), px.blue(), 255]);
            } else {
                let un = |c: u8| -> u8 {
                    #[allow(clippy::cast_possible_truncation)] // The quotient is at most 255.
                    let v = (u32::from(c) * 255 + u32::from(a) / 2) / u32::from(a);
                    v.min(255) as u8
                };
                out.extend_from_slice(&[un(px.red()), un(px.green()), un(px.blue()), a]);
            }
        }
        Ok(())
    }

    /// Compose the poster frame and encode it as a PNG.
    ///
    /// # Errors
    ///
    /// [`crate::RenderError::Poster`] when the PNG encoder refuses, and whatever
    /// [`FrameRenderer::render`] refuses.
    pub fn poster_png(&self) -> Result<(Vec<u8>, u32), crate::RenderError> {
        let index = self.plan.poster_frame();
        let frame = self.render(index)?;
        let bytes = encode_png(&frame)?;
        Ok((bytes, index))
    }

    fn new_pixmap(&self) -> Result<Pixmap, crate::RenderError> {
        Pixmap::new(self.width(), self.height()).ok_or(crate::RenderError::Allocation {
            width: self.width(),
            height: self.height(),
        })
    }

    fn draw_background(&self, frame: &mut Pixmap, zoom: u32, clip_frame: u32) {
        frame.fill(self.background.to_skia());
        match &self.deck.background {
            Background::Color { .. } => {}
            Background::Gradient {
                color,
                color_to,
                angle_deg,
            } => {
                self.draw_gradient(frame, color, color_to, *angle_deg);
            }
            Background::Clip { src, trim_ms } => {
                self.draw_clip(
                    frame,
                    src,
                    *trim_ms,
                    Fit::Cover,
                    0,
                    clip_frame,
                    Overrun::Loop,
                );
            }
            Background::Image { src, .. } => {
                if let Some(image) = self.media.image(src) {
                    let full = PxRect {
                        x: 0,
                        y: 0,
                        #[allow(clippy::cast_possible_truncation, clippy::cast_possible_wrap)]
                        w: self.width() as i32,
                        #[allow(clippy::cast_possible_truncation, clippy::cast_possible_wrap)]
                        h: self.height() as i32,
                    };
                    draw_image_fitted(frame, image, full, Fit::Cover, 1.0, zoom);
                }
            }
        }
    }

    fn draw_gradient(&self, frame: &mut Pixmap, from: &str, to: &str, angle_deg: f64) {
        let (Some(start), Some(end)) = (parse_hex(from), parse_hex(to)) else {
            return;
        };
        #[allow(clippy::cast_precision_loss)] // Frame dimensions are at most a few thousand.
        let (w, h) = (self.width() as f32, self.height() as f32);
        // Clockwise from "up", so 180 runs top to bottom. Folded into one turn for `sin_det`.
        let theta = radians(wrap_degrees(angle_deg));
        #[allow(clippy::cast_possible_truncation)] // Unit vector components.
        let (dx, dy) = (sin_det(theta) as f32, -(cos_det(theta) as f32));
        // Project the frame onto the gradient axis so the stops land on the frame edges at any
        // angle. Not `midpoint`: changing the rounding would change every gradient frame hash.
        #[allow(clippy::manual_midpoint)]
        let length = (w * dx.abs() + h * dy.abs()) / 2.0;
        let (cx, cy) = (w / 2.0, h / 2.0);
        let shader = LinearGradient::new(
            Point::from_xy(cx - dx * length, cy - dy * length),
            Point::from_xy(cx + dx * length, cy + dy * length),
            vec![
                GradientStop::new(0.0, start.to_skia()),
                GradientStop::new(1.0, end.to_skia()),
            ],
            SpreadMode::Pad,
            Transform::identity(),
        );
        let Some(shader) = shader else { return };
        let Some(rect) = tiny_skia::Rect::from_xywh(0.0, 0.0, w, h) else {
            return;
        };
        let paint = Paint {
            shader,
            anti_alias: false,
            // Force the wide pipeline: the narrow one depends on SIMD width.
            force_hq_pipeline: true,
            ..Paint::default()
        };
        frame.fill_rect(rect, &paint, Transform::identity(), None);
    }

    fn draw_layer(&self, frame: &mut Pixmap, layer: &SlideLayer) -> Result<(), crate::RenderError> {
        let Some(slide) = self.deck.slides.get(layer.slide) else {
            return Ok(());
        };

        // The common case: one opaque slide, in place. Drawing it straight into the frame saves a
        // full-size allocation and a full-size blend on every frame that is not mid-transition.
        if layer.alpha == 255 && layer.offset_x_px == 0 {
            self.draw_slide_media(frame, &slide.media, layer);
            self.draw_boxes(frame, layer, 0);
            return Ok(());
        }

        let mut scratch = self.new_pixmap()?;
        self.draw_slide_media(&mut scratch, &slide.media, layer);
        self.draw_boxes(&mut scratch, layer, 0);
        let paint = PixmapPaint {
            opacity: f32::from(layer.alpha) / 255.0,
            blend_mode: BlendMode::SourceOver,
            quality: FilterQuality::Nearest,
        };
        frame.draw_pixmap(
            layer.offset_x_px,
            0,
            scratch.as_ref(),
            &paint,
            Transform::identity(),
            None,
        );
        Ok(())
    }

    fn draw_slide_media(&self, target: &mut Pixmap, media: &Media, layer: &SlideLayer) {
        let (src, fit) = match media {
            Media::None => return,
            Media::Clip {
                src,
                fit,
                trim_ms,
                scrim,
            } => {
                let index = layer.media_frame;
                self.draw_clip(target, src, *trim_ms, *fit, *scrim, index, Overrun::Hold);
                return;
            }
            Media::Image { src, fit, .. } => (src, *fit),
        };
        let zoom = layer.media_zoom;
        let Some(image) = self.media.image(src) else {
            // A missing image has nothing to draw; the background shows and `MediaCache` reports
            // the problem.
            return;
        };
        #[allow(clippy::cast_possible_truncation, clippy::cast_possible_wrap)]
        let dest = PxRect {
            x: 0,
            y: 0,
            w: self.width() as i32,
            h: self.height() as i32,
        };
        draw_image_fitted(target, image, dest, fit, 1.0, zoom);
    }

    /// Draw frame `index` of a clip over `target`, under `scrim` percent of the ground colour.
    fn draw_clip(
        &self,
        target: &mut Pixmap,
        src: &str,
        trim_ms: u32,
        fit: Fit,
        scrim: u8,
        index: u32,
        overrun: Overrun,
    ) {
        // Not fetched: `MediaCache` reports why, as it does for an image.
        let Some(path) = self.media.clip_path(src) else {
            return;
        };
        let clip = ClipFrame {
            src,
            path,
            trim_ms,
            fit,
            index,
            overrun,
        };
        self.footage.with_frame(&clip, |frame| {
            draw_clip_frame(target, frame, self.background, scrim);
        });
    }

    fn draw_boxes(&self, target: &mut Pixmap, layer: &SlideLayer, dx: i32) {
        for state in &layer.boxes {
            let Some(art) = self.boxes.get(layer.slide).and_then(|s| s.get(state.index)) else {
                continue;
            };
            let key = TileKey::Box {
                slide: layer.slide,
                index: state.index,
                reveal: state.reveal_q,
                count: state.count_q,
            };
            let tile = self.cached_tile(key, || {
                let counting = crate::count::counted(&art.layout, state.count_q);
                render_tile(
                    self.fonts,
                    counting.as_ref().unwrap_or(&art.layout),
                    &art.style,
                    self.scale,
                    reveal_of(state),
                )
            });
            let Some(tile) = tile else { continue };
            draw_tile(
                target,
                &tile,
                dx,
                state.offset_y_px,
                state.alpha,
                state.scale_q,
            );
        }
    }

    fn draw_captions(&self, frame: &mut Pixmap, ms: u32) {
        let Some((index, cue)) = self.cues.iter().enumerate().find(|(_, cue)| cue.covers(ms))
        else {
            return;
        };
        let Some(art) = self.cue_art.get(index) else {
            return;
        };

        let karaoke = self.deck.captions.style == CaptionStyle::Karaoke;
        let active = if karaoke && art.lines_match {
            cue.active_word(ms)
        } else {
            None
        };
        let active_word = active.and_then(|(li, wi)| {
            cue.lines
                .get(li)
                .and_then(|line| line.words.get(wi))
                .map(|word| (li, word))
        });
        let active_key = active.map_or(0u32, |(li, wi)| {
            u32::try_from(li * 64 + wi + 1).unwrap_or(u32::MAX)
        });

        let base = self.cached_tile(
            TileKey::CaptionBase {
                cue: index,
                active: active_key,
            },
            || {
                let layout = match &active_word {
                    Some((line, word)) => without_word(&art.layout, *line, word),
                    None => art.layout.clone(),
                };
                render_tile(
                    self.fonts,
                    &layout,
                    &self.caption_design.base,
                    self.scale,
                    REVEAL_FULL,
                )
            },
        );
        if let Some(tile) = base {
            draw_tile(frame, &tile, 0, 0, 255, UNIT);
        }

        if let Some((line, word)) = active_word {
            let tile = self.cached_tile(
                TileKey::CaptionActive {
                    cue: index,
                    active: active_key,
                },
                || {
                    let only = only_word(&art.layout, line, word);
                    render_tile(
                        self.fonts,
                        &only,
                        &self.caption_design.active,
                        self.scale,
                        REVEAL_FULL,
                    )
                },
            );
            if let Some(tile) = tile {
                draw_tile(frame, &tile, 0, 0, 255, UNIT);
            }
        }
    }

    fn draw_overlays(&self, frame: &mut Pixmap, ms: u32) {
        for overlay in &self.deck.overlays {
            if !(overlay.start_ms..overlay.end_ms).contains(&ms) {
                continue;
            }
            if let Some(image) = self.media.image(&overlay.src) {
                let rect = PxRect::from_deck(overlay.rect, self.width(), self.height());
                draw_image_fitted(frame, image, rect, Fit::Contain, 1.0, ZOOM_UNIT);
            }
        }
    }

    fn draw_watermark(&self, frame: &mut Pixmap) {
        if let Some(image) = self
            .deck
            .watermark
            .logo
            .as_deref()
            .and_then(|src| self.media.image(src))
        {
            // Left-aligned in the mark's rect, at the rect's height.
            let rect = PxRect::from_deck(self.watermark_design.rect, self.width(), self.height());
            let natural =
                i64::from(rect.h) * i64::from(image.width()) / i64::from(image.height().max(1));
            let w = i32::try_from(natural.min(i64::from(rect.w))).unwrap_or(rect.w);
            draw_image_fitted(
                frame,
                image,
                PxRect { w, ..rect },
                Fit::Contain,
                0.9,
                ZOOM_UNIT,
            );
            return;
        }
        let text = self.deck.watermark.text.trim();
        if text.is_empty() {
            return;
        }
        let tile = self.cached_tile(TileKey::Watermark, || {
            let rect = PxRect::from_deck(self.watermark_design.rect, self.width(), self.height());
            let laid = layout(
                self.fonts,
                text,
                &self.watermark_design.style,
                rect,
                self.scale,
            );
            render_tile(
                self.fonts,
                &laid,
                &self.watermark_design.style,
                self.scale,
                REVEAL_FULL,
            )
        });
        if let Some(tile) = tile {
            draw_tile(frame, &tile, 0, 0, 255, UNIT);
        }
    }

    /// Look a tile up, rasterising it on a miss. See [`TILE_CACHE_CAPACITY`] for the eviction
    /// policy, which is "drop everything", and why that is the right one here.
    fn cached_tile(
        &self,
        key: TileKey,
        build: impl FnOnce() -> Option<TextTile>,
    ) -> Option<Arc<TextTile>> {
        if let Some(hit) = self.tiles.lock().get(&key) {
            return hit.clone();
        }
        let built = build().map(Arc::new);
        let mut cache = self.tiles.lock();
        if cache.len() >= TILE_CACHE_CAPACITY {
            cache.clear();
        }
        cache.insert(key, built.clone());
        built
    }
}

/// The reveal a box state asks for, in [`crate::text`]'s units.
///
/// Both scales are 1024ths, asserted equal by a test because they live in different modules.
const fn reveal_of(state: &BoxState) -> u16 {
    state.reveal_q
}

/// The caption band in pixels.
fn caption_rect(position: f64, design: &CaptionDesign, width: u32, height: u32) -> PxRect {
    let half = design.band_height / 2.0;
    let y = (position - half).clamp(0.0, 1.0 - design.band_height);
    let rect = Rect {
        x: design.inset,
        y,
        w: (1.0 - design.inset * 2.0).max(0.05),
        h: design.band_height,
    };
    PxRect::from_deck(rect, width, height)
}

/// The deck's background colour, or the ground colour when it does not have one.
fn background_colour(deck: &Deck) -> Rgba {
    let hex = match &deck.background {
        Background::Color { color } | Background::Gradient { color, .. } => color.as_str(),
        Background::Image { .. } | Background::Clip { .. } => looptake_core::deck::GROUND_COLOR,
    };
    parse_hex(hex).unwrap_or(Rgba::BLACK)
}

/// A copy of a layout with one word's glyphs removed.
///
/// The karaoke highlight is a second tile at the same positions; leaving the word in the base
/// tile would leave a pale fringe.
fn without_word(source: &TextLayout, line_index: usize, word: &CueWord) -> TextLayout {
    filter_word(source, line_index, word, false)
}

/// A copy of a layout containing only one word's glyphs, at their original positions.
fn only_word(source: &TextLayout, line_index: usize, word: &CueWord) -> TextLayout {
    filter_word(source, line_index, word, true)
}

fn filter_word(source: &TextLayout, line_index: usize, word: &CueWord, keep: bool) -> TextLayout {
    let mut out = source.clone();
    for (i, line) in out.lines.iter_mut().enumerate() {
        let in_word = |g: usize| i == line_index && word.chars.contains(&g);
        let kept: Vec<LaidGlyph> = line
            .glyphs
            .iter()
            .enumerate()
            .filter(|(g, _)| in_word(*g) == keep)
            .map(|(_, glyph)| *glyph)
            .collect();
        *line = LaidLine {
            glyphs: kept,
            ..line.clone()
        };
    }
    out
}

/// Draw an image into `dest`, scaled by `fit`, then by `zoom` ([`ZOOM_UNIT`]s), and centred.
///
/// `cover` crops, `contain` letterboxes; both centre. The image fills `dest` as a pattern, which
/// clips it and gives a filtered resample. The resample is bilinear at every scale, so a zoom
/// costs nothing over a still at full size.
pub fn draw_image_fitted(
    target: &mut Pixmap,
    image: &Pixmap,
    dest: PxRect,
    fit: Fit,
    opacity: f32,
    zoom: u32,
) {
    if dest.w <= 0 || dest.h <= 0 || image.width() == 0 || image.height() == 0 {
        return;
    }
    #[allow(clippy::cast_precision_loss)] // Pixel counts, well inside f32's exact integer range.
    let (dw, dh) = (dest.w as f32, dest.h as f32);
    #[allow(clippy::cast_precision_loss)]
    let (iw, ih) = (image.width() as f32, image.height() as f32);
    let fitted = match fit {
        Fit::Cover => (dw / iw).max(dh / ih),
        Fit::Contain => (dw / iw).min(dh / ih),
    };
    // Exact: the zoom is clamped below 2^24 and divided by a power of two, so `ZOOM_UNIT` is
    // exactly 1.0 and an unzoomed still keeps its old pixels.
    #[allow(clippy::cast_precision_loss)]
    let scale = fitted * (zoom.min(4 * ZOOM_UNIT) as f32 / ZOOM_UNIT as f32);
    if !scale.is_finite() || scale <= 0.0 {
        return;
    }
    #[allow(clippy::cast_precision_loss)]
    let (dx, dy) = (dest.x as f32, dest.y as f32);
    let tx = dx + (dw - iw * scale) / 2.0;
    let ty = dy + (dh - ih * scale) / 2.0;

    let Some(rect) = tiny_skia::Rect::from_xywh(dx, dy, dw, dh) else {
        return;
    };
    let paint = Paint {
        shader: Pattern::new(
            image.as_ref(),
            // Pad, not Repeat: `contain` must leave the background in the letterbox.
            SpreadMode::Pad,
            FilterQuality::Bilinear,
            opacity,
            Transform::from_row(scale, 0.0, 0.0, scale, tx, ty),
        ),
        anti_alias: false,
        // Forced: the low-quality pipeline is chosen at runtime and rounds differently.
        force_hq_pipeline: true,
        ..Paint::default()
    };

    if matches!(fit, Fit::Contain) {
        // A `contain` fit must not paint the letterbox: clip the fill to where the image actually
        // lands, so what shows through is the deck's background rather than a padded edge pixel.
        let Some(mut inner) = tiny_skia::Rect::from_xywh(tx, ty, iw * scale, ih * scale) else {
            return;
        };
        // A zoomed `contain` image can outgrow `dest`; it stays inside it. Unzoomed, the rect is
        // left as it was, so old decks keep their pixels.
        if zoom != ZOOM_UNIT {
            let Some(clipped) = inner.intersect(&rect) else {
                return;
            };
            inner = clipped;
        }
        target.fill_rect(inner, &paint, Transform::identity(), None);
        return;
    }
    target.fill_rect(rect, &paint, Transform::identity(), None);
}

/// Composite a text tile at an offset, with an opacity and an optional scale about its centre.
fn draw_tile(target: &mut Pixmap, tile: &TextTile, dx: i32, dy: i32, alpha: u8, scale_q: u16) {
    if alpha == 0 {
        return;
    }
    let paint = PixmapPaint {
        opacity: f32::from(alpha) / 255.0,
        blend_mode: BlendMode::SourceOver,
        // Nearest at unit scale is exact; bilinear only when a `pop` scales the tile.
        quality: if scale_q == UNIT {
            FilterQuality::Nearest
        } else {
            FilterQuality::Bilinear
        },
    };
    let x = tile.x_px + dx;
    let y = tile.y_px + dy;
    let transform = if scale_q == UNIT {
        Transform::identity()
    } else {
        let s = f32::from(scale_q) / f32::from(UNIT);
        #[allow(clippy::cast_precision_loss)] // Pixel magnitudes.
        let (cx, cy) = (
            x as f32 + tile.pixmap.width() as f32 / 2.0,
            y as f32 + tile.pixmap.height() as f32 / 2.0,
        );
        Transform::from_translate(cx, cy)
            .pre_scale(s, s)
            .pre_translate(-cx, -cy)
    };
    target.draw_pixmap(x, y, tile.pixmap.as_ref(), &paint, transform, None);
}

/// Encode a frame as a PNG poster.
///
/// Uses the `png` crate so colour type, depth and compression are fixed: the poster is stored
/// under the deck hash.
pub fn encode_png(frame: &Pixmap) -> Result<Vec<u8>, crate::RenderError> {
    let mut straight = Vec::with_capacity(frame.data().len());
    for px in frame.pixels() {
        let a = px.alpha();
        if a == 0 {
            straight.extend_from_slice(&[0, 0, 0, 0]);
        } else if a == 255 {
            straight.extend_from_slice(&[px.red(), px.green(), px.blue(), 255]);
        } else {
            let un = |c: u8| -> u8 {
                #[allow(clippy::cast_possible_truncation)] // Bounded by 255.
                let v = (u32::from(c) * 255 + u32::from(a) / 2) / u32::from(a);
                v.min(255) as u8
            };
            straight.extend_from_slice(&[un(px.red()), un(px.green()), un(px.blue()), a]);
        }
    }

    let mut out = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut out, frame.width(), frame.height());
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        // Pinned explicitly: png 0.18 `Compression` defaults pick an adaptive filter, which would
        // change the poster bytes. Sub filter at flate2's default level is the 0.17 output.
        encoder.set_deflate_compression(png::DeflateCompression::Level(6));
        encoder.set_filter(png::Filter::Sub);
        let mut writer = encoder
            .write_header()
            .map_err(|err| crate::RenderError::Poster {
                reason: err.to_string(),
            })?;
        writer
            .write_image_data(&straight)
            .map_err(|err| crate::RenderError::Poster {
                reason: err.to_string(),
            })?;
    }
    Ok(out)
}

/// A solid colour, for a caller that wants a frame-sized fill without building a deck.
#[must_use]
pub fn solid(width: u32, height: u32, color: Rgba) -> Option<Pixmap> {
    let mut pixmap = Pixmap::new(width, height)?;
    pixmap.fill(Color::from_rgba8(color.r, color.g, color.b, color.a));
    Some(pixmap)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::assets::fixtures;
    use crate::captions::CaptionScript;
    use looptake_core::deck::{
        Captions, Enter, EnterKind, Motion, Ratio, Slide, TextBox, Transition, TransitionKind,
        Watermark,
    };
    use looptake_core::speech::WordTiming;

    fn fonts() -> FontSet {
        FontSet::embedded().expect("embedded faces parse")
    }

    fn deck() -> Deck {
        let mut deck = Deck::new(Ratio::R9x16, 2_000, 30);
        deck.captions = Captions {
            enabled: false,
            ..Captions::default()
        };
        deck.slides[0].boxes = vec![TextBox {
            id: "hook".to_owned(),
            text: "SHIP IT".to_owned(),
            rect: Rect {
                x: 0.08,
                y: 0.25,
                w: 0.78,
                h: 0.3,
            },
            style: TextStyle::default(),
            enter: Enter::default(),
            exit: looptake_core::deck::Exit::default(),
        }];
        deck
    }

    /// A small preview scale keeps these tests to a few hundred kilobytes of pixels each.
    fn plan_of(deck: &Deck) -> FramePlan {
        FramePlan::with_scale(deck, 20).expect("valid deck")
    }

    fn opaque_count(frame: &Pixmap) -> usize {
        frame.pixels().iter().filter(|p| p.alpha() == 255).count()
    }

    fn ink_count(frame: &Pixmap, colour: (u8, u8, u8)) -> usize {
        frame
            .pixels()
            .iter()
            .filter(|p| (p.red(), p.green(), p.blue()) == colour)
            .count()
    }

    #[test]
    fn a_frame_is_fully_opaque_because_an_mp4_has_no_alpha_channel() {
        // A transparent pixel becomes whatever the encoder decides — black on one build, green on
        // another — and nobody sees it until it is on a customer's account.
        let deck = deck();
        let plan = plan_of(&deck);
        let media = MediaCache::empty();
        let faces = fonts();
        let renderer = FrameRenderer::new(&deck, &plan, &faces, &media, &[]);
        let frame = renderer.render(0).expect("frame");
        assert_eq!(
            opaque_count(&frame),
            (frame.width() * frame.height()) as usize
        );
    }

    #[test]
    fn the_same_frame_is_identical_when_drawn_twice() {
        let deck = deck();
        let plan = plan_of(&deck);
        let media = MediaCache::empty();
        // Two separate FontSets, so this tests rasterisation, not one shared glyph cache.
        let faces_a = fonts();
        let faces_b = fonts();
        let a = FrameRenderer::new(&deck, &plan, &faces_a, &media, &[]);
        let b = FrameRenderer::new(&deck, &plan, &faces_b, &media, &[]);
        for n in [0u32, 7, 29] {
            assert_eq!(
                a.render(n).expect("a").data(),
                b.render(n).expect("b").data(),
                "frame {n} differed between two renderers"
            );
        }
    }

    #[test]
    fn the_tile_cache_does_not_change_what_is_drawn() {
        // The cache must never change a pixel.
        let deck = deck();
        let plan = plan_of(&deck);
        let media = MediaCache::empty();
        let faces = fonts();
        let renderer = FrameRenderer::new(&deck, &plan, &faces, &media, &[]);
        let first = renderer.render(10).expect("first");
        for _ in 0..3 {
            let _ = renderer.render(11).expect("warm the cache");
        }
        let again = renderer.render(10).expect("again");
        assert_eq!(first.data(), again.data());
    }

    #[test]
    fn the_background_colour_reaches_the_pixels() {
        let mut deck = deck();
        deck.background = Background::Color {
            color: "#5b5bff".to_owned(),
        };
        deck.slides[0].boxes.clear();
        let plan = plan_of(&deck);
        let media = MediaCache::empty();
        let faces = fonts();
        let renderer = FrameRenderer::new(&deck, &plan, &faces, &media, &[]);
        let frame = renderer.render(0).expect("frame");
        assert_eq!(
            ink_count(&frame, (0x5b, 0x5b, 0xff)),
            (frame.width() * frame.height()) as usize
        );
    }

    #[test]
    fn a_gradient_runs_from_one_stop_to_the_other_in_the_declared_direction() {
        let mut deck = deck();
        deck.slides[0].boxes.clear();
        deck.background = Background::Gradient {
            color: "#000000".to_owned(),
            color_to: "#ffffff".to_owned(),
            angle_deg: 180.0,
        };
        let plan = plan_of(&deck);
        let media = MediaCache::empty();
        let faces = fonts();
        let renderer = FrameRenderer::new(&deck, &plan, &faces, &media, &[]);
        let frame = renderer.render(0).expect("frame");
        let top = frame.pixel(frame.width() / 2, 1).expect("in range");
        let bottom = frame
            .pixel(frame.width() / 2, frame.height() - 2)
            .expect("in range");
        assert!(
            top.red() < 32,
            "180 degrees must start dark at the top: {}",
            top.red()
        );
        assert!(
            bottom.red() > 220,
            "and end light at the bottom: {}",
            bottom.red()
        );

        // `Deck::validate` only checks `angleDeg` is finite; `1e300` must still draw a gradient.
        deck.background = Background::Gradient {
            color: "#000000".to_owned(),
            color_to: "#ffffff".to_owned(),
            angle_deg: 1e300,
        };
        let plan = plan_of(&deck);
        let renderer = FrameRenderer::new(&deck, &plan, &faces, &media, &[]);
        let frame = renderer.render(0).expect("frame");
        let corners = [
            frame.pixel(1, 1).expect("in range").red(),
            frame
                .pixel(frame.width() - 2, frame.height() - 2)
                .expect("in range")
                .red(),
        ];
        assert!(
            corners[0].abs_diff(corners[1]) > 64,
            "a huge angle rendered a flat background instead of a gradient: {corners:?}"
        );

        // And the reverse angle reverses it, which is the whole point of carrying the angle.
        deck.background = Background::Gradient {
            color: "#000000".to_owned(),
            color_to: "#ffffff".to_owned(),
            angle_deg: 0.0,
        };
        let plan = plan_of(&deck);
        let renderer = FrameRenderer::new(&deck, &plan, &faces, &media, &[]);
        let frame = renderer.render(0).expect("frame");
        let top = frame.pixel(frame.width() / 2, 1).expect("in range");
        assert!(
            top.red() > 220,
            "0 degrees runs bottom to top: {}",
            top.red()
        );
    }

    #[test]
    fn a_background_image_covers_the_whole_frame() {
        let mut deck = deck();
        deck.slides[0].boxes.clear();
        deck.background = Background::Image {
            src: "bg".to_owned(),
            motion: Motion::None,
        };
        let mut media = MediaCache::empty();
        media.insert(
            "bg",
            crate::assets::decode_image("bg", &fixtures::png(4, 4, [0, 229, 160, 255]))
                .expect("decode"),
        );
        let plan = plan_of(&deck);
        let faces = fonts();
        let renderer = FrameRenderer::new(&deck, &plan, &faces, &media, &[]);
        let frame = renderer.render(0).expect("frame");
        assert_eq!(
            ink_count(&frame, (0, 229, 160)),
            (frame.width() * frame.height()) as usize,
            "a cover fit must leave no background showing"
        );
    }

    #[test]
    fn a_missing_image_falls_through_to_the_background_rather_than_failing() {
        // The customer already approved this piece; a 404 on one asset must not cost them the
        // video.
        let mut deck = deck();
        deck.slides[0].boxes.clear();
        deck.background = Background::Color {
            color: "#101014".to_owned(),
        };
        deck.slides[0].media = Media::Image {
            src: "gone".to_owned(),
            fit: Fit::Cover,
            motion: Motion::None,
        };
        let plan = plan_of(&deck);
        let media = MediaCache::empty();
        let faces = fonts();
        let renderer = FrameRenderer::new(&deck, &plan, &faces, &media, &[]);
        let frame = renderer.render(0).expect("frame");
        assert_eq!(
            ink_count(&frame, (0x10, 0x10, 0x14)),
            (frame.width() * frame.height()) as usize
        );
    }

    #[test]
    fn contain_leaves_the_background_visible_and_cover_does_not() {
        let mut deck = deck();
        deck.slides[0].boxes.clear();
        deck.background = Background::Color {
            color: "#000000".to_owned(),
        };
        let mut media = MediaCache::empty();
        // A wide image in a tall frame: `contain` must letterbox it, `cover` must crop it.
        media.insert(
            "shot",
            crate::assets::decode_image("shot", &fixtures::png(64, 8, [255, 255, 255, 255]))
                .expect("decode"),
        );
        let plan = plan_of(&deck);

        deck.slides[0].media = Media::Image {
            src: "shot".to_owned(),
            fit: Fit::Contain,
            motion: Motion::None,
        };
        let faces = fonts();
        let contained = FrameRenderer::new(&deck, &plan, &faces, &media, &[])
            .render(0)
            .expect("frame");
        deck.slides[0].media = Media::Image {
            src: "shot".to_owned(),
            fit: Fit::Cover,
            motion: Motion::None,
        };
        let covered = FrameRenderer::new(&deck, &plan, &faces, &media, &[])
            .render(0)
            .expect("frame");

        let white = |f: &Pixmap| ink_count(f, (255, 255, 255));
        assert!(white(&contained) > 0, "the contained image must be drawn");
        assert!(
            white(&contained) < (contained.width() * contained.height()) as usize / 2,
            "contain must letterbox a 8:1 image in a 9:16 frame"
        );
        assert_eq!(
            white(&covered),
            (covered.width() * covered.height()) as usize,
            "cover must fill the frame"
        );
    }

    #[test]
    fn text_is_drawn_over_the_background() {
        let deck = deck();
        let plan = plan_of(&deck);
        let media = MediaCache::empty();
        let faces = fonts();
        let renderer = FrameRenderer::new(&deck, &plan, &faces, &media, &[]);
        let with_text = renderer.render(0).expect("frame");

        let mut blank = deck.clone();
        blank.slides[0].boxes.clear();
        let blank_plan = plan_of(&blank);
        let without = FrameRenderer::new(&blank, &blank_plan, &faces, &media, &[])
            .render(0)
            .expect("frame");
        assert_ne!(with_text.data(), without.data(), "the hook did not draw");

        let light = with_text.pixels().iter().filter(|p| p.red() > 200).count();
        assert!(
            light > 20,
            "only {light} light pixels: the glyphs are missing"
        );
    }

    #[test]
    fn a_fading_box_is_drawn_at_a_lower_opacity_than_a_settled_one() {
        let mut deck = deck();
        deck.slides[0].boxes[0].enter = Enter::new(EnterKind::Fade, 600);
        let plan = plan_of(&deck);
        let media = MediaCache::empty();
        let faces = fonts();
        let renderer = FrameRenderer::new(&deck, &plan, &faces, &media, &[]);
        let early = renderer.render(3).expect("early");
        let late = renderer.render(40).expect("late");
        let brightness = |f: &Pixmap| f.pixels().iter().map(|p| u64::from(p.red())).sum::<u64>();
        assert!(
            brightness(&early) < brightness(&late),
            "a mid-fade frame must be dimmer than a settled one"
        );
    }

    #[test]
    fn a_count_draws_fewer_digits_first_and_lands_on_the_static_text() {
        let mut counting = deck();
        counting.slides[0].boxes[0].text = "1,284,000".to_owned();
        counting.slides[0].boxes[0].style.font = looptake_core::deck::FontFamily::Mono;
        let still = counting.clone();
        counting.slides[0].boxes[0].enter = Enter::new(EnterKind::Count, 600);
        let media = MediaCache::empty();
        let faces = fonts();
        let (plan, still_plan) = (plan_of(&counting), plan_of(&still));
        let renderer = FrameRenderer::new(&counting, &plan, &faces, &media, &[]);
        let reference = FrameRenderer::new(&still, &still_plan, &faces, &media, &[]);
        let white = (255, 255, 255);
        let first = ink_count(&renderer.render(0).expect("first"), white);
        let landed = renderer.render(40).expect("landed");
        assert!(
            first * 3 < ink_count(&landed, white),
            "frame 0 reads `0`, not the figure"
        );
        assert_eq!(
            landed.data(),
            reference.render(40).expect("static").data(),
            "after the count the box is exactly the static text"
        );
    }

    #[test]
    fn a_pushed_in_still_starts_as_the_held_still_and_then_moves() {
        let mut moving = deck();
        moving.slides[0].boxes.clear();
        let mut cache = MediaCache::empty();
        let image = crate::assets::decode_image("s", &fixtures::png_halves(40, 80)).expect("png");
        cache.insert("s", image);
        let mut held = moving.clone();
        held.slides[0].media = Media::Image {
            src: "s".to_owned(),
            fit: Fit::Cover,
            motion: Motion::None,
        };
        moving.slides[0].media = Media::Image {
            src: "s".to_owned(),
            fit: Fit::Cover,
            motion: Motion::PushIn,
        };
        let faces = fonts();
        let (moving_plan, held_plan) = (plan_of(&moving), plan_of(&held));
        let pushed = FrameRenderer::new(&moving, &moving_plan, &faces, &cache, &[]);
        let still = FrameRenderer::new(&held, &held_plan, &faces, &cache, &[]);
        let first = pushed.render(0).expect("first");
        assert_eq!(first.data(), still.render(0).expect("held").data());
        assert_eq!(
            still.render(0).expect("held").data(),
            still.render(59).expect("held late").data(),
            "a still without motion holds"
        );
        assert_ne!(first.data(), pushed.render(59).expect("late").data());
    }

    #[test]
    fn a_crossfade_shows_both_slides_at_once() {
        let mut deck = Deck::new(Ratio::R9x16, 4_000, 30);
        deck.captions = Captions {
            enabled: false,
            ..Captions::default()
        };
        deck.background = Background::Color {
            color: "#000000".to_owned(),
        };
        deck.slides = vec![
            Slide {
                start_ms: 0,
                end_ms: 2_000,
                media: Media::Image {
                    src: "red".to_owned(),
                    fit: Fit::Cover,
                    motion: Motion::None,
                },
                boxes: Vec::new(),
                transition: Transition {
                    kind: TransitionKind::Fade,
                    dur_ms: 600,
                },
            },
            Slide {
                start_ms: 2_000,
                end_ms: 4_000,
                media: Media::Image {
                    src: "blue".to_owned(),
                    fit: Fit::Cover,
                    motion: Motion::None,
                },
                boxes: Vec::new(),
                transition: Transition::default(),
            },
        ];
        let mut media = MediaCache::empty();
        media.insert(
            "red",
            crate::assets::decode_image("r", &fixtures::png(4, 4, [255, 0, 0, 255])).expect("d"),
        );
        media.insert(
            "blue",
            crate::assets::decode_image("b", &fixtures::png(4, 4, [0, 0, 255, 255])).expect("d"),
        );
        let plan = plan_of(&deck);
        let faces = fonts();
        let renderer = FrameRenderer::new(&deck, &plan, &faces, &media, &[]);

        // Frame 60 is the cut; the fade runs to frame 78. Half way through, the frame is a mix.
        let mid = renderer.render(69).expect("mid");
        let px = mid
            .pixel(mid.width() / 2, mid.height() / 2)
            .expect("in range");
        assert!(
            px.red() > 40 && px.blue() > 40,
            "expected a blend, got {px:?}"
        );

        let after = renderer.render(90).expect("after");
        let px = after
            .pixel(after.width() / 2, after.height() / 2)
            .expect("in range");
        assert_eq!((px.red(), px.blue()), (0, 255), "the fade must complete");
    }

    #[test]
    fn captions_are_drawn_only_while_their_cue_is_live() {
        let mut deck = deck();
        deck.slides[0].boxes.clear();
        deck.captions = Captions {
            enabled: true,
            style: CaptionStyle::Karaoke,
            position: 0.78,
            ..Captions::default()
        };
        let script = CaptionScript::new(vec![
            WordTiming::new("ship", 400, 800),
            WordTiming::new("it", 820, 1_100),
        ])
        .expect("valid");
        let cues = script.cues(CaptionStyle::Karaoke);
        let plan = FramePlan::with_scale(&deck, 40).expect("valid");
        let media = MediaCache::empty();
        let faces = fonts();
        let renderer = FrameRenderer::new(&deck, &plan, &faces, &media, &cues);

        let before = renderer.render(2).expect("before");
        let during = renderer.render(20).expect("during");
        assert_ne!(before.data(), during.data(), "the caption did not draw");

        let light = |f: &Pixmap| f.pixels().iter().filter(|p| p.red() > 200).count();
        assert_eq!(light(&before), 0, "nothing is spoken yet");
        assert!(light(&during) > 10);
    }

    #[test]
    fn the_karaoke_highlight_colours_exactly_one_word() {
        let mut deck = deck();
        deck.slides[0].boxes.clear();
        deck.captions = Captions {
            enabled: true,
            style: CaptionStyle::Karaoke,
            position: 0.7,
            ..Captions::default()
        };
        let script = CaptionScript::new(vec![
            WordTiming::new("alpha", 0, 400),
            WordTiming::new("bravo", 420, 900),
        ])
        .expect("valid");
        let cues = script.cues(CaptionStyle::Karaoke);
        let plan = FramePlan::with_scale(&deck, 50).expect("valid");
        let media = MediaCache::empty();
        let faces = fonts();
        let renderer = FrameRenderer::new(&deck, &plan, &faces, &media, &cues);

        let first = renderer.render(3).expect("first word");
        let second = renderer.render(20).expect("second word");
        let accent = |f: &Pixmap| {
            f.pixels()
                .iter()
                .filter(|p| p.green() > 150 && p.red() < 120 && p.blue() > 100)
                .count()
        };
        assert!(
            accent(&first) > 0,
            "the active word must be in the highlight colour"
        );
        assert!(accent(&second) > 0);
        assert_ne!(
            first.data(),
            second.data(),
            "the highlight must move with the audio"
        );
    }

    #[test]
    fn a_block_caption_has_no_highlight() {
        let mut deck = deck();
        deck.slides[0].boxes.clear();
        deck.captions = Captions {
            enabled: true,
            style: CaptionStyle::Block,
            position: 0.7,
            ..Captions::default()
        };
        let script = CaptionScript::new(vec![
            WordTiming::new("alpha", 0, 400),
            WordTiming::new("bravo", 420, 900),
        ])
        .expect("valid");
        let cues = script.cues(CaptionStyle::Block);
        let plan = FramePlan::with_scale(&deck, 50).expect("valid");
        let media = MediaCache::empty();
        let faces = fonts();
        let renderer = FrameRenderer::new(&deck, &plan, &faces, &media, &cues);
        let a = renderer.render(3).expect("a");
        let b = renderer.render(20).expect("b");
        assert_eq!(
            a.data(),
            b.data(),
            "a block caption must not change within its cue"
        );
    }

    #[test]
    fn the_watermark_is_drawn_in_the_only_strip_no_platform_covers() {
        let mut deck = deck();
        deck.slides[0].boxes.clear();
        deck.watermark = Watermark {
            enabled: true,
            text: "looptake.com".to_owned(),
            logo: None,
        };
        let plan = FramePlan::with_scale(&deck, 50).expect("valid");
        let media = MediaCache::empty();
        let faces = fonts();
        let renderer = FrameRenderer::new(&deck, &plan, &faces, &media, &[]);
        let frame = renderer.render(0).expect("frame");

        let (w, h) = (frame.width(), frame.height());
        let mut top_left = 0usize;
        let mut elsewhere = 0usize;
        for y in 0..h {
            for x in 0..w {
                let px = frame.pixel(x, y).expect("in range");
                if px.red() > 120 {
                    #[allow(clippy::cast_precision_loss)]
                    let in_strip =
                        (f64::from(y) / f64::from(h)) < 0.12 && (f64::from(x) / f64::from(w)) < 0.6;
                    if in_strip {
                        top_left += 1;
                    } else {
                        elsewhere += 1;
                    }
                }
            }
        }
        assert!(top_left > 5, "the mark did not draw");
        assert_eq!(
            elsewhere, 0,
            "the mark must stay clear of the platform's own overlays"
        );
    }

    #[test]
    fn the_reveal_scales_of_the_timeline_and_the_text_layer_agree() {
        // They are defined in two modules. If they ever diverged, every typewriter animation would
        // be truncated to a fraction of its text and nothing would fail to compile.
        assert_eq!(UNIT, REVEAL_FULL);
    }

    #[test]
    fn a_poster_is_a_decodable_png_of_the_right_size() {
        let deck = deck();
        let plan = plan_of(&deck);
        let media = MediaCache::empty();
        let faces = fonts();
        let renderer = FrameRenderer::new(&deck, &plan, &faces, &media, &[]);
        let (bytes, index) = renderer.poster_png().expect("poster");
        assert_eq!(index, plan.poster_frame());
        let decoded = Pixmap::decode_png(&bytes).expect("the poster must be a real png");
        assert_eq!(
            (decoded.width(), decoded.height()),
            (plan.width(), plan.height())
        );
    }

    #[test]
    fn rgba_output_is_straight_alpha_and_the_right_length() {
        let deck = deck();
        let plan = plan_of(&deck);
        let media = MediaCache::empty();
        let faces = fonts();
        let renderer = FrameRenderer::new(&deck, &plan, &faces, &media, &[]);
        let mut buf = Vec::new();
        renderer.render_rgba(0, &mut buf).expect("rgba");
        assert_eq!(buf.len(), (plan.width() * plan.height() * 4) as usize);
        assert!(buf.as_chunks::<4>().0.iter().all(|px| px[3] == 255));

        // The buffer is reused across frames; a second call must not append to the first.
        renderer.render_rgba(1, &mut buf).expect("rgba");
        assert_eq!(buf.len(), (plan.width() * plan.height() * 4) as usize);
    }

    #[test]
    fn text_that_cannot_fit_is_reported_rather_than_silently_clipped() {
        let mut deck = deck();
        deck.slides[0].boxes[0].text = "word ".repeat(200);
        deck.slides[0].boxes[0].rect = Rect {
            x: 0.1,
            y: 0.1,
            w: 0.2,
            h: 0.05,
        };
        let plan = plan_of(&deck);
        let media = MediaCache::empty();
        let faces = fonts();
        let renderer = FrameRenderer::new(&deck, &plan, &faces, &media, &[]);
        let warnings = renderer.overflowing_boxes();
        assert_eq!(warnings.len(), 1, "{warnings:?}");
        assert!(warnings[0].contains("hook"));
    }
}
