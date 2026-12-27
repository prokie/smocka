//! 3D runner characters (`minigames/dodge/runner.glb` with procedural fallback), animated legs
//! and arms for sprinting/jumping/diving, jump squash & stretch, respawn blink, and projected
//! ground contact shadows.

use std::f32::consts::FRAC_PI_2;

use bevy::light::NotShadowCaster;
use bevy::prelude::*;
use bevy::world_serialization::WorldInstanceReady;
use lightyear::prelude::{DisableReplicateHierarchy, LocalTimeline};

use crate::minigames::countdown::StartTick;
use crate::minigames::gltf_models::{MaterialFinish, TeamColorTint, attach_glb_or_mesh};
use crate::minigames::model::Model;
use crate::minigames::obstacle_course::PHASE;
use crate::minigames::obstacle_course::config::{RUN_SPEED, RUNNER_HEIGHT, RUNNER_RADIUS};
use crate::minigames::obstacle_course::course::BuiltCourse;
use crate::minigames::obstacle_course::movement::run_elapsed_seconds;
use crate::minigames::obstacle_course::runner::{Runner, RunnerState};
use crate::players::player_color;

const RUNNER_GLB: &str = "minigames/dodge/runner.glb";
/// Height of `runner.glb` in its own model space (centered at the origin, `-0.75..+0.75`).
const RUNNER_GLB_HEIGHT: f32 = 1.5;

/// Anatomical socket pivots in `runner.glb` model space (`+X` forward, `+Y` up).
const LEFT_HIP: Vec3 = Vec3::new(0.0, -0.20, 0.17);
const RIGHT_HIP: Vec3 = Vec3::new(0.0, -0.20, -0.17);
const LEFT_SHOULDER: Vec3 = Vec3::new(0.0, 0.17, 0.36);
const RIGHT_SHOULDER: Vec3 = Vec3::new(0.0, 0.17, -0.36);

const STRIDE_RATE: f32 = 2.1;
const LEG_SWING_RAD: f32 = 0.72;
const ARM_SWING_RAD: f32 = 0.48;
const STRIDE_BOB: f32 = 0.045;

/// Cached procedural meshes created once at startup so rounds never leak meshes or materials.
#[derive(Resource)]
pub(super) struct ObstacleSharedAssets {
    pub(super) fallback_mesh: Handle<Mesh>,
    pub(super) shadow_mesh: Handle<Mesh>,
    pub(super) shadow_mat: Handle<StandardMaterial>,
    pub(super) particle_mesh: Handle<Mesh>,
}

/// Marker on the child `body` entity hosting `runner.glb` so [`collect_runner_limbs`] caches its
/// named leg and arm nodes once the glTF scene finishes spawning.
#[derive(Component)]
struct RunnerBodyRoot;

/// Cached limb node entities inside a spawned `runner.glb` scene.
#[derive(Component, Default)]
struct RunnerLimbs {
    left_leg: Vec<Entity>,
    right_leg: Vec<Entity>,
    left_arm: Vec<Entity>,
    right_arm: Vec<Entity>,
}

#[derive(Component)]
struct RunnerVisual {
    body: Entity,
    shadow: Entity,
    stride_phase: f32,
    stride_blend: f32,
}

pub(super) struct RunnersVisualsPlugin;

impl Plugin for RunnersVisualsPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Startup, init_shared_assets);
        app.add_observer(collect_runner_limbs);
        app.add_systems(
            Update,
            (attach_runner_visuals, sync_runner_visuals)
                .chain()
                .run_if(in_state(PHASE)),
        );
    }
}

/// Transform that rotates a model-space node around `pivot` by `rot`.
fn rotate_around(pivot: Vec3, rot: Quat) -> Transform {
    Transform {
        translation: pivot - rot * pivot,
        rotation: rot,
        scale: Vec3::ONE,
    }
}

fn collect_runner_limbs(
    trigger: On<WorldInstanceReady>,
    roots: Query<(), With<RunnerBodyRoot>>,
    children: Query<&Children>,
    names: Query<&Name>,
    mut commands: Commands,
) {
    if !roots.contains(trigger.entity) {
        return;
    }
    let mut limbs = RunnerLimbs::default();
    let mut stack = vec![trigger.entity];
    while let Some(entity) = stack.pop() {
        if let Ok(name) = names.get(entity) {
            match name.as_str() {
                "LegL" | "BootL" => limbs.left_leg.push(entity),
                "LegR" | "BootR" => limbs.right_leg.push(entity),
                "UpperArm_-1.0" | "Elbow_-1.0" | "Forearm_-1.0" | "Glove_-1.0" => {
                    limbs.left_arm.push(entity);
                }
                "UpperArm_1.0" | "Elbow_1.0" | "Forearm_1.0" | "Glove_1.0" => {
                    limbs.right_arm.push(entity);
                }
                _ => {}
            }
        }
        if let Ok(kids) = children.get(entity) {
            stack.extend(kids.iter());
        }
    }
    commands.entity(trigger.entity).insert(limbs);
}

fn init_shared_assets(
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut commands: Commands,
) {
    let mut fallback = Model::default();
    fallback.add(
        Capsule3d::new(RUNNER_RADIUS, RUNNER_HEIGHT - 2.0 * RUNNER_RADIUS)
            .mesh()
            .latitudes(10)
            .longitudes(16),
        Color::WHITE,
        Transform::IDENTITY,
    );
    fallback.add(
        Cuboid::new(0.16, 0.18, 0.42),
        Color::srgb(0.12, 0.15, 0.22),
        Transform::from_xyz(RUNNER_RADIUS * 0.85, RUNNER_HEIGHT * 0.26, 0.0),
    );
    let fallback_mesh = meshes.add(fallback.build());

    let shadow_mesh = meshes.add(
        Cylinder::new(RUNNER_RADIUS * 1.15, 0.006)
            .mesh()
            .resolution(16),
    );
    let shadow_mat = materials.add(StandardMaterial {
        base_color: Color::srgba(0.04, 0.06, 0.10, 0.40),
        unlit: true,
        alpha_mode: AlphaMode::Blend,
        ..default()
    });
    let particle_mesh = meshes.add(Sphere::new(0.08).mesh().ico(0).unwrap());

    commands.insert_resource(ObstacleSharedAssets {
        fallback_mesh,
        shadow_mesh,
        shadow_mat,
        particle_mesh,
    });
}

fn attach_runner_visuals(
    shared: Res<ObstacleSharedAssets>,
    assets: Res<AssetServer>,
    runners: Query<(Entity, &Runner, &RunnerState), Without<RunnerVisual>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut commands: Commands,
) {
    for (entity, runner, state) in &runners {
        let color = player_color(runner.color);
        let fallback_mat = materials.add(StandardMaterial {
            base_color: color,
            perceptual_roughness: 0.32,
            clearcoat: 0.5,
            ..default()
        });
        let shadow = commands
            .spawn((
                Mesh3d(shared.shadow_mesh.clone()),
                MeshMaterial3d(shared.shadow_mat.clone()),
                NotShadowCaster,
                Transform::from_translation(state.position + Vec3::Y * 0.02),
                DespawnOnExit(PHASE),
            ))
            .id();
        let body = commands
            .spawn((
                RunnerBodyRoot,
                Transform::from_xyz(0.0, RUNNER_HEIGHT * 0.5, 0.0)
                    .with_scale(Vec3::splat(RUNNER_HEIGHT / RUNNER_GLB_HEIGHT)),
                Visibility::Inherited,
                DisableReplicateHierarchy,
            ))
            .id();
        commands
            .entity(entity)
            .insert((
                RunnerVisual {
                    body,
                    shadow,
                    stride_phase: 0.0,
                    stride_blend: 0.0,
                },
                Transform::from_translation(state.position),
                Visibility::Inherited,
            ))
            .add_child(body);
        let fallback_mesh = shared.fallback_mesh.clone();
        attach_glb_or_mesh(
            &mut commands,
            &assets,
            body,
            RUNNER_GLB,
            TeamColorTint::new(color).with_finish(MaterialFinish::GlossyPaint),
            || fallback_mesh,
            fallback_mat,
        );
    }
}

type SyncRunners<'w, 's> = Query<
    'w,
    's,
    (
        &'static RunnerState,
        &'static mut RunnerVisual,
        &'static mut Transform,
        &'static mut Visibility,
    ),
>;

#[allow(clippy::too_many_arguments)]
fn sync_runner_visuals(
    time: Res<Time>,
    timeline: Res<LocalTimeline>,
    fixed: Res<Time<Fixed>>,
    run: Option<Single<(&StartTick, &BuiltCourse)>>,
    mut runners: SyncRunners,
    limb_sets: Query<&RunnerLimbs>,
    mut parts: Query<(&mut Transform, Option<&mut Visibility>), Without<RunnerVisual>>,
) {
    let dt = time.delta_secs();
    let run_time = run.as_deref().map_or(0.0, |(s, _)| {
        run_elapsed_seconds(**s, timeline.tick(), fixed.timestep())
    });
    let course = run.as_deref().map(|(_, c)| c);
    let ease = 1.0 - (-14.0 * dt).exp();

    for (state, mut visual, mut tf, mut vis) in &mut runners {
        // Blink during brief respawn grace.
        let blink_off =
            state.respawn_flash > 0.0 && ((state.respawn_flash * 14.0) as u32).is_multiple_of(2);
        vis.set_if_neq(if blink_off {
            Visibility::Hidden
        } else {
            Visibility::Inherited
        });

        // Advance sprint stride cycle from horizontal speed.
        let horiz_speed = state.velocity.xz().length();
        let target_blend = if state.grounded && state.dive_timer <= 0.0 && state.stumble <= 0.0 {
            (horiz_speed / RUN_SPEED).clamp(0.0, 1.0)
        } else {
            0.0
        };
        visual.stride_blend += (target_blend - visual.stride_blend) * ease;
        if visual.stride_blend > 0.02 {
            visual.stride_phase += horiz_speed * STRIDE_RATE * dt;
        }

        // Facing: `runner.glb` faces +X in Dodge, so rotate +90° around Y to align with -Z forward.
        let base_rot = Quat::from_rotation_y(state.facing + FRAC_PI_2);
        let tilt = if state.dive_timer > 0.0 {
            Quat::from_rotation_z(-0.85)
        } else if state.stumble > 0.0 {
            Quat::from_rotation_z((state.stumble * 24.0).sin() * 0.35)
        } else {
            // Subtle forward lean while sprinting.
            Quat::from_rotation_z(-0.10 * visual.stride_blend)
        };

        let stretch = (state.velocity.y * 0.015).clamp(-0.14, 0.22);
        let horiz_sq = 1.0 - stretch * 0.45;

        tf.translation = state.position;
        tf.rotation = base_rot * tilt;
        tf.scale = Vec3::new(horiz_sq, 1.0 + stretch, horiz_sq);

        // Subtle vertical bounce on the child body during sprinting stride.
        let bob = STRIDE_BOB * visual.stride_phase.sin().abs() * visual.stride_blend;
        if let Ok((mut body_tf, _)) = parts.get_mut(visual.body) {
            body_tf.translation.y = RUNNER_HEIGHT * 0.5 + bob;
        }

        // Animate legs and arms around their hip/shoulder sockets.
        if let Ok(limbs) = limb_sets.get(visual.body) {
            let (left_leg_a, right_leg_a, left_arm_a, right_arm_a) = if state.dive_timer > 0.0 {
                (-0.75, -0.75, 0.85, 0.85)
            } else if !state.grounded {
                (0.55, -0.45, -0.45, 0.55)
            } else {
                let s = visual.stride_phase.sin() * visual.stride_blend;
                (
                    s * LEG_SWING_RAD,
                    -s * LEG_SWING_RAD,
                    -s * ARM_SWING_RAD,
                    s * ARM_SWING_RAD,
                )
            };

            let groups = [
                (&limbs.left_leg, LEFT_HIP, left_leg_a),
                (&limbs.right_leg, RIGHT_HIP, right_leg_a),
                (&limbs.left_arm, LEFT_SHOULDER, left_arm_a),
                (&limbs.right_arm, RIGHT_SHOULDER, right_arm_a),
            ];
            for (entities, pivot, angle) in groups {
                let limb_tf = rotate_around(pivot, Quat::from_rotation_z(angle));
                for &limb_entity in entities {
                    if let Ok((mut t, _)) = parts.get_mut(limb_entity) {
                        *t = limb_tf;
                    }
                }
            }
        }

        // Project shadow onto the highest platform beneath the runner.
        if let Ok((mut s_tf, Some(mut s_vis))) = parts.get_mut(visual.shadow) {
            let ground_y = course.and_then(|c| {
                c.platforms
                    .iter()
                    .filter_map(|p| {
                        p.support_at(state.position.x, state.position.z, 0.05, run_time)
                            .map(|(y, ..)| y)
                    })
                    .filter(|&y| y <= state.position.y + 0.15)
                    .max_by(|a, b| a.total_cmp(b))
            });
            if !blink_off && let Some(y) = ground_y {
                let height = (state.position.y - y).max(0.0);
                let scale = (1.0 - height * 0.14).clamp(0.35, 1.0);
                s_tf.translation = Vec3::new(state.position.x, y + 0.025, state.position.z);
                s_tf.scale = Vec3::splat(scale);
                s_vis.set_if_neq(Visibility::Inherited);
            } else {
                s_vis.set_if_neq(Visibility::Hidden);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{LEFT_HIP, rotate_around};
    use bevy::prelude::*;

    #[test]
    fn rotate_around_keeps_pivot_fixed_and_swings_foot_forward() {
        let tf = rotate_around(LEFT_HIP, Quat::from_rotation_z(0.6));
        assert!(tf.transform_point(LEFT_HIP).distance(LEFT_HIP) < 1e-5);

        let boot = Vec3::new(0.0, -0.64, 0.17);
        let swung = tf.transform_point(boot);
        assert!(
            swung.x > 0.2,
            "positive Z rotation should swing foot forward (+X): {swung}"
        );
        assert!(swung.y > boot.y, "swung foot should lift slightly: {swung}");
    }
}
