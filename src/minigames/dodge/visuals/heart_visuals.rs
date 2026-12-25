//! Draws the hearts to pick up: each floats over a glowing ring on the floor, facing the camera, and
//! blinks before it goes.

use bevy::light::NotShadowCaster;
use bevy::prelude::*;
use lightyear::prelude::{DisableReplicateHierarchy, LocalTimeline};

use super::hazard_visuals::glowing;
use super::hud::{HEART_COLOR, HEART_IMAGE};
use super::{ViewClock, camera_at_rest, flat_on_floor};
use crate::minigames::dodge::PHASE;
use crate::minigames::dodge::config::HEART_RADIUS;
use crate::minigames::dodge::dodger::on_floor;
use crate::minigames::dodge::heart_pickups::HeartPickup;
use crate::minigames::impact::unfrozen;
use crate::minigames::lighting::brighter;

/// How big a heart is drawn, and how high its middle floats (metres).
const HEART_SIZE: f32 = 1.15;
const FLOAT_HEIGHT: f32 = 0.95;
/// How far it bobs up and down (metres), and how fast (radians per second).
const BOB: f32 = 0.09;
const BOB_SPEED: f32 = 4.0;
/// How bright the heart and its ring are, as a multiple of their colour: enough to glow.
const HEART_GLOW: f32 = 2.2;
const RING_GLOW: f32 = 5.0;
/// Height of the ring over the floor: under the dodgers' shadows.
const RING_HEIGHT: f32 = 0.026;
/// It blinks for this long before it goes (seconds), this many times a second.
const BLINK_TIME: f32 = 2.5;
const BLINKS_PER_SECOND: f32 = 4.0;

/// Draws the hearts to pick up.
pub struct HeartVisualsPlugin;

impl Plugin for HeartVisualsPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (attach_heart_visuals, draw_hearts.run_if(unfrozen))
                .chain()
                .run_if(in_state(PHASE)),
        );
    }
}

/// On a heart once it has its looks.
#[derive(Component)]
struct HeartVisual {
    /// The heart itself, without its ring.
    heart: Entity,
}

fn attach_heart_visuals(
    mut commands: Commands,
    assets: Res<AssetServer>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    pickups: Query<(Entity, &HeartPickup), Without<HeartVisual>>,
) {
    for (entity, pickup) in &pickups {
        let heart = commands
            .spawn((
                Mesh3d(meshes.add(Rectangle::from_length(HEART_SIZE))),
                MeshMaterial3d(materials.add(StandardMaterial {
                    base_color: brighter(HEART_COLOR, HEART_GLOW),
                    base_color_texture: Some(assets.load(HEART_IMAGE)),
                    unlit: true,
                    alpha_mode: AlphaMode::Blend,
                    ..default()
                })),
                NotShadowCaster,
                Transform::from_xyz(0.0, FLOAT_HEIGHT, 0.0)
                    .with_rotation(camera_at_rest().rotation),
                DisableReplicateHierarchy,
            ))
            .id();
        let ring = Annulus::new(HEART_RADIUS * 1.15, HEART_RADIUS * 1.45);
        let ring = commands
            .spawn((
                Mesh3d(meshes.add(ring.mesh().resolution(48).build())),
                MeshMaterial3d(materials.add(glowing(brighter(HEART_COLOR, RING_GLOW)))),
                NotShadowCaster,
                Transform::from_xyz(0.0, RING_HEIGHT, 0.0).with_rotation(flat_on_floor()),
                DisableReplicateHierarchy,
            ))
            .id();
        commands
            .entity(entity)
            .insert((
                HeartVisual { heart },
                Transform::from_translation(on_floor(pickup.spot)),
                Visibility::Hidden,
            ))
            .add_children(&[heart, ring]);
    }
}

/// Whether a heart with `left` seconds to go is drawn right now. The less there are, the shorter
/// it's off.
fn shown(left: f32) -> bool {
    left > BLINK_TIME || (left > 0.0 && (left * BLINKS_PER_SECOND).fract() > 0.35)
}

fn draw_hearts(
    clock: ViewClock,
    time: Res<Time>,
    timeline: Res<LocalTimeline>,
    mut pickups: Query<(&HeartPickup, &HeartVisual, &mut Visibility)>,
    mut parts: Query<&mut Transform, Without<HeartVisual>>,
) {
    for (pickup, visual, mut visibility) in &mut pickups {
        let left = -clock.since(pickup.gone_at);
        let there = pickup.is_there(timeline.tick()) && shown(left);
        visibility.set_if_neq(if there {
            Visibility::Inherited
        } else {
            Visibility::Hidden
        });
        if let Ok(mut heart) = parts.get_mut(visual.heart) {
            heart.translation.y = FLOAT_HEIGHT + BOB * (time.elapsed_secs() * BOB_SPEED).sin();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{BLINK_TIME, shown};

    #[test]
    fn a_heart_blinks_before_it_goes() {
        assert!(shown(BLINK_TIME + 0.1));
        let blinking: Vec<bool> = (1..250).map(|step| shown(step as f32 / 100.0)).collect();
        assert!(blinking.contains(&true) && blinking.contains(&false));
        assert!(!shown(0.0) && !shown(-1.0), "gone");
    }
}
