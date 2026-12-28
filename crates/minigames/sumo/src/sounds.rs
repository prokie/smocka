//! Sumo's sounds: belly-clash slaps, taiko charge stomps, hyoshigi ring-outs, and cushions.

use bevy::prelude::*;

use super::bumps::SumoWrestlersClashed;
use super::config::CHARGE_SPEED;
use super::visuals::{CushionLanded, CushionThrown};
use super::wrestler::{SumoWrestlerCharged, SumoWrestlerEliminated};
use smocka_shared::sound::{play_sound, play_varied_sound};

const CLASH_SOUND: &str = "minigames/sumo/clash.wav";
const DASH_SOUND: &str = "minigames/sumo/dash.wav";
const RING_OUT_SOUND: &str = "minigames/sumo/ring_out.wav";

const DASH_VOLUME: f32 = 0.60;
const RING_OUT_VOLUME: f32 = 0.65;
/// Cushions stomp and slap like wrestlers do, but softly.
const THROW_VOLUME: f32 = 0.18;
const CUSHION_VOLUME: f32 = 0.34;
const CLASH_MAX_VOLUME: f32 = 0.85;
const CLASH_MIN_IMPACT: f32 = 20.0;

#[derive(Resource)]
struct SumoSounds {
    clash: Handle<AudioSource>,
    dash: Handle<AudioSource>,
    ring_out: Handle<AudioSource>,
}

/// Plays Sumo's clash, charge stomp, and ring-out sounds on every peer.
pub(super) struct SumoSoundsPlugin;

impl Plugin for SumoSoundsPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Startup, load_sounds);
        app.add_observer(play_clash_sound);
        app.add_observer(play_charge_sound);
        app.add_observer(play_ring_out_sound);
        app.add_observer(play_throw_sound);
        app.add_observer(play_cushion_sound);
    }
}

fn load_sounds(assets: Res<AssetServer>, mut commands: Commands) {
    commands.insert_resource(SumoSounds {
        clash: assets.load(CLASH_SOUND),
        dash: assets.load(DASH_SOUND),
        ring_out: assets.load(RING_OUT_SOUND),
    });
}

fn clash_volume(impact: f32) -> Option<f32> {
    let hardest = 1.6 * CHARGE_SPEED;
    (impact >= CLASH_MIN_IMPACT).then(|| CLASH_MAX_VOLUME * (impact / hardest).min(1.0).sqrt())
}

fn play_clash_sound(
    trigger: On<SumoWrestlersClashed>,
    sounds: Option<Res<SumoSounds>>,
    mut commands: Commands,
) {
    let Some(sounds) = sounds else {
        return;
    };
    if let Some(volume) = clash_volume(trigger.impact) {
        play_varied_sound(&mut commands, &sounds.clash, volume);
    }
}

fn play_charge_sound(
    _trigger: On<SumoWrestlerCharged>,
    sounds: Option<Res<SumoSounds>>,
    mut commands: Commands,
) {
    let Some(sounds) = sounds else {
        return;
    };
    play_varied_sound(&mut commands, &sounds.dash, DASH_VOLUME);
}

fn play_ring_out_sound(
    _trigger: On<SumoWrestlerEliminated>,
    sounds: Option<Res<SumoSounds>>,
    mut commands: Commands,
) {
    let Some(sounds) = sounds else {
        return;
    };
    play_sound(&mut commands, &sounds.ring_out, RING_OUT_VOLUME);
}

fn play_throw_sound(
    _trigger: On<CushionThrown>,
    sounds: Option<Res<SumoSounds>>,
    mut commands: Commands,
) {
    if let Some(sounds) = sounds {
        play_varied_sound(&mut commands, &sounds.dash, THROW_VOLUME);
    }
}

fn play_cushion_sound(
    _trigger: On<CushionLanded>,
    sounds: Option<Res<SumoSounds>>,
    mut commands: Commands,
) {
    if let Some(sounds) = sounds {
        play_varied_sound(&mut commands, &sounds.clash, CUSHION_VOLUME);
    }
}
