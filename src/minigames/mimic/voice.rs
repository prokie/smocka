//! Where this peer's attempts come from: a [`VoiceSource`] in the [`VoiceInput`] resource. The
//! game puts the microphone there (see [`microphone`](super::microphone)); tests put a
//! [`CannedVoice`]. With no [`VoiceInput`], attempts are sent as "no microphone".

use bevy::prelude::*;

use super::audio::VoiceClip;

/// Something that records this player's attempts.
pub trait VoiceSource: Send + Sync + 'static {
    /// Start recording, dropping anything recorded before, or say why it can't (such as "no
    /// microphone found").
    fn start(&mut self) -> Result<(), String>;

    /// How loud the input is right now, from 0 to 1, for the level meter.
    fn level(&self) -> f32;

    /// Stop recording and hand over what was recorded since [`start`](Self::start), if it
    /// started.
    fn stop(&mut self) -> Option<VoiceClip>;

    /// Why this source can't record, if it can't (such as "no microphone found").
    fn problem(&self) -> Option<String> {
        None
    }

    /// While recording: the samples recorded so far, from sample `from` on, to draw the attempt
    /// as it's made. `None` when not recording.
    fn peek(&self, from: usize) -> Option<VoiceClip>;
}

/// This peer's [`VoiceSource`], while Mimic is played.
#[derive(Resource)]
pub struct VoiceInput(pub Box<dyn VoiceSource>);

/// A [`VoiceSource`] that "records" the same clip every time, for tests.
#[derive(Debug, Clone)]
pub struct CannedVoice {
    pub clip: VoiceClip,
    recording: bool,
}

impl CannedVoice {
    pub fn new(clip: VoiceClip) -> Self {
        Self {
            clip,
            recording: false,
        }
    }
}

impl VoiceSource for CannedVoice {
    fn start(&mut self) -> Result<(), String> {
        self.recording = true;
        Ok(())
    }

    fn level(&self) -> f32 {
        if self.recording {
            self.clip.peak()
        } else {
            0.0
        }
    }

    fn stop(&mut self) -> Option<VoiceClip> {
        std::mem::take(&mut self.recording).then(|| self.clip.clone())
    }

    fn peek(&self, from: usize) -> Option<VoiceClip> {
        self.recording.then(|| VoiceClip {
            rate: self.clip.rate,
            samples: self.clip.samples.get(from..).unwrap_or_default().to_vec(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::{CannedVoice, VoiceSource};
    use crate::minigames::mimic::audio::VoiceClip;

    #[test]
    fn a_canned_voice_gives_its_clip_once_per_recording() {
        let clip = VoiceClip {
            rate: 8_000,
            samples: vec![0.5, -0.5],
        };
        let mut voice = CannedVoice::new(clip.clone());
        assert_eq!(voice.stop(), None);
        assert_eq!(voice.peek(0), None);
        voice.start().unwrap();
        assert_eq!(voice.peek(1).unwrap().samples, vec![-0.5]);
        assert!((voice.level() - 0.5).abs() < 1e-6);
        assert_eq!(voice.stop(), Some(clip));
        assert_eq!(voice.stop(), None);
    }
}
