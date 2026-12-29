//! Blend In's sounds: the bell where someone ran their errand, a chime for this player's own,
//! pounces, and who they land on. Each peer plays them locally from what it sees.

use bevy::prelude::*;

use super::figure::Unmasked;
use super::square::Stop;
use super::visuals::{BellRang, OwnErrandDone, Pounced};
use smocka_shared::sound::{play_sound, play_varied_sound, sound_effect_at_speed};

const BELL_VOLUME: f32 = 0.42;
const CHIME_VOLUME: f32 = 0.45;
const POUNCE_VOLUME: f32 = 0.50;
const CATCH_VOLUME: f32 = 0.65;
const BLUNDER_VOLUME: f32 = 0.60;
/// How loud others' pounces are, next to this player's.
const OTHERS: f32 = 0.6;

#[derive(Resource)]
struct BlendInSounds {
    bell: Handle<AudioSource>,
    chime: Handle<AudioSource>,
    pounce: Handle<AudioSource>,
    /// Someone was a player, and is out.
    catch: Handle<AudioSource>,
    /// Someone wasn't.
    blunder: Handle<AudioSource>,
}

/// Plays Blend In's sounds on every peer.
pub(super) struct BlendInSoundsPlugin;

impl Plugin for BlendInSoundsPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Startup, load_sounds);
        app.add_observer(play_bell);
        app.add_observer(play_chime);
        app.add_observer(play_pounce);
        app.add_observer(play_knocked_over);
    }
}

fn load_sounds(assets: Res<AssetServer>, mut commands: Commands) {
    commands.insert_resource(BlendInSounds {
        bell: assets.load("minigames/blend_in/bell.wav"),
        chime: assets.load("minigames/blend_in/chime.wav"),
        pounce: assets.load("minigames/blend_in/pounce.wav"),
        catch: assets.load("minigames/blend_in/catch.wav"),
        blunder: assets.load("minigames/blend_in/blunder.wav"),
    });
}

/// How fast a stop's bell is played, so each has a note of its own and players can learn to hear
/// where it was.
const fn bell_speed(stop: Stop) -> f32 {
    match stop {
        Stop::Statue => 0.794,
        Stop::Fountain => 0.891,
        Stop::NoticeBoard => 1.0,
        Stop::Postbox => 1.122,
        Stop::Bakery => 1.335,
        Stop::Flowers => 1.498,
    }
}

fn play_bell(rang: On<BellRang>, sounds: Res<BlendInSounds>, mut commands: Commands) {
    let speed = bell_speed(rang.stop);
    commands.spawn(sound_effect_at_speed(&sounds.bell, BELL_VOLUME, speed));
}

fn play_chime(_: On<OwnErrandDone>, sounds: Res<BlendInSounds>, mut commands: Commands) {
    play_sound(&mut commands, &sounds.chime, CHIME_VOLUME);
}

fn play_pounce(pounced: On<Pounced>, sounds: Res<BlendInSounds>, mut commands: Commands) {
    let volume = if pounced.own { 1.0 } else { OTHERS };
    play_varied_sound(&mut commands, &sounds.pounce, POUNCE_VOLUME * volume);
}

fn play_knocked_over(
    trigger: On<Add<Unmasked>>,
    figures: Query<&Unmasked>,
    sounds: Res<BlendInSounds>,
    mut commands: Commands,
) {
    match figures.get(trigger.entity) {
        Ok(Unmasked { was: Some(_), .. }) => {
            play_sound(&mut commands, &sounds.catch, CATCH_VOLUME);
        }
        Ok(_) => play_sound(&mut commands, &sounds.blunder, BLUNDER_VOLUME),
        Err(_) => {}
    }
}

#[cfg(test)]
mod tests {
    use super::bell_speed;
    use crate::square::Stop;

    #[test]
    fn every_stop_has_a_bell_of_its_own() {
        let mut speeds = Stop::ALL.map(bell_speed);
        speeds.sort_by(f32::total_cmp);
        assert!(speeds.is_sorted_by(|a, b| b / a > 1.05), "{speeds:?}");
    }
}
