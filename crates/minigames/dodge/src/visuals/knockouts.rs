//! Dodgers who are knocked out go flying: a loose-limbed copy tumbles over the floor, off the hub
//! and down the shaft (see [`tumble`](smocka_shared::minigames::tumble)). Local to each peer.

use bevy::prelude::*;

use super::{insert_figure, pointing};
use crate::PHASE;
use crate::config::{
    ARENA_RADIUS, GRAVITY, HUB_HEIGHT, HUB_RADIUS, KNOCK_SPEED, KNOCK_UP_SPEED, PLAYER_HEIGHT,
};
use crate::dodger::{DodgerKnockedOut, on_floor};
use smocka_shared::minigames::impact::unfrozen;
use smocka_shared::minigames::runner_figure::RunnerFigure;
use smocka_shared::minigames::tumble::{Obstacles, Tumble, Tumbles};
use smocka_shared::players::player_color;

/// How far from its middle a body lying down reaches.
const BODY_RADIUS: f32 = 0.32;

/// Shows those knocked out as they go flying.
pub(super) struct KnockoutsPlugin;

impl Plugin for KnockoutsPlugin {
    fn build(&self, app: &mut App) {
        app.add_observer(throw_knocked_out_dodger);
        app.add_systems(
            Update,
            tumble_over_the_platform
                .run_if(in_state(PHASE))
                .run_if(unfrozen),
        );
    }
}

/// The platform, and the hub in its middle.
struct Platform;

impl Obstacles for Platform {
    fn floor(&self, at: Vec3) -> Option<f32> {
        // Nobody falls back up once they're over the edge.
        (at.y >= 0.0 && at.xz().length() <= ARENA_RADIUS).then_some(0.0)
    }

    fn wall(&self, _: Vec3, to: Vec3, reach: f32) -> Option<(Vec3, Vec3)> {
        let near = HUB_RADIUS + reach;
        if to.y >= HUB_HEIGHT || to.xz().length() >= near {
            return None;
        }
        let out = on_floor(to.xz().normalize_or(Vec2::X));
        Some(((out * near).with_y(to.y), out))
    }
}

/// How a dodger is thrown that was at `position`, going at `velocity`: at least as hard as a hit
/// throws anyone, as this peer may not have heard of the last one's throw.
fn throw(position: Vec3, velocity: Vec3) -> Vec3 {
    let outward = position.xz().normalize_or(Vec2::X);
    let way = velocity.xz().try_normalize().unwrap_or(outward);
    let speed = velocity.xz().length().max(KNOCK_SPEED);
    on_floor(way * speed) + Vec3::Y * velocity.y.max(KNOCK_UP_SPEED)
}

fn throw_knocked_out_dodger(
    out: On<DodgerKnockedOut>,
    assets: Res<AssetServer>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut commands: Commands,
) {
    let middle = out.position + Vec3::Y * PLAYER_HEIGHT * 0.5;
    let body = commands
        .spawn((
            Tumble::thrown(throw(out.position, out.velocity))
                .with_gravity(GRAVITY)
                .sized(BODY_RADIUS, PLAYER_HEIGHT * 0.5),
            Transform::from_translation(middle).with_rotation(pointing(out.facing)),
            DespawnOnExit(PHASE),
        ))
        .id();
    let figure = commands
        .spawn((
            RunnerFigure,
            Transform::default(),
            Visibility::default(),
            ChildOf(body),
        ))
        .id();
    insert_figure(
        &mut commands,
        &assets,
        &mut meshes,
        &mut materials,
        figure,
        player_color(out.color),
    );
}

fn tumble_over_the_platform(mut tumbles: Tumbles) {
    tumbles.step(&Platform);
}

#[cfg(test)]
mod tests {
    use bevy::prelude::*;

    use super::{BODY_RADIUS, Platform, throw};
    use crate::config::{ARENA_RADIUS, HUB_HEIGHT, HUB_RADIUS, KNOCK_SPEED, KNOCK_UP_SPEED};
    use smocka_shared::minigames::tumble::Obstacles;

    #[test]
    fn everyone_goes_flying_even_if_the_throw_was_not_heard_of() {
        let position = Vec3::new(0.0, 0.0, 5.0);
        let heard = Vec3::new(-KNOCK_SPEED, KNOCK_UP_SPEED, 0.0);
        assert!(throw(position, heard).distance(heard) < 1e-4);
        // Standing still, and running: away from the hub, and the way they ran.
        let still = throw(position, Vec3::ZERO);
        assert!(still.distance(Vec3::new(0.0, KNOCK_UP_SPEED, KNOCK_SPEED)) < 1e-4);
        let running = throw(position, Vec3::new(2.0, 0.0, 0.0));
        assert!(running.distance(Vec3::new(KNOCK_SPEED, KNOCK_UP_SPEED, 0.0)) < 1e-4);
        // In the middle of everything.
        assert!(throw(Vec3::ZERO, Vec3::ZERO).is_finite());
    }

    #[test]
    fn bodies_land_on_the_platform_and_fall_past_its_edge() {
        assert_eq!(Platform.floor(Vec3::new(5.0, 0.4, 0.0)), Some(0.0));
        assert_eq!(
            Platform.floor(Vec3::new(ARENA_RADIUS + 0.1, 0.4, 0.0)),
            None
        );
        assert_eq!(
            Platform.floor(Vec3::new(ARENA_RADIUS - 0.1, -0.2, 0.0)),
            None
        );
    }

    #[test]
    fn bodies_stay_out_of_the_hub() {
        let inside = Vec3::new(0.0, 1.0, HUB_RADIUS);
        let (stopped, normal) = Platform.wall(Vec3::Z * 3.0, inside, BODY_RADIUS).unwrap();
        assert!(stopped.distance(Vec3::new(0.0, 1.0, HUB_RADIUS + BODY_RADIUS)) < 1e-5);
        assert_eq!(normal, Vec3::Z);
        let over = inside.with_y(HUB_HEIGHT + 0.1);
        assert_eq!(Platform.wall(over, over, BODY_RADIUS), None);
    }
}
