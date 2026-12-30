//! What shooting and being shot feel like through the player's eyes: the camera and the gun (see
//! [`gun`](super::gun)) kick when firing, the screen's edges flash red when hit, and a knockout
//! freezes and shakes the view like in every minigame (see
//! [`impact`](smocka_shared::minigames::impact)). What it looks like from then on is in
//! [`knockout`](super::knockout).
//!
//! Only the view moves. [`LookAngles`](crate::LookAngles) and the simulation
//! never see any of it, so it can't spoil anyone's aim for longer than it shows.

use bevy::prelude::*;

use super::knockout::Down;
use crate::PHASE;
use crate::body::{ShooterHurt, ShooterKnockedOut, ShooterRespawned};
use crate::shots::{PaintBall, PaintBallPlayerHit};
use crate::spectate::Viewpoint;
use smocka_shared::minigames::impact::{Impact, unfrozen};

/// How long the kick of a shot takes to settle (seconds). Shorter than the time between shots, but
/// not than that of rapid fire: its gun never quite settles.
const KICK_TIME: f32 = 0.14;
/// How far up a shot kicks the camera (radians).
const KICK_PITCH: f32 = 0.5_f32.to_radians();
/// Directional camera kick strength when hit by a paint ball.
const HURT_KICK: f32 = 0.65;

/// How hard the camera shakes for a player who's knocked out, and for whoever did it.
const KNOCKED_OUT_SHAKE: f32 = 1.0;
const SCORED_SHAKE: f32 = 0.37;

/// How long a full flash takes to fade (seconds).
const FLASH_TIME: f32 = 0.6;
/// How strongly the screen flashes when hit. Being knocked out is 1.
const HURT_FLASH: f32 = 0.6;
/// How strong it stays for as long as the player is knocked out.
const DOWN_FLASH: f32 = 0.35;
/// The edges of the screen at a full flash.
const FLASH_COLOR: Color = Color::srgba(0.85, 0.05, 0.05, 0.75);
/// How far out from the middle of the screen the flash starts, so it never hides the crosshair
/// (percent of the way to a corner).
const FLASH_CLEAR_PERCENT: f32 = 40.0;

/// The red edges of the screen when hit.
#[derive(Component)]
struct DamageFlash;

/// How much of each effect is left. Each goes from 1 (or less) down to 0.
#[derive(Resource, Debug, Default, Clone, Copy, PartialEq)]
pub(super) struct Feel {
    kick: f32,
    flash: f32,
}

impl Feel {
    /// How much of the last shot's kick is left, from 1 to 0.
    pub(super) fn kick(self) -> f32 {
        self.kick
    }

    /// How far the kick turns the camera up from where the player looks.
    pub(super) fn turn(self) -> Quat {
        Quat::from_rotation_x(self.kick * self.kick * KICK_PITCH)
    }

    /// Let `dt` seconds pass.
    fn fade(&mut self, dt: f32) {
        self.kick = (self.kick - dt / KICK_TIME).max(0.0);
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
        app.add_observer(kick_when_hit);
        app.add_observer(flash_when_hurt);
        app.add_observer(shake_on_knockout);
        app.add_observer(settle_on_respawn);
        app.add_systems(
            Update,
            (fade_feel.run_if(unfrozen), show_flash)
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

fn kick_when_hit(hit: On<PaintBallPlayerHit>, viewpoint: Viewpoint, mut impact: ResMut<Impact>) {
    if viewpoint.player() == Some(hit.victim) {
        impact.kick(hit.direction, HURT_KICK);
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
    mut impact: ResMut<Impact>,
) {
    let viewed = viewpoint.player();
    if viewed == Some(knockout.victim) {
        impact.knockout(KNOCKED_OUT_SHAKE);
        feel.flash = 1.0;
    } else if viewed == Some(knockout.shooter) {
        impact.shake(SCORED_SHAKE);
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

fn show_flash(
    feel: Res<Feel>,
    down: Res<Down>,
    flash: Single<(&mut BackgroundGradient, &mut Visibility), With<DamageFlash>>,
) {
    let (mut gradient, mut visibility) = flash.into_inner();
    let strength = feel.flash.max(DOWN_FLASH * down.drained());
    if strength <= 0.0 {
        visibility.set_if_neq(Visibility::Hidden);
        return;
    }
    visibility.set_if_neq(Visibility::Inherited);
    *gradient = flash_gradient(strength);
}

#[cfg(test)]
mod tests {
    use bevy::prelude::*;
    use lightyear::prelude::PeerId;

    use super::{
        FLASH_TIME, Feel, HURT_KICK, KICK_PITCH, KNOCKED_OUT_SHAKE, SCORED_SHAKE, flash_when_hurt,
        kick_when_hit, shake_on_knockout,
    };
    use crate::body::{ShooterHurt, ShooterKnockedOut};
    use crate::shots::PaintBallPlayerHit;
    use crate::spectate::Watched;
    use smocka_shared::minigames::impact::Impact;

    #[test]
    fn a_kick_turns_the_view_up_and_then_fades_away_like_the_flash() {
        let mut feel = Feel {
            kick: 1.0,
            flash: 1.0,
        };
        let forward = feel.turn() * Vec3::NEG_Z;
        assert!((forward.y - KICK_PITCH.sin()).abs() < 1e-5, "{forward}");
        feel.fade(FLASH_TIME);
        assert_eq!(feel, Feel::default());
        assert_eq!(feel.turn(), Quat::IDENTITY);
    }

    #[test]
    fn only_the_viewed_players_hits_and_knockouts_are_felt() {
        let [ada, bo, cy] = [1, 2, 3].map(PeerId::Netcode);
        let mut world = World::new();
        world.init_resource::<Feel>();
        world.init_resource::<Impact>();
        world.insert_resource(Watched(Some(ada)));
        world.add_observer(flash_when_hurt);
        world.add_observer(shake_on_knockout);

        world.trigger(ShooterHurt(bo));
        world.trigger(ShooterKnockedOut {
            victim: bo,
            shooter: cy,
        });
        assert_eq!(*world.resource::<Feel>(), Feel::default());
        assert_eq!(*world.resource::<Impact>(), Impact::default());

        world.trigger(ShooterHurt(ada));
        assert!(world.resource::<Feel>().flash > 0.0);

        // Knocking someone out shakes, being knocked out freezes too.
        world.trigger(ShooterKnockedOut {
            victim: bo,
            shooter: ada,
        });
        let mut expected = Impact::default();
        expected.shake(SCORED_SHAKE);
        assert_eq!(*world.resource::<Impact>(), expected);
        world.trigger(ShooterKnockedOut {
            victim: ada,
            shooter: bo,
        });
        expected.knockout(KNOCKED_OUT_SHAKE);
        assert_eq!(*world.resource::<Impact>(), expected);
        assert!(expected.is_frozen());
    }

    #[test]
    fn taking_a_paint_ball_kicks_only_the_viewed_players_camera_directionally() {
        let [ada, bo] = [1, 2].map(PeerId::Netcode);
        let mut world = World::new();
        world.init_resource::<Impact>();
        world.insert_resource(Watched(Some(ada)));
        world.add_observer(kick_when_hit);

        world.trigger(PaintBallPlayerHit {
            victim: bo,
            position: Vec3::ZERO,
            direction: Vec3::X,
            color: 0,
        });
        assert_eq!(*world.resource::<Impact>(), Impact::default());

        world.trigger(PaintBallPlayerHit {
            victim: ada,
            position: Vec3::ZERO,
            direction: Vec3::X,
            color: 0,
        });
        let mut expected = Impact::default();
        expected.kick(Vec3::X, HURT_KICK);
        assert_eq!(*world.resource::<Impact>(), expected);
    }
}
