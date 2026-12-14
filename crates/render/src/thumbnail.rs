//! A poster made small enough for a platform's thumbnail upload.
//!
//! The poster is a full-frame PNG, and a still behind the text can push it past a platform's
//! limit (YouTube's `thumbnails.set` takes 2 MB). This crate has a PNG codec and no JPEG one, so
//! the poster is re-encoded as opaque RGB at the strongest compression, then halved with a 2x2 box
//! filter until it fits. Integer maths throughout, so the same poster always gives the same bytes.

use std::io::Cursor;

/// Most times a poster is halved: 1080x1920 down to 135x240, smaller than any platform shows.
const MAX_HALVINGS: u32 = 3;

/// Why a poster could not be made to fit.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ThumbnailError {
    /// The bytes are not a PNG the decoder reads.
    #[error("the poster is not a readable PNG: {reason}")]
    Decode {
        /// What the decoder said.
        reason: String,
    },

    /// The smaller image could not be encoded.
    #[error("the poster could not be re-encoded: {reason}")]
    Encode {
        /// What the encoder said.
        reason: String,
    },

    /// Halved [`MAX_HALVINGS`] times and still over the limit.
    #[error("the poster is still {bytes} bytes at {width}x{height}, over the {max}-byte limit")]
    TooLarge {
        /// The smallest encoding's size.
        bytes: usize,
        /// The limit.
        max: usize,
        /// Its width.
        width: u32,
        /// Its height.
        height: u32,
    },
}

/// `png` as it is when it already fits in `max_bytes`, else a smaller PNG of the same picture.
///
/// # Errors
///
/// [`ThumbnailError`] for bytes that are not a PNG, or a picture that does not fit even small.
pub fn png_within(png: &[u8], max_bytes: usize) -> Result<Vec<u8>, ThumbnailError> {
    if png.len() <= max_bytes {
        return Ok(png.to_vec());
    }
    let mut image = Rgb::decode(png)?;
    let mut halvings = 0;
    loop {
        let encoded = image.encode()?;
        if encoded.len() <= max_bytes {
            return Ok(encoded);
        }
        if halvings == MAX_HALVINGS || image.width < 2 || image.height < 2 {
            return Err(ThumbnailError::TooLarge {
                bytes: encoded.len(),
                max: max_bytes,
                width: image.width,
                height: image.height,
            });
        }
        image = image.halved();
        halvings += 1;
    }
}

/// An opaque 8-bit RGB picture.
struct Rgb {
    width: u32,
    height: u32,
    pixels: Vec<u8>,
}

impl Rgb {
    /// Decode any 8- or 16-bit PNG to RGB. Alpha is dropped: a poster is a video frame, and opaque.
    fn decode(png: &[u8]) -> Result<Self, ThumbnailError> {
        let decode = |error: png::DecodingError| ThumbnailError::Decode {
            reason: error.to_string(),
        };
        let mut decoder = png::Decoder::new(Cursor::new(png));
        decoder.set_transformations(png::Transformations::normalize_to_color8());
        let mut reader = decoder.read_info().map_err(decode)?;
        let size = reader.output_buffer_size().ok_or(ThumbnailError::Decode {
            reason: "the image is too large to buffer".to_owned(),
        })?;
        let mut buffer = vec![0_u8; size];
        let info = reader.next_frame(&mut buffer).map_err(decode)?;
        let channels = match info.color_type {
            png::ColorType::Grayscale => 1,
            png::ColorType::GrayscaleAlpha => 2,
            png::ColorType::Rgb => 3,
            png::ColorType::Rgba => 4,
            png::ColorType::Indexed => {
                return Err(ThumbnailError::Decode {
                    reason: "a palette survived expansion".to_owned(),
                });
            }
        };
        let mut pixels = Vec::with_capacity(info.width as usize * info.height as usize * 3);
        for row in buffer.chunks(info.line_size).take(info.height as usize) {
            for px in row.chunks_exact(channels).take(info.width as usize) {
                if channels < 3 {
                    pixels.extend_from_slice(&[px[0], px[0], px[0]]);
                } else {
                    pixels.extend_from_slice(&px[..3]);
                }
            }
        }
        Ok(Self {
            width: info.width,
            height: info.height,
            pixels,
        })
    }

    /// Half the size on each axis, each pixel the rounded mean of the four it replaces. An odd
    /// last row or column is dropped.
    fn halved(&self) -> Self {
        let (width, height) = (self.width / 2, self.height / 2);
        let stride = self.width as usize * 3;
        let mut pixels = Vec::with_capacity(width as usize * height as usize * 3);
        for y in 0..height as usize {
            let top = 2 * y * stride;
            let bottom = top + stride;
            for x in 0..width as usize {
                let left = 2 * x * 3;
                for channel in 0..3 {
                    let at = |row: usize, column: usize| u32::from(self.pixels[row + column]);
                    let sum = at(top, left + channel)
                        + at(top, left + 3 + channel)
                        + at(bottom, left + channel)
                        + at(bottom, left + 3 + channel);
                    #[allow(clippy::cast_possible_truncation)] // The mean of four bytes is one.
                    pixels.push(((sum + 2) / 4) as u8);
                }
            }
        }
        Self {
            width,
            height,
            pixels,
        }
    }

    /// The smallest PNG the encoder makes of this picture.
    fn encode(&self) -> Result<Vec<u8>, ThumbnailError> {
        let encode = |error: png::EncodingError| ThumbnailError::Encode {
            reason: error.to_string(),
        };
        let mut out = Vec::new();
        {
            let mut encoder = png::Encoder::new(&mut out, self.width, self.height);
            encoder.set_color(png::ColorType::Rgb);
            encoder.set_depth(png::BitDepth::Eight);
            encoder.set_deflate_compression(png::DeflateCompression::Level(9));
            encoder.set_filter(png::Filter::Adaptive);
            let mut writer = encoder.write_header().map_err(encode)?;
            writer.write_image_data(&self.pixels).map_err(encode)?;
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An RGBA PNG of `width` x `height` noise, which compresses badly, from a fixed seed.
    fn noise(width: u32, height: u32) -> Vec<u8> {
        let mut state: u32 = 0x9E37_79B9;
        let mut rgba = Vec::with_capacity(width as usize * height as usize * 4);
        for _ in 0..width * height {
            state ^= state << 13;
            state ^= state >> 17;
            state ^= state << 5;
            let [r, g, b, _] = state.to_le_bytes();
            rgba.extend_from_slice(&[r, g, b, 255]);
        }
        let mut out = Vec::new();
        {
            let mut encoder = png::Encoder::new(&mut out, width, height);
            encoder.set_color(png::ColorType::Rgba);
            encoder.set_depth(png::BitDepth::Eight);
            let mut writer = encoder.write_header().expect("header");
            writer.write_image_data(&rgba).expect("data");
        }
        out
    }

    fn size_of(png: &[u8]) -> (u32, u32) {
        let decoder = png::Decoder::new(Cursor::new(png));
        let reader = decoder.read_info().expect("png");
        let info = reader.info();
        (info.width, info.height)
    }

    #[test]
    fn a_poster_that_fits_is_sent_as_it_is() {
        let poster = noise(8, 8);
        assert_eq!(png_within(&poster, poster.len()).expect("fits"), poster);
    }

    #[test]
    fn a_poster_over_the_limit_is_halved_until_it_fits_and_keeps_its_shape() {
        let poster = noise(216, 384);
        let limit = poster.len() / 3;
        let small = png_within(&poster, limit).expect("fits");
        assert!(small.len() <= limit, "{} > {limit}", small.len());
        let (width, height) = size_of(&small);
        assert_eq!(width * 384, height * 216, "the shape is kept");
        assert!(width < 216);
        assert_eq!(
            png_within(&poster, limit).expect("fits"),
            small,
            "reproducible"
        );
    }

    #[test]
    fn a_poster_that_cannot_fit_and_bytes_that_are_not_a_png_are_refused() {
        let poster = noise(64, 64);
        assert!(matches!(
            png_within(&poster, 10),
            Err(ThumbnailError::TooLarge { max: 10, .. })
        ));
        assert!(matches!(
            png_within(b"definitely not a png, and long enough", 4),
            Err(ThumbnailError::Decode { .. })
        ));
    }

    #[test]
    fn halving_averages_each_block_of_four() {
        let image = Rgb {
            width: 2,
            height: 2,
            pixels: vec![0, 0, 0, 255, 255, 255, 10, 20, 30, 11, 21, 31],
        };
        let half = image.halved();
        assert_eq!((half.width, half.height), (1, 1));
        assert_eq!(half.pixels, vec![69, 74, 79]);
    }
}
