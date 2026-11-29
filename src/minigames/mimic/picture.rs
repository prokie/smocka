//! Mimic's picture of a sound: a row of bars, one per [`BAR_SECS`] slice of time, each as tall as
//! the sound is loud then. The clip's bars are drawn faint, an attempt's over them in its
//! player's colour, and a playhead shows where the sound has got to. Drawn into an RGBA image.

use super::audio::{HIGH_PASS_HZ, HighPass, VoiceClip};

/// The picture's width in pixels.
pub const PANEL_WIDTH: u32 = 480;
/// The picture's height in pixels.
pub const PANEL_HEIGHT: u32 = 110;
/// How much time each bar stands for, in seconds.
pub const BAR_SECS: f32 = 0.05;
/// Bars are as tall as a slice's level (RMS, relative to the loudest slice's) to this power:
/// under 1 lifts quiet slices a little, so they still show.
const CURVE: f32 = 0.7;
/// Slices quieter than this RMS level outright (about -46 dB) count as silence and are left off
/// the waveform.
const MIN_BAR_LEVEL: f32 = 0.005;
/// Slices quieter than this share of the loudest slice (about -28 dB) count as silence.
const BAR_NOISE_FLOOR_RATIO: f32 = 0.04;
/// When the loudest slice is at least this many times louder than the quietest 15% of slices,
/// treat those quiet slices as a background noise floor and gate above them.
const BAR_DYNAMIC_RANGE_RATIO: f32 = 5.0;
const BAR_FLOOR_MARGIN_RATIO: f32 = 2.5;
const BAR_MAX_CUTOFF_RATIO: f32 = 0.25;
/// Space left above and below the tallest bar, in pixels.
const MARGIN: f32 = 8.0;
/// The share of its slot a clip's bar fills; the rest is the gap to the next.
const CLIP_BAR_WIDTH: f32 = 0.8;
/// The share of its slot an attempt's bar fills, narrower so the clip's shows around it.
const ATTEMPT_BAR_WIDTH: f32 = 0.45;

const BACKGROUND: [u8; 3] = [16, 12, 30];
const BASELINE: [u8; 3] = [60, 52, 90];
/// The colour a clip's bars are drawn in.
pub const CLIP_COLOR: [u8; 3] = [200, 196, 230];
const PLAYHEAD_COLOR: [u8; 3] = [255, 255, 255];

/// A sound as bars: how loud each [`BAR_SECS`] slice of it is, from 0 to 1 (its loudest).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Bars(pub Vec<f32>);

impl Bars {
    /// `clip` as bars.
    pub fn of(clip: &VoiceClip) -> Self {
        let mut live = LiveBars::new(clip.rate);
        live.push(&clip.samples);
        live.finish()
    }

    /// The bars for slices with RMS levels `levels`, each relative to the loudest, with quiet and
    /// background-noise slices zeroed out so they don't draw stray dots.
    fn from_levels(levels: &[f32]) -> Self {
        let loudest = levels.iter().copied().fold(0.0f32, f32::max);
        if loudest < MIN_BAR_LEVEL {
            return Self(vec![0.0; levels.len()]);
        }
        let mut cutoff = (loudest * BAR_NOISE_FLOOR_RATIO).max(MIN_BAR_LEVEL);
        if !levels.is_empty() {
            let mut sorted = levels.to_vec();
            sorted.sort_by(f32::total_cmp);
            let floor = sorted[sorted.len() * 15 / 100];
            if floor > 0.0 && loudest >= floor * BAR_DYNAMIC_RANGE_RATIO {
                cutoff = cutoff
                    .max((floor * BAR_FLOOR_MARGIN_RATIO).min(loudest * BAR_MAX_CUTOFF_RATIO));
            }
        }
        let span = (loudest - cutoff).max(f32::EPSILON);
        Self(
            levels
                .iter()
                .map(|&level| {
                    if level <= cutoff {
                        0.0
                    } else {
                        ((level - cutoff) / span).clamp(0.0, 1.0).powf(CURVE)
                    }
                })
                .collect(),
        )
    }
}

/// A recording turned into [`Bars`] as it comes in, a few samples at a time.
#[derive(Debug, Clone)]
pub struct LiveBars {
    rate: u32,
    /// High-pass filter removing DC offset and sub-vocal rumble as samples arrive.
    high_pass: HighPass,
    /// Samples pushed so far.
    len: usize,
    /// The RMS level of each slice finished so far.
    levels: Vec<f32>,
    /// The slice being filled: its sum of squares, and how many samples are in it.
    sum: f32,
    count: usize,
}

impl LiveBars {
    /// Ready for samples at `rate` a second.
    pub fn new(rate: u32) -> Self {
        let rate = rate.max(1);
        Self {
            rate,
            high_pass: HighPass::new(rate, HIGH_PASS_HZ),
            len: 0,
            levels: Vec::new(),
            sum: 0.0,
            count: 0,
        }
    }

    /// The recording's sample rate.
    pub fn rate(&self) -> u32 {
        self.rate
    }

    /// How many samples have been pushed.
    pub fn len(&self) -> usize {
        self.len
    }

    /// Whether nothing has been pushed yet.
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// Add the next `samples`.
    pub fn push(&mut self, samples: &[f32]) {
        let slice = ((self.rate as f32 * BAR_SECS) as usize).max(1);
        for &sample in samples {
            let filtered = self.high_pass.step(sample);
            self.sum += filtered * filtered;
            self.count += 1;
            if self.count == slice {
                self.levels.push(rms(self.sum, self.count));
                (self.sum, self.count) = (0.0, 0);
            }
        }
        self.len += samples.len();
    }

    /// The bars of the slices finished so far.
    pub fn bars(&self) -> Bars {
        Bars::from_levels(&self.levels)
    }

    /// The bars of everything pushed, the last slice too even if it's short.
    pub fn finish(mut self) -> Bars {
        if self.count > 0 {
            self.levels.push(rms(self.sum, self.count));
        }
        Bars::from_levels(&self.levels)
    }
}

/// The RMS level of `count` samples whose squares add up to `sum`.
fn rms(sum: f32, count: usize) -> f32 {
    (sum / count as f32).sqrt()
}

/// Bars to draw.
#[derive(Debug, Clone, Copy)]
pub struct Layer<'a> {
    pub bars: &'a Bars,
    /// When the first bar starts, in seconds from the left edge.
    pub start: f32,
    pub color: [u8; 3],
    /// How many bars to draw, from the first: fewer while a sound is still playing.
    pub count: usize,
    /// Whether these are a clip's bars (wide and faint) or an attempt's (narrow and solid).
    pub clip: bool,
}

/// Draw `layers` in order into `pixels` ([`PANEL_WIDTH`] × [`PANEL_HEIGHT`] RGBA, top row
/// first), across `span` seconds, with a playhead at `playhead` seconds if given.
pub fn draw(layers: &[Layer], span: f32, playhead: Option<f32>, pixels: &mut [u8]) {
    let mut canvas = Canvas(pixels);
    canvas.fill(BACKGROUND);
    let middle = PANEL_HEIGHT as f32 / 2.0;
    canvas.rect(
        0.0,
        PANEL_WIDTH as f32,
        middle - 0.5,
        middle + 0.5,
        BASELINE,
        1.0,
    );
    let x_of = |secs: f32| secs / span.max(f32::EPSILON) * PANEL_WIDTH as f32;
    let slot = x_of(BAR_SECS);
    for layer in layers {
        let (width, alpha) = if layer.clip {
            (CLIP_BAR_WIDTH, 0.55)
        } else {
            (ATTEMPT_BAR_WIDTH, 1.0)
        };
        for (i, &height) in layer.bars.0.iter().take(layer.count).enumerate() {
            if height <= 0.0 {
                continue;
            }
            let centre = x_of(layer.start + (i as f32 + 0.5) * BAR_SECS);
            let half_width = (slot * width / 2.0).max(0.75);
            let half_height = (height * (middle - MARGIN)).max(1.0);
            canvas.rect(
                centre - half_width,
                centre + half_width,
                middle - half_height,
                middle + half_height,
                layer.color,
                alpha,
            );
        }
    }
    if let Some(secs) = playhead {
        let x = x_of(secs);
        canvas.rect(
            x - 1.0,
            x + 1.0,
            0.0,
            PANEL_HEIGHT as f32,
            PLAYHEAD_COLOR,
            0.8,
        );
    }
}

/// A [`PANEL_WIDTH`] × [`PANEL_HEIGHT`] RGBA image to draw on.
struct Canvas<'a>(&'a mut [u8]);

impl Canvas<'_> {
    fn fill(&mut self, color: [u8; 3]) {
        for pixel in self.0.as_chunks_mut::<4>().0 {
            *pixel = [color[0], color[1], color[2], 255];
        }
    }

    /// Fill the pixels from `left` to `right` and `top` to `bottom` with `color`, `alpha` of the
    /// way over what's there.
    fn rect(&mut self, left: f32, right: f32, top: f32, bottom: f32, color: [u8; 3], alpha: f32) {
        let x0 = left.round().max(0.0) as u32;
        let x1 = (right.round().max(0.0) as u32).min(PANEL_WIDTH);
        let y0 = top.round().max(0.0) as u32;
        let y1 = (bottom.round().max(0.0) as u32).min(PANEL_HEIGHT);
        for y in y0..y1 {
            for x in x0..x1 {
                let i = ((y * PANEL_WIDTH + x) * 4) as usize;
                for (c, &value) in color.iter().enumerate() {
                    let old = f32::from(self.0[i + c]);
                    self.0[i + c] = (old + (f32::from(value) - old) * alpha).round() as u8;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::f32::consts::TAU;

    use super::{BAR_SECS, Bars, Layer, LiveBars, PANEL_HEIGHT, PANEL_WIDTH, draw};
    use crate::minigames::mimic::audio::VoiceClip;

    const RATE: u32 = 8_000;

    /// A tone `secs` long, then as long again of silence.
    fn beep(secs: f32) -> VoiceClip {
        let len = (secs * RATE as f32) as usize;
        let mut samples: Vec<f32> = (0..len)
            .map(|i| 0.5 * (TAU * 300.0 * i as f32 / RATE as f32).sin())
            .collect();
        samples.extend(std::iter::repeat_n(0.0, len));
        VoiceClip {
            rate: RATE,
            samples,
        }
    }

    #[test]
    fn bars_are_tall_where_the_sound_is_loud() {
        let bars = Bars::of(&beep(0.5));
        assert_eq!(bars.0.len(), (1.0 / BAR_SECS).round() as usize);
        assert!(bars.0[..10].iter().all(|&h| h > 0.95));
        assert!(bars.0[10..].iter().all(|&h| h < 0.05));
    }

    #[test]
    fn bars_made_as_a_recording_comes_in_match_bars_made_at_the_end() {
        let clip = beep(0.4);
        let mut live = LiveBars::new(RATE);
        for chunk in clip.samples.chunks(333) {
            live.push(chunk);
        }
        assert_eq!(live.len(), clip.samples.len());
        assert_eq!(live.finish(), Bars::of(&clip));
    }

    fn pixel(pixels: &[u8], x: u32, y: u32) -> [u8; 3] {
        let i = ((y * PANEL_WIDTH + x) * 4) as usize;
        [pixels[i], pixels[i + 1], pixels[i + 2]]
    }

    #[test]
    fn an_attempt_is_drawn_in_its_colour_as_far_as_it_has_played() {
        let bars = Bars(vec![1.0; 20]);
        let red = [255, 0, 0];
        let mut pixels = vec![0u8; (PANEL_WIDTH * PANEL_HEIGHT * 4) as usize];
        // One second across: each bar's slot is 24 pixels wide.
        let layer = Layer {
            bars: &bars,
            start: 0.0,
            color: red,
            count: 10,
            clip: false,
        };
        draw(&[layer], 1.0, None, &mut pixels);
        let middle = PANEL_HEIGHT / 2;
        assert_eq!(pixel(&pixels, 12, middle), red);
        assert_eq!(pixel(&pixels, 9 * 24 + 12, middle), red);
        // The 11th bar hasn't played yet.
        assert_ne!(pixel(&pixels, 10 * 24 + 12, middle), red);
    }

    #[test]
    fn silent_and_noise_floor_slices_leave_the_baseline_clean() {
        let mut clip = beep(0.5);
        // Add a DC offset and quiet room noise across the whole clip (including the silent half).
        for (i, sample) in clip.samples.iter_mut().enumerate() {
            let hiss = if i % 2 == 0 { 0.012 } else { -0.012 };
            *sample += 0.05 + hiss;
        }
        let bars = Bars::of(&clip);
        assert!(bars.0[..10].iter().all(|&h| h > 0.8), "{:?}", bars.0);
        assert!(bars.0[11..].iter().all(|&h| h == 0.0), "{:?}", bars.0);

        let red = [255, 0, 0];
        let mut pixels = vec![0u8; (PANEL_WIDTH * PANEL_HEIGHT * 4) as usize];
        let layer = Layer {
            bars: &bars,
            start: 0.0,
            color: red,
            count: usize::MAX,
            clip: false,
        };
        draw(&[layer], 1.0, None, &mut pixels);
        let middle = PANEL_HEIGHT / 2;
        // Active slice draws in red; trailing quiet slice draws no red dot at all.
        assert_eq!(pixel(&pixels, 5 * 24 + 12, middle), red);
        assert_ne!(pixel(&pixels, 15 * 24 + 12, middle), red);
    }
}
