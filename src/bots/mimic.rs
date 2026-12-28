//! How bots do impressions in Mimic: they have no microphone, so their attempts are the clip
//! itself, played by an unsteady hand and with some hiss on top. How unsteady differs from
//! attempt to attempt, and with it the score.

use std::f32::consts::TAU;

use bevy::prelude::*;
use rand::{Rng, RngExt};

use crate::minigames::mimic::PHASE;
use crate::minigames::mimic::audio::VoiceClip;
use crate::minigames::mimic::config::CLIPS;
use crate::minigames::mimic::round::{MimicRound, load_clip};
use crate::minigames::mimic::voice::{CannedVoice, VoiceInput};

/// How much a bot slips up, from attempt to attempt (see [`impression`]): people's own voices
/// don't come out much like a train either.
const SLIPS: std::ops::Range<f32> = 0.6..1.8;

pub(super) fn plugin(app: &mut App) {
    app.add_systems(Update, rehearse.run_if(in_state(PHASE)));
    app.add_systems(OnExit(PHASE), |mut commands: Commands| {
        commands.remove_resource::<VoiceInput>();
    });
}

/// Get the attempt ready as each round starts.
fn rehearse(
    round: Option<Single<&MimicRound>>,
    mut rehearsed: Local<Option<(Entity, u32)>>,
    rounds: Query<Entity, With<MimicRound>>,
    mut commands: Commands,
) {
    let (Some(round), Ok(entity)) = (round, rounds.single()) else {
        return;
    };
    // The first round isn't on until the clip has been drawn.
    if round.round == 0 || rehearsed.replace((entity, round.round)) == Some((entity, round.round)) {
        return;
    }
    let Some(clip) = CLIPS.get(round.clip) else {
        return;
    };
    match load_clip(clip) {
        Ok(sound) => {
            let mut rng = rand::rng();
            let slips = rng.random_range(SLIPS);
            let attempt = impression(&sound, slips, &mut rng);
            commands.insert_resource(VoiceInput(Box::new(CannedVoice::new(attempt))));
        }
        Err(err) => warn!("No idea what to mimic: {err}"),
    }
}

/// `clip` as someone would do it who slips up by `slips`: from 0, not at all, to 1, a lot,
/// and beyond.
fn impression(clip: &VoiceClip, slips: f32, rng: &mut impl Rng) -> VoiceClip {
    let mut wave = |most: f32, hz: std::ops::Range<f32>| {
        let (size, hz) = (rng.random_range(0.6..1.0) * most, rng.random_range(hz));
        let start = rng.random_range(0.0..TAU);
        move |secs: f32| size * (TAU * hz * secs + start).sin()
    };
    // How much faster and higher it goes than the clip, and how much louder, over time.
    let (drift, quiver) = (wave(0.35 * slips, 0.3..0.9), wave(0.12 * slips, 2.0..5.0));
    let swell = wave(0.6 * slips, 0.5..2.0);
    let hiss = 0.12 * slips * clip.peak();
    let rate = clip.rate.max(1) as f32;
    let mut samples = Vec::with_capacity(clip.samples.len());
    let mut at = 0.0f32;
    while let Some(&sample) = clip.samples.get(at as usize) {
        let next = clip.samples.get(at as usize + 1).copied().unwrap_or(sample);
        let secs = samples.len() as f32 / rate;
        let sound = sample.lerp(next, at.fract()) * (1.0 + swell(secs));
        samples.push((sound + hiss * rng.random_range(-1.0..1.0)).clamp(-1.0, 1.0));
        at += (1.0 + drift(secs) + quiver(secs)).max(0.3);
    }
    VoiceClip {
        rate: clip.rate,
        samples,
    }
}

#[cfg(test)]
mod tests {
    use rand::{SeedableRng, rngs::StdRng};

    use super::impression;
    use crate::minigames::mimic::analysis::{Features, compare};
    use crate::minigames::mimic::audio::EncodedVoice;
    use crate::minigames::mimic::config::CLIPS;
    use crate::minigames::mimic::round::load_clip;

    #[test]
    fn impressions_score_something_but_the_sloppier_the_less() {
        let mut rng = StdRng::seed_from_u64(3);
        let (mut careful, mut sloppy) = (0, 0);
        for clip in CLIPS {
            let sound = load_clip(clip).unwrap();
            let target = Features::of(&sound);
            let mut score = |slips: f32| {
                let attempt = impression(&sound, slips, &mut rng);
                let sent = EncodedVoice::encode(&attempt).decode();
                compare(&target, &Features::of(&sent)).score
            };
            let (good, bad) = (score(0.1), score(1.0));
            assert!(good > 30, "{}: {good}", clip.file);
            careful += good;
            sloppy += bad;
        }
        assert!(careful > sloppy, "{careful} and {sloppy}");
    }
}
