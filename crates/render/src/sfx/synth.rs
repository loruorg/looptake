//! The kit, synthesised: the generator behind the committed WAVs.
//!
//! Made here so the kit has no licence terms. Only `+ - * /` and [`crate::num`], so it writes the
//! same bytes on any machine, and a test holds the committed files to it. Regenerate with
//! `cargo run -p looptake-render --example sfx_kit -- crates/render/sfx`.
//!
//! Every sound starts and ends on a zero sample, has its DC removed, and is levelled so its
//! loudest 100 ms has the RMS of dialog ([`DIALOG_RMS`]), or as near as the −1 dBFS ceiling
//! allows (the tick is too short to get there). The mix gains in [`crate::loudness`] are then
//! gains relative to the voice.

use super::Sound;
use crate::num::{exp_det, sin_det};

/// The kit's sample rate: the house rate, so the mix resamples nothing.
pub const SAMPLE_RATE: u32 = 48_000;

/// −16 dBFS as a linear RMS: the dialog target of [`crate::loudness::DIALOG`].
pub const DIALOG_RMS: f64 = 0.158_489_319_246_111_35;

/// The highest sample any sound may reach: −1 dBFS, the house ceiling.
const PEAK_CEILING: f64 = 0.891;

/// The window the level is measured over: about the ear's integration time for a short sound.
const RMS_WINDOW: usize = 4_800;

/// The step the RMS window moves by.
const RMS_STEP: usize = 480;

const TAU: f64 = std::f64::consts::TAU;

/// One sound as a mono 16-bit PCM WAV at [`SAMPLE_RATE`].
#[must_use]
pub fn wav(sound: Sound) -> Vec<u8> {
    encode_wav(&samples(sound))
}

/// One sound as samples in `-1.0..=1.0`, levelled and faded.
#[must_use]
pub fn samples(sound: Sound) -> Vec<f64> {
    let mut raw = match sound {
        Sound::Impact => impact(),
        Sound::Whoosh => whoosh(),
        Sound::Pop => pop(),
        Sound::Tick => tick(),
        Sound::Ding => ding(),
    };
    remove_dc(&mut raw);
    fade(&mut raw, 48, sound.fade_out_samples());
    level(&mut raw);
    raw
}

/// A low thud for the hook's first frame: a sine falling from 115 Hz to 40 Hz under a short
/// burst of low-passed noise for the transient.
fn impact() -> Vec<f64> {
    let len = ms(520);
    let mut noise = Noise(0x1234_5678);
    let mut low = 0.0;
    let mut phase = 0.0;
    (0..len)
        .map(|n| {
            let t = seconds(n);
            let freq = 40.0 + 75.0 * exp_det(-t / 0.06);
            phase = wrap(phase + TAU * freq / f64::from(SAMPLE_RATE));
            let body = sin_det(phase) * exp_det(-t / 0.13);
            // A one-pole low-pass at about 400 Hz: the thump without the hiss.
            low += 0.05 * (noise.next() - low);
            let thump = 2.5 * low * exp_det(-t / 0.015);
            (body + thump) * attack(t, 0.003)
        })
        .collect()
}

/// Air moving past: band-passed noise whose centre rises with the swell and falls with it.
fn whoosh() -> Vec<f64> {
    let len = ms(420);
    let mut noise = Noise(0x9E37_79B9);
    let (mut low, mut band) = (0.0, 0.0);
    (0..len)
        .map(|n| {
            let t = seconds(n);
            // Up in 150 ms, down over the rest, both smooth, so the sound has no edge of its own.
            let swell = if t < 0.15 {
                let x = sin_det(t / 0.15 * TAU / 4.0);
                x * x
            } else {
                let x = 1.0 - (t - 0.15) / 0.27;
                x * x
            };
            let centre = 400.0 + 2_200.0 * swell;
            // Chamberlin state-variable filter: stable while the centre is under a sixth of the
            // sample rate.
            let f = 2.0 * sin_det(std::f64::consts::PI * centre / f64::from(SAMPLE_RATE));
            low += f * band;
            let high = noise.next() - low - 0.8 * band;
            band += f * high;
            (band + 0.3 * low) * swell
        })
        .collect()
}

/// A rounded pop: a sine dropping from 1.1 kHz to 380 Hz in a few milliseconds.
fn pop() -> Vec<f64> {
    let len = ms(140);
    let mut phase = 0.0;
    (0..len)
        .map(|n| {
            let t = seconds(n);
            let freq = 380.0 + 720.0 * exp_det(-t / 0.018);
            phase = wrap(phase + TAU * freq / f64::from(SAMPLE_RATE));
            let tone = sin_det(phase) + 0.2 * sin_det(wrap(2.0 * phase));
            tone * exp_det(-t / 0.024) * attack(t, 0.0015)
        })
        .collect()
}

/// A soft click: two high partials gone in a few milliseconds.
fn tick() -> Vec<f64> {
    let len = ms(55);
    (0..len)
        .map(|n| {
            let t = seconds(n);
            let tone = sin_det(wrap(TAU * 2_400.0 * t)) + 0.6 * sin_det(wrap(TAU * 3_700.0 * t));
            tone * exp_det(-t / 0.007) * attack(t, 0.0004)
        })
        .collect()
}

/// A small bell on E6: four slightly inharmonic partials, the higher ones dying first.
fn ding() -> Vec<f64> {
    const PARTIALS: [(f64, f64, f64); 4] = [
        (1.0, 1.0, 0.22),
        (2.0, 0.28, 0.12),
        (3.01, 0.10, 0.07),
        (4.17, 0.05, 0.045),
    ];
    let len = ms(600);
    let base = 1_318.51;
    (0..len)
        .map(|n| {
            let t = seconds(n);
            let tone: f64 = PARTIALS
                .iter()
                .map(|(ratio, gain, decay)| {
                    gain * sin_det(wrap(TAU * base * ratio * t)) * exp_det(-t / decay)
                })
                .sum();
            tone * attack(t, 0.002)
        })
        .collect()
}

impl Sound {
    /// How long the closing fade is: long enough that a tail never stops on a click.
    const fn fade_out_samples(self) -> usize {
        match self {
            Self::Impact | Self::Ding => 3_840,
            Self::Whoosh => 960,
            Self::Pop => 720,
            Self::Tick => 240,
        }
    }
}

/// A raised-cosine attack over `secs`, so no sound starts on a step.
fn attack(t: f64, secs: f64) -> f64 {
    if t >= secs {
        return 1.0;
    }
    let x = sin_det(t / secs * TAU / 4.0);
    x * x
}

/// Samples in `millis` milliseconds.
const fn ms(millis: usize) -> usize {
    millis * SAMPLE_RATE as usize / 1_000
}

/// The time of sample `n`, in seconds.
fn seconds(n: usize) -> f64 {
    // At most a second of samples, so the conversion is exact.
    #[allow(clippy::cast_precision_loss)]
    let n = n as f64;
    n / f64::from(SAMPLE_RATE)
}

/// A phase brought back into `0..TAU`, where [`sin_det`] is most accurate.
fn wrap(phase: f64) -> f64 {
    phase % TAU
}

/// Remove DC with a one-pole high-pass at about 20 Hz, under the impact's lowest note.
fn remove_dc(samples: &mut [f64]) {
    let r = 0.997_4;
    let (mut previous_in, mut previous_out) = (0.0, 0.0);
    for sample in samples.iter_mut() {
        let out = *sample - previous_in + r * previous_out;
        previous_in = *sample;
        previous_out = out;
        *sample = out;
    }
}

/// Raised-cosine fades at both ends, so the first and the last sample are zero.
fn fade(samples: &mut [f64], fade_in: usize, fade_out: usize) {
    let len = samples.len();
    for (i, sample) in samples.iter_mut().enumerate() {
        let from_end = len - 1 - i;
        let gain = if i < fade_in {
            ramp(i, fade_in)
        } else if from_end < fade_out {
            ramp(from_end, fade_out)
        } else {
            1.0
        };
        *sample *= gain;
    }
}

/// `sin²` from 0 at `i = 0` to 1 at `i = len`.
fn ramp(i: usize, len: usize) -> f64 {
    #[allow(clippy::cast_precision_loss)] // Both under a second of samples.
    let x = sin_det(i as f64 / len as f64 * TAU / 4.0);
    x * x
}

/// Scale so the loudest [`RMS_WINDOW`] is at [`DIALOG_RMS`], and no sample passes the ceiling.
fn level(samples: &mut [f64]) {
    let loudest = loudest_rms(samples);
    if loudest <= 0.0 {
        return;
    }
    let peak = samples.iter().fold(0.0_f64, |m, s| m.max(s.abs()));
    let gain = (DIALOG_RMS / loudest).min(PEAK_CEILING / peak);
    for sample in samples.iter_mut() {
        *sample *= gain;
    }
}

/// The RMS of the loudest [`RMS_WINDOW`], stepped by [`RMS_STEP`]. A sound shorter than the
/// window is measured over the window anyway, as the silence after it.
pub fn loudest_rms(samples: &[f64]) -> f64 {
    let mut loudest = 0.0_f64;
    let mut start = 0;
    loop {
        let end = (start + RMS_WINDOW).min(samples.len());
        let energy: f64 = samples[start..end].iter().map(|s| s * s).sum();
        #[allow(clippy::cast_precision_loss)] // A window is 4,800 samples.
        let rms = (energy / RMS_WINDOW as f64).sqrt();
        loudest = loudest.max(rms);
        if end == samples.len() {
            return loudest;
        }
        start += RMS_STEP;
    }
}

/// Mono 16-bit little-endian PCM in a RIFF container.
fn encode_wav(samples: &[f64]) -> Vec<u8> {
    let data_len = u32::try_from(samples.len() * 2).unwrap_or(u32::MAX);
    let mut out = Vec::with_capacity(44 + samples.len() * 2);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + data_len).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16_u32.to_le_bytes());
    out.extend_from_slice(&1_u16.to_le_bytes()); // PCM
    out.extend_from_slice(&1_u16.to_le_bytes()); // mono
    out.extend_from_slice(&SAMPLE_RATE.to_le_bytes());
    out.extend_from_slice(&(SAMPLE_RATE * 2).to_le_bytes());
    out.extend_from_slice(&2_u16.to_le_bytes());
    out.extend_from_slice(&16_u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data_len.to_le_bytes());
    for sample in samples {
        // Clamped first, so the cast cannot truncate.
        #[allow(clippy::cast_possible_truncation)]
        let value = (sample.clamp(-1.0, 1.0) * 32_767.0).round() as i16;
        out.extend_from_slice(&value.to_le_bytes());
    }
    out
}

/// Xorshift: noise that is the same on every machine.
struct Noise(u32);

impl Noise {
    fn next(&mut self) -> f64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.0 = x;
        f64::from(x) / f64::from(u32::MAX) * 2.0 - 1.0
    }
}
