//! Sumo's sounds: car bumps, ring-out knockouts, and the local car's engine.

use bevy::prelude::*;
use lightyear::prelude::input::native::InputMarker;

use super::bumps::SumoCarsBumped;
use super::car::{SumoCarDashed, SumoCarEliminated, SumoCarState};
use super::config::MAX_SPEED;
use super::{PHASE, SumoInput};
use crate::sound::{Sound, play_sound, play_varied_sound};

const BUMP_SOUND: &str = "minigames/racing/bump.wav";
const DASH_SOUND: &str = "minigames/sumo/dash.wav";
const ENGINE_SOUND: &str = "minigames/racing/engine.wav";
const KNOCKOUT_SOUND: &str = "minigames/shootout/knockout.wav";

const DASH_VOLUME: f32 = 0.55;
const ENGINE_VOLUME: f32 = 0.22;
const KNOCKOUT_VOLUME: f32 = 0.6;
const BUMP_MAX_VOLUME: f32 = 0.8;
const BUMP_MIN_IMPACT: f32 = 20.0;
const ENGINE_IDLE_SPEED: f32 = 0.7;
const ENGINE_TOP_SPEED: f32 = 2.0;
const ENGINE_SPEED_STEP: f32 = 0.01;

#[derive(Component)]
struct SumoEngineSound;

type OwnSumoCar = With<InputMarker<SumoInput>>;

#[derive(Resource)]
struct SumoSounds {
    bump: Handle<AudioSource>,
    dash: Handle<AudioSource>,
    engine: Handle<AudioSource>,
    knockout: Handle<AudioSource>,
}

/// Plays Sumo's bump, dash, knockout and engine sounds on every peer.
pub(super) struct SumoSoundsPlugin;

impl Plugin for SumoSoundsPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Startup, load_sounds);
        app.add_observer(play_bump_sound);
        app.add_observer(play_dash_sound);
        app.add_observer(play_knockout_sound);
        app.add_systems(
            Update,
            (run_engine_sound, rev_engine_sound).run_if(in_state(PHASE)),
        );
    }
}

fn load_sounds(assets: Res<AssetServer>, mut commands: Commands) {
    commands.insert_resource(SumoSounds {
        bump: assets.load(BUMP_SOUND),
        dash: assets.load(DASH_SOUND),
        engine: assets.load(ENGINE_SOUND),
        knockout: assets.load(KNOCKOUT_SOUND),
    });
}

fn bump_volume(impact: f32) -> Option<f32> {
    let hardest = 2.0 * MAX_SPEED;
    (impact >= BUMP_MIN_IMPACT).then(|| BUMP_MAX_VOLUME * (impact / hardest).min(1.0).sqrt())
}

fn engine_speed(speed: f32) -> f32 {
    let throttle = (speed.abs() / MAX_SPEED).min(1.0);
    ENGINE_IDLE_SPEED + (ENGINE_TOP_SPEED - ENGINE_IDLE_SPEED) * throttle
}

fn play_bump_sound(
    trigger: On<SumoCarsBumped>,
    sounds: Option<Res<SumoSounds>>,
    mut commands: Commands,
) {
    let Some(sounds) = sounds else {
        return;
    };
    if let Some(volume) = bump_volume(trigger.impact) {
        play_varied_sound(&mut commands, &sounds.bump, volume);
    }
}

fn play_dash_sound(
    _trigger: On<SumoCarDashed>,
    sounds: Option<Res<SumoSounds>>,
    mut commands: Commands,
) {
    let Some(sounds) = sounds else {
        return;
    };
    play_varied_sound(&mut commands, &sounds.dash, DASH_VOLUME);
}

fn play_knockout_sound(
    _trigger: On<SumoCarEliminated>,
    sounds: Option<Res<SumoSounds>>,
    mut commands: Commands,
) {
    let Some(sounds) = sounds else {
        return;
    };
    play_sound(&mut commands, &sounds.knockout, KNOCKOUT_VOLUME);
}

fn run_engine_sound(
    own_car: Query<(), OwnSumoCar>,
    engine: Query<Entity, With<SumoEngineSound>>,
    sounds: Res<SumoSounds>,
    mut commands: Commands,
) {
    let driving = !own_car.is_empty();
    if driving && engine.is_empty() {
        commands.spawn((
            SumoEngineSound,
            Sound::effect(ENGINE_VOLUME),
            AudioPlayer::new(sounds.engine.clone()),
            PlaybackSettings::LOOP.with_speed(ENGINE_IDLE_SPEED),
            DespawnOnExit(PHASE),
        ));
    } else if !driving {
        for entity in &engine {
            commands.entity(entity).despawn();
        }
    }
}

fn rev_engine_sound(
    own_car: Query<&SumoCarState, OwnSumoCar>,
    mut sink: Query<&mut AudioSink, With<SumoEngineSound>>,
) {
    let (Ok(state), Ok(sink)) = (own_car.single(), sink.single_mut()) else {
        return;
    };
    let wanted = engine_speed(state.speed);
    if (sink.speed() - wanted).abs() >= ENGINE_SPEED_STEP {
        sink.set_speed(wanted);
    }
}
