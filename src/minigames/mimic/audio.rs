//! Mimic's audio data: [`VoiceClip`] (samples in memory), reading and writing WAV files, and
//! [`EncodedVoice`], the compact form attempts travel over the network in (4-bit IMA ADPCM).

use std::f32::consts::TAU;

use serde::{Deserialize, Serialize};

use super::config::{MAX_RECORD_SECS, VOICE_RATE};
use super::resample::resample;

/// Cutoff frequency for [`HighPass`] filtering out DC offset and low-frequency rumble (fan/desk
/// noise) below the lowest vocal pitch Mimic tracks.
pub(super) const HIGH_PASS_HZ: f32 = 70.0;

/// Single-pole high-pass filter stripping DC offset and sub-vocal rumble before analysis and
/// waveform drawing.
#[derive(Debug, Clone, Copy)]
pub(super) struct HighPass {
    alpha: f32,
    prev_in: f32,
    prev_out: f32,
}

impl HighPass {
    /// Filter cutting off frequencies below `cutoff_hz` at sample rate `rate`.
    pub(super) fn new(rate: u32, cutoff_hz: f32) -> Self {
        let alpha = if rate == 0 || cutoff_hz <= 0.0 {
            1.0
        } else {
            let rc = 1.0 / (TAU * cutoff_hz);
            let dt = 1.0 / rate as f32;
            rc / (rc + dt)
        };
        Self {
            alpha,
            prev_in: 0.0,
            prev_out: 0.0,
        }
    }

    /// Filter one sample.
    pub(super) fn step(&mut self, input: f32) -> f32 {
        let output = self.alpha * (self.prev_out + input - self.prev_in);
        self.prev_in = input;
        self.prev_out = output;
        output
    }

    /// Filter a slice of samples in order.
    pub(super) fn filter(&mut self, samples: &[f32]) -> Vec<f32> {
        samples.iter().map(|&sample| self.step(sample)).collect()
    }
}

/// The loudest sample [`VoiceClip::normalized`] leaves, from 0 to 1.
const NORMALIZED_PEAK: f32 = 0.9;
/// The most [`VoiceClip::normalized`] turns a quiet recording up: 30 dB, so a quiet microphone
/// is still heard without turning hiss into a roar.
const MAX_GAIN: f32 = 32.0;
/// Recordings whose peak is quieter than this (~-42 dB) are treated as silent room noise and left
/// alone instead of being turned up into audible noise.
const MIN_NORMALIZE_PEAK: f32 = 0.008;

/// Mono audio in memory: samples from -1 to 1, `rate` per second.
#[derive(Debug, Clone, PartialEq)]
pub struct VoiceClip {
    pub rate: u32,
    pub samples: Vec<f32>,
}

impl VoiceClip {
    /// How long it plays, in seconds.
    pub fn secs(&self) -> f32 {
        if self.rate == 0 {
            return 0.0;
        }
        self.samples.len() as f32 / self.rate as f32
    }

    /// The loudest sample, from 0 to 1.
    pub fn peak(&self) -> f32 {
        self.samples
            .iter()
            .fold(0.0f32, |peak, sample| peak.max(sample.abs()))
    }

    /// The same sound at `rate` samples per second, through a sharp windowed-sinc low-pass
    /// filter: going down, frequencies the new rate can't hold are removed rather than folded
    /// back as noise, and going up adds nothing above the sound. Empty if either rate is zero.
    pub fn resampled(&self, rate: u32) -> Self {
        Self {
            rate,
            samples: resample(&self.samples, self.rate, rate),
        }
    }

    /// Turned up (or down) so the loudest sample is at 90%, by at most 30 dB, so every attempt
    /// plays back about as loud. Silence stays silent.
    pub fn normalized(&self) -> Self {
        let peak = self.peak();
        if peak <= f32::EPSILON {
            return self.clone();
        }
        if peak <= f32::EPSILON || peak < MIN_NORMALIZE_PEAK {
            return self.clone();
        }
        let gain = (NORMALIZED_PEAK / peak).min(MAX_GAIN);
        Self {
            rate: self.rate,
            samples: self
                .samples
                .iter()
                .map(|sample| (sample * gain).clamp(-1.0, 1.0))
                .collect(),
        }
    }

    /// At most the first `secs` seconds.
    pub fn truncated(mut self, secs: f32) -> Self {
        let max = (secs.max(0.0) * self.rate as f32) as usize;
        self.samples.truncate(max);
        self
    }

    /// A 16-bit mono WAV file of this clip, which Bevy can play from memory.
    pub fn to_wav(&self) -> Vec<u8> {
        let data_len = (self.samples.len() * 2) as u32;
        let mut bytes = Vec::with_capacity(44 + data_len as usize);
        bytes.extend_from_slice(b"RIFF");
        bytes.extend_from_slice(&(36 + data_len).to_le_bytes());
        bytes.extend_from_slice(b"WAVE");
        bytes.extend_from_slice(b"fmt ");
        bytes.extend_from_slice(&16u32.to_le_bytes());
        bytes.extend_from_slice(&1u16.to_le_bytes()); // PCM
        bytes.extend_from_slice(&1u16.to_le_bytes()); // mono
        bytes.extend_from_slice(&self.rate.to_le_bytes());
        bytes.extend_from_slice(&(self.rate * 2).to_le_bytes()); // bytes per second
        bytes.extend_from_slice(&2u16.to_le_bytes()); // bytes per frame
        bytes.extend_from_slice(&16u16.to_le_bytes()); // bits per sample
        bytes.extend_from_slice(b"data");
        bytes.extend_from_slice(&data_len.to_le_bytes());
        for &sample in &self.samples {
            let value = (sample.clamp(-1.0, 1.0) * 32767.0).round() as i16;
            bytes.extend_from_slice(&value.to_le_bytes());
        }
        bytes
    }

    /// Read a WAV file: 8, 16, 24 or 32-bit integer or 32-bit float samples, any sample rate,
    /// with the channels mixed down to mono.
    pub fn from_wav(bytes: &[u8]) -> Result<Self, String> {
        if bytes.len() < 12 || &bytes[0..4] != b"RIFF" || &bytes[8..12] != b"WAVE" {
            return Err("not a WAV file".into());
        }
        let mut format = None;
        let mut data = None;
        let mut position = 12;
        while position + 8 <= bytes.len() {
            let id = &bytes[position..position + 4];
            let size = u32::from_le_bytes([
                bytes[position + 4],
                bytes[position + 5],
                bytes[position + 6],
                bytes[position + 7],
            ]) as usize;
            let start = position + 8;
            let end = start.saturating_add(size).min(bytes.len());
            match id {
                b"fmt " => format = Some(WavFormat::parse(&bytes[start..end])?),
                b"data" => data = Some(&bytes[start..end]),
                _ => {}
            }
            position = start.saturating_add(size).saturating_add(size & 1);
        }
        let format = format.ok_or("no fmt chunk")?;
        let data = data.ok_or("no data chunk")?;
        format.decode(data)
    }
}

/// What a WAV file's `fmt ` chunk says about its samples.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct WavFormat {
    float: bool,
    channels: u16,
    rate: u32,
    bits: u16,
}

impl WavFormat {
    fn parse(chunk: &[u8]) -> Result<Self, String> {
        if chunk.len() < 16 {
            return Err("fmt chunk too short".into());
        }
        let u16_at = |at: usize| u16::from_le_bytes([chunk[at], chunk[at + 1]]);
        let mut tag = u16_at(0);
        // WAVE_FORMAT_EXTENSIBLE keeps the real format in the first two bytes of its sub-format.
        if tag == 0xFFFE && chunk.len() >= 26 {
            tag = u16_at(24);
        }
        let format = Self {
            float: tag == 3,
            channels: u16_at(2),
            rate: u32::from_le_bytes([chunk[4], chunk[5], chunk[6], chunk[7]]),
            bits: u16_at(14),
        };
        let supported = matches!((tag, format.bits), (1, 8 | 16 | 24 | 32) | (3, 32));
        if !supported {
            return Err(format!(
                "unsupported WAV format {tag} with {} bits",
                format.bits
            ));
        }
        if format.channels == 0 || format.rate == 0 {
            return Err("WAV file with no channels or no sample rate".into());
        }
        Ok(format)
    }

    fn decode(self, data: &[u8]) -> Result<VoiceClip, String> {
        let width = usize::from(self.bits / 8);
        let channels = usize::from(self.channels);
        let frame = width * channels;
        let mut samples = Vec::with_capacity(data.len() / frame);
        for chunk in data.chunks_exact(frame) {
            let mut sum = 0.0f32;
            for sample in chunk.chunks_exact(width) {
                sum += match (self.float, width) {
                    (true, _) => f32::from_le_bytes([sample[0], sample[1], sample[2], sample[3]]),
                    (false, 1) => (f32::from(sample[0]) - 128.0) / 128.0,
                    (false, 2) => f32::from(i16::from_le_bytes([sample[0], sample[1]])) / 32768.0,
                    (false, 3) => {
                        let value = i32::from_le_bytes([0, sample[0], sample[1], sample[2]]) >> 8;
                        value as f32 / 8_388_608.0
                    }
                    (false, _) => {
                        i32::from_le_bytes([sample[0], sample[1], sample[2], sample[3]]) as f32
                            / 2_147_483_648.0
                    }
                };
            }
            samples.push((sum / channels as f32).clamp(-1.0, 1.0));
        }
        Ok(VoiceClip {
            rate: self.rate,
            samples,
        })
    }
}

/// An attempt as it travels over the network: [`VOICE_RATE`] mono, 4-bit IMA ADPCM, two
/// samples to a byte (the first in the low half).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct EncodedVoice {
    pub rate: u32,
    /// How many samples it holds.
    pub len: u32,
    pub data: Vec<u8>,
}

impl EncodedVoice {
    /// `clip` at [`VOICE_RATE`], cut to [`MAX_RECORD_SECS`] and turned up to a steady loudness.
    pub fn encode(clip: &VoiceClip) -> Self {
        let clip = clip
            .resampled(VOICE_RATE)
            .truncated(MAX_RECORD_SECS)
            .normalized();
        let mut state = Adpcm::default();
        let mut data = Vec::with_capacity(clip.samples.len().div_ceil(2));
        for pair in clip.samples.chunks(2) {
            let low = state.encode(to_i16(pair[0]));
            let high = pair
                .get(1)
                .map_or(0, |&sample| state.encode(to_i16(sample)));
            data.push(low | (high << 4));
        }
        Self {
            rate: VOICE_RATE,
            len: clip.samples.len() as u32,
            data,
        }
    }

    /// Whether this came from a peer playing by the rules: [`VOICE_RATE`], no longer than
    /// [`MAX_RECORD_SECS`], and as many bytes as samples need.
    pub fn check(&self) -> Result<(), String> {
        if self.rate != VOICE_RATE {
            return Err(format!("sample rate {} instead of {VOICE_RATE}", self.rate));
        }
        let max = (MAX_RECORD_SECS * VOICE_RATE as f32).ceil() as usize;
        if self.len as usize > max {
            return Err(format!("{} samples, more than {max}", self.len));
        }
        if self.data.len() != (self.len as usize).div_ceil(2) {
            return Err(format!(
                "{} bytes for {} samples",
                self.data.len(),
                self.len
            ));
        }
        Ok(())
    }

    /// How long it plays, in seconds.
    pub fn secs(&self) -> f32 {
        if self.rate == 0 {
            return 0.0;
        }
        self.len as f32 / self.rate as f32
    }

    /// The samples back. Call [`check`](Self::check) first on anything from the network.
    pub fn decode(&self) -> VoiceClip {
        let len = (self.len as usize).min(self.data.len() * 2);
        let mut state = Adpcm::default();
        let mut samples = Vec::with_capacity(len);
        for &byte in &self.data {
            for nibble in [byte & 0x0F, byte >> 4] {
                if samples.len() < len {
                    samples.push(f32::from(state.decode(nibble)) / 32768.0);
                }
            }
        }
        VoiceClip {
            rate: self.rate,
            samples,
        }
    }
}

fn to_i16(sample: f32) -> i16 {
    (sample.clamp(-1.0, 1.0) * 32767.0).round() as i16
}

/// How much the step size moves after each 4-bit code (IMA ADPCM).
const INDEX_TABLE: [i32; 16] = [-1, -1, -1, -1, 2, 4, 6, 8, -1, -1, -1, -1, 2, 4, 6, 8];
/// The step sizes the codes scale (IMA ADPCM).
const STEP_TABLE: [i32; 89] = [
    7, 8, 9, 10, 11, 12, 13, 14, 16, 17, 19, 21, 23, 25, 28, 31, 34, 37, 41, 45, 50, 55, 60, 66,
    73, 80, 88, 97, 107, 118, 130, 143, 157, 173, 190, 209, 230, 253, 279, 307, 337, 371, 408, 449,
    494, 544, 598, 658, 724, 796, 876, 963, 1060, 1166, 1282, 1411, 1552, 1707, 1878, 2066, 2272,
    2499, 2749, 3024, 3327, 3660, 4026, 4428, 4871, 5358, 5894, 6484, 7132, 7845, 8630, 9493,
    10442, 11487, 12635, 13899, 15289, 16818, 18500, 20350, 22385, 24623, 27086, 29794, 32767,
];

/// The running guess and step size an IMA ADPCM encoder and decoder share. Both update it the
/// same way from each code, so they stay in step.
#[derive(Debug, Default, Clone, Copy)]
struct Adpcm {
    predicted: i32,
    index: i32,
}

impl Adpcm {
    fn encode(&mut self, sample: i16) -> u8 {
        let step = STEP_TABLE[self.index as usize];
        let mut diff = i32::from(sample) - self.predicted;
        let mut code = 0u8;
        if diff < 0 {
            code = 8;
            diff = -diff;
        }
        if diff >= step {
            code |= 4;
            diff -= step;
        }
        if diff >= step >> 1 {
            code |= 2;
            diff -= step >> 1;
        }
        if diff >= step >> 2 {
            code |= 1;
        }
        self.decode(code);
        code
    }

    fn decode(&mut self, code: u8) -> i16 {
        let step = STEP_TABLE[self.index as usize];
        let mut delta = step >> 3;
        if code & 4 != 0 {
            delta += step;
        }
        if code & 2 != 0 {
            delta += step >> 1;
        }
        if code & 1 != 0 {
            delta += step >> 2;
        }
        if code & 8 != 0 {
            self.predicted -= delta;
        } else {
            self.predicted += delta;
        }
        self.predicted = self.predicted.clamp(-32768, 32767);
        self.index = (self.index + INDEX_TABLE[usize::from(code & 0x0F)]).clamp(0, 88);
        self.predicted as i16
    }
}

#[cfg(test)]
mod tests {
    use std::f32::consts::TAU;

    use super::{EncodedVoice, VoiceClip};
    use crate::minigames::mimic::config::{MAX_RECORD_SECS, VOICE_RATE};

    fn sine(rate: u32, hz: f32, secs: f32, amplitude: f32) -> VoiceClip {
        let samples = (0..(rate as f32 * secs) as usize)
            .map(|i| amplitude * (TAU * hz * i as f32 / rate as f32).sin())
            .collect();
        VoiceClip { rate, samples }
    }

    #[test]
    fn a_wav_file_reads_back_as_written() {
        let clip = sine(22_050, 440.0, 0.25, 0.5);
        let read = VoiceClip::from_wav(&clip.to_wav()).unwrap();
        assert_eq!(read.rate, clip.rate);
        assert_eq!(read.samples.len(), clip.samples.len());
        for (a, b) in read.samples.iter().zip(&clip.samples) {
            assert!((a - b).abs() < 1e-3);
        }
    }

    #[test]
    fn stereo_and_float_wav_files_mix_down_to_mono() {
        // Two frames of stereo float: (0.5, -0.5) and (1.0, 0.0).
        let samples: [f32; 4] = [0.5, -0.5, 1.0, 0.0];
        let mut bytes = Vec::new();
        bytes.extend_from_slice(b"RIFF");
        bytes.extend_from_slice(&(36u32 + 16).to_le_bytes());
        bytes.extend_from_slice(b"WAVEfmt ");
        bytes.extend_from_slice(&16u32.to_le_bytes());
        bytes.extend_from_slice(&3u16.to_le_bytes());
        bytes.extend_from_slice(&2u16.to_le_bytes());
        bytes.extend_from_slice(&48_000u32.to_le_bytes());
        bytes.extend_from_slice(&(48_000u32 * 8).to_le_bytes());
        bytes.extend_from_slice(&8u16.to_le_bytes());
        bytes.extend_from_slice(&32u16.to_le_bytes());
        bytes.extend_from_slice(b"data");
        bytes.extend_from_slice(&16u32.to_le_bytes());
        for sample in samples {
            bytes.extend_from_slice(&sample.to_le_bytes());
        }
        let clip = VoiceClip::from_wav(&bytes).unwrap();
        assert_eq!(clip.rate, 48_000);
        assert_eq!(clip.samples, vec![0.0, 0.5]);
        assert!(VoiceClip::from_wav(b"not a wav file at all").is_err());
    }

    #[test]
    fn resampling_keeps_the_length_in_seconds() {
        let clip = sine(48_000, 300.0, 1.0, 0.5);
        let down = clip.resampled(VOICE_RATE);
        assert_eq!(down.rate, VOICE_RATE);
        assert!((down.secs() - 1.0).abs() < 0.01);
        let up = down.resampled(44_100);
        assert!((up.secs() - 1.0).abs() < 0.01);
    }

    #[test]
    fn quiet_recordings_are_turned_up_but_silence_stays_silent() {
        let quiet = sine(VOICE_RATE, 200.0, 0.2, 0.1).normalized();
        assert!((quiet.peak() - 0.9).abs() < 0.01);
        let silent = VoiceClip {
            rate: VOICE_RATE,
            samples: vec![0.0; 100],
        };
        assert!(silent.normalized().peak() < f32::EPSILON);
    }

    #[test]
    fn adpcm_keeps_a_voice_close_to_the_original_at_a_quarter_of_the_size() {
        let clip = sine(VOICE_RATE, 330.0, 0.5, 0.9);
        let encoded = EncodedVoice::encode(&clip);
        assert!(encoded.check().is_ok());
        assert_eq!(encoded.data.len(), clip.samples.len().div_ceil(2));
        let decoded = encoded.decode();
        assert_eq!(decoded.samples.len(), clip.samples.len());
        let error: f32 = decoded
            .samples
            .iter()
            .zip(&clip.samples)
            .skip(50)
            .map(|(a, b)| (a - b).abs())
            .sum::<f32>()
            / (clip.samples.len() - 50) as f32;
        assert!(error < 0.02, "mean error {error}");
    }

    #[test]
    fn attempts_are_cut_to_the_longest_recording() {
        let long = sine(VOICE_RATE, 200.0, MAX_RECORD_SECS + 2.0, 0.5);
        let encoded = EncodedVoice::encode(&long);
        assert!((encoded.secs() - MAX_RECORD_SECS).abs() < 0.01);
        assert!(encoded.check().is_ok());
    }

    #[test]
    fn attempts_breaking_the_rules_are_refused() {
        let good = EncodedVoice::encode(&sine(VOICE_RATE, 200.0, 0.1, 0.5));
        let wrong_rate = EncodedVoice {
            rate: 44_100,
            ..good.clone()
        };
        assert!(wrong_rate.check().is_err());
        let too_long = EncodedVoice {
            len: u32::MAX,
            ..good.clone()
        };
        assert!(too_long.check().is_err());
        let short_data = EncodedVoice {
            data: good.data[..good.data.len() / 2].to_vec(),
            ..good
        };
        assert!(short_data.check().is_err());
    }
}
