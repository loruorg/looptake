//! The house loudness: the filter strings every path that writes a soundtrack shares.
//!
//! Narration is levelled to dialog loudness ([`DIALOG`]), music sits well under it
//! ([`MUSIC_UNDER_VOICE`]), and each finished output ends in one limiter ([`CEILING`]). The
//! limiter runs once per output, where the output is written: the encoder for a render, the
//! track builder for a dub. Two limiters in a row would pump twice on every peak.

/// Narration levelled to dialog loudness: −16 LUFS integrated, −1.5 dBTP, 11 LU range.
///
/// Single pass: a measuring pass would double the `ffmpeg` runs per render, and synthesised
/// speech is even enough that the dynamic mode settles in its first second. `loudnorm` works at
/// 192 kHz internally, so the chain resamples back to the house rate.
pub const DIALOG: &str = "loudnorm=I=-16:TP=-1.5:LRA=11,aresample=48000";

/// The output ceiling: −1 dBFS (0.891 linear), so the platforms' AAC re-encode does not clip.
///
/// `level=false` is what makes it a ceiling: the default auto-level gains the limited signal back
/// up to 0 dBFS.
pub const CEILING: &str = "alimiter=limit=0.891:level=false";

/// Music under a voice, as a linear gain: about −23 dB, a bed the voice sits on.
pub const MUSIC_UNDER_VOICE: &str = "0.07";

/// Music with nothing over it, as a linear gain.
pub const MUSIC_ALONE: &str = "0.55";

/// Sound effects, as linear gains on a kit levelled to dialog
/// ([`crate::sfx::synth::DIALOG_RMS`]): each sits 8 to 14 dB under the voice, heard on the
/// motion and gone before the next word.
///
/// Mixed into the voice before the [`CEILING`], so the one limiter still catches every peak.
pub const SFX_IMPACT: &str = "0.4";

/// The whoosh on a new slide. See [`SFX_IMPACT`].
pub const SFX_WHOOSH: &str = "0.35";

/// The ding on the call to action. See [`SFX_IMPACT`].
pub const SFX_DING: &str = "0.35";

/// The pop when a key box lands. See [`SFX_IMPACT`].
pub const SFX_POP: &str = "0.28";

/// The tick on a staged reveal: the softest, because it is the most frequent. See [`SFX_IMPACT`].
pub const SFX_TICK: &str = "0.2";
