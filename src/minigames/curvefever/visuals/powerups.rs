//! Curve Fever's power-ups: coins with a picture of what they do, hovering over a ring on the
//! floor as large as what picks them up.

use bevy::light::NotShadowCaster;
use bevy::prelude::*;
use lightyear::prelude::DisableReplicateHierarchy;

use crate::minigames::curvefever::PHASE;
use crate::minigames::curvefever::config::POWERUP_RADIUS;
use crate::minigames::curvefever::powerups::{Powerup, PowerupKind};
use crate::minigames::effect_materials::EffectMaterials;
use crate::minigames::impact::unfrozen;
use crate::minigames::lighting::brighter;
use crate::minigames::tabletop::{WORLD_SCALE, flat_on_table, to_world};

/// The ring's radius, and the coin's.
const RING_RADIUS: f32 = POWERUP_RADIUS * WORLD_SCALE;
const COIN_RADIUS: f32 = 0.88 * RING_RADIUS;
const COIN_THICKNESS: f32 = 0.06;
/// How high the middle of a coin hovers, and how far it bobs up and down, in metres.
const HOVER_HEIGHT: f32 = 0.42;
const BOB_HEIGHT: f32 = 0.05;
const BOB_SPEED: f32 = 3.8;
/// How far it leans back, so its face is towards the camera, and how far it turns from side to
/// side, in radians.
const LEAN: f32 = 0.55;
const SWAY: f32 = 0.28;
/// How bright its picture is, whatever the light.
const PICTURE_SHINE: f32 = 2.0;
const RING_THICKNESS: f32 = 0.014;
const RING_GLOW: f32 = 3.0;

/// The parts of a power-up that hover.
#[derive(Component)]
struct Hovers;

/// Draws the power-ups.
pub(super) struct PowerupVisualsPlugin;

impl Plugin for PowerupVisualsPlugin {
    fn build(&self, app: &mut App) {
        app.add_observer(add_powerup_model);
        app.add_systems(Update, hover.run_if(in_state(PHASE)).run_if(unfrozen));
    }
}

/// The colour of a power-up of `kind`, and of what it does: for whoever takes it, against the
/// others, or for the whole arena.
pub(super) fn powerup_color(kind: PowerupKind) -> Color {
    if kind.is_global() {
        Color::srgb(0.48, 0.9, 1.0)
    } else if kind.affects_rivals() {
        Color::srgb(1.0, 0.42, 0.46)
    } else {
        Color::srgb(0.45, 0.96, 0.56)
    }
}

fn picture(kind: PowerupKind) -> &'static str {
    match kind {
        PowerupKind::SpeedUp => "minigames/curvefever/powerup_speed.png",
        PowerupKind::SlowDown => "minigames/curvefever/powerup_slow.png",
        PowerupKind::Ghost => "minigames/curvefever/powerup_ghost.png",
        PowerupKind::WallWrap => "minigames/curvefever/powerup_wrap.png",
        PowerupKind::ThickRivals => "minigames/curvefever/powerup_thick.png",
        PowerupKind::InvertRivals => "minigames/curvefever/powerup_invert.png",
        PowerupKind::ClearTrails => "minigames/curvefever/powerup_clear.png",
    }
}

fn add_powerup_model(
    trigger: On<Add<Powerup>>,
    pickups: Query<&Powerup>,
    assets: Res<AssetServer>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut shared: ResMut<EffectMaterials>,
    mut commands: Commands,
) {
    let Ok(pickup) = pickups.get(trigger.entity) else {
        return;
    };
    let color = powerup_color(pickup.kind);
    let ring = Torus {
        major_radius: RING_RADIUS,
        minor_radius: RING_THICKNESS,
    };
    // On top of the coin.
    let face = Rectangle::from_length(2.0 * COIN_RADIUS)
        .mesh()
        .build()
        .rotated_by(flat_on_table())
        .translated_by(Vec3::Y * (COIN_THICKNESS * 0.5 + 0.004));
    commands.entity(trigger.entity).insert((
        Transform::from_translation(to_world(pickup.position, 0.0)),
        Visibility::default(),
    ));
    // The power-up is replicated: keep its parts on this peer.
    commands.entity(trigger.entity).with_children(|parent| {
        parent.spawn((
            DisableReplicateHierarchy,
            Mesh3d(meshes.add(ring.mesh().minor_resolution(6).major_resolution(40))),
            MeshMaterial3d(shared.glowing(&mut materials, brighter(color, RING_GLOW))),
            NotShadowCaster,
            Transform::from_xyz(0.0, RING_THICKNESS, 0.0),
        ));
        parent.spawn((
            Hovers,
            DisableReplicateHierarchy,
            // The picture has a dark rim.
            Mesh3d(meshes.add(Cylinder::new(COIN_RADIUS * 0.96, COIN_THICKNESS))),
            MeshMaterial3d(shared.lit(&mut materials, color, 0.25)),
            hovering(0.0),
        ));
        parent.spawn((
            Hovers,
            DisableReplicateHierarchy,
            Mesh3d(meshes.add(face)),
            MeshMaterial3d(materials.add(StandardMaterial {
                base_color: brighter(Color::WHITE, PICTURE_SHINE),
                base_color_texture: Some(assets.load(picture(pickup.kind))),
                unlit: true,
                alpha_mode: AlphaMode::Blend,
                ..default()
            })),
            NotShadowCaster,
            hovering(0.0),
        ));
    });
}

/// Where a coin is over its power-up at `phase` of its bobbing, in radians.
fn hovering(phase: f32) -> Transform {
    Transform::from_xyz(0.0, HOVER_HEIGHT + BOB_HEIGHT * phase.sin(), 0.0).with_rotation(
        Quat::from_rotation_y(SWAY * (phase * 0.5).sin()) * Quat::from_rotation_x(LEAN),
    )
}

fn hover(
    time: Res<Time>,
    pickups: Query<&Powerup>,
    mut parts: Query<(&ChildOf, &mut Transform), With<Hovers>>,
) {
    for (child_of, mut transform) in &mut parts {
        let Ok(pickup) = pickups.get(child_of.parent()) else {
            continue;
        };
        // Not all in step.
        *transform = hovering(time.elapsed_secs() * BOB_SPEED + pickup.position.x * 0.05);
    }
}
