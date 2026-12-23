//! The [`Microphone`]: the system's default input device, opened through `cpal`, as a
//! [`VoiceSource`]. It opens when Mimic starts and stays open until it ends, so the level meter
//! works before recording and recording starts at once.

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use bevy::prelude::*;
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, SizedSample};

use super::audio::VoiceClip;
use super::config::MAX_RECORD_SECS;
use super::voice::VoiceSource;

/// What the input stream's callback shares with the game.
#[derive(Default)]
struct Shared {
    /// Whether samples are being kept.
    recording: AtomicBool,
    /// The samples kept since recording started, mixed down to mono.
    samples: Mutex<Vec<f32>>,
    /// The loudest sample in the last chunk the device delivered, as `f32` bits.
    level: AtomicU32,
    /// The latest error reported by the audio stream callback, if it failed after opening.
    stream_error: Mutex<Option<String>>,
}

/// The default microphone, or why it couldn't be opened.
pub struct Microphone {
    /// Kept to keep the device delivering samples; dropped to close it.
    stream: Option<cpal::Stream>,
    shared: Arc<Shared>,
    rate: u32,
    error: Option<String>,
}

impl Microphone {
    /// Open the default input device. Never fails: if it can't be opened, every
    /// [`start`](VoiceSource::start) says why.
    pub fn open() -> Self {
        let shared = Arc::new(Shared::default());
        match open_stream(&shared) {
            Ok((stream, rate, name)) => {
                info!("Microphone open for Mimic: {name} at {rate} Hz");
                Self {
                    stream: Some(stream),
                    shared,
                    rate,
                    error: None,
                }
            }
            Err(err) => {
                warn!("No microphone for Mimic: {err}");
                Self {
                    stream: None,
                    shared,
                    rate: 0,
                    error: Some(err),
                }
            }
        }
    }
}

impl VoiceSource for Microphone {
    fn start(&mut self) -> Result<(), String> {
        let stream_failed = self
            .shared
            .stream_error
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .is_some();
        if self.stream.is_none() || stream_failed {
            self.stream = None;
            *self
                .shared
                .stream_error
                .lock()
                .unwrap_or_else(PoisonError::into_inner) = None;
            match open_stream(&self.shared) {
                Ok((stream, rate, name)) => {
                    info!("Reopened microphone for Mimic: {name} at {rate} Hz");
                    self.stream = Some(stream);
                    self.rate = rate;
                    self.error = None;
                }
                Err(err) => {
                    warn!("Couldn't reopen microphone for Mimic: {err}");
                    self.rate = 0;
                    self.error = Some(err.clone());
                    return Err(err);
                }
            }
        }
        if let Some(err) = &self.error {
            return Err(err.clone());
        }
        self.shared
            .samples
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clear();
        self.shared.recording.store(true, Ordering::Release);
        Ok(())
    }

    fn level(&self) -> f32 {
        f32::from_bits(self.shared.level.load(Ordering::Relaxed))
    }

    fn problem(&self) -> Option<String> {
        let stream_error = self
            .shared
            .stream_error
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        stream_error.or_else(|| self.error.clone())
    }

    fn peek(&self, from: usize) -> Option<VoiceClip> {
        if self.stream.is_none() || !self.shared.recording.load(Ordering::Acquire) {
            return None;
        }
        let samples = self
            .shared
            .samples
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        Some(VoiceClip {
            rate: self.rate,
            samples: samples.get(from..).unwrap_or_default().to_vec(),
        })
    }

    fn stop(&mut self) -> Option<VoiceClip> {
        if self.stream.is_none() || !self.shared.recording.swap(false, Ordering::AcqRel) {
            return None;
        }
        // Copy out and clear instead of taking the Vec so its pre-allocated capacity stays intact
        // across rounds and the audio callback never reallocates.
        let mut guard = self
            .shared
            .samples
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let samples = guard.clone();
        guard.clear();
        Some(VoiceClip {
            rate: self.rate,
            samples,
        })
    }
}

/// Open the default input device, and start it delivering samples into `shared`. Returns the
/// stream, its sample rate, and the device's name.
fn open_stream(shared: &Arc<Shared>) -> Result<(cpal::Stream, u32, String), String> {
    let host = cpal::default_host();
    let device = host.default_input_device().ok_or("no microphone found")?;
    let name = device
        .description()
        .map_or_else(|_| "default input".to_string(), |d| d.name().to_string());
    let config = device
        .default_input_config()
        .map_err(|err| format!("{name}: {err}"))?;
    let rate = config.sample_rate();
    let channels = usize::from(config.channels());
    let max_samples = (MAX_RECORD_SECS * 1.5 * rate as f32) as usize;
    // Pre-allocate before starting the stream so the real-time audio callback never reallocates.
    shared
        .samples
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .reserve_exact(max_samples);
    let stream_config = config.config();
    let input = Input {
        device: &device,
        config: stream_config,
        channels,
        max_samples,
        shared,
    };
    let stream = match config.sample_format() {
        cpal::SampleFormat::I8 => input.build::<i8>(),
        cpal::SampleFormat::I16 => input.build::<i16>(),
        cpal::SampleFormat::I24 => input.build::<cpal::I24>(),
        cpal::SampleFormat::I32 => input.build::<i32>(),
        cpal::SampleFormat::I64 => input.build::<i64>(),
        cpal::SampleFormat::U8 => input.build::<u8>(),
        cpal::SampleFormat::U16 => input.build::<u16>(),
        cpal::SampleFormat::U24 => input.build::<cpal::U24>(),
        cpal::SampleFormat::U32 => input.build::<u32>(),
        cpal::SampleFormat::U64 => input.build::<u64>(),
        cpal::SampleFormat::F32 => input.build::<f32>(),
        cpal::SampleFormat::F64 => input.build::<f64>(),
        format => return Err(format!("{name}: unsupported sample format {format}")),
    }
    .map_err(|err| format!("{name}: {err}"))?;
    stream.play().map_err(|err| format!("{name}: {err}"))?;
    Ok((stream, rate, name))
}

/// What's needed to open an input stream, whatever its sample type.
struct Input<'a> {
    device: &'a cpal::Device,
    config: cpal::StreamConfig,
    channels: usize,
    /// The most samples kept, so a recording left running can't grow without end.
    max_samples: usize,
    shared: &'a Arc<Shared>,
}

impl Input<'_> {
    /// An input stream of `T` samples that mixes each frame down to mono, keeps it in `shared`
    /// while recording (up to `max_samples`), and notes how loud each chunk was.
    fn build<T>(&self) -> Result<cpal::Stream, cpal::BuildStreamError>
    where
        T: SizedSample,
        f32: FromSample<T>,
    {
        let shared = Arc::clone(self.shared);
        let err_shared = Arc::clone(self.shared);
        let (channels, max_samples) = (self.channels, self.max_samples);
        self.device.build_input_stream::<T, _, _>(
            &self.config,
            move |data: &[T], _: &cpal::InputCallbackInfo| {
                let mut peak = 0.0f32;
                let recording = shared.recording.load(Ordering::Acquire);
                let mut kept = recording.then(|| {
                    shared
                        .samples
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner)
                });
                for frame in data.chunks(channels.max(1)) {
                    let mono = frame
                        .iter()
                        .map(|&sample| sample.to_sample::<f32>())
                        .sum::<f32>()
                        / frame.len() as f32;
                    peak = peak.max(mono.abs());
                    if let Some(samples) = kept.as_mut()
                        && samples.len() < max_samples.min(samples.capacity())
                    {
                        samples.push(mono);
                    }
                }
                shared.level.store(peak.to_bits(), Ordering::Relaxed);
            },
            move |err| {
                let mut slot = err_shared
                    .stream_error
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner);
                if slot.is_none() {
                    warn!("Microphone stream error: {err}");
                }
                *slot = Some(err.to_string());
                err_shared.level.store(0.0f32.to_bits(), Ordering::Relaxed);
            },
            None,
        )
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::Microphone;
    use crate::minigames::mimic::voice::VoiceSource;

    /// Needs a real microphone, so it doesn't run by default. Run it with
    /// `cargo test --lib the_microphone_records -- --ignored --nocapture`, and make a noise.
    #[test]
    #[ignore = "needs a microphone"]
    fn the_microphone_records() {
        let mut microphone = Microphone::open();
        microphone.start().unwrap();
        std::thread::sleep(Duration::from_secs(2));
        let clip = microphone.stop().unwrap();
        println!(
            "Recorded {:.1} s at {} Hz, loudest sample {:.3}",
            clip.secs(),
            clip.rate,
            clip.peak()
        );
        assert!(clip.secs() > 1.5);
        assert!(clip.peak() > 0.0, "only silence: is the microphone muted?");
    }
}
