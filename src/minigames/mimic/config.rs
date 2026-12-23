//! Mimic's timings, rounds, sound clips and voice format.

use std::time::Duration;

/// The most players who can play at once: everyone records together.
pub const MAX_PLAYERS: usize = 8;

/// Fewest rounds the host can pick.
pub const MIN_ROUNDS: u32 = 1;
/// Most rounds the host can pick.
pub const MAX_ROUNDS: u32 = 6;
/// Rounds a game of Mimic plays unless the host picks otherwise.
pub const DEFAULT_ROUNDS: u32 = 3;

/// How many times everyone hears the clip before recording.
pub const LISTEN_PLAYS: u32 = 2;
/// Quiet before the clip plays (each time) and after the "go" sound (`go.wav` lasts 0.6 s) before
/// recording opens, so players on speakers don't record the cue.
pub const LEAD_IN: Duration = Duration::from_millis(700);
/// Silence after each play of the clip.
pub const LISTEN_GAP: Duration = Duration::from_millis(700);
/// The "Get ready" countdown between listening and recording.
pub const READY: Duration = Duration::from_secs(3);
/// Recording time on top of the clip's own length, so a late start still fits.
pub const RECORD_SLACK_SECS: f32 = 1.5;
/// Shortest recording time, for very short clips.
pub const MIN_RECORD_SECS: f32 = 2.0;
/// Longest recording time. Attempts longer than this are cut, and the host refuses any that
/// claim to be much longer.
pub const MAX_RECORD_SECS: f32 = 6.0;
/// How long the host waits for attempts to arrive once recording time is up.
pub const COLLECT_TIMEOUT: Duration = Duration::from_secs(10);
/// How long a score stays up after its attempt has played, before the next one.
pub const REVEAL: Duration = Duration::from_millis(2200);
/// How long the round's scores show before the next round.
pub const ROUND_PAUSE: Duration = Duration::from_secs(5);

/// Sample rate attempts are sent and played back at, in Hz. Keeps a voice's sound up to about
/// 10 kHz, where "s", "sh" and whistles live (at 12 kHz voices sounded like they came from a
/// jar), and is still small to send: 12 KB a second once encoded.
pub const VOICE_RATE: u32 = 24_000;
/// Sample rate attempts are turned into for playing, in Hz: what most output devices run at,
/// so the audio engine has no converting of its own to do (it only draws straight lines
/// between samples, which adds a metallic ring).
pub const PLAYBACK_RATE: u32 = 48_000;

/// A sound players hear and then mimic.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Clip {
    /// What it is, shown while everyone listens.
    pub name: &'static str,
    /// Its WAV file under `assets/`.
    pub file: &'static str,
}

/// Every sound Mimic picks from, a different one each round. The files are real recordings
/// fetched by `tools/fetch_mimic_sounds.py` (sources and licenses in `CREDITS.md`); replace them
/// with other WAV recordings of the same name (any sample rate, mono or stereo, 16-bit or float
/// WAV), ideally 1 to 3 seconds long.
pub const CLIPS: &[Clip] = &[
    Clip {
        name: "Police siren",
        file: "minigames/mimic/siren.wav",
    },
    Clip {
        name: "Cuckoo clock",
        file: "minigames/mimic/cuckoo.wav",
    },
    Clip {
        name: "Dog barking",
        file: "minigames/mimic/dog.wav",
    },
    Clip {
        name: "Cow",
        file: "minigames/mimic/cow.wav",
    },
    Clip {
        name: "Rooster",
        file: "minigames/mimic/rooster.wav",
    },
    Clip {
        name: "Cat",
        file: "minigames/mimic/cat.wav",
    },
    Clip {
        name: "Owl",
        file: "minigames/mimic/owl.wav",
    },
    Clip {
        name: "Car horn",
        file: "minigames/mimic/horn.wav",
    },
    Clip {
        name: "Slide whistle",
        file: "minigames/mimic/slide_whistle.wav",
    },
    Clip {
        name: "Doorbell",
        file: "minigames/mimic/doorbell.wav",
    },
    Clip {
        name: "Ghost",
        file: "minigames/mimic/ghost.wav",
    },
    Clip {
        name: "Steam train",
        file: "minigames/mimic/train.wav",
    },
];

/// How long players record for a clip `clip_secs` long.
pub fn record_secs(clip_secs: f32) -> f32 {
    (clip_secs + RECORD_SLACK_SECS).clamp(MIN_RECORD_SECS, MAX_RECORD_SECS)
}

#[cfg(test)]
mod tests {
    use super::{CLIPS, MAX_RECORD_SECS, MIN_RECORD_SECS, record_secs};

    #[test]
    fn recording_time_covers_the_clip_within_limits() {
        assert!((record_secs(1.0) - 2.5).abs() < 1e-6);
        assert!((record_secs(0.1) - MIN_RECORD_SECS).abs() < 1e-6);
        assert!((record_secs(30.0) - MAX_RECORD_SECS).abs() < 1e-6);
    }

    #[test]
    fn every_clip_has_its_own_name_and_file() {
        for (i, a) in CLIPS.iter().enumerate() {
            for b in &CLIPS[i + 1..] {
                assert_ne!(a.name, b.name);
                assert_ne!(a.file, b.file);
            }
        }
    }
}
