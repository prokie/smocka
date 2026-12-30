//! The skiers, in their player's colour: Blender models, or rounded shapes for any that's missing.
//! They lean into turns, crouch as they speed up, snowplough to brake, spread their arms in the air
//! and tumble when they fall.

use std::f32::consts::{FRAC_PI_2, TAU};

use bevy::prelude::*;
use lightyear::prelude::DisableReplicateHierarchy;
use lightyear::prelude::input::native::ActionState;

use super::{DrawSkiers, Drawn, Run, approach, smooth_skiers};
use crate::config::{CRUISE_SPEED, TUCK_SPEED, TUMBLE_TIME, TURN_RATE};
use crate::run::RunStatus;
use crate::skier::Skier;
use crate::{PHASE, SkiInput};
use smocka_shared::emotes::EmoteAnchor;
use smocka_shared::minigames::gltf_models::{MaterialFinish, TeamColorTint, attach_glb_or_mesh};
use smocka_shared::minigames::impact::unfrozen;
use smocka_shared::minigames::model::{Model, Rounded};
use smocka_shared::players::player_color;

const SKI_GLB: &str = "minigames/skiing/ski.glb";
const LEGS_GLB: &str = "minigames/skiing/skier_legs.glb";
const UPPER_GLB: &str = "minigames/skiing/skier_upper.glb";
/// Left, right.
const ARM_GLBS: [&str; 2] = [
    "minigames/skiing/skier_arm_left.glb",
    "minigames/skiing/skier_arm_right.glb",
];

const TROUSERS: Color = Color::srgb(0.13, 0.15, 0.24);
const BOOTS: Color = Color::srgb(0.10, 0.10, 0.13);
const SKIN: Color = Color::srgb(0.94, 0.74, 0.60);
const GOGGLES: Color = Color::srgb(1.0, 0.62, 0.16);
const WHITE: Color = Color::srgb(0.95, 0.96, 0.98);
const POLE: Color = Color::srgb(0.30, 0.32, 0.38);

/// How high the hips are, standing up and crouching.
const HIPS: (f32, f32) = (0.84, 0.58);
/// How far the skier bends forwards, standing up and crouching.
const BEND: (f32, f32) = (0.22, 0.95);
/// How quickly they change pose.
const POSE_RATE: f32 = 11.0;
/// How far they lean over in the hardest turn.
const LEAN: f32 = 0.52;
/// How far the skis point inwards in a snowplough.
const PLOUGH: f32 = 0.34;
/// How many times a skier who just fell flashes per second while nothing can hit them.
const FLASHES: f32 = 6.0;

/// A skier's parts, and how they're posed.
#[derive(Component)]
struct SkierVisual {
    parts: SkierParts,
    pose: Pose,
    last_heading: f32,
}

pub(super) struct SkierParts {
    /// Everything, which tilts and tumbles.
    pub(super) body: Entity,
    /// Left, right.
    skis: [Entity; 2],
    legs: Entity,
    /// From the hips up.
    upper: Entity,
    /// Left, right.
    arms: [Entity; 2],
}

/// How a skier holds themselves. Each part goes smoothly from one pose to the next.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
struct Pose {
    /// 0 standing, 1 all the way down.
    crouch: f32,
    /// To the right.
    lean: f32,
    /// Skis pointing up.
    pitch: f32,
    plough: f32,
    /// Arms out for balance.
    spread: f32,
}

impl Pose {
    fn towards(self, target: Self, amount: f32) -> Self {
        Self {
            crouch: self.crouch.lerp(target.crouch, amount),
            lean: self.lean.lerp(target.lean, amount),
            pitch: self.pitch.lerp(target.pitch, amount),
            plough: self.plough.lerp(target.plough, amount),
            spread: self.spread.lerp(target.spread, amount),
        }
    }
}

/// Builds and poses the skiers.
pub(super) struct SkierModelPlugin;

impl Plugin for SkierModelPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Update, build_skiers.run_if(in_state(PHASE)));
        app.add_systems(
            PostUpdate,
            pose_skiers
                .after(smooth_skiers)
                .in_set(DrawSkiers)
                .run_if(unfrozen),
        );
    }
}

type NewSkiers<'w, 's> =
    Query<'w, 's, (Entity, &'static Skier, &'static Drawn), Without<SkierVisual>>;

fn build_skiers(
    skiers: NewSkiers,
    assets: Res<AssetServer>,
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
) {
    for (entity, skier, drawn) in &skiers {
        let color = player_color(skier.color);
        let parts = spawn_parts(&mut commands, &assets, &mut meshes, &mut materials, color);
        let body = parts.body;
        commands
            .entity(entity)
            .insert((
                SkierVisual {
                    parts,
                    pose: Pose::default(),
                    last_heading: drawn.0.heading,
                },
                Transform::from_translation(drawn.0.position),
                Visibility::default(),
                EmoteAnchor::head_3d(skier.owner, 2.6),
                // The parts are this peer's own: they aren't sent.
                DisableReplicateHierarchy,
            ))
            .add_child(body);
    }
}

/// Spawn a skier in `color`, standing up straight.
pub(super) fn spawn_parts(
    commands: &mut Commands,
    assets: &AssetServer,
    meshes: &mut Assets<Mesh>,
    materials: &mut Assets<StandardMaterial>,
    color: Color,
) -> SkierParts {
    let material = materials.add(StandardMaterial {
        perceptual_roughness: 0.36,
        reflectance: 0.45,
        clearcoat: 0.45,
        clearcoat_perceptual_roughness: 0.22,
        ..default()
    });
    let mut part = |glb: &str, model: &dyn Fn() -> Model, at: Vec3| {
        let part = commands
            .spawn((Transform::from_translation(at), Visibility::default()))
            .id();
        attach_glb_or_mesh(
            commands,
            assets,
            part,
            glb,
            TeamColorTint::new(color).with_finish(MaterialFinish::GlossyPaint),
            || meshes.add(model().build()),
            material.clone(),
        );
        part
    };
    let skis = [-1.0, 1.0].map(|side| {
        let at = Vec3::new(side * 0.17, 0.0, 0.0);
        part(SKI_GLB, &|| ski(color), at)
    });
    let legs = part(LEGS_GLB, &legs, Vec3::ZERO);
    let upper = part(UPPER_GLB, &|| upper(color), Vec3::Y * HIPS.0);
    let arms = [(-1.0, ARM_GLBS[0]), (1.0, ARM_GLBS[1])].map(|(side, glb)| {
        let at = Vec3::new(side * 0.25, 0.47, 0.0);
        part(glb, &|| arm(side, color), at)
    });
    let body = commands
        .spawn((Transform::default(), Visibility::default()))
        .add_children(&[skis[0], skis[1], legs, upper])
        .id();
    commands.entity(upper).add_children(&arms);
    SkierParts {
        body,
        skis,
        legs,
        upper,
        arms,
    }
}

/// One ski, its tip turned up at the front (`-Z`).
fn ski(color: Color) -> Model {
    let mut model = Model::default();
    let at = |y: f32, z: f32, tilt: f32| {
        Transform::from_xyz(0.0, y, z).with_rotation(Quat::from_rotation_x(tilt))
    };
    let board = |length: f32| Cuboid::new(0.105, 0.028, length);
    model.add(board(1.36), color, at(0.03, -0.02, 0.0));
    model.add(board(0.3), WHITE, at(0.034, -0.35, 0.0));
    model.add(board(0.22), color, at(0.055, -0.80, 0.28));
    model.add(board(0.12), color, at(0.115, -0.95, 0.62));
    model.add(
        Rounded::new(Vec3::new(0.075, 0.13, 0.15), 0.6, 0.6),
        BOOTS,
        at(0.17, 0.03, 0.0),
    );
    model
}

/// Both legs, from the boots up to the hips. As tall as when standing: crouching squashes them.
fn legs() -> Model {
    let mut model = Model::default();
    for side in [-1.0, 1.0] {
        let foot = Vec3::new(side * 0.17, 0.22, 0.04);
        let knee = Vec3::new(side * 0.17, 0.52, -0.13);
        let hip = Vec3::new(side * 0.11, HIPS.0, 0.06);
        for (from, to, radius) in [(foot, knee, 0.082), (knee, hip, 0.10)] {
            model.add_stick(from, to, radius, TROUSERS);
        }
        model.add(
            Rounded::ball(Vec3::splat(0.10)),
            TROUSERS,
            Transform::from_translation(knee),
        );
    }
    model.add(
        Rounded::new(Vec3::new(0.21, 0.13, 0.16), 0.8, 0.7),
        TROUSERS,
        Transform::from_xyz(0.0, HIPS.0, 0.05),
    );
    model
}

/// The jacket and the head, from the hips.
fn upper(color: Color) -> Model {
    let mut model = Model::default();
    let at = Transform::from_xyz;
    let dark = color.to_linear() * 0.55;
    model.add(
        Rounded::new(Vec3::new(0.25, 0.32, 0.18), 0.75, 0.7),
        color,
        at(0.0, 0.29, 0.0),
    );
    model.add(
        Rounded::new(Vec3::new(0.255, 0.05, 0.187), 0.5, 0.7),
        WHITE,
        at(0.0, 0.32, 0.0),
    );
    model.add(
        Rounded::new(Vec3::new(0.24, 0.05, 0.175), 0.5, 0.7),
        dark,
        at(0.0, 0.05, 0.0),
    );
    // Head up, to look where they're going when bent over.
    let head = Vec3::new(0.0, 0.76, -0.06);
    model.add(
        Rounded::ball(Vec3::new(0.135, 0.15, 0.145)),
        SKIN,
        Transform::from_translation(head),
    );
    model.add(
        Rounded::ball(Vec3::new(0.175, 0.165, 0.185)),
        color,
        Transform::from_translation(head + Vec3::new(0.0, 0.055, 0.025)),
    );
    model.add(
        Rounded::new(Vec3::new(0.03, 0.17, 0.19), 0.9, 0.9),
        WHITE,
        Transform::from_translation(head + Vec3::new(0.0, 0.06, 0.03)),
    );
    model.add(
        Rounded::new(Vec3::new(0.135, 0.06, 0.06), 0.6, 0.6),
        BOOTS,
        Transform::from_translation(head + Vec3::new(0.0, 0.0, -0.115)),
    );
    model.add(
        Rounded::new(Vec3::new(0.115, 0.045, 0.06), 0.6, 0.6),
        GOGGLES,
        Transform::from_translation(head + Vec3::new(0.0, 0.0, -0.13)),
    );
    model
}

/// An arm and its pole, from the shoulder, held forwards.
fn arm(side: f32, color: Color) -> Model {
    let mut model = Model::default();
    let elbow = Vec3::new(side * 0.13, -0.24, -0.05);
    let hand = Vec3::new(side * 0.13, -0.27, -0.34);
    for (from, to) in [(Vec3::ZERO, elbow), (elbow, hand)] {
        model.add_stick(from, to, 0.062, color);
    }
    for (at, radius, color) in [
        (Vec3::ZERO, 0.085, color),
        (elbow, 0.064, color),
        (hand, 0.075, BOOTS),
    ] {
        model.add(
            Rounded::ball(Vec3::splat(radius)),
            color,
            Transform::from_translation(at),
        );
    }
    // Trailing behind.
    let tip = hand + Vec3::new(side * 0.12, -0.42, 0.82);
    model.add_stick(hand + Vec3::new(0.0, 0.10, -0.06), tip, 0.013, POLE);
    let basket = hand.lerp(tip, 0.92);
    model.add(
        Rounded::ball(Vec3::new(0.05, 0.015, 0.05)),
        WHITE,
        Transform::from_translation(basket),
    );
    model
}

type PosedSkier = (
    &'static Drawn,
    &'static RunStatus,
    Option<&'static ActionState<SkiInput>>,
    &'static mut SkierVisual,
    &'static mut Transform,
);

/// Put every skier in their place and pose. Reads what they're pressing where this peer knows, so
/// they react at once, and otherwise goes by how they move.
fn pose_skiers(
    time: Res<Time>,
    run: Run,
    mut skiers: Query<PosedSkier>,
    mut parts: Query<(&mut Transform, &mut Visibility), Without<SkierVisual>>,
) {
    let Some(course) = run.course() else {
        return;
    };
    let dt = time.delta_secs();
    for (drawn, status, input, mut visual, mut transform) in &mut skiers {
        let state = drawn.0;
        *transform = Transform::from_translation(state.position)
            .with_rotation(Quat::from_rotation_y(-state.heading));

        let turning = if dt > 0.0 {
            (state.heading - visual.last_heading) / dt / TURN_RATE
        } else {
            0.0
        };
        visual.last_heading = state.heading;
        let input = input.map(|input| input.0).unwrap_or(SkiInput {
            tuck: state.speed > CRUISE_SPEED.midpoint(TUCK_SPEED),
            ..default()
        });
        let going = state.speed > 1.0;
        let finished = matches!(status, RunStatus::Finished { .. });
        let braking = going && (input.brake || finished);
        let pitch = if state.grounded {
            let (across, down) = state.heading.sin_cos();
            let height = |ahead: f32| {
                course.surface(
                    state.position.x + across * ahead,
                    state.down() + down * ahead,
                )
            };
            (height(0.7) - height(-0.7)).atan2(1.4)
        } else {
            (state.rising * 0.8).atan2(state.speed.max(4.0))
        };
        let target = Pose {
            crouch: match (state.grounded, input.tuck && !braking) {
                (true, true) => 1.0,
                (true, false) if braking => 0.45,
                (true, false) => 0.12,
                (false, _) => 0.55,
            },
            lean: (turning * 0.7 + state.heading * 0.35).clamp(-1.0, 1.0) * LEAN,
            pitch,
            plough: if braking { 1.0 } else { 0.0 },
            spread: if state.grounded { 0.0 } else { 1.0 },
        };
        visual.pose = visual.pose.towards(target, approach(POSE_RATE, dt));
        let pose = visual.pose;

        let mut set = |part: Entity, place: Transform| {
            if let Ok((mut transform, _)) = parts.get_mut(part) {
                *transform = place;
            }
        };
        let hips = HIPS.0.lerp(HIPS.1, pose.crouch);
        let bend = BEND.0.lerp(BEND.1, pose.crouch);
        // Over the front of the skis and round once, about their middle.
        let fallen = (state.tumble / TUMBLE_TIME).clamp(0.0, 1.0);
        let spin = if fallen > 0.0 {
            TAU * (1.0 - fallen).powf(0.7)
        } else {
            0.0
        };
        let middle = Vec3::Y * 0.5 * (fallen * TAU * 0.5).sin().abs();
        let tumbling = Quat::from_rotation_x(-spin) * Quat::from_rotation_z(spin * 0.35 * fallen);
        let tilt = Quat::from_rotation_x(pose.pitch) * Quat::from_rotation_z(-pose.lean);
        set(
            visual.parts.body,
            Transform::from_translation(middle * 1.2 - tumbling * middle)
                .with_rotation(tilt * tumbling),
        );
        for (side, ski) in [-1.0, 1.0].into_iter().zip(visual.parts.skis) {
            let apart = 0.17 + 0.10 * pose.plough + 0.03 * pose.spread;
            set(
                ski,
                Transform::from_xyz(side * apart, 0.0, 0.0)
                    .with_rotation(Quat::from_rotation_y(side * PLOUGH * pose.plough)),
            );
        }
        set(
            visual.parts.legs,
            Transform::from_scale(Vec3::new(1.0, hips / HIPS.0, 1.0 + 0.5 * pose.crouch)),
        );
        set(
            visual.parts.upper,
            Transform::from_xyz(0.0, hips, 0.05 + 0.10 * pose.crouch)
                .with_rotation(Quat::from_rotation_x(-bend)),
        );
        for (side, arm) in [-1.0, 1.0].into_iter().zip(visual.parts.arms) {
            let out = side * (0.10 + 0.75 * pose.spread + 0.5 * fallen);
            let up = bend * 0.75 - 0.25 * pose.crouch + FRAC_PI_2 * 0.25 * pose.spread;
            set(
                arm,
                Transform::from_xyz(side * 0.25, 0.47, 0.0)
                    .with_rotation(Quat::from_rotation_z(out) * Quat::from_rotation_x(up)),
            );
        }

        // Under the avalanche there's nothing to see. Flashing means nothing can hit them.
        let flash_off =
            state.safe > 0.0 && state.tumble <= 0.0 && (state.safe * FLASHES).fract() < 0.35;
        let hidden = *status == RunStatus::Buried || flash_off;
        if let Ok((_, mut visibility)) = parts.get_mut(visual.parts.body) {
            visibility.set_if_neq(if hidden {
                Visibility::Hidden
            } else {
                Visibility::Inherited
            });
        }
    }
}
