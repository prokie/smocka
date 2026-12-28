//! Curve Fever's sounds: crash burst, power-up pickup chime, and clear-trails sweep.

use bevy::prelude::*;

use super::curve::CurveCrashed;
use super::powerups::{PowerupKind, PowerupPickedUp};
use smocka_shared::sound::{play_sound, play_varied_sound};

const CRASH_SOUND: &str = "minigames/curvefever/crash.wav";
const POWERUP_SOUND: &str = "minigames/curvefever/powerup.wav";
const CLEAR_SOUND: &str = "minigames/curvefever/clear.wav";

const CRASH_VOLUME: f32 = 0.6;
const POWERUP_VOLUME: f32 = 0.5;
const CLEAR_VOLUME: f32 = 0.55;

#[derive(Resource)]
struct CurveSounds {
    crash: Handle<AudioSource>,
    powerup: Handle<AudioSource>,
    clear: Handle<AudioSource>,
}

/// Plays Curve Fever's crash, power-up and clear-trails sounds on every peer.
pub(super) struct CurveSoundsPlugin;

impl Plugin for CurveSoundsPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Startup, load_sounds);
        app.add_observer(play_crash_sound);
        app.add_observer(play_powerup_sound);
    }
}

fn load_sounds(assets: Res<AssetServer>, mut commands: Commands) {
    commands.insert_resource(CurveSounds {
        crash: assets.load(CRASH_SOUND),
        powerup: assets.load(POWERUP_SOUND),
        clear: assets.load(CLEAR_SOUND),
    });
}

fn play_crash_sound(
    _trigger: On<CurveCrashed>,
    sounds: Option<Res<CurveSounds>>,
    mut commands: Commands,
) {
    let Some(sounds) = sounds else {
        return;
    };
    play_varied_sound(&mut commands, &sounds.crash, CRASH_VOLUME);
}

fn play_powerup_sound(
    trigger: On<PowerupPickedUp>,
    sounds: Option<Res<CurveSounds>>,
    mut commands: Commands,
) {
    let Some(sounds) = sounds else {
        return;
    };
    if trigger.kind == PowerupKind::ClearTrails {
        play_sound(&mut commands, &sounds.clear, CLEAR_VOLUME);
    } else {
        play_varied_sound(&mut commands, &sounds.powerup, POWERUP_VOLUME);
    }
}
