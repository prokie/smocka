//! What shooting and being shot feel like through the player's eyes: the gun and camera kick when
//! firing, a red flash at the screen's edges when hit, and on a knockout a moment's freeze and a
//! shake.
//!
//! Only the view moves. [`LookAngles`](crate::minigames::shooter3d::LookAngles) and the simulation
//! never see any of it, so it can't spoil anyone's aim for longer than it shows.

use bevy::prelude::*;

use crate::minigames::shooter3d::PHASE;
use crate::minigames::shooter3d::body::{ShooterHurt, ShooterKnockedOut, ShooterRespawned};
use crate::minigames::shooter3d::shots::PaintBall;
use crate::minigames::shooter3d::spectate::Viewpoint;

/// How long the kick of a shot takes to settle (seconds). Shorter than the time between shots.
const KICK_TIME: f32 = 0.14;
/// How far up a shot kicks the camera (radians).
const KICK_PITCH: f32 = 0.5_f32.to_radians();
/// How far back a shot kicks the gun (metres).
const KICK_BACK: f32 = 0.08;

/// How long a full shake takes to settle (seconds).
const SHAKE_TIME: f32 = 0.5;
/// How far a full shake turns the camera (radians).
const SHAKE_ANGLE: f32 = 2.5_f32.to_radians();
/// How hard the camera shakes for a player who knocks someone out. Being knocked out is 1.
const SCORED_SHAKE: f32 = 0.5;
/// How long the view freezes when knocked out (seconds): three frames at 60 Hz.
const FREEZE_TIME: f32 = 0.05;

/// How long a full flash takes to fade (seconds).
const FLASH_TIME: f32 = 0.6;
/// How strongly the screen flashes when hit. Being knocked out is 1.
const HURT_FLASH: f32 = 0.6;
/// The edges of the screen at a full flash.
const FLASH_COLOR: Color = Color::srgba(0.85, 0.05, 0.05, 0.75);
/// How far out from the middle of the screen the flash starts, so it never hides the crosshair
/// (percent of the way to a corner).
const FLASH_CLEAR_PERCENT: f32 = 40.0;

/// Where the gun rests in front of the camera.
pub(super) const GUN_REST: Vec3 = Vec3::new(0.26, -0.22, -0.46);

/// Marker on the first-person gun, a child of the camera.
#[derive(Component)]
pub(super) struct ViewGun;

/// The red edges of the screen when hit.
#[derive(Component)]
struct DamageFlash;

/// How much of each effect is left. Each goes from 1 (or less) down to 0, except `freeze`, which
/// is in seconds.
#[derive(Resource, Debug, Default, Clone, Copy, PartialEq)]
pub(super) struct Feel {
    kick: f32,
    shake: f32,
    flash: f32,
    freeze: f32,
}

impl Feel {
    /// Whether the camera should stay exactly as it is.
    pub(super) fn frozen(self) -> bool {
        self.freeze > 0.0
    }

    /// How far the camera is turned off where the player looks, `time` seconds into the app.
    pub(super) fn turn(self, time: f32) -> Quat {
        let shake = self.shake * self.shake * SHAKE_ANGLE;
        // Unrelated speeds, so the three never line up into a visible circle.
        let wobble = |speed: f32, start: f32| shake * (time * speed + start).sin();
        Quat::from_euler(
            EulerRot::YXZ,
            wobble(47.0, 0.0),
            wobble(61.0, 1.3) + self.kick * self.kick * KICK_PITCH,
            wobble(37.0, 2.1),
        )
    }

    /// Let `dt` seconds pass. While frozen, nothing else fades.
    fn fade(&mut self, dt: f32) {
        if self.frozen() {
            self.freeze -= dt;
            return;
        }
        self.kick = (self.kick - dt / KICK_TIME).max(0.0);
        self.shake = (self.shake - dt / SHAKE_TIME).max(0.0);
        self.flash = (self.flash - dt / FLASH_TIME).max(0.0);
    }
}

/// Kicks, shakes, freezes and flashes the view of the player whose eyes this peer sees through.
pub(super) struct FeelPlugin;

impl Plugin for FeelPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Feel>();
        app.add_systems(OnEnter(PHASE), (settle, spawn_flash));
        app.add_observer(kick_when_firing);
        app.add_observer(flash_when_hurt);
        app.add_observer(shake_on_knockout);
        app.add_observer(settle_on_respawn);
        app.add_systems(
            Update,
            (fade_feel, (kick_gun, show_flash))
                .chain()
                .run_if(in_state(PHASE)),
        );
    }
}

fn settle(mut feel: ResMut<Feel>) {
    *feel = Feel::default();
}

fn spawn_flash(mut commands: Commands) {
    commands.spawn((
        DamageFlash,
        // Under the HUD, which has to stay readable.
        GlobalZIndex(-1),
        Pickable::IGNORE,
        Visibility::Hidden,
        Node {
            position_type: PositionType::Absolute,
            width: percent(100.0),
            height: percent(100.0),
            ..default()
        },
        flash_gradient(0.0),
        DespawnOnExit(PHASE),
    ));
}

/// Red towards the corners, clear in the middle, at `strength` from 0 to 1.
fn flash_gradient(strength: f32) -> BackgroundGradient {
    BackgroundGradient::from(RadialGradient::new(
        UiPosition::CENTER,
        RadialGradientShape::FarthestCorner,
        vec![
            ColorStop::percent(FLASH_COLOR.with_alpha(0.0), FLASH_CLEAR_PERCENT),
            ColorStop::percent(
                FLASH_COLOR.with_alpha(FLASH_COLOR.alpha() * strength),
                100.0,
            ),
        ],
    ))
}

fn kick_when_firing(
    fired: On<Add<PaintBall>>,
    balls: Query<&PaintBall>,
    viewpoint: Viewpoint,
    mut feel: ResMut<Feel>,
) {
    if balls
        .get(fired.entity)
        .is_ok_and(|ball| viewpoint.player() == Some(ball.shooter))
    {
        feel.kick = 1.0;
    }
}

fn flash_when_hurt(hurt: On<ShooterHurt>, viewpoint: Viewpoint, mut feel: ResMut<Feel>) {
    if viewpoint.player() == Some(hurt.0) {
        feel.flash = feel.flash.max(HURT_FLASH);
    }
}

fn shake_on_knockout(
    knockout: On<ShooterKnockedOut>,
    viewpoint: Viewpoint,
    mut feel: ResMut<Feel>,
) {
    let viewed = viewpoint.player();
    if viewed == Some(knockout.victim) {
        feel.freeze = FREEZE_TIME;
        feel.shake = 1.0;
        feel.flash = 1.0;
    } else if viewed == Some(knockout.shooter) {
        feel.shake = feel.shake.max(SCORED_SHAKE);
    }
}

fn settle_on_respawn(
    respawned: On<ShooterRespawned>,
    viewpoint: Viewpoint,
    mut feel: ResMut<Feel>,
) {
    if viewpoint.player() == Some(respawned.0) {
        *feel = Feel::default();
    }
}

fn fade_feel(time: Res<Time>, mut feel: ResMut<Feel>) {
    feel.fade(time.delta_secs());
}

fn kick_gun(feel: Res<Feel>, mut guns: Query<&mut Transform, With<ViewGun>>) {
    for mut gun in &mut guns {
        gun.translation = GUN_REST + Vec3::Z * (feel.kick * KICK_BACK);
    }
}

fn show_flash(
    feel: Res<Feel>,
    flash: Single<(&mut BackgroundGradient, &mut Visibility), With<DamageFlash>>,
) {
    let (mut gradient, mut visibility) = flash.into_inner();
    if feel.flash <= 0.0 {
        visibility.set_if_neq(Visibility::Hidden);
        return;
    }
    visibility.set_if_neq(Visibility::Inherited);
    *gradient = flash_gradient(feel.flash);
}

#[cfg(test)]
mod tests {
    use bevy::prelude::*;
    use lightyear::prelude::PeerId;

    use super::{
        FLASH_TIME, FREEZE_TIME, Feel, KICK_PITCH, SHAKE_ANGLE, flash_when_hurt, shake_on_knockout,
    };
    use crate::minigames::shooter3d::body::{ShooterHurt, ShooterKnockedOut};
    use crate::minigames::shooter3d::spectate::Watched;

    #[test]
    fn a_still_view_is_not_turned() {
        assert!(Feel::default().turn(12.3).angle_between(Quat::IDENTITY) < 1e-4);
    }

    #[test]
    fn a_kick_turns_the_view_up_and_shaking_stays_small() {
        let kicked = Feel {
            kick: 1.0,
            ..default()
        };
        let forward = kicked.turn(0.0) * Vec3::NEG_Z;
        assert!((forward.y - KICK_PITCH.sin()).abs() < 1e-5, "{forward}");

        let shaken = Feel {
            shake: 1.0,
            ..default()
        };
        for step in 0..200 {
            let turned = shaken.turn(step as f32 * 0.01);
            assert!(turned.angle_between(Quat::IDENTITY) < SHAKE_ANGLE * 2.0);
        }
    }

    #[test]
    fn only_the_viewed_players_hits_and_knockouts_are_felt() {
        let [ada, bo, cy] = [1, 2, 3].map(PeerId::Netcode);
        let mut world = World::new();
        world.init_resource::<Feel>();
        world.insert_resource(Watched(Some(ada)));
        world.add_observer(flash_when_hurt);
        world.add_observer(shake_on_knockout);

        world.trigger(ShooterHurt(bo));
        world.trigger(ShooterKnockedOut {
            victim: bo,
            shooter: cy,
        });
        assert_eq!(*world.resource::<Feel>(), Feel::default());

        world.trigger(ShooterHurt(ada));
        assert!(world.resource::<Feel>().flash > 0.0);

        // Knocking someone out shakes, being knocked out freezes too.
        world.trigger(ShooterKnockedOut {
            victim: bo,
            shooter: ada,
        });
        let scored = *world.resource::<Feel>();
        assert!(scored.shake > 0.0 && !scored.frozen());
        world.trigger(ShooterKnockedOut {
            victim: ada,
            shooter: bo,
        });
        let down = *world.resource::<Feel>();
        assert!(down.shake > scored.shake && down.frozen());
    }

    #[test]
    fn effects_wait_for_the_freeze_then_fade_away() {
        let mut feel = Feel {
            kick: 1.0,
            shake: 1.0,
            flash: 1.0,
            freeze: FREEZE_TIME,
        };
        feel.fade(FREEZE_TIME);
        assert!(!feel.frozen());
        assert!((feel.shake - 1.0).abs() < 1e-6);
        feel.fade(FLASH_TIME);
        assert!(feel.turn(1.0).angle_between(Quat::IDENTITY) < 1e-4);
        assert!(feel.flash <= 0.0);
    }
}
