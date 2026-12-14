//! The "Made with Looptake" mark on what a Free team takes out of Looptake.
//!
//! One drawing with two uses: [`crate::render_deck`] draws it on every frame of a render when
//! [`crate::RenderAssets::mark`] is set, and [`Mark::png`] gives the same pixels to the `ffmpeg`
//! overlay ([`crate::ClipTool::mark`]) for a file Looptake did not render, such as a Lab output.
//! Bottom right, white type on a dark translucent plate, so it reads on dark and light frames.

use looptake_core::deck::{Align, FontFamily, TextStyle, TextTransform};
use tiny_skia::{Pixmap, PixmapPaint, Transform};

use crate::fonts::{FontSet, REFERENCE_SHORT_EDGE};
use crate::text::{PxRect, REVEAL_FULL, layout, render_tile};

/// What the mark says.
pub const TEXT: &str = "Made with Looptake";

/// Space between the plate and the frame's right and bottom edges, in pixels at 1080.
const MARGIN_PX: f64 = 28.0;

/// The smallest scale the mark is drawn at, so it stays legible on a small image.
const MIN_SCALE: f64 = 0.45;

/// The type and plate, in pixels at 1080.
fn style() -> TextStyle {
    TextStyle {
        font: FontFamily::Body,
        size_pt: 22.0,
        weight: 600,
        line_height: 1.0,
        align: Align::Left,
        color: "#ffffff".to_owned(),
        stroke: None,
        stroke_width: 0.0,
        background: Some("#0000008c".to_owned()),
        pad_px: 10.0,
        radius_px: 8.0,
        transform: TextTransform::None,
        shadow: None,
    }
}

/// The mark for one frame size, and where it goes.
pub struct Mark {
    tile: Pixmap,
    x: i32,
    y: i32,
}

impl std::fmt::Debug for Mark {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Mark")
            .field("x", &self.x)
            .field("y", &self.y)
            .field("width", &self.tile.width())
            .field("height", &self.tile.height())
            .finish()
    }
}

impl Mark {
    /// The mark for a `width` x `height` frame. `None` when the frame is too small to hold it.
    #[must_use]
    pub fn for_frame(fonts: &FontSet, width: u32, height: u32) -> Option<Self> {
        let (w, h) = (i32::try_from(width).ok()?, i32::try_from(height).ok()?);
        let scale = (f64::from(width.min(height)) / REFERENCE_SHORT_EDGE).max(MIN_SCALE);
        let style = style();
        let area = PxRect { x: 0, y: 0, w, h };
        let laid = layout(fonts, TEXT, &style, area, scale);
        let tile = render_tile(fonts, &laid, &style, scale, REVEAL_FULL)?.pixmap;
        #[allow(clippy::cast_possible_truncation)] // A margin of a few dozen pixels.
        let margin = (MARGIN_PX * scale).round() as i32;
        let x = w - margin - i32::try_from(tile.width()).ok()?;
        let y = h - margin - i32::try_from(tile.height()).ok()?;
        (x >= 0 && y >= 0).then_some(Self { tile, x, y })
    }

    /// The top-left corner of the mark in the frame.
    #[must_use]
    pub const fn position(&self) -> (i32, i32) {
        (self.x, self.y)
    }

    /// Draw the mark on `frame`, which must be the size it was made for.
    pub fn draw(&self, frame: &mut Pixmap) {
        frame.draw_pixmap(
            self.x,
            self.y,
            self.tile.as_ref(),
            &PixmapPaint::default(),
            Transform::identity(),
            None,
        );
    }

    /// The mark alone as a PNG with alpha, for an overlay at [`Self::position`].
    ///
    /// # Errors
    ///
    /// [`crate::RenderError::Poster`] when the PNG encoder fails.
    pub fn png(&self) -> Result<Vec<u8>, crate::RenderError> {
        crate::raster::encode_png(&self.tile)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fonts() -> FontSet {
        FontSet::embedded().expect("embedded faces parse")
    }

    fn pixel(frame: &Pixmap, x: u32, y: u32) -> [u8; 3] {
        let px = frame.pixel(x, y).expect("inside the frame");
        [px.red(), px.green(), px.blue()]
    }

    #[test]
    fn the_mark_sits_in_the_bottom_right_corner_and_scales_with_the_frame() {
        let fonts = fonts();
        let full = Mark::for_frame(&fonts, 1080, 1920).expect("a mark");
        let (x, y) = full.position();
        assert!(x > 540 && y > 1700, "bottom right, got {x},{y}");
        assert!(
            full.tile.width() < 400,
            "small, got {} wide",
            full.tile.width()
        );
        let half = Mark::for_frame(&fonts, 540, 960).expect("a mark");
        assert!(half.tile.width() < full.tile.width());
        assert!(Mark::for_frame(&fonts, 40, 40).is_none(), "no room");
    }

    #[test]
    fn the_mark_reads_on_a_dark_and_a_light_frame() {
        let fonts = fonts();
        let mark = Mark::for_frame(&fonts, 1080, 1080).expect("a mark");
        let (x, y) = mark.position();
        let (cx, cy) = (
            u32::try_from(x).expect("x") + mark.tile.width() / 2,
            u32::try_from(y).expect("y") + mark.tile.height() / 2,
        );
        for ground in [tiny_skia::Color::BLACK, tiny_skia::Color::WHITE] {
            let mut frame = Pixmap::new(1080, 1080).expect("a frame");
            frame.fill(ground);
            let before = pixel(&frame, cx, cy);
            mark.draw(&mut frame);
            let row: Vec<[u8; 3]> = (x..x + i32::try_from(mark.tile.width()).expect("w"))
                .map(|px| pixel(&frame, u32::try_from(px).expect("px"), cy))
                .collect();
            assert!(row.iter().any(|px| px[0] > 200), "white type on {before:?}");
            if before == [255, 255, 255] {
                assert!(row.iter().any(|px| px[0] < 140), "a dark plate on white");
            }
        }
    }

    #[test]
    fn the_png_has_the_marks_size_and_alpha() {
        let fonts = fonts();
        let mark = Mark::for_frame(&fonts, 720, 1280).expect("a mark");
        let png = mark.png().expect("a png");
        let decoder = png::Decoder::new(std::io::Cursor::new(png));
        let reader = decoder.read_info().expect("a readable png");
        let info = reader.info();
        assert_eq!(
            (info.width, info.height),
            (mark.tile.width(), mark.tile.height())
        );
        assert_eq!(info.color_type, png::ColorType::Rgba);
    }
}
