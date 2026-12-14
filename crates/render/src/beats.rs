//! Beats in a music track, and where a join cuts on them.
//!
//! [`detect`] reads mono samples. The onset envelope is the rise in loudness, every 10 ms, of the
//! whole signal, its lows (the kick) and its highs (snare and hats). The tempo is the lag at which
//! the envelope repeats best, weighted toward 120 BPM. The beats are then placed by dynamic
//! programming: each on a strong onset, about one period after the one before. [`cut_lengths`]
//! ends each clip of a join on the last beat it reaches, so every cut lands on the music.
//!
//! The logarithms come from [`crate::num`], so a track gives the same beats on every machine.

use crate::num::{exp_det, ln_det};

/// Hops in a second of the onset envelope: one every 10 ms.
const HOPS_PER_SECOND: u32 = 100;

/// One hop, in ms.
const HOP_MS: u32 = 1_000 / HOPS_PER_SECOND;

/// The tempo range searched, in BPM.
const MIN_BPM: f64 = 70.0;
const MAX_BPM: f64 = 180.0;

/// The tempo the search leans toward, and how far it leans away from it, in octaves.
const PRIOR_BPM: f64 = 120.0;
const PRIOR_OCTAVES: f64 = 1.0;

/// How strongly a beat is held to one period after the beat before: higher keeps the tempo
/// steadier against a loud off-beat hit.
const TIGHTNESS: f64 = 100.0;

/// The corners of the low band (the kick) and the high band (snare and hats), in Hz.
const LOW_HZ: f64 = 150.0;
const HIGH_HZ: f64 = 2_000.0;

/// How loud a hop must be to count, before the logarithm: it keeps hiss out of the envelope.
const LOUDNESS_GAIN: f64 = 10_000.0;

/// Hops on each side of the moving mean the envelope is measured against: 150 ms.
const MEAN_HOPS: usize = 15;

/// The shortest track read for beats, in ms. A shorter one has too few to find a tempo.
pub const MIN_TRACK_MS: u32 = 4_000;

/// The shortest a clip plays when a join cuts to the beat, in ms.
pub const MIN_SHOT_MS: u32 = 400;

/// What [`detect`] found in a track.
#[derive(Debug, Clone, PartialEq)]
pub struct Beats {
    /// The tempo, in beats per minute.
    pub bpm: f64,
    /// Each beat's time from the start of the track, in ms, in order.
    pub times_ms: Vec<u32>,
}

/// A count as a float. Counts here are hops and samples of a track of at most minutes, far
/// below 2^52, so the conversion is exact.
#[expect(
    clippy::cast_precision_loss,
    reason = "counts of hops and samples stay far below 2^52"
)]
const fn float(count: usize) -> f64 {
    count as f64
}

/// A non-negative float rounded to a count. Callers pass lags and periods of under a minute of
/// hops.
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "callers pass small non-negative values"
)]
fn count(value: f64) -> usize {
    value.round().max(0.0) as usize
}

/// The coefficient of a one-pole low-pass at `cutoff_hz`. `w / (1 + w)` rather than
/// `1 - e^-w`: close enough for a band split, and free of transcendentals.
fn one_pole(cutoff_hz: f64, rate: u32) -> f64 {
    let w = std::f64::consts::TAU * cutoff_hz / f64::from(rate);
    w / (1.0 + w)
}

/// The onset envelope, one value per hop: how much louder the whole signal, its lows and its
/// highs got since the hop before, above the moving mean, in standard deviations. Empty when
/// the track is silent.
fn onset_envelope(samples: &[f32], rate: u32) -> Vec<f64> {
    let hop = usize::try_from(rate / HOPS_PER_SECOND).unwrap_or(1).max(1);
    let (low_a, high_a) = (one_pole(LOW_HZ, rate), one_pole(HIGH_HZ, rate));
    let (mut low, mut below_high) = (0.0_f64, 0.0_f64);
    let loudness: Vec<[f64; 3]> = samples
        .chunks_exact(hop)
        .map(|chunk| {
            let mut sums = [0.0_f64; 3];
            for &sample in chunk {
                let x = f64::from(sample);
                low += low_a * (x - low);
                below_high += high_a * (x - below_high);
                let high = x - below_high;
                sums[0] += x * x;
                sums[1] += low * low;
                sums[2] += high * high;
            }
            sums.map(|sum| ln_det(1.0 + LOUDNESS_GAIN * sum / float(hop)))
        })
        .collect();
    let flux: Vec<f64> = (0..loudness.len())
        .map(|t| {
            if t == 0 {
                return 0.0;
            }
            (0..3)
                .map(|band| (loudness[t][band] - loudness[t - 1][band]).max(0.0))
                .sum()
        })
        .collect();

    // Against the moving mean, so a swell or a loud chorus does not read as a run of onsets.
    let mut prefix = Vec::with_capacity(flux.len() + 1);
    prefix.push(0.0_f64);
    for value in &flux {
        prefix.push(prefix[prefix.len() - 1] + value);
    }
    let onset: Vec<f64> = (0..flux.len())
        .map(|t| {
            let (from, to) = (
                t.saturating_sub(MEAN_HOPS),
                (t + MEAN_HOPS + 1).min(flux.len()),
            );
            let mean = (prefix[to] - prefix[from]) / float(to - from);
            (flux[t] - mean).max(0.0)
        })
        .collect();

    let n = float(onset.len().max(1));
    let mean = onset.iter().sum::<f64>() / n;
    let variance = onset.iter().map(|v| (v - mean) * (v - mean)).sum::<f64>() / n;
    if variance <= f64::EPSILON {
        return Vec::new();
    }
    let deviation = variance.sqrt();
    onset.into_iter().map(|v| v / deviation).collect()
}

/// The beat period in hops: the lag at which the envelope repeats best, weighted toward
/// [`PRIOR_BPM`], refined between hops. `None` when nothing repeats.
fn period(onset: &[f64]) -> Option<f64> {
    let hops = f64::from(HOPS_PER_SECOND) * 60.0;
    let (shortest, longest) = (count(hops / MAX_BPM), count(hops / MIN_BPM));
    if onset.len() < longest * 4 {
        return None;
    }
    let prior = hops / PRIOR_BPM;
    let weighted = |lag: usize| {
        let pairs = onset.len() - lag;
        let repeat = onset[..pairs]
            .iter()
            .zip(&onset[lag..])
            .map(|(a, b)| a * b)
            .sum::<f64>()
            / float(pairs);
        let octaves = ln_det(float(lag) / prior) / std::f64::consts::LN_2 / PRIOR_OCTAVES;
        repeat * exp_det(-0.5 * octaves * octaves)
    };
    // One lag either side, so the best one can be refined between its neighbours.
    let first = shortest - 1;
    let scores: Vec<f64> = (first..=longest + 1).map(weighted).collect();
    let best = (1..scores.len() - 1).max_by(|&a, &b| scores[a].total_cmp(&scores[b]))?;
    if scores[best] <= 0.0 {
        return None;
    }
    let (before, at, after) = (scores[best - 1], scores[best], scores[best + 1]);
    let bend = before - 2.0 * at + after;
    let shift = if bend < 0.0 {
        (0.5 * (before - after) / bend).clamp(-0.5, 0.5)
    } else {
        0.0
    };
    Some(float(first + best) + shift)
}

/// The hops the beats fall on: the chain of strong onsets, each about `period` after the one
/// before, that scores best, ending in the track's last period.
fn place(onset: &[f64], period: f64) -> Vec<usize> {
    let (nearest, farthest) = (count(period / 2.0).max(1), count(period * 2.0));
    let penalty: Vec<f64> = (0..=farthest)
        .map(|gap| {
            let drift = ln_det(float(gap.max(1)) / period);
            -TIGHTNESS * drift * drift
        })
        .collect();
    let mut score = vec![0.0_f64; onset.len()];
    let mut before: Vec<Option<usize>> = vec![None; onset.len()];
    for t in 0..onset.len() {
        let mut best: Option<(f64, usize)> = None;
        for gap in nearest..=farthest.min(t) {
            let candidate = score[t - gap] + penalty[gap];
            if best.is_none_or(|(value, _)| candidate > value) {
                best = Some((candidate, t - gap));
            }
        }
        score[t] = onset[t] + best.map_or(0.0, |(value, _)| value);
        before[t] = best.map(|(_, from)| from);
    }
    let tail = onset.len().saturating_sub(count(period));
    let Some(mut t) = (tail..onset.len()).max_by(|&a, &b| score[a].total_cmp(&score[b])) else {
        return Vec::new();
    };
    let mut beats = vec![t];
    while let Some(from) = before[t] {
        beats.push(from);
        t = from;
    }
    beats.reverse();
    beats
}

/// The beats in `samples`, mono at `rate` Hz. `None` for a track shorter than
/// [`MIN_TRACK_MS`], a silent one, or one with no steady pulse.
pub fn detect(samples: &[f32], rate: u32) -> Option<Beats> {
    if rate < HOPS_PER_SECOND
        || u64::try_from(samples.len()).ok()? * 1_000 < u64::from(MIN_TRACK_MS) * u64::from(rate)
    {
        return None;
    }
    let onset = onset_envelope(samples, rate);
    let period = period(&onset)?;
    let times_ms = place(&onset, period)
        .into_iter()
        .map(|hop| u32::try_from(hop).map_or(u32::MAX, |hop| hop.saturating_mul(HOP_MS)))
        .collect();
    Some(Beats {
        bpm: f64::from(HOPS_PER_SECOND) * 60.0 / period,
        times_ms,
    })
}

/// The samples of a 16-bit PCM WAV, mixed to mono, and its rate. `None` for anything else.
pub fn wav_samples(bytes: &[u8]) -> Option<(Vec<f32>, u32)> {
    if bytes.len() < 12 || &bytes[0..4] != b"RIFF" || &bytes[8..12] != b"WAVE" {
        return None;
    }
    let word = |at: usize| Some(u16::from_le_bytes(bytes.get(at..at + 2)?.try_into().ok()?));
    let long = |at: usize| Some(u32::from_le_bytes(bytes.get(at..at + 4)?.try_into().ok()?));
    let mut at = 12;
    let mut format: Option<(usize, u32)> = None;
    while at + 8 <= bytes.len() {
        let size = usize::try_from(long(at + 4)?).ok()?;
        let body = at + 8;
        match &bytes[at..at + 4] {
            b"fmt " => {
                let (encoding, channels) = (word(body)?, word(body + 2)?);
                let (rate, bits) = (long(body + 4)?, word(body + 14)?);
                if encoding != 1 || bits != 16 || channels == 0 {
                    return None;
                }
                format = Some((usize::from(channels), rate));
            }
            b"data" => {
                let (channels, rate) = format?;
                // ffmpeg writing to a pipe leaves the size unset; the file's length is the truth.
                let end = if size == 0 || size == usize::try_from(u32::MAX).ok()? {
                    bytes.len()
                } else {
                    body.saturating_add(size).min(bytes.len())
                };
                let samples = bytes[body..end]
                    .chunks_exact(2 * channels)
                    .map(|frame| {
                        let sum: f32 = frame
                            .as_chunks::<2>()
                            .0
                            .iter()
                            .map(|pair| f32::from(i16::from_le_bytes(*pair)))
                            .sum();
                        sum / (32_768.0 * f32::from(u16::try_from(channels).unwrap_or(1)))
                    })
                    .collect();
                return Some((samples, rate));
            }
            _ => {}
        }
        at = body.checked_add(size)?.checked_add(size % 2)?;
    }
    None
}

/// How long each clip of a join plays, from its start, so that every cut lands on a beat. Each
/// clip ends on the last beat it reaches, counted from where the clip before it ended, and
/// plays at least [`MIN_SHOT_MS`]; a clip that reaches no beat plays whole. `beats_ms` is in
/// order.
pub fn cut_lengths(clips_ms: &[u32], beats_ms: &[u32]) -> Vec<u32> {
    let mut at = 0_u32;
    clips_ms
        .iter()
        .map(|&length| {
            let end = at.saturating_add(length);
            let reached = beats_ms.partition_point(|&beat| beat <= end);
            let play = reached
                .checked_sub(1)
                .map(|index| beats_ms[index])
                .filter(|&beat| beat >= at.saturating_add(MIN_SHOT_MS))
                .map_or(length, |beat| beat - at);
            at = at.saturating_add(play);
            play
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: u32 = 24_000;

    /// `seconds` of a kick on every beat at `bpm`, with a quieter hat on each off-beat and a
    /// low hum under both, starting `offset_ms` in.
    fn groove(bpm: f64, seconds: u32, offset_ms: u32) -> Vec<f32> {
        let total = usize::try_from(RATE * seconds).expect("fits");
        let mut samples = vec![0.0_f32; total];
        let beat = 60.0 / bpm * f64::from(RATE);
        let offset = f64::from(offset_ms) / 1_000.0 * f64::from(RATE);
        for (index, sample) in samples.iter_mut().enumerate() {
            // A deterministic hum: a triangle wave at 110 Hz.
            let phase = f32::from(u8::try_from(index % 218).expect("under 218")) / 218.0;
            *sample = 0.02 * (2.0 * (2.0 * phase - 1.0).abs() - 1.0);
        }
        let mut hit = |at: f64, gain: f32, period: usize| {
            let start = count(at);
            for step in 0..2_400 {
                let Some(sample) = samples.get_mut(start + step) else {
                    return;
                };
                let decay = 1.0 - f32::from(u16::try_from(step).expect("under 2,400")) / 2_400.0;
                // A square wave at the given period, decaying.
                let sign = if (step / period).is_multiple_of(2) {
                    1.0
                } else {
                    -1.0
                };
                *sample += gain * decay * decay * sign;
            }
        };
        let mut at = offset;
        while at < float(total) {
            hit(at, 0.8, 120);
            hit(at + beat / 2.0, 0.25, 3);
            at += beat;
        }
        samples
    }

    #[test]
    fn a_steady_groove_gives_its_tempo_and_beats() {
        for bpm in [90.0, 120.0, 128.0, 150.0] {
            let found = detect(&groove(bpm, 20, 300), RATE).expect("beats");
            assert!(
                (found.bpm - bpm).abs() < 2.0,
                "{bpm} BPM read as {}",
                found.bpm
            );
            let period_ms = 60_000.0 / bpm;
            for (index, &time) in found.times_ms.iter().enumerate().skip(1) {
                let expected = 300.0 + period_ms * ((f64::from(time) - 300.0) / period_ms).round();
                assert!(
                    (f64::from(time) - expected).abs() <= 25.0,
                    "beat {index} at {time} ms, expected near {expected} at {bpm} BPM"
                );
            }
            let beats_expected = 20.0 * bpm / 60.0;
            assert!(
                float(found.times_ms.len()) > beats_expected * 0.9,
                "{} beats at {bpm} BPM",
                found.times_ms.len()
            );
        }
    }

    #[test]
    fn silence_and_short_tracks_have_no_beats() {
        assert_eq!(detect(&vec![0.0; 24_000 * 10], RATE), None);
        assert_eq!(detect(&groove(120.0, 3, 0), RATE), None);
        assert_eq!(detect(&[], RATE), None);
    }

    #[test]
    fn every_cut_lands_on_the_last_beat_a_clip_reaches() {
        let beats: Vec<u32> = (0..40).map(|n| 250 + n * 500).collect();
        // 5.0 s ends on 4750; 4.2 s from there reaches 8950, so ends on 8750; 0.3 s reaches no
        // beat at least 400 ms on, so plays whole; the last ends on 13250.
        assert_eq!(
            cut_lengths(&[5_000, 4_200, 300, 4_600], &beats),
            [4_750, 4_000, 300, 4_200]
        );
        let ends: Vec<u32> = cut_lengths(&[5_000, 4_200, 4_600], &beats)
            .iter()
            .scan(0, |at, play| {
                *at += play;
                Some(*at)
            })
            .collect();
        assert!(ends.iter().all(|end| beats.contains(end)), "{ends:?}");
    }

    #[test]
    fn with_no_beats_every_clip_plays_whole() {
        assert_eq!(cut_lengths(&[3_000, 2_000], &[]), [3_000, 2_000]);
    }

    #[test]
    fn a_wav_reads_as_mono_samples() {
        let mut wav = Vec::new();
        wav.extend_from_slice(b"RIFF\0\0\0\0WAVEfmt ");
        wav.extend_from_slice(&16_u32.to_le_bytes());
        wav.extend_from_slice(&1_u16.to_le_bytes());
        wav.extend_from_slice(&2_u16.to_le_bytes());
        wav.extend_from_slice(&RATE.to_le_bytes());
        wav.extend_from_slice(&(RATE * 4).to_le_bytes());
        wav.extend_from_slice(&4_u16.to_le_bytes());
        wav.extend_from_slice(&16_u16.to_le_bytes());
        wav.extend_from_slice(b"data");
        wav.extend_from_slice(&8_u32.to_le_bytes());
        for value in [16_384_i16, 0, -32_768, -32_768] {
            wav.extend_from_slice(&value.to_le_bytes());
        }
        let (samples, rate) = wav_samples(&wav).expect("a wav");
        assert_eq!(rate, RATE);
        assert_eq!(samples, [0.25, -1.0]);
        assert_eq!(wav_samples(b"not a wav at all"), None);
    }
}
