//! Sound effects on a deck's animation hits, mixed under the voice.
//!
//! A deck with [`looptake_core::deck::Deck::sfx`] on gets a [`cues::cue_map`] off its timeline: a
//! whoosh on each new slide, a pop when a key box lands, a tick on a staged reveal, a ding on the
//! call to action and a low impact under the opening hook. The encoder mixes each cue in at its
//! instant ([`crate::encode::ffmpeg_argv`]).
//!
//! The kit is five short mono WAVs made by [`synth`], committed under `crates/render/sfx` and
//! compiled in, so a render reads no file it did not write and the kit has no licence terms.

pub mod cues;
pub mod synth;

pub use cues::{Cue, cue_map};

/// One sound of the kit.
///
/// Declared from the most to the least important: when two hits fall too close together, the
/// one declared first is the one heard ([`cues::cue_map`]).
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, serde::Serialize, serde::Deserialize,
)]
#[serde(rename_all = "lowercase")]
pub enum Sound {
    /// A low thud under the hook on the first frame.
    Impact,
    /// A small bell on the call to action.
    Ding,
    /// Air moving, on a new slide.
    Whoosh,
    /// A rounded pop, when a key box lands.
    Pop,
    /// A soft click, on a staged list or tier reveal.
    Tick,
}

impl Sound {
    /// Every sound, in the order the encoder adds their files as inputs.
    pub const ALL: [Self; 5] = [
        Self::Impact,
        Self::Ding,
        Self::Whoosh,
        Self::Pop,
        Self::Tick,
    ];

    /// The name of the sound, and of its file in `crates/render/sfx`.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Impact => "impact",
            Self::Ding => "ding",
            Self::Whoosh => "whoosh",
            Self::Pop => "pop",
            Self::Tick => "tick",
        }
    }

    /// The committed WAV: mono, 16-bit, 48 kHz.
    #[must_use]
    pub const fn wav(self) -> &'static [u8] {
        match self {
            Self::Impact => include_bytes!("../../sfx/impact.wav"),
            Self::Ding => include_bytes!("../../sfx/ding.wav"),
            Self::Whoosh => include_bytes!("../../sfx/whoosh.wav"),
            Self::Pop => include_bytes!("../../sfx/pop.wav"),
            Self::Tick => include_bytes!("../../sfx/tick.wav"),
        }
    }

    /// The file name the encoder writes the sound to.
    ///
    /// Named after its bytes, so workers that share a work directory write one identical file,
    /// and a changed kit can never be read from a stale one.
    #[must_use]
    pub fn file_name(self) -> String {
        let hash = crate::sha256_hex(self.wav());
        format!("looptake-sfx-{}-{}.wav", self.name(), &hash[..12])
    }

    /// The gain the sound is mixed at, relative to dialog level. See [`crate::loudness`].
    #[must_use]
    pub const fn gain(self) -> &'static str {
        match self {
            Self::Impact => crate::loudness::SFX_IMPACT,
            Self::Ding => crate::loudness::SFX_DING,
            Self::Whoosh => crate::loudness::SFX_WHOOSH,
            Self::Pop => crate::loudness::SFX_POP,
            Self::Tick => crate::loudness::SFX_TICK,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The samples of a committed WAV, after checking its header is the one the synth writes.
    fn decode(sound: Sound) -> Vec<f64> {
        let bytes = sound.wav();
        assert_eq!(&bytes[..4], b"RIFF", "{}", sound.name());
        assert_eq!(&bytes[8..16], b"WAVEfmt ", "{}", sound.name());
        let channels = u16::from_le_bytes([bytes[22], bytes[23]]);
        let rate = u32::from_le_bytes([bytes[24], bytes[25], bytes[26], bytes[27]]);
        let bits = u16::from_le_bytes([bytes[34], bytes[35]]);
        assert_eq!((channels, rate, bits), (1, 48_000, 16), "{}", sound.name());
        bytes[44..]
            .as_chunks::<2>()
            .0
            .iter()
            .map(|pair| f64::from(i16::from_le_bytes(*pair)) / 32_768.0)
            .collect()
    }

    #[test]
    fn the_committed_kit_is_what_the_synth_writes() {
        // The WAVs are the source of truth for renders; the synth is how they were made. If they
        // part, a regenerated kit would change every render with sound effects.
        for sound in Sound::ALL {
            assert!(
                synth::wav(sound) == sound.wav(),
                "crates/render/sfx/{}.wav is not what the synth writes; run the sfx_kit example",
                sound.name()
            );
        }
    }

    #[test]
    fn every_sound_is_short_clean_and_under_the_ceiling() {
        for sound in Sound::ALL {
            let name = sound.name();
            let samples = decode(sound);
            assert!(
                sound.wav().len() < 60_000,
                "{name} is {} bytes",
                sound.wav().len()
            );
            #[allow(clippy::cast_precision_loss)]
            let seconds = samples.len() as f64 / 48_000.0;
            assert!(seconds <= 0.6, "{name} is {seconds} s");

            // No clipping: every sample stays under the −1 dBFS ceiling.
            let peak = samples.iter().fold(0.0_f64, |m, s| m.max(s.abs()));
            assert!(peak < 0.9, "{name} peaks at {peak}");
            assert!(peak > 0.05, "{name} is nearly silent: {peak}");

            // No DC: the mean is a rounding error.
            #[allow(clippy::cast_precision_loss)]
            let mean = samples.iter().sum::<f64>() / samples.len() as f64;
            assert!(mean.abs() < 0.002, "{name} has a DC offset of {mean}");

            // Clean edges: it starts and ends on silence, and its last 5 ms are under −60 dBFS.
            assert_eq!(
                samples.first().copied(),
                Some(0.0),
                "{name} starts on a step"
            );
            assert_eq!(samples.last().copied(), Some(0.0), "{name} ends on a step");
            let tail = &samples[samples.len() - 240..];
            let tail_peak = tail.iter().fold(0.0_f64, |m, s| m.max(s.abs()));
            assert!(tail_peak < 0.001, "{name} has a long tail: {tail_peak}");
        }
    }

    #[test]
    fn every_sound_is_levelled_to_dialog_or_to_the_ceiling() {
        // The mix gains are relative to the voice only if the kit sits at the voice's level. The
        // tick is too short to reach it under the ceiling, so it stops there.
        for sound in Sound::ALL {
            let samples = decode(sound);
            let rms = synth::loudest_rms(&samples);
            let db = 20.0 * crate::num::ln_det(rms / synth::DIALOG_RMS) / std::f64::consts::LN_10;
            let peak = samples.iter().fold(0.0_f64, |m, s| m.max(s.abs()));
            assert!(
                db.abs() < 0.5 || (db < 0.0 && peak > 0.88),
                "{} is {db:.2} dB from dialog with a peak of {peak}",
                sound.name()
            );
        }
    }

    #[test]
    fn a_file_name_follows_the_bytes() {
        let name = Sound::Pop.file_name();
        assert!(name.starts_with("looptake-sfx-pop-"), "{name}");
        assert_eq!(
            std::path::Path::new(&name).extension(),
            Some(std::ffi::OsStr::new("wav"))
        );
        assert_eq!(name, Sound::Pop.file_name());
        assert_ne!(Sound::Pop.file_name(), Sound::Tick.file_name());
    }
}
