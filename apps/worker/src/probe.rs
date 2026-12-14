//! Reading a media file's real shape (width, height, length) out of its own header.
//!
//! The bytes come from a customer URL, so lengths are attacker-controlled: this walks headers
//! only (no decode), checks every length against the buffer, and returns `None` rather than
//! guessing. Duration is read from MP4 `mvhd` and Matroska `Info` so over-long videos are refused
//! at ingest. Callers treat `None` as "unknown", never zero. Used by `jobs::media` and `jobs::asset`.

/// What a file's own header says about it.
///
/// Each field is independently optional: reporting `0x0` for unmeasured dimensions would make
/// `validate_ratio` refuse the video.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct MediaShape {
    /// Pixel width.
    pub width: Option<u32>,
    /// Pixel height.
    pub height: Option<u32>,
    /// Length in milliseconds. Always `None` for a still.
    pub duration_ms: Option<u32>,
}

impl MediaShape {
    /// Whether anything at all was established.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.width.is_none() && self.height.is_none() && self.duration_ms.is_none()
    }

    /// The duration in whole seconds, rounded **up**, so 900.4 s fails `ViceVox`'s 900 s limit
    /// here rather than at the network.
    #[must_use]
    pub fn duration_s(&self) -> Option<u32> {
        self.duration_ms.map(|ms| ms.div_ceil(1_000))
    }

    /// The aspect ratio, when the dimensions are one of the three the platforms name.
    ///
    /// `None` for anything else (4:5, 2:3, hand crops); `validate_ratio` runs only when this
    /// answers, so unknown shapes are not refused.
    #[must_use]
    pub fn ratio(&self) -> Option<looptake_core::Ratio> {
        let (width, height) = (self.width?, self.height?);
        if width == 0 || height == 0 {
            return None;
        }
        let divisor = gcd(width, height);
        match (width / divisor, height / divisor) {
            (9, 16) => Some(looptake_core::Ratio::R9x16),
            (1, 1) => Some(looptake_core::Ratio::R1x1),
            (16, 9) => Some(looptake_core::Ratio::R16x9),
            _ => None,
        }
    }
}

/// Greatest common divisor, so `1080x1920` and `720x1280` are both `9:16`.
const fn gcd(mut a: u32, mut b: u32) -> u32 {
    while b != 0 {
        let t = b;
        b = a % b;
        a = t;
    }
    // Never zero: the only input that reaches zero is `gcd(0, 0)`, and the caller divides by this.
    if a == 0 { 1 } else { a }
}

/// Measure whatever this build can measure from `bytes`.
///
/// Dispatches on the leading bytes, never on a filename or a `Content-Type` — both are chosen by
/// the same server that chose the body.
#[must_use]
pub fn probe(bytes: &[u8]) -> MediaShape {
    if bytes.len() >= 12 && &bytes[4..8] == b"ftyp" {
        return iso_bmff(bytes);
    }
    if bytes.starts_with(&[0x1A, 0x45, 0xDF, 0xA3]) {
        return matroska(bytes);
    }
    // PNG and JPEG, via the asset probe's header walk, so there is one image parser.
    let Some((width, height)) = crate::jobs::asset::image_dimensions(bytes) else {
        return MediaShape::default();
    };
    MediaShape {
        width: u32::try_from(width).ok(),
        height: u32::try_from(height).ok(),
        duration_ms: None,
    }
}

// -------------------------------------------------------------------------------------------
// ISO base media (MP4, M4V, MOV)
// -------------------------------------------------------------------------------------------

/// The header of one ISO box: `[u32 size][4-byte type]`, with two extensions.
struct BoxHeader<'a> {
    kind: &'a [u8],
    payload: &'a [u8],
    /// Where the next sibling starts, relative to the slice this was read from.
    next: usize,
}

/// Read one box at `offset`, or `None` if the buffer cannot hold what it declares.
fn read_box(bytes: &[u8], offset: usize) -> Option<BoxHeader<'_>> {
    let header = bytes.get(offset..offset.checked_add(8)?)?;
    let declared = u64::from(u32::from_be_bytes(header[0..4].try_into().ok()?));
    let kind = &header[4..8];

    let (size, header_len) = match declared {
        // `size == 1` means the real size is a 64-bit value in the eight bytes that follow. A file
        // over 4 GB uses this, and a walker that skipped it would read the largesize as a box type.
        1 => {
            let large = bytes.get(offset + 8..offset + 16)?;
            (u64::from_be_bytes(large.try_into().ok()?), 16_usize)
        }
        // `size == 0` means "to the end of the file". Legal, and the last box only.
        0 => (u64::try_from(bytes.len().checked_sub(offset)?).ok()?, 8),
        other => (other, 8),
    };

    let size = usize::try_from(size).ok()?;
    // A box that claims to be smaller than its own header, or larger than what is left, is a
    // truncated or hostile file. Either way the walk ends rather than indexing past the buffer.
    if size < header_len || offset.checked_add(size)? > bytes.len() {
        return None;
    }
    Some(BoxHeader {
        kind,
        payload: &bytes[offset + header_len..offset + size],
        next: offset + size,
    })
}

/// Walk an ISO base media file for the two headers that describe it.
fn iso_bmff(bytes: &[u8]) -> MediaShape {
    let mut shape = MediaShape::default();
    let Some(moov) = child_box(bytes, *b"moov") else {
        // No `moov` in the buffer. The whole object is fetched first, so a trailing `moov` is
        // still found.
        return shape;
    };

    if let Some(mvhd) = child_box(moov, *b"mvhd") {
        shape.duration_ms = movie_duration_ms(mvhd);
    }

    // The largest track wins. An MP4 with sound has an audio `trak` whose `tkhd` states `0x0`, and
    // taking the first track would report a video with no dimensions.
    let mut offset = 0;
    let mut best = 0_u64;
    while let Some(found) = read_box(moov, offset) {
        offset = found.next;
        if found.kind != b"trak" {
            continue;
        }
        let Some(tkhd) = child_box(found.payload, *b"tkhd") else {
            continue;
        };
        let Some((width, height)) = track_dimensions(tkhd) else {
            continue;
        };
        let area = u64::from(width) * u64::from(height);
        if area > best {
            best = area;
            shape.width = Some(width);
            shape.height = Some(height);
        }
    }
    shape
}

/// One direct child of a box, by type. No recursion, so a nested `tkhd` is never matched.
/// Terminates because [`read_box`] refuses boxes smaller than their header.
fn child_box(bytes: &[u8], wanted: [u8; 4]) -> Option<&[u8]> {
    let mut offset = 0;
    while let Some(found) = read_box(bytes, offset) {
        if found.kind == wanted {
            return Some(found.payload);
        }
        offset = found.next;
    }
    None
}

/// `mvhd`: a version byte, three flag bytes, then timestamps, a timescale and a duration.
///
/// Field offsets depend on the version (32- or 64-bit fields); a v1 file read as v0 gives a
/// plausible but wrong duration.
fn movie_duration_ms(mvhd: &[u8]) -> Option<u32> {
    let version = *mvhd.first()?;
    let (timescale, duration) = match version {
        0 => {
            let scale = u32::from_be_bytes(mvhd.get(12..16)?.try_into().ok()?);
            let duration = u32::from_be_bytes(mvhd.get(16..20)?.try_into().ok()?);
            (u64::from(scale), u64::from(duration))
        }
        1 => {
            let scale = u32::from_be_bytes(mvhd.get(20..24)?.try_into().ok()?);
            let duration = u64::from_be_bytes(mvhd.get(24..32)?.try_into().ok()?);
            (u64::from(scale), duration)
        }
        _ => return None,
    };
    if timescale == 0 {
        // A file that declares "no ticks per second" states nothing about its length, and dividing
        // by it would be the one panic this module could produce.
        return None;
    }
    // `0xFFFFFFFF` is the conventional "unknown", written by a muxer that was still recording.
    if duration == 0 || duration == u64::from(u32::MAX) {
        return None;
    }
    u32::try_from(duration.saturating_mul(1_000) / timescale).ok()
}

/// `tkhd`: width and height are the last eight bytes of the payload, as 16.16 fixed point.
/// Read from the end, which is the same in versions 0 and 1.
fn track_dimensions(tkhd: &[u8]) -> Option<(u32, u32)> {
    // 20 bytes is the shortest legal v0 `tkhd` prefix before the matrix; anything shorter than the
    // trailing eight plus that is not a track header, it is a coincidence.
    if tkhd.len() < 44 {
        return None;
    }
    let tail = tkhd.get(tkhd.len() - 8..)?;
    let width = u32::from_be_bytes(tail[0..4].try_into().ok()?) >> 16;
    let height = u32::from_be_bytes(tail[4..8].try_into().ok()?) >> 16;
    (width > 0 && height > 0).then_some((width, height))
}

// -------------------------------------------------------------------------------------------
// Matroska / WebM
// -------------------------------------------------------------------------------------------

/// EBML element ids, kept with their length-marker bits so they compare as written in the spec.
const EBML_SEGMENT: u64 = 0x1853_8067;
const EBML_INFO: u64 = 0x1549_A966;
const EBML_TIMECODE_SCALE: u64 = 0x2A_D7B1;
const EBML_DURATION: u64 = 0x4489;
const EBML_TRACKS: u64 = 0x1654_AE6B;
const EBML_TRACK_ENTRY: u64 = 0xAE;
const EBML_VIDEO: u64 = 0xE0;
const EBML_PIXEL_WIDTH: u64 = 0xB0;
const EBML_PIXEL_HEIGHT: u64 = 0xBA;

/// Nanoseconds per timecode tick when a file does not say. The spec's default.
const DEFAULT_TIMECODE_SCALE: u64 = 1_000_000;

/// Walk a Matroska file for `Info` and the first video track.
fn matroska(bytes: &[u8]) -> MediaShape {
    let mut shape = MediaShape::default();
    let Some(segment) = ebml_child(bytes, EBML_SEGMENT) else {
        return shape;
    };

    if let Some(info) = ebml_child(segment, EBML_INFO) {
        let scale = ebml_child(info, EBML_TIMECODE_SCALE)
            .and_then(ebml_uint)
            .filter(|scale| *scale > 0)
            .unwrap_or(DEFAULT_TIMECODE_SCALE);
        // Duration is stated in ticks and is a *float*, which is the one place this format asks
        // for floating point. Milliseconds come out as an integer immediately.
        if let Some(ticks) = ebml_child(info, EBML_DURATION).and_then(ebml_float) {
            shape.duration_ms = ticks_to_ms(ticks, scale);
        }
    }

    if let Some(tracks) = ebml_child(segment, EBML_TRACKS) {
        let mut offset = 0;
        while let Some((id, payload, next)) = ebml_element(tracks, offset) {
            offset = next;
            if id != EBML_TRACK_ENTRY {
                continue;
            }
            let Some(video) = ebml_child(payload, EBML_VIDEO) else {
                // An audio or subtitle track. Not an error — a file with sound has one.
                continue;
            };
            let width = ebml_child(video, EBML_PIXEL_WIDTH).and_then(ebml_uint);
            let height = ebml_child(video, EBML_PIXEL_HEIGHT).and_then(ebml_uint);
            if let (Some(width), Some(height)) = (width, height) {
                shape.width = u32::try_from(width).ok();
                shape.height = u32::try_from(height).ok();
                break;
            }
        }
    }
    shape
}

/// `ticks * scale_ns / 1_000_000`, in milliseconds, refusing anything that is not a real length.
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_precision_loss,
    clippy::cast_sign_loss,
    reason = "the value is bounded and checked immediately below; the cast is the only way out of \
              the float this container states its duration in, and a saturating one at that"
)]
fn ticks_to_ms(ticks: f64, scale_ns: u64) -> Option<u32> {
    if !ticks.is_finite() || ticks <= 0.0 {
        return None;
    }
    let ms = ticks * (scale_ns as f64) / 1_000_000.0;
    // Over a day is more likely a misparse than a short-form video; report nothing.
    if !(ms.is_finite() && ms < 86_400_000.0) {
        return None;
    }
    Some(ms as u32)
}

/// Read one EBML element at `offset`: `(id, payload, next offset)`.
fn ebml_element(bytes: &[u8], offset: usize) -> Option<(u64, &[u8], usize)> {
    let (id, id_len) = ebml_vint(bytes, offset, true)?;
    let (size, size_len) = ebml_vint(bytes, offset.checked_add(id_len)?, false)?;
    let start = offset.checked_add(id_len)?.checked_add(size_len)?;

    // An "unknown size" element — every value bit set — is legal for `Segment` in a stream that is
    // still being written. It runs to the end of what we hold, which is the whole object.
    let unknown = size == unknown_size(size_len);
    let end = if unknown {
        bytes.len()
    } else {
        let size = usize::try_from(size).ok()?;
        let end = start.checked_add(size)?;
        if end > bytes.len() {
            return None;
        }
        end
    };
    Some((id, bytes.get(start..end)?, end))
}

/// The all-ones value for a size vint of `len` bytes, which the spec reserves for "unknown".
fn unknown_size(len: usize) -> u64 {
    // Seven value bits per byte, and never a shift wide enough to be undefined.
    let bits = (7 * u32::try_from(len).unwrap_or(8)).min(63);
    (1_u64 << bits) - 1
}

/// A variable-length integer. `keep_marker` is true for ids, which compare as written.
fn ebml_vint(bytes: &[u8], offset: usize, keep_marker: bool) -> Option<(u64, usize)> {
    let first = *bytes.get(offset)?;
    if first == 0 {
        // A leading zero byte means a length over eight, which no element in this format uses and
        // which a crafted file uses to make a walker read forever.
        return None;
    }
    let len = usize::try_from(first.leading_zeros() + 1).ok()?;
    if len > 8 {
        return None;
    }
    let mut value = if keep_marker {
        u64::from(first)
    } else {
        // Strip the length marker: the bit that announced the width is not part of the number.
        u64::from(first & (0xFF_u8 >> len))
    };
    for index in 1..len {
        value = (value << 8) | u64::from(*bytes.get(offset.checked_add(index)?)?);
    }
    Some((value, len))
}

/// One direct child element by id. Terminates because [`ebml_element`] always advances.
fn ebml_child(bytes: &[u8], wanted: u64) -> Option<&[u8]> {
    let mut offset = 0;
    while let Some((id, payload, next)) = ebml_element(bytes, offset) {
        if id == wanted {
            return Some(payload);
        }
        offset = next;
    }
    None
}

/// An EBML unsigned integer: big-endian, one to eight bytes.
fn ebml_uint(payload: &[u8]) -> Option<u64> {
    if payload.is_empty() || payload.len() > 8 {
        return None;
    }
    Some(
        payload
            .iter()
            .fold(0_u64, |value, byte| (value << 8) | u64::from(*byte)),
    )
}

/// An EBML float: four or eight bytes, big-endian.
fn ebml_float(payload: &[u8]) -> Option<f64> {
    match payload.len() {
        4 => Some(f64::from(f32::from_be_bytes(payload.try_into().ok()?))),
        8 => Some(f64::from_be_bytes(payload.try_into().ok()?)),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use looptake_core::Ratio;

    /// An ISO box: `[u32 size][type][payload]`.
    fn iso(kind: [u8; 4], payload: &[u8]) -> Vec<u8> {
        let mut out = Vec::with_capacity(payload.len() + 8);
        let size = u32::try_from(payload.len() + 8).expect("small fixture");
        out.extend_from_slice(&size.to_be_bytes());
        out.extend_from_slice(&kind);
        out.extend_from_slice(payload);
        out
    }

    /// A version-0 `mvhd` payload with the given timescale and duration.
    fn mvhd(timescale: u32, duration: u32) -> Vec<u8> {
        let mut out = vec![0, 0, 0, 0];
        out.extend_from_slice(&0_u32.to_be_bytes()); // creation
        out.extend_from_slice(&0_u32.to_be_bytes()); // modification
        out.extend_from_slice(&timescale.to_be_bytes());
        out.extend_from_slice(&duration.to_be_bytes());
        out.extend_from_slice(&[0; 80]); // rate, volume, matrix, predefined
        out
    }

    /// A version-0 `tkhd` payload whose last eight bytes are the 16.16 dimensions.
    fn tkhd(width: u32, height: u32) -> Vec<u8> {
        let mut out = vec![0, 0, 0, 0];
        out.extend_from_slice(&[0; 20]); // creation, modification, id, reserved, duration
        out.extend_from_slice(&[0; 16]); // reserved, layer, group, volume, reserved
        out.extend_from_slice(&[0; 36]); // matrix
        out.extend_from_slice(&(width << 16).to_be_bytes());
        out.extend_from_slice(&(height << 16).to_be_bytes());
        out
    }

    /// A whole MP4: an `ftyp`, then a `moov` holding an `mvhd` and one `trak` per track.
    fn mp4(timescale: u32, duration: u32, tracks: &[(u32, u32)]) -> Vec<u8> {
        let mut moov = iso(*b"mvhd", &mvhd(timescale, duration));
        for (width, height) in tracks {
            moov.extend_from_slice(&iso(*b"trak", &iso(*b"tkhd", &tkhd(*width, *height))));
        }
        let mut out = iso(*b"ftyp", b"isom\0\0\0\0isomiso2");
        out.extend_from_slice(&iso(*b"moov", &moov));
        out
    }

    /// An EBML element: id bytes as written, then a size vint, then the payload.
    fn ebml(id: &[u8], payload: &[u8]) -> Vec<u8> {
        let mut out = id.to_vec();
        // A four-byte size vint covers every fixture here and keeps the encoding one shape.
        let size = u32::try_from(payload.len()).expect("small fixture");
        out.extend_from_slice(&(size | 0x1000_0000).to_be_bytes());
        out.extend_from_slice(payload);
        out
    }

    /// A whole `WebM`: the EBML header, then a Segment holding Info and Tracks.
    fn webm(duration_ticks: f64, scale_ns: u64, dimensions: Option<(u64, u64)>) -> Vec<u8> {
        let mut info = ebml(&[0x2A, 0xD7, 0xB1], &scale_ns.to_be_bytes()[4..8]);
        info.extend_from_slice(&ebml(&[0x44, 0x89], &duration_ticks.to_be_bytes()));

        let mut segment = ebml(&[0x15, 0x49, 0xA9, 0x66], &info);
        if let Some((width, height)) = dimensions {
            let mut video = ebml(&[0xB0], &width.to_be_bytes()[6..8]);
            video.extend_from_slice(&ebml(&[0xBA], &height.to_be_bytes()[6..8]));
            let entry = ebml(&[0xAE], &ebml(&[0xE0], &video));
            segment.extend_from_slice(&ebml(&[0x16, 0x54, 0xAE, 0x6B], &entry));
        }

        let mut out = ebml(&[0x1A, 0x45, 0xDF, 0xA3], b"\x42\x86\x81\x01");
        out.extend_from_slice(&ebml(&[0x18, 0x53, 0x80, 0x67], &segment));
        out
    }

    #[test]
    fn an_mp4_states_its_length_and_its_frame_in_its_own_header() {
        // A twenty-minute video is refused at ingest, not by the network hours later.
        let shape = probe(&mp4(600, 600 * 20 * 60, &[(1080, 1920)]));
        assert_eq!(shape.duration_ms, Some(20 * 60 * 1_000));
        assert_eq!(shape.duration_s(), Some(1_200));
        assert_eq!(shape.width, Some(1080));
        assert_eq!(shape.height, Some(1920));
        assert_eq!(shape.ratio(), Some(Ratio::R9x16));
    }

    #[test]
    fn a_timescale_is_not_assumed_to_be_a_thousand() {
        // 90 kHz is what a file muxed from a transport stream carries, and reading its duration as
        // milliseconds would report a nine-second clip as fourteen minutes.
        assert_eq!(
            probe(&mp4(90_000, 90_000 * 9, &[(720, 1280)])).duration_ms,
            Some(9_000)
        );
        assert_eq!(
            probe(&mp4(600, 600 * 9, &[(720, 1280)])).duration_ms,
            Some(9_000)
        );
    }

    #[test]
    fn the_video_track_wins_over_the_audio_track() {
        // Every real MP4 has both, and the audio `tkhd` states `0x0`. Taking the first track would
        // report a video with no dimensions and skip the ratio check entirely.
        let shape = probe(&mp4(1_000, 8_000, &[(0, 0), (1080, 1920)]));
        assert_eq!(shape.width, Some(1080));
        assert_eq!(shape.height, Some(1920));
    }

    #[test]
    fn a_truncated_or_hostile_mp4_is_none_rather_than_a_panic() {
        // The lengths in these files are chosen by whoever supplied the URL. A box claiming to be
        // four gigabytes inside a forty-byte buffer has to end the walk.
        let mut hostile = iso(*b"ftyp", b"isom\0\0\0\0");
        hostile.extend_from_slice(&u32::MAX.to_be_bytes());
        hostile.extend_from_slice(b"moov");
        assert_eq!(probe(&hostile), MediaShape::default());

        // A box that claims to be smaller than its own header would otherwise make the walk step
        // backwards forever.
        let mut looping = iso(*b"ftyp", b"isom\0\0\0\0");
        looping.extend_from_slice(&[0, 0, 0, 2]);
        looping.extend_from_slice(b"moov");
        assert_eq!(probe(&looping), MediaShape::default());

        assert_eq!(probe(b"\0\0\0\x10ftypisom"), MediaShape::default());
        assert_eq!(probe(&[]), MediaShape::default());
    }

    #[test]
    fn a_zero_timescale_is_refused_rather_than_divided_by() {
        assert_eq!(probe(&mp4(0, 5_000, &[(1080, 1920)])).duration_ms, None);
    }

    #[test]
    fn an_unknown_duration_is_not_reported_as_a_length() {
        // `0xFFFFFFFF` is what a muxer writes while it is still recording. Reporting it as
        // 4,294,967 seconds would refuse the video for every platform.
        assert_eq!(
            probe(&mp4(1_000, u32::MAX, &[(1080, 1920)])).duration_ms,
            None
        );
        assert_eq!(probe(&mp4(1_000, 0, &[(1080, 1920)])).duration_ms, None);
    }

    #[test]
    fn a_webm_states_its_length_and_its_frame_too() {
        // The other container short-form video arrives in. Without this, a WebM's duration is
        // unknown and the platform check silently does not run.
        let shape = probe(&webm(9_000.0, DEFAULT_TIMECODE_SCALE, Some((1080, 1920))));
        assert_eq!(shape.duration_ms, Some(9_000));
        assert_eq!(shape.width, Some(1080));
        assert_eq!(shape.height, Some(1920));
        assert_eq!(shape.ratio(), Some(Ratio::R9x16));
    }

    #[test]
    fn a_webm_with_no_tracks_still_reports_its_length() {
        let shape = probe(&webm(3_500.0, DEFAULT_TIMECODE_SCALE, None));
        assert_eq!(shape.duration_ms, Some(3_500));
        assert_eq!(shape.width, None, "nothing was established about the frame");
        assert_eq!(shape.ratio(), None);
    }

    #[test]
    fn a_hostile_webm_terminates() {
        // A vint whose first byte is zero declares a width over eight bytes, which is how a
        // crafted file makes a naive walker read forever.
        assert_eq!(
            probe(&[0x1A, 0x45, 0xDF, 0xA3, 0x00, 0x00]),
            MediaShape::default()
        );
        // A declared size past the end of the buffer.
        assert_eq!(
            probe(&[0x1A, 0x45, 0xDF, 0xA3, 0x7F, 0xFF, 0x01]),
            MediaShape::default()
        );
    }

    #[test]
    fn an_absurd_declared_duration_is_treated_as_a_misparse() {
        // A number this large is more likely a misread field than a real video.
        assert_eq!(
            probe(&webm(1e18, DEFAULT_TIMECODE_SCALE, None)).duration_ms,
            None
        );
        assert_eq!(
            probe(&webm(-5.0, DEFAULT_TIMECODE_SCALE, None)).duration_ms,
            None
        );
        assert_eq!(
            probe(&webm(f64::NAN, DEFAULT_TIMECODE_SCALE, None)).duration_ms,
            None
        );
    }

    #[test]
    fn a_still_is_measured_by_the_same_walk_the_asset_probe_uses() {
        let mut png = vec![0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a];
        png.extend_from_slice(&13_u32.to_be_bytes());
        png.extend_from_slice(b"IHDR");
        png.extend_from_slice(&1080_u32.to_be_bytes());
        png.extend_from_slice(&1080_u32.to_be_bytes());
        png.extend_from_slice(&[8, 6, 0, 0, 0]);

        let shape = probe(&png);
        assert_eq!(shape.width, Some(1080));
        assert_eq!(shape.height, Some(1080));
        assert_eq!(shape.duration_ms, None, "a still has no length");
        assert_eq!(shape.ratio(), Some(Ratio::R1x1));
    }

    #[test]
    fn a_ratio_is_named_only_when_it_is_one_of_the_three() {
        let shape = |width, height| MediaShape {
            width: Some(width),
            height: Some(height),
            duration_ms: None,
        };
        assert_eq!(shape(720, 1280).ratio(), Some(Ratio::R9x16));
        assert_eq!(shape(1920, 1080).ratio(), Some(Ratio::R16x9));
        assert_eq!(shape(500, 500).ratio(), Some(Ratio::R1x1));
        // 4:5 is not one of the three named ratios; unknown shapes are not refused.
        assert_eq!(shape(1080, 1350).ratio(), None);
        assert_eq!(shape(0, 1920).ratio(), None);
        assert_eq!(MediaShape::default().ratio(), None);
    }

    #[test]
    fn a_duration_in_seconds_rounds_up_because_it_is_checked_against_a_ceiling() {
        // 180.4 seconds is over a 180-second limit. Rounding down would report it as exactly at
        // the limit and let it through to be refused by the network instead.
        let shape = |ms| MediaShape {
            duration_ms: Some(ms),
            ..MediaShape::default()
        };
        assert_eq!(shape(180_400).duration_s(), Some(181));
        assert_eq!(shape(180_000).duration_s(), Some(180));
        assert_eq!(shape(1).duration_s(), Some(1));
        assert_eq!(MediaShape::default().duration_s(), None);
    }
}
