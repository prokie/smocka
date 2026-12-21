//! Dodge's sounds: cannons, blasts, laser arms lighting up, jumps, hits and knockouts. Each peer
//! plays them locally from what it sees.

use bevy::prelude::*;
use lightyear::prelude::input::native::InputMarker;

use super::dodge_input::DodgeInput;
use super::dodger::{DodgerHurt, DodgerKnockedOut};
use super::visuals::{BallBurst, BombExploded, CannonFired, DodgerJumped, LaserLit};
use crate::sound::{play_sound, play_varied_sound, sound_effect_at_speed};

const CANNON_VOLUME: f32 = 0.45;
const BURST_VOLUME: f32 = 0.18;
const BLAST_VOLUME: f32 = 0.5;
const LASER_VOLUME: f32 = 0.45;
const JUMP_VOLUME: f32 = 0.3;
const HURT_VOLUME: f32 = 0.65;
const KNOCKOUT_VOLUME: f32 = 0.6;
/// How loud what happens to other players is, next to this one.
const OTHERS: f32 = 0.45;
/// A cannonball breaking on the hub is a small, high blast.
const BURST_SPEED: f32 = 1.8;

#[derive(Resource)]
struct DodgeSounds {
    cannon: Handle<AudioSource>,
    blast: Handle<AudioSource>,
    laser: Handle<AudioSource>,
    jump: Handle<AudioSource>,
    hurt: Handle<AudioSource>,
    knockout: Handle<AudioSource>,
}

/// Plays Dodge's sounds on every peer.
pub struct DodgeSoundsPlugin;

impl Plugin for DodgeSoundsPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Startup, load_sounds);
        app.add_observer(play_cannon);
        app.add_observer(play_ball_burst);
        app.add_observer(play_blast);
        app.add_observer(play_laser);
        app.add_observer(play_jump);
        app.add_observer(play_hurt);
        app.add_observer(play_knockout);
    }
}

fn load_sounds(assets: Res<AssetServer>, mut commands: Commands) {
    commands.insert_resource(DodgeSounds {
        cannon: assets.load("minigames/dodge/cannon.wav"),
        blast: assets.load("minigames/dodge/blast.wav"),
        laser: assets.load("minigames/dodge/laser.wav"),
        jump: assets.load("minigames/dodge/jump.wav"),
        hurt: assets.load("minigames/dodge/hurt.wav"),
        knockout: assets.load("minigames/dodge/knockout.wav"),
    });
}

fn play_cannon(_: On<CannonFired>, sounds: Res<DodgeSounds>, mut commands: Commands) {
    play_varied_sound(&mut commands, &sounds.cannon, CANNON_VOLUME);
}

fn play_ball_burst(_: On<BallBurst>, sounds: Res<DodgeSounds>, mut commands: Commands) {
    commands.spawn(sound_effect_at_speed(
        &sounds.blast,
        BURST_VOLUME,
        BURST_SPEED,
    ));
}

fn play_blast(_: On<BombExploded>, sounds: Res<DodgeSounds>, mut commands: Commands) {
    play_varied_sound(&mut commands, &sounds.blast, BLAST_VOLUME);
}

fn play_laser(_: On<LaserLit>, sounds: Res<DodgeSounds>, mut commands: Commands) {
    play_sound(&mut commands, &sounds.laser, LASER_VOLUME);
}

fn play_jump(jumped: On<DodgerJumped>, sounds: Res<DodgeSounds>, mut commands: Commands) {
    let volume = if jumped.own { 1.0 } else { OTHERS };
    play_varied_sound(&mut commands, &sounds.jump, JUMP_VOLUME * volume);
}

fn play_hurt(
    hurt: On<DodgerHurt>,
    own: Query<(), With<InputMarker<DodgeInput>>>,
    sounds: Res<DodgeSounds>,
    mut commands: Commands,
) {
    let volume = if own.contains(hurt.dodger) {
        1.0
    } else {
        OTHERS
    };
    play_varied_sound(&mut commands, &sounds.hurt, HURT_VOLUME * volume);
}

fn play_knockout(_: On<DodgerKnockedOut>, sounds: Res<DodgeSounds>, mut commands: Commands) {
    play_sound(&mut commands, &sounds.knockout, KNOCKOUT_VOLUME);
}
