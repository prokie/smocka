//! Changing a sound's sample rate with a windowed-sinc low-pass filter, so going down doesn't
//! fold the frequencies the lower rate can't hold back into the sound as noise, and going up
//! doesn't leave mirror images of the sound above it. (Averaging samples going down, and drawing
//! straight lines between them going up, left voices sounding like they were in a jar.)

use std::f64::consts::PI;
use std::sync::OnceLock;

/// Zero crossings of the filter's sinc on each side of its middle. More makes the cutoff
/// sharper and takes longer: 24 makes it about a fifth of the lower rate's top frequency wide.
const ZEROS: usize = 24;
/// The middle of the cutoff, as a share of the lower rate's top frequency (half the rate).
/// Frequencies below about 80% of the top pass untouched, and from the top on they're gone, so
/// nothing folds back.
const CUTOFF: f64 = 0.9;
/// The shape of the Kaiser window that ends the sinc: 8 takes what's above the cutoff down by
/// about 80 dB.
const KAISER_BETA: f64 = 8.0;
/// Points of the filter worked out in advance for each sample of the lower rate. Between them
/// it's read in straight lines.
const STEPS: usize = 512;

/// `samples` at `from` samples per second, at `to` instead: as many seconds long, rounded down.
/// Outside the clip counts as silence. Nothing comes out if either rate is zero.
pub(super) fn resample(samples: &[f32], from: u32, to: u32) -> Vec<f32> {
    if from == 0 || to == 0 {
        return Vec::new();
    }
    if samples.is_empty() || from == to {
        return samples.to_vec();
    }
    let kernel = kernel();
    // Input samples per output sample, and per sample of the lower rate, which the filter
    // is measured in.
    let step = f64::from(from) / f64::from(to);
    let scale = step.max(1.0);
    let reach = ZEROS as f64 / CUTOFF * scale;
    let points_per_sample = STEPS as f64 / scale;
    // Going down, the filter is spread over more input samples, so each counts for less.
    let gain = (1.0 / scale) as f32;
    let len = (samples.len() as f64 / step).floor() as usize;
    let last_sample = samples.len() - 1;
    (0..len)
        .map(|i| {
            let middle = i as f64 * step;
            let first = (middle - reach).ceil().max(0.0) as usize;
            let last = ((middle + reach).floor() as usize).min(last_sample);
            let mut sum = 0.0f32;
            for (offset, &sample) in samples[first..=last].iter().enumerate() {
                let point = (middle - (first + offset) as f64).abs() * points_per_sample;
                let index = point as usize;
                let fraction = (point - index as f64) as f32;
                let (a, b) = (kernel[index], kernel[index + 1]);
                sum += sample * (a + (b - a) * fraction);
            }
            sum * gain
        })
        .collect()
}

/// The filter's right half, from its middle to where the window ends, [`STEPS`] points to a
/// sample of the lower rate. It's symmetric, so the left half reads the same.
fn kernel() -> &'static [f32] {
    static KERNEL: OnceLock<Vec<f32>> = OnceLock::new();
    KERNEL.get_or_init(|| {
        let half_width = ZEROS as f64 / CUTOFF;
        // Two points past the end, so reading between points never runs off it.
        let len = (half_width * STEPS as f64).ceil() as usize + 2;
        let window_norm = bessel_i0(KAISER_BETA);
        (0..len)
            .map(|i| {
                let at = i as f64 / STEPS as f64;
                if at >= half_width {
                    return 0.0;
                }
                let x = PI * CUTOFF * at;
                let sinc = if i == 0 { 1.0 } else { x.sin() / x };
                let edge = at / half_width;
                let window = bessel_i0(KAISER_BETA * (1.0 - edge * edge).sqrt()) / window_norm;
                (CUTOFF * sinc * window) as f32
            })
            .collect()
    })
}

/// The modified Bessel function of the first kind, order zero, which shapes the Kaiser window.
fn bessel_i0(x: f64) -> f64 {
    let quarter_square = x * x / 4.0;
    let (mut sum, mut term, mut k) = (1.0, 1.0, 1.0);
    while term > sum * 1e-12 {
        term *= quarter_square / (k * k);
        sum += term;
        k += 1.0;
    }
    sum
}

#[cfg(test)]
mod tests {
    use std::f64::consts::TAU;

    use super::resample;

    fn sine(rate: u32, hz: f64, secs: f64) -> Vec<f32> {
        (0..(f64::from(rate) * secs) as usize)
            .map(|i| (0.5 * (TAU * hz * i as f64 / f64::from(rate)).sin()) as f32)
            .collect()
    }

    /// How loud `hz` is in `samples` (leaving out the first and last 1000, where the filter
    /// reaches past the clip), in dB relative to a sine of amplitude 0.5.
    fn level_db(samples: &[f32], rate: u32, hz: f64) -> f64 {
        let samples = &samples[1000..samples.len() - 1000];
        let w = TAU * hz / f64::from(rate);
        let (mut re, mut im) = (0.0, 0.0);
        for (i, &sample) in samples.iter().enumerate() {
            re += f64::from(sample) * (w * i as f64).cos();
            im += f64::from(sample) * (w * i as f64).sin();
        }
        let amplitude = 2.0 * re.hypot(im) / samples.len() as f64;
        20.0 * (amplitude / 0.5).max(1e-12).log10()
    }

    #[test]
    fn going_down_keeps_the_length_and_what_the_lower_rate_can_hold() {
        for (from, to) in [(48_000, 24_000), (44_100, 24_000), (48_000, 12_000)] {
            let out = resample(&sine(from, 1000.0, 1.0), from, to);
            assert_eq!(out.len(), to as usize);
            let level = level_db(&out, to, 1000.0);
            assert!(level.abs() < 0.1, "{from} -> {to}: 1 kHz at {level:.2} dB");
        }
        let out = resample(&sine(48_000, 9000.0, 1.0), 48_000, 24_000);
        let level = level_db(&out, 24_000, 9000.0);
        assert!(level.abs() < 0.1, "9 kHz at {level:.2} dB");
    }

    #[test]
    fn going_down_leaves_no_noise_from_frequencies_too_high_to_keep() {
        // 13 kHz is above what 24 kHz can hold: averaging folded it back as 11 kHz.
        for from in [48_000, 44_100] {
            let out = resample(&sine(from, 13_000.0, 1.0), from, 24_000);
            let folded = level_db(&out, 24_000, 11_000.0);
            assert!(folded < -60.0, "{from}: folded back at {folded:.1} dB");
        }
    }

    #[test]
    fn going_up_leaves_no_mirror_image_above_the_sound() {
        let out = resample(&sine(24_000, 5000.0, 1.0), 24_000, 48_000);
        assert_eq!(out.len(), 48_000);
        let kept = level_db(&out, 48_000, 5000.0);
        assert!(kept.abs() < 0.1, "5 kHz at {kept:.2} dB");
        // Straight lines between samples left an image at 24 - 5 = 19 kHz.
        let image = level_db(&out, 48_000, 19_000.0);
        assert!(image < -60.0, "image at {image:.1} dB");
    }
}
