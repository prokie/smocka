//! How close an attempt sounds to the clip.
//!
//! Both are cut into short overlapping frames, and each frame is described by three things a
//! voice can copy from any sound: how loud it is (relative to the loudest frame), its pitch if it
//! has one (relative to the sound's own middle pitch, so a deep voice copying a high whistle isn't
//! marked down for being lower), and how bright or hissy it is (zero crossings). Silence before
//! and after is cut off, so starting late doesn't matter.
//!
//! The attempt's frames are then lined up with the clip's by dynamic time warping, which lets an
//! attempt be a little faster or slower in places, and the [`Similarity`] scores how well the
//! lined-up frames agree: pitch, rhythm (loudness over time), tone (brightness) and length.

use serde::{Deserialize, Serialize};

use super::audio::{HIGH_PASS_HZ, HighPass, VoiceClip};

/// The sample rate sounds are analysed at, whatever they were recorded at: plenty for pitch,
/// loudness and brightness. [`HOP`], [`WINDOW`] and [`FULL_BRIGHTNESS`] are measured in it.
const RATE: u32 = 12_000;
/// Samples between the starts of two frames: 15 ms.
const HOP: usize = 180;
/// Samples in a frame: 40 ms, enough for two periods of the lowest pitch.
const WINDOW: usize = 480;
/// The lowest pitch looked for, in Hz.
const MIN_PITCH: f32 = 70.0;
/// The highest pitch looked for, in Hz: high enough for whistling.
const MAX_PITCH: f32 = 2000.0;
/// How clearly a frame must repeat to have a pitch: YIN's threshold on its normalised
/// difference, lower is stricter.
const YIN_THRESHOLD: f32 = 0.15;
/// Frames quieter than this (dB below full scale) are silence, whatever else is in the sound.
const SILENCE_DB: f32 = -50.0;
/// Frames this far below the loudest are silence too, for cutting it off before and after.
const ACTIVE_RANGE_DB: f32 = 26.0;
/// If the quietest part of the recording is at least this many dB below the peak, treat it as a
/// background noise floor and gate [`NOISE_FLOOR_MARGIN_DB`] above it (up to
/// [`MIN_SPEECH_MARGIN_DB`] below the peak).
const NOISE_FLOOR_DYNAMIC_RANGE_DB: f32 = 15.0;
const NOISE_FLOOR_MARGIN_DB: f32 = 8.0;
const MIN_SPEECH_MARGIN_DB: f32 = 12.0;
/// Consecutive active frames required at the start and end of a sound, so a short breath pop or
/// key click after a player stops doesn't stretch the trimmed clip. Because [`WINDOW`] (40 ms)
/// overlaps nearly 3 [`HOP`]s (15 ms), a 10–30 ms click lights up 3–4 frames; requiring 6 frames
/// demands at least ~35 ms of real sound.
const MIN_ACTIVE_RUN: usize = 6;
/// The loudness range frames are compared over, below the loudest frame.
const LOUDNESS_RANGE_DB: f32 = 40.0;
/// Zero crossings per sample that count as fully bright (white noise has about 0.4 with
/// [`CROSSING_SWING`]).
const FULL_BRIGHTNESS: f32 = 0.4;
/// How far past zero (as a share of the frame's RMS level) the signal must swing for a zero
/// crossing to count, so faint noise (such as from encoding an attempt) doesn't make a smooth
/// sound look hissy.
const CROSSING_SWING: f32 = 0.2;

/// How far the warping may stray from a straight line, as a share of the longer sound.
const BAND: f32 = 0.3;
/// Semitones apart at which two pitches count as nothing alike.
const PITCH_TOLERANCE: f32 = 4.0;
/// Average loudness difference (0 to 1) that scores no rhythm at all.
const RHYTHM_TOLERANCE: f32 = 0.35;
/// Average brightness difference (0 to 1) that scores no tone at all.
const TONE_TOLERANCE: f32 = 0.3;
/// Below this share of frames with a pitch, a clip counts as noise (a hiss or a rumble): its
/// pitch score is then whether the attempt has no pitch either.
const NOISY_CLIP: f32 = 0.15;
/// How much each part counts towards the score: pitch, rhythm, tone, length. Pitch counts most:
/// any steady sound of about the right length gets rhythm and length nearly right for free.
const WEIGHTS: [f32; 4] = [0.50, 0.20, 0.20, 0.10];
/// The score is the weighted parts raised to this power, which spreads the scores out: a sound
/// that agrees on half of everything scores about 33, not 50.
const SCORE_CURVE: f32 = 1.6;

/// One frame of a sound, as compared.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Frame {
    /// From 0 (silent) to 1 (the sound's loudest frame).
    pub loudness: f32,
    /// In semitones above or below the sound's middle pitch, if this frame has one.
    pub pitch: Option<f32>,
    /// From 0 (smooth, like a hum) to 1 (hissy, like white noise).
    pub brightness: f32,
}

/// How long one frame lasts (and how far apart frames start), in seconds.
const FRAME_SECS: f32 = HOP as f32 / RATE as f32;

/// A sound described as [`Frame`]s, with the silence before and after left out.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Features {
    pub frames: Vec<Frame>,
}

/// One frame of a sound before it's made relative to the rest of the sound.
#[derive(Debug, Clone, Copy, PartialEq)]
struct RawFrame {
    /// How loud it is, in dB below full scale.
    db: f32,
    /// Its pitch in Hz, if it has one.
    hz: Option<f32>,
    /// Zero crossings per sample, counting only swings clearly past zero.
    crossings: f32,
}

impl Features {
    /// Describe `clip`, high-pass filtering out DC offset and sub-vocal rumble first.
    pub fn of(clip: &VoiceClip) -> Self {
        let resampled = clip.resampled(RATE);
        let filtered = HighPass::new(RATE, HIGH_PASS_HZ).filter(&resampled.samples);
        Self::from_raw(&raw_frames(&filtered))
    }

    /// Describe a sound from its [`RawFrame`]s, in order.
    fn from_raw(raw: &[RawFrame]) -> Self {
        let Some(loudest) = raw.iter().map(|frame| frame.db).reduce(f32::max) else {
            return Self::default();
        };
        if loudest < SILENCE_DB {
            return Self::default();
        }
        let threshold = active_threshold(raw, loudest);
        let Some((first, last)) = active_bounds(raw, threshold) else {
            return Self::default();
        };
        let active = &raw[first..=last];

        let semitones =
            |frame: &RawFrame| frame.hz.filter(|_| frame.db >= threshold).map(semitones_of);
        let mut pitches: Vec<f32> = active.iter().filter_map(semitones).collect();
        pitches.sort_by(f32::total_cmp);
        let middle = pitches.get(pitches.len() / 2).copied().unwrap_or(0.0);

        let frames = active
            .iter()
            .map(|frame| Frame {
                loudness: ((frame.db - (loudest - LOUDNESS_RANGE_DB)) / LOUDNESS_RANGE_DB)
                    .clamp(0.0, 1.0),
                pitch: semitones(frame).map(|pitch| pitch - middle),
                brightness: (frame.crossings / FULL_BRIGHTNESS).clamp(0.0, 1.0).sqrt(),
            })
            .collect();
        Self { frames }
    }

    /// Whether there's nothing to compare: no frame louder than silence.
    pub fn is_silent(&self) -> bool {
        self.frames.is_empty()
    }

    /// The share of frames with a pitch, from 0 to 1.
    pub fn voiced(&self) -> f32 {
        if self.frames.is_empty() {
            return 0.0;
        }
        let voiced = self
            .frames
            .iter()
            .filter(|frame| frame.pitch.is_some())
            .count();
        voiced as f32 / self.frames.len() as f32
    }

    /// How long the sound lasts without the silence around it, in seconds.
    pub fn secs(&self) -> f32 {
        self.frames.len() as f32 * FRAME_SECS
    }
}

/// Silence cutoff in dB for trimming leading and trailing quiet from `raw`: at least
/// [`ACTIVE_RANGE_DB`] below `loudest` and [`SILENCE_DB`], raised above the recording's own quiet
/// background floor when it has one.
fn active_threshold(raw: &[RawFrame], loudest: f32) -> f32 {
    let base = (loudest - ACTIVE_RANGE_DB).max(SILENCE_DB);
    let mut sorted: Vec<f32> = raw.iter().map(|frame| frame.db).collect();
    sorted.sort_by(f32::total_cmp);
    let floor = sorted[sorted.len() * 15 / 100];
    if loudest - floor >= NOISE_FLOOR_DYNAMIC_RANGE_DB {
        let gated = (floor + NOISE_FLOOR_MARGIN_DB).min(loudest - MIN_SPEECH_MARGIN_DB);
        base.max(gated)
    } else {
        base
    }
}

/// First and last active frame indexes (inclusive). Prefers runs of at least [`MIN_ACTIVE_RUN`]
/// consecutive active frames so isolated clicks or breaths don't stretch the trimmed clip,
/// falling back to single frames for very short sounds.
fn active_bounds(raw: &[RawFrame], threshold: f32) -> Option<(usize, usize)> {
    let run_start = raw
        .windows(MIN_ACTIVE_RUN)
        .position(|run| run.iter().all(|frame| frame.db >= threshold));
    let run_end = raw
        .windows(MIN_ACTIVE_RUN)
        .rposition(|run| run.iter().all(|frame| frame.db >= threshold))
        .map(|start| start + MIN_ACTIVE_RUN - 1);
    if let (Some(first), Some(last)) = (run_start, run_end) {
        return Some((first, last));
    }
    let first = raw.iter().position(|frame| frame.db >= threshold)?;
    let last = raw.iter().rposition(|frame| frame.db >= threshold)?;
    Some((first, last))
}

/// `hz` in semitones: MIDI note numbers, where 69 is A 440 Hz.
fn semitones_of(hz: f32) -> f32 {
    12.0 * (hz / 440.0).log2() + 69.0
}

fn raw_frames(samples: &[f32]) -> Vec<RawFrame> {
    if samples.len() < WINDOW {
        return Vec::new();
    }
    (0..=(samples.len() - WINDOW) / HOP)
        .map(|index| analyse(&samples[index * HOP..index * HOP + WINDOW]))
        .collect()
}

/// One [`WINDOW`] of samples at [`RATE`], described.
fn analyse(window: &[f32]) -> RawFrame {
    let energy = window.iter().map(|sample| sample * sample).sum::<f32>() / window.len() as f32;
    RawFrame {
        db: 10.0 * (energy + 1e-12).log10(),
        hz: pitch(window),
        crossings: crossings(window, CROSSING_SWING * energy.sqrt()) as f32 / window.len() as f32,
    }
}

/// How many times `window` crosses zero, counting a crossing only once the signal gets more
/// than `swing` past zero on the other side.
fn crossings(window: &[f32], swing: f32) -> usize {
    let mut above: Option<bool> = None;
    let mut count = 0;
    for &sample in window {
        if sample.abs() <= swing {
            continue;
        }
        let now = sample > 0.0;
        if above.is_some_and(|was| was != now) {
            count += 1;
        }
        above = Some(now);
    }
    count
}

/// The pitch of `window` in Hz, if it repeats clearly enough to have one (the YIN method).
fn pitch(window: &[f32]) -> Option<f32> {
    let shortest = (RATE as f32 / MAX_PITCH) as usize;
    let longest = (RATE as f32 / MIN_PITCH) as usize;
    let span = window.len().checked_sub(longest)?;
    let mut normalised = vec![1.0f32; longest + 1];
    let mut running = 0.0f32;
    for lag in 1..=longest {
        let difference: f32 = (0..span)
            .map(|i| {
                let d = window[i] - window[i + lag];
                d * d
            })
            .sum();
        running += difference;
        normalised[lag] = if running > 0.0 {
            difference * lag as f32 / running
        } else {
            1.0
        };
    }
    let mut lag = (shortest..=longest).find(|&lag| normalised[lag] < YIN_THRESHOLD)?;
    while lag < longest && normalised[lag + 1] < normalised[lag] {
        lag += 1;
    }
    // Between samples: the bottom of a parabola through the dip and its neighbours, only when
    // `lag` is a true local minimum (not falling off below `shortest`).
    let exact = if lag > 1 && lag < longest {
        let (a, b, c) = (normalised[lag - 1], normalised[lag], normalised[lag + 1]);
        let curve = a - 2.0 * b + c;
        if a >= b && c >= b && curve > 1e-9 {
            lag as f32 + (0.5 * (a - c) / curve).clamp(-0.5, 0.5)
        } else {
            lag as f32
        }
    } else {
        lag as f32
    };
    Some(RATE as f32 / exact)
}

/// How close an attempt came to the clip. Each part is from 0 to 100.
#[derive(Serialize, Deserialize, Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Similarity {
    /// Overall, from the parts below.
    pub score: u32,
    /// How well the pitch rose and fell with the clip's (or, for a noisy clip, stayed unpitched).
    pub pitch: u8,
    /// How well it got louder and quieter with the clip.
    pub rhythm: u8,
    /// How alike it is in brightness: hissy where the clip hisses, smooth where it hums.
    pub tone: u8,
    /// How close it is to the clip's length.
    pub length: u8,
}

/// How close `attempt` sounds to `target`. Silence scores 0.
pub fn compare(target: &Features, attempt: &Features) -> Similarity {
    if target.is_silent() || attempt.is_silent() {
        return Similarity::default();
    }
    let path = warp(&target.frames, &attempt.frames);
    let noisy = target.voiced() < NOISY_CLIP;

    let mut pitch_sum = 0.0;
    let mut pitch_count = 0usize;
    let mut loudness_diff = 0.0;
    let mut brightness_diff = 0.0;
    for &(i, j) in &path {
        let (a, b) = (target.frames[i], attempt.frames[j]);
        loudness_diff += (a.loudness - b.loudness).abs();
        brightness_diff += (a.brightness - b.brightness).abs();
        if noisy {
            pitch_sum += if a.pitch.is_some() == b.pitch.is_some() {
                if a.pitch.is_none() {
                    // Weight unpitched matches by loudness similarity so flat room noise doesn't
                    // earn full pitch marks against a rhythmic sound like the Cuckoo clock.
                    (1.0 - (a.loudness - b.loudness).abs()).clamp(0.0, 1.0)
                } else {
                    1.0
                }
            } else {
                0.0
            };
            pitch_count += 1;
        } else if let Some(pa) = a.pitch {
            pitch_sum += b
                .pitch
                .map_or(0.0, |pb| 1.0 - ((pa - pb).abs() / PITCH_TOLERANCE).min(1.0));
            pitch_count += 1;
        }
    }
    let steps = path.len().max(1) as f32;
    let pitch = if pitch_count == 0 {
        0.0
    } else {
        pitch_sum / pitch_count as f32
    };
    let rhythm = (1.0 - loudness_diff / steps / RHYTHM_TOLERANCE).clamp(0.0, 1.0);
    let tone = (1.0 - brightness_diff / steps / TONE_TOLERANCE).clamp(0.0, 1.0);
    let (shorter, longer) = {
        let (n, m) = (target.frames.len(), attempt.frames.len());
        (n.min(m) as f32, n.max(m) as f32)
    };
    let length = (shorter / longer).powf(0.75);

    let parts = [pitch, rhythm, tone, length];
    let weighted: f32 = parts.iter().zip(WEIGHTS).map(|(part, w)| part * w).sum();
    let percent = |part: f32| (part * 100.0).round().clamp(0.0, 100.0) as u8;
    Similarity {
        score: (weighted.powf(SCORE_CURVE) * 100.0)
            .round()
            .clamp(0.0, 100.0) as u32,
        pitch: percent(pitch),
        rhythm: percent(rhythm),
        tone: percent(tone),
        length: percent(length),
    }
}

/// How unlike two frames are, from 0 to 1, for lining sounds up.
fn frame_cost(a: Frame, b: Frame) -> f32 {
    let pitch = match (a.pitch, b.pitch) {
        (Some(pa), Some(pb)) => ((pa - pb).abs() / PITCH_TOLERANCE).min(1.0),
        (None, None) => 0.0,
        _ => 1.0,
    };
    ((a.loudness - b.loudness).abs() + 0.8 * pitch + 0.6 * (a.brightness - b.brightness).abs())
        / 2.4
}

/// Line `b`'s frames up with `a`'s (dynamic time warping), as pairs of indexes from the first
/// frames to the last. Each step moves on in one sound or both, and never strays more than
/// [`BAND`] of the longer sound from the straight line between their ends.
fn warp(a: &[Frame], b: &[Frame]) -> Vec<(usize, usize)> {
    let (n, m) = (a.len(), b.len());
    let band = ((n.max(m) as f32 * BAND) as usize).max(n.abs_diff(m)) + 1;
    let diagonal = |i: usize| i * m / n.max(1);
    let mut cost = vec![f32::INFINITY; n * m];
    let at = |i: usize, j: usize| i * m + j;
    for i in 0..n {
        let centre = diagonal(i);
        let from = centre.saturating_sub(band);
        let to = (centre + band).min(m - 1);
        for j in from..=to {
            let best = if i == 0 && j == 0 {
                0.0
            } else {
                let mut best = f32::INFINITY;
                if i > 0 {
                    best = best.min(cost[at(i - 1, j)]);
                }
                if j > 0 {
                    best = best.min(cost[at(i, j - 1)]);
                }
                if i > 0 && j > 0 {
                    best = best.min(cost[at(i - 1, j - 1)]);
                }
                best
            };
            cost[at(i, j)] = best + frame_cost(a[i], b[j]);
        }
    }
    let (mut i, mut j) = (n - 1, m - 1);
    let mut path = vec![(i, j)];
    while i > 0 || j > 0 {
        let mut options = Vec::with_capacity(3);
        if i > 0 && j > 0 {
            options.push((i - 1, j - 1));
        }
        if i > 0 {
            options.push((i - 1, j));
        }
        if j > 0 {
            options.push((i, j - 1));
        }
        (i, j) = options
            .into_iter()
            .min_by(|&(a1, b1), &(a2, b2)| cost[at(a1, b1)].total_cmp(&cost[at(a2, b2)]))
            .expect("at least one step back while not at the start");
        path.push((i, j));
    }
    path.reverse();
    path
}

#[cfg(test)]
mod tests {
    use std::f32::consts::TAU;

    use rand::{RngExt, SeedableRng, rngs::StdRng};

    use super::{Features, compare};
    use crate::minigames::mimic::audio::{EncodedVoice, VoiceClip};

    const RATE: u32 = 44_100;

    /// Notes one after another: (Hz, seconds), with 0 Hz for a rest. Each has a few harmonics
    /// and a quick fade in and out, like a hummed or whistled tune.
    fn tune(notes: &[(f32, f32)]) -> VoiceClip {
        let mut samples = Vec::new();
        let mut phase = 0.0f32;
        for &(hz, secs) in notes {
            let len = (secs * RATE as f32) as usize;
            for i in 0..len {
                let fade = (i.min(len - i) as f32 / (0.02 * RATE as f32)).min(1.0);
                if hz <= 0.0 {
                    samples.push(0.0);
                    continue;
                }
                phase += TAU * hz / RATE as f32;
                let value = phase.sin() + 0.4 * (2.0 * phase).sin() + 0.2 * (3.0 * phase).sin();
                samples.push(0.5 * fade * value);
            }
        }
        VoiceClip {
            rate: RATE,
            samples,
        }
    }

    fn noise(secs: f32, amplitude: f32) -> VoiceClip {
        let mut rng = StdRng::seed_from_u64(7);
        VoiceClip {
            rate: RATE,
            samples: (0..(secs * RATE as f32) as usize)
                .map(|_| amplitude * rng.random_range(-1.0f32..1.0))
                .collect(),
        }
    }

    const MELODY: [(f32, f32); 5] = [
        (440.0, 0.3),
        (0.0, 0.1),
        (554.4, 0.3),
        (0.0, 0.1),
        (659.3, 0.5),
    ];

    fn scaled(notes: &[(f32, f32)], pitch: f32, time: f32) -> Vec<(f32, f32)> {
        notes
            .iter()
            .map(|&(hz, secs)| (hz * pitch, secs * time))
            .collect()
    }

    fn score(target: &VoiceClip, attempt: &VoiceClip) -> u32 {
        compare(&Features::of(target), &Features::of(attempt)).score
    }

    #[test]
    fn a_tune_has_a_pitch_that_follows_its_notes() {
        let features = Features::of(&tune(&[(220.0, 0.3), (440.0, 0.3)]));
        let pitches: Vec<f32> = features.frames.iter().filter_map(|f| f.pitch).collect();
        assert!(pitches.len() > 20);
        // An octave apart, measured from the middle pitch: one end is 0 and the other ±12.
        let low = pitches.iter().copied().fold(f32::INFINITY, f32::min);
        let high = pitches.iter().copied().fold(f32::NEG_INFINITY, f32::max);
        assert!((high - low - 12.0).abs() < 0.5, "{low} to {high}");
    }

    #[test]
    fn silence_has_nothing_to_compare_and_scores_nothing() {
        let silence = VoiceClip {
            rate: RATE,
            samples: vec![0.0; RATE as usize],
        };
        assert!(Features::of(&silence).is_silent());
        assert_eq!(score(&tune(&MELODY), &silence), 0);
        // Quiet room noise (~-54 dB) must not be amplified into a scorable attempt.
        let room_noise = noise(1.5, 0.002);
        let sent_noise = EncodedVoice::encode(&room_noise).decode();
        assert!(Features::of(&sent_noise).is_silent());
        assert_eq!(score(&noise(1.5, 0.4), &sent_noise), 0);
    }

    #[test]
    fn the_same_sound_scores_full_marks() {
        let melody = tune(&MELODY);
        assert!(score(&melody, &melody) >= 98);
        let quiet = VoiceClip {
            samples: melody.samples.iter().map(|s| s * 0.05).collect(),
            ..melody.clone()
        };
        assert!(score(&melody, &quiet) >= 95, "{}", score(&melody, &quiet));
    }

    #[test]
    fn sending_an_attempt_barely_changes_its_score() {
        for clip in [tune(&MELODY), noise(1.0, 0.3)] {
            let sent = EncodedVoice::encode(&clip).decode();
            let s = score(&clip, &sent);
            assert!(s >= 95, "{s}");
        }
    }

    #[test]
    fn starting_late_doesnt_matter() {
        let mut late = vec![(0.0, 0.8)];
        late.extend(MELODY);
        // Not quite full marks: frames fall at slightly different points in the sound.
        let s = score(&tune(&MELODY), &tune(&late));
        assert!(s >= 90, "{s}");
    }

    #[test]
    fn copying_the_tune_an_octave_lower_still_scores_high() {
        let s = score(&tune(&MELODY), &tune(&scaled(&MELODY, 0.5, 1.0)));
        assert!(s >= 85, "{s}");
    }

    #[test]
    fn a_little_slower_still_scores_well() {
        let s = score(&tune(&MELODY), &tune(&scaled(&MELODY, 1.0, 1.25)));
        assert!(s >= 70, "{s}");
    }

    #[test]
    fn the_wrong_tune_scores_lower_than_the_right_one() {
        let right = tune(&MELODY);
        let backwards: Vec<(f32, f32)> = MELODY.iter().rev().copied().collect();
        let wrong = score(&right, &tune(&backwards));
        let close = score(&right, &tune(&scaled(&MELODY, 1.06, 1.1)));
        assert!(wrong + 20 <= close, "wrong {wrong}, close {close}");
    }

    #[test]
    fn hissing_at_a_tune_scores_low() {
        let s = score(&tune(&MELODY), &noise(1.3, 0.4));
        assert!(s <= 35, "{s}");
    }

    #[test]
    fn hissing_at_a_hiss_scores_better_than_humming_at_it() {
        let hiss = noise(1.2, 0.4);
        let other_hiss = VoiceClip {
            samples: noise(1.3, 0.3).samples.into_iter().rev().collect(),
            rate: hiss.rate,
        };
        let hum = tune(&[(200.0, 1.2)]);
        let hissed = score(&hiss, &other_hiss);
        let hummed = score(&hiss, &hum);
        assert!(hissed >= 70, "{hissed}");
        assert!(hissed >= hummed + 30, "hissed {hissed}, hummed {hummed}");
    }

    #[test]
    fn a_much_shorter_attempt_loses_marks_for_length() {
        let full = compare(
            &Features::of(&tune(&[(300.0, 2.0)])),
            &Features::of(&tune(&[(300.0, 0.5)])),
        );
        assert!(full.length < 50, "{full:?}");
    }

    #[test]
    fn tones_above_the_highest_pitch_never_produce_nan() {
        // Above MAX_PITCH (2000 Hz): the YIN dip falls below `shortest`, so `lag == shortest`
        // isn't a local minimum and must not extrapolate a negative or NaN pitch.
        for hz in [2200.0, 2400.0, 3000.0] {
            let high = tune(&[(hz, 0.4)]);
            let features = Features::of(&high);
            assert!(!features.is_silent());
            for frame in &features.frames {
                if let Some(pitch) = frame.pitch {
                    assert!(pitch.is_finite(), "non-finite pitch {pitch} for {hz} Hz");
                }
            }
            let result = compare(&Features::of(&tune(&MELODY)), &features);
            assert!(result.score <= 100);
        }
    }

    #[test]
    fn background_noise_and_low_rumble_around_an_attempt_dont_hurt_its_score() {
        let target = tune(&MELODY);
        let mut padded = vec![(0.0, 0.7)];
        padded.extend(MELODY);
        padded.push((0.0, 1.0));
        let mut noisy = tune(&padded);
        let mut rng = StdRng::seed_from_u64(42);
        for (i, sample) in noisy.samples.iter_mut().enumerate() {
            let t = i as f32 / RATE as f32;
            // DC offset + 30 Hz fan/desk rumble + steady -28 dB room hiss.
            let rumble = 0.04 + 0.04 * (TAU * 30.0 * t).sin();
            let hiss = 0.025 * rng.random_range(-1.0f32..1.0);
            *sample = (*sample + rumble + hiss).clamp(-1.0, 1.0);
        }

        let target_features = Features::of(&target);
        let noisy_features = Features::of(&noisy);
        assert!(
            (noisy_features.secs() - target_features.secs()).abs() < 0.2,
            "expected trimmed length near {:.2}s, got {:.2}s",
            target_features.secs(),
            noisy_features.secs()
        );
        let result = compare(&target_features, &noisy_features);
        assert!(result.score >= 80, "{result:?}");
    }

    #[test]
    fn an_isolated_trailing_click_doesnt_stretch_the_trimmed_sound() {
        let target = tune(&MELODY);
        let mut padded = MELODY.to_vec();
        padded.push((0.0, 1.2));
        let mut with_click = tune(&padded);
        // Drop a short 10 ms key-click / breath pop near the end of the trailing silence.
        let click_at = with_click.samples.len() - (0.2 * RATE as f32) as usize;
        let click_len = (0.01 * RATE as f32) as usize;
        for i in 0..click_len {
            with_click.samples[click_at + i] = 0.4 * (TAU * 600.0 * i as f32 / RATE as f32).sin();
        }

        let target_features = Features::of(&target);
        let click_features = Features::of(&with_click);
        assert!(
            (click_features.secs() - target_features.secs()).abs() < 0.15,
            "trailing click stretched sound from {:.2}s to {:.2}s",
            target_features.secs(),
            click_features.secs()
        );
        let result = compare(&target_features, &click_features);
        assert!(result.score >= 85, "{result:?}");
    }
}
