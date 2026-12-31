//! Everyone in the scene behind the menus: racing cars, runners on the footpath, sumo wrestlers on
//! their dohyō, and two knights.

use std::f32::consts::{PI, TAU};

use bevy::prelude::*;

use super::Stage;
use super::island::{ARENA, DOHYO, on_ground};
use super::motion::{Motion, facing_x, facing_z};
use super::scenery::SLAB_HEIGHT;
use crate::minigames::gltf_models::{MaterialFinish, TeamColorTint};
use crate::minigames::model::Model;
use crate::minigames::runner_figure::RunnerFigure;
use crate::players::PLAYER_COLORS;

const CAR_GLB: &str = "minigames/racing/car.glb";
const RUNNER_GLB: &str = "minigames/dodge/runner.glb";
const WRESTLER_BODY_GLB: &str = "minigames/sumo/wrestler_body.glb";
const WRESTLER_LEG_GLB: &str = "minigames/sumo/wrestler_leg.glb";
const WRESTLER_ARM_GLB: &str = "minigames/sumo/wrestler_arm.glb";
const KNIGHT_GLB: &str = "minigames/melee/knight.glb";
const KNIGHT_LEG_GLB: &str = "minigames/melee/knight_leg.glb";
const LONGSWORD_GLB: &str = "minigames/melee/longsword.glb";
const SHIELD_GLB: &str = "minigames/melee/heater_shield.glb";

const BLUE: Color = PLAYER_COLORS[0];
const RED: Color = PLAYER_COLORS[1];
const GREEN: Color = PLAYER_COLORS[2];
const YELLOW: Color = PLAYER_COLORS[3];
const PURPLE: Color = PLAYER_COLORS[4];
const ORANGE: Color = PLAYER_COLORS[5];
const CYAN: Color = PLAYER_COLORS[6];
const PINK: Color = PLAYER_COLORS[7];

const WRESTLER_SCALE: f32 = 0.82;
const KNIGHT_SCALE: f32 = 0.88;
/// The parts of a knight, from its middle, as in Medieval Melee.
const KNIGHT_HIP: Vec3 = Vec3::new(0.14, -0.18, 0.0);
const KNIGHT_LEG: f32 = 0.72;
const KNIGHT_SHOULDER: Vec3 = Vec3::new(0.34, 0.26, -0.02);
const SWORD_HAND: Vec3 = Vec3::new(0.06, -0.16, -0.24);
const SHIELD_HAND: Vec3 = Vec3::new(-0.06, -0.18, -0.22);

pub(super) fn spawn(stage: &mut Stage) {
    spawn_cars(stage);
    spawn_runners(stage);
    spawn_wrestlers(stage);
    spawn_knights(stage);
}

/// Two to a lane. Those in the inner lane are faster, so they pass the others now and then.
fn spawn_cars(stage: &mut Stage) {
    for (color, lane, speed, phase) in [
        (RED, -0.35, 0.50, 0.2),
        (YELLOW, -0.35, 0.50, 0.2 + PI),
        (BLUE, 0.35, 0.43, 1.5),
        (GREEN, 0.35, 0.43, 1.5 + PI),
    ] {
        stage.model(
            CAR_GLB,
            (
                Motion::Car { lane, speed, phase },
                TeamColorTint::new(color).with_finish(MaterialFinish::GlossyPaint),
            ),
        );
    }
}

/// The other way around than the cars.
fn spawn_runners(stage: &mut Stage) {
    for (index, color) in [CYAN, ORANGE, PINK].into_iter().enumerate() {
        let motion = Motion::Runner {
            speed: -0.40,
            phase: index as f32 * TAU / 3.0,
        };
        stage.model(
            RUNNER_GLB,
            (motion, RunnerFigure, TeamColorTint::new(color)),
        );
    }
}

/// Face to face in the middle of the dohyō.
fn spawn_wrestlers(stage: &mut Stage) {
    for (color, side) in [(GREEN, -1.0), (PURPLE, 1.0)] {
        let tint = TeamColorTint::new(color).with_finish(MaterialFinish::Satin);
        let across = Vec2::from_angle(0.9) * side;
        let at = Transform::from_translation(
            on_ground(DOHYO.middle + across * 0.62) + Vec3::Y * SLAB_HEIGHT,
        )
        .with_rotation(facing_x(-across))
        .with_scale(Vec3::splat(WRESTLER_SCALE));
        let phase = side * 0.8;
        let body = stage.spawn(Motion::Stomp { at, phase });
        stage.model_on(body, WRESTLER_BODY_GLB, (tint, Transform::IDENTITY));
        for side in [-1.0, 1.0] {
            let leg = Transform::from_xyz(-0.02, 0.21, side * 0.22);
            stage.model_on(body, WRESTLER_LEG_GLB, (tint, leg));
            let arm = Transform::from_xyz(0.08, 0.68, side * 0.43);
            stage.model_on(body, WRESTLER_ARM_GLB, (tint, arm));
        }
    }
}

/// Face to face on the arena's paving, taking turns to strike.
fn spawn_knights(stage: &mut Stage) {
    let mut arms = Model::default();
    let steel = Color::srgb(0.60, 0.64, 0.70);
    let elbow = Vec3::new(0.05, -0.20, -0.04);
    arms.add_stick(Vec3::ZERO, elbow, 0.062, steel);
    arms.add_stick(elbow, SWORD_HAND, 0.054, steel);
    for (at, radius) in [(Vec3::ZERO, 0.085), (elbow, 0.066), (SWORD_HAND, 0.07)] {
        let joint = Sphere::new(radius).mesh().ico(2).unwrap();
        arms.add(joint, steel, Transform::from_translation(at));
    }
    let arm = stage.meshes.add(arms.build());

    for (color, side) in [(BLUE, 1.0), (RED, -1.0)] {
        let tint = TeamColorTint::new(color).with_finish(MaterialFinish::PolishedMetal);
        let across = Vec2::from_angle(2.2) * side;
        let feet = on_ground(ARENA.middle + across * 0.72) + Vec3::Y * SLAB_HEIGHT;
        let middle = KNIGHT_LEG - KNIGHT_HIP.y;
        // They face `-Z`.
        let at = Transform::from_translation(feet + Vec3::Y * middle * KNIGHT_SCALE)
            .with_rotation(facing_z(across))
            .with_scale(Vec3::splat(KNIGHT_SCALE));
        let phase = if side > 0.0 { 0.0 } else { 0.5 };

        let hips = stage.spawn(at);
        for leg in [-1.0, 1.0] {
            // One foot in front of the other.
            let stance = Quat::from_rotation_x(leg * 0.16);
            let hip = KNIGHT_HIP * Vec3::new(leg, 1.0, 1.0);
            let leg = Transform::from_translation(hip).with_rotation(stance);
            stage.model_on(hips, KNIGHT_LEG_GLB, (tint, leg));
        }

        let torso = stage.spawn_on(
            hips,
            Motion::Sway {
                at: Transform::IDENTITY,
                by: 0.14,
                speed: 1.4,
            },
        );
        stage.model_on(torso, KNIGHT_GLB, (tint, Transform::IDENTITY));
        let shoulder =
            |side: f32| Transform::from_translation(KNIGHT_SHOULDER * Vec3::new(side, 1.0, 1.0));
        let arm_part = (Mesh3d(arm.clone()), MeshMaterial3d(stage.solid.clone()));
        let sword_arm = stage.spawn_on(
            torso,
            Motion::Strike {
                at: shoulder(1.0),
                phase,
            },
        );
        stage.spawn_on(sword_arm, (arm_part.clone(), Transform::IDENTITY));
        let sword =
            Transform::from_translation(SWORD_HAND).with_rotation(Quat::from_rotation_x(-0.65));
        stage.model_on(sword_arm, LONGSWORD_GLB, (tint, sword));
        let shield_arm = stage.spawn_on(
            torso,
            Motion::Guard {
                at: shoulder(-1.0),
                phase: phase + 0.5,
            },
        );
        // The same arm, turned to end at the shield.
        let left = Transform::from_rotation(Quat::from_rotation_y(0.48));
        stage.spawn_on(shield_arm, (arm_part, left));
        let shield = Transform::from_translation(SHIELD_HAND);
        stage.model_on(shield_arm, SHIELD_GLB, (tint, shield));
    }
}
