//! 3D Shooter's sounds: firing, paint splatting, taking and landing hits, knockouts, respawning and
//! picking up weapons. They're Shootout's sounds, for now.
//!
//! Each peer plays them locally from what it sees. Anything that happens somewhere in the arena is
//! quieter further from the camera; what happens to the player whose eyes this peer sees through
//! is always heard in full.

use std::time::Duration;

use avian3d::prelude::Position;
use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use lightyear::prelude::PeerId;

use super::body::{Shooter, ShooterHurt, ShooterKnockedOut, ShooterRespawned};
use super::pickups::WeaponPickedUp;
use super::shots::{
    LocalHitConfirmed, PaintBall, PaintBallPlayerHit, PaintBallPosition, PaintBallWallHit,
};
use super::spectate::Viewpoint;
use crate::camera::GameplayCamera;
use crate::sound::{play_sound, play_varied_sound, sound_effect_at_speed};

const SHOT_SOUND: &str = "minigames/shootout/shot.wav";
const SPLAT_SOUND: &str = "minigames/shootout/wall_hit.wav";
const HIT_SOUND: &str = "minigames/shootout/hit.wav";
const KNOCKOUT_SOUND: &str = "minigames/shootout/knockout.wav";
/// For respawning and for weapons.
const PICKUP_SOUND: &str = "minigames/shootout/pickup.wav";

const SHOT_VOLUME: f32 = 0.45;
const SPLAT_VOLUME: f32 = 0.35;
const HIT_VOLUME: f32 = 0.5;
const HURT_VOLUME: f32 = 0.65;
const KNOCKOUT_VOLUME: f32 = 0.65;
const RESPAWN_VOLUME: f32 = 0.45;
const WEAPON_VOLUME: f32 = 0.6;

/// Taking a hit plays [`HIT_SOUND`] this much slower and lower than landing one, to tell the two
/// apart.
const HURT_SPEED: f32 = 0.65;
/// Picking up a weapon plays [`PICKUP_SOUND`] this much faster and higher than respawning.
const WEAPON_SPEED: f32 = 1.25;
/// How far away something is still heard in full (metres). Past it, twice as far is half as loud.
const FULL_VOLUME_DISTANCE: f32 = 4.0;

/// How much of its volume is left of a sound made `distance` metres from the camera, from 0 to 1.
pub fn volume_at(distance: f32) -> f32 {
    FULL_VOLUME_DISTANCE / distance.max(FULL_VOLUME_DISTANCE)
}

#[derive(Resource)]
struct Shooter3dSounds {
    shot: Handle<AudioSource>,
    splat: Handle<AudioSource>,
    hit: Handle<AudioSource>,
    knockout: Handle<AudioSource>,
    pickup: Handle<AudioSource>,
}

/// Plays 3D Shooter's sounds on every peer.
pub struct Shooter3dSoundsPlugin;

impl Plugin for Shooter3dSoundsPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Startup, load_sounds);
        app.add_observer(play_shot_sound);
        app.add_observer(play_wall_splat_sound);
        app.add_observer(play_player_splat_sound);
        app.add_observer(play_landed_hit_sound);
        app.add_observer(play_hurt_sound);
        app.add_observer(play_knockout_sound);
        app.add_observer(play_respawn_sound);
        app.add_observer(play_weapon_sound);
    }
}

fn load_sounds(assets: Res<AssetServer>, mut commands: Commands) {
    commands.insert_resource(Shooter3dSounds {
        shot: assets.load(SHOT_SOUND),
        splat: assets.load(SPLAT_SOUND),
        hit: assets.load(HIT_SOUND),
        knockout: assets.load(KNOCKOUT_SOUND),
        pickup: assets.load(PICKUP_SOUND),
    });
}

/// Where this peer hears from.
#[derive(SystemParam)]
struct Ears<'w, 's> {
    camera: Query<'w, 's, &'static Transform, With<GameplayCamera>>,
    shooters: Query<'w, 's, (&'static Shooter, &'static Position)>,
}

impl Ears<'_, '_> {
    /// [`volume_at`] the distance from the camera to `position`.
    fn volume_at(&self, position: Vec3) -> f32 {
        self.camera.iter().next().map_or(1.0, |camera| {
            volume_at(camera.translation.distance(position))
        })
    }

    /// [`volume_at`] the distance from the camera to `player`. Full if they're gone.
    fn volume_of(&self, player: PeerId) -> f32 {
        self.shooters
            .iter()
            .find(|(shooter, _)| shooter.owner == player)
            .map_or(1.0, |(_, position)| self.volume_at(position.0))
    }
}

/// Once for each shot, however many balls it fires: `last` is whose sound played last, and when.
fn play_shot_sound(
    fired: On<Add<PaintBall>>,
    time: Res<Time<Real>>,
    balls: Query<(&PaintBall, &PaintBallPosition)>,
    ears: Ears,
    sounds: Option<Res<Shooter3dSounds>>,
    mut last: Local<Option<(PeerId, Duration)>>,
    mut commands: Commands,
) {
    if let (Some(sounds), Ok((ball, position))) = (sounds, balls.get(fired.entity)) {
        let shot = Some((ball.shooter, time.elapsed()));
        if *last == shot {
            return;
        }
        *last = shot;
        let volume = SHOT_VOLUME * ears.volume_at(position.0);
        play_varied_sound(&mut commands, &sounds.shot, volume);
    }
}

fn play_wall_splat_sound(
    hit: On<PaintBallWallHit>,
    ears: Ears,
    sounds: Option<Res<Shooter3dSounds>>,
    mut commands: Commands,
) {
    if let Some(sounds) = sounds {
        let volume = SPLAT_VOLUME * ears.volume_at(hit.position);
        play_varied_sound(&mut commands, &sounds.splat, volume);
    }
}

fn play_player_splat_sound(
    hit: On<PaintBallPlayerHit>,
    ears: Ears,
    sounds: Option<Res<Shooter3dSounds>>,
    mut commands: Commands,
) {
    if let Some(sounds) = sounds {
        let volume = SPLAT_VOLUME * ears.volume_at(hit.position);
        play_varied_sound(&mut commands, &sounds.splat, volume);
    }
}

fn play_landed_hit_sound(
    _hit: On<LocalHitConfirmed>,
    sounds: Option<Res<Shooter3dSounds>>,
    mut commands: Commands,
) {
    if let Some(sounds) = sounds {
        play_varied_sound(&mut commands, &sounds.hit, HIT_VOLUME);
    }
}

fn play_hurt_sound(
    hurt: On<ShooterHurt>,
    viewpoint: Viewpoint,
    sounds: Option<Res<Shooter3dSounds>>,
    mut commands: Commands,
) {
    if let Some(sounds) = sounds
        && viewpoint.player() == Some(hurt.0)
    {
        commands.spawn(sound_effect_at_speed(&sounds.hit, HURT_VOLUME, HURT_SPEED));
    }
}

fn play_knockout_sound(
    knockout: On<ShooterKnockedOut>,
    viewpoint: Viewpoint,
    ears: Ears,
    sounds: Option<Res<Shooter3dSounds>>,
    mut commands: Commands,
) {
    let Some(sounds) = sounds else {
        return;
    };
    let viewed = viewpoint.player();
    let loudness = if viewed == Some(knockout.shooter) || viewed == Some(knockout.victim) {
        1.0
    } else {
        ears.volume_of(knockout.victim)
    };
    play_sound(&mut commands, &sounds.knockout, KNOCKOUT_VOLUME * loudness);
}

fn play_respawn_sound(
    respawned: On<ShooterRespawned>,
    viewpoint: Viewpoint,
    sounds: Option<Res<Shooter3dSounds>>,
    mut commands: Commands,
) {
    if let Some(sounds) = sounds
        && viewpoint.player() == Some(respawned.0)
    {
        play_sound(&mut commands, &sounds.pickup, RESPAWN_VOLUME);
    }
}

/// Everyone nearby hears someone get a weapon, to know to look out for them.
fn play_weapon_sound(
    picked_up: On<WeaponPickedUp>,
    viewpoint: Viewpoint,
    ears: Ears,
    sounds: Option<Res<Shooter3dSounds>>,
    mut commands: Commands,
) {
    if let Some(sounds) = sounds {
        let loudness = if viewpoint.player() == Some(picked_up.owner) {
            1.0
        } else {
            ears.volume_of(picked_up.owner)
        };
        let volume = WEAPON_VOLUME * loudness;
        commands.spawn(sound_effect_at_speed(&sounds.pickup, volume, WEAPON_SPEED));
    }
}

#[cfg(test)]
mod tests {
    use super::{FULL_VOLUME_DISTANCE, volume_at};

    #[test]
    fn sounds_are_full_up_close_and_halve_with_each_doubling() {
        for near in [0.0, FULL_VOLUME_DISTANCE] {
            assert!((volume_at(near) - 1.0).abs() < 1e-6);
        }
        assert!((volume_at(FULL_VOLUME_DISTANCE * 2.0) - 0.5).abs() < 1e-6);
        assert!((volume_at(FULL_VOLUME_DISTANCE * 4.0) - 0.25).abs() < 1e-6);
    }
}
