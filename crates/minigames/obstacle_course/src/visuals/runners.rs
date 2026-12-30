//! 3D runner characters (`minigames/dodge/runner.glb` with procedural fallback), animated legs
//! and arms for sprinting/jumping/diving, jump squash & stretch, respawn blink, and projected
//! ground contact shadows.
//!
//! Runners hit by a hazard turn over in the air until they land, and those who fall leave a copy
//! that tumbles on into the clouds (see [`tumble`](smocka_shared::minigames::tumble)). That's only
//! how they're drawn: where they are and what they can do is the simulation's.

use std::f32::consts::FRAC_PI_2;

use bevy::light::NotShadowCaster;
use bevy::prelude::*;
use lightyear::prelude::{DisableReplicateHierarchy, LocalTimeline};

use crate::PHASE;
use crate::config::{RUN_SPEED, RUNNER_HEIGHT, RUNNER_RADIUS, STUMBLE_DURATION};
use crate::course::BuiltCourse;
use crate::movement::run_elapsed_seconds;
use crate::runner::{Runner, RunnerState};
use smocka_shared::emotes::EmoteAnchor;
use smocka_shared::minigames::countdown::StartTick;
use smocka_shared::minigames::gltf_models::{MaterialFinish, TeamColorTint, attach_glb_or_mesh};
use smocka_shared::minigames::impact::unfrozen;
use smocka_shared::minigames::model::Model;
use smocka_shared::minigames::runner_figure::{RunnerFigure, RunnerLimbs, rotate_around};
use smocka_shared::minigames::tumble::{Tumble, head_over_heels, tumble_in_open_air};
use smocka_shared::players::player_color;

const RUNNER_GLB: &str = "minigames/dodge/runner.glb";
/// Height of `runner.glb` in its own model space (centered at the origin, `-0.75..+0.75`).
const RUNNER_GLB_HEIGHT: f32 = 1.5;

const STRIDE_RATE: f32 = 2.1;
const LEG_SWING_RAD: f32 = 0.72;
const ARM_SWING_RAD: f32 = 0.48;
const STRIDE_BOB: f32 = 0.045;

/// How fast a runner who was hit turns over in the air, in radians per second.
const HIT_SPIN: f32 = 10.0;
/// How long a runner who fell is seen tumbling on, in seconds, and how fast they fall at most and
/// speed up. Slower than they fell so far, or they'd be gone in a blink.
const FALL_DURATION: f32 = 1.3;
const FALL_SPEED: f32 = 12.0;
const FALL_GRAVITY: f32 = 6.0;

/// Cached procedural meshes created once at startup so rounds never leak meshes or materials.
#[derive(Resource)]
pub(super) struct ObstacleSharedAssets {
    pub(super) fallback_mesh: Handle<Mesh>,
    pub(super) shadow_mesh: Handle<Mesh>,
    pub(super) shadow_mat: Handle<StandardMaterial>,
    pub(super) particle_mesh: Handle<Mesh>,
}

#[derive(Component)]
struct RunnerVisual {
    body: Entity,
    shadow: Entity,
    stride_phase: f32,
    stride_blend: f32,
    /// How far the body has turned over since it was hit, and how it still turns: around each of
    /// the runner's own axes, in radians per second.
    tumble: Quat,
    spin: Vec3,
    /// The [`RunnerState`] last drawn, except that `life` never goes back: a rollback may take
    /// back a fall and then redo it.
    stumble: f32,
    velocity: Vec3,
    life: u16,
}

/// Local only: triggered when a runner has fallen and is back at a checkpoint.
#[derive(Event, Debug, Clone, Copy)]
struct RunnerFell {
    /// Where the middle of the body was last drawn, and which way it was turned.
    body: Transform,
    velocity: Vec3,
    color: u8,
}

pub(super) struct RunnersVisualsPlugin;

impl Plugin for RunnersVisualsPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Startup, init_shared_assets);
        app.add_observer(drop_fallen_runner);
        app.add_systems(
            Update,
            (attach_runner_visuals, sync_runner_visuals)
                .chain()
                .run_if(in_state(PHASE)),
        );
        app.add_systems(
            Update,
            tumble_in_open_air.run_if(in_state(PHASE)).run_if(unfrozen),
        );
    }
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

/// Spawn a runner's figure in `color`, with its middle at the origin.
fn spawn_figure(
    commands: &mut Commands,
    assets: &AssetServer,
    shared: &ObstacleSharedAssets,
    materials: &mut Assets<StandardMaterial>,
    color: Color,
) -> Entity {
    let fallback_mat = materials.add(StandardMaterial {
        base_color: color,
        perceptual_roughness: 0.32,
        clearcoat: 0.5,
        ..default()
    });
    let figure = commands
        .spawn((
            RunnerFigure,
            Transform::from_scale(Vec3::splat(RUNNER_HEIGHT / RUNNER_GLB_HEIGHT)),
            Visibility::Inherited,
            DisableReplicateHierarchy,
        ))
        .id();
    attach_glb_or_mesh(
        commands,
        assets,
        figure,
        RUNNER_GLB,
        TeamColorTint::new(color).with_finish(MaterialFinish::GlossyPaint),
        || shared.fallback_mesh.clone(),
        fallback_mat,
    );
    figure
}

fn drop_fallen_runner(
    fell: On<RunnerFell>,
    assets: Res<AssetServer>,
    shared: Res<ObstacleSharedAssets>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut commands: Commands,
) {
    let figure = spawn_figure(
        &mut commands,
        &assets,
        &shared,
        &mut materials,
        player_color(fell.color),
    );
    let velocity = fell.velocity.with_y(fell.velocity.y.max(-FALL_SPEED));
    commands
        .spawn((
            Tumble::thrown(velocity)
                .with_gravity(FALL_GRAVITY)
                .lasting(FALL_DURATION),
            fell.body,
            DespawnOnExit(PHASE),
        ))
        .add_child(figure);
}

fn attach_runner_visuals(
    shared: Res<ObstacleSharedAssets>,
    assets: Res<AssetServer>,
    runners: Query<(Entity, &Runner, &RunnerState), Without<RunnerVisual>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut commands: Commands,
) {
    for (entity, runner, state) in &runners {
        let shadow = commands
            .spawn((
                Mesh3d(shared.shadow_mesh.clone()),
                MeshMaterial3d(shared.shadow_mat.clone()),
                NotShadowCaster,
                Transform::from_translation(state.position + Vec3::Y * 0.02),
                DespawnOnExit(PHASE),
            ))
            .id();
        let body = spawn_figure(
            &mut commands,
            &assets,
            &shared,
            &mut materials,
            player_color(runner.color),
        );
        commands
            .entity(entity)
            .insert((
                RunnerVisual {
                    body,
                    shadow,
                    stride_phase: 0.0,
                    stride_blend: 0.0,
                    tumble: Quat::IDENTITY,
                    spin: Vec3::ZERO,
                    stumble: state.stumble,
                    velocity: state.velocity,
                    life: state.life,
                },
                Transform::from_translation(state.position),
                Visibility::Inherited,
                EmoteAnchor::head_3d(runner.owner, RUNNER_HEIGHT + 0.65),
            ))
            .add_child(body);
    }
}

/// Whether a hazard hit a runner whose stumble went from `before` to `now`. Being shoved by another
/// runner makes for a shorter one.
fn was_hit(before: f32, now: f32) -> bool {
    now > before && now > STUMBLE_DURATION * 0.8
}

/// Whether `life` comes after `seen`, though the count may have wrapped around.
fn is_later_life(life: u16, seen: u16) -> bool {
    (1..u16::MAX / 2).contains(&life.wrapping_sub(seen))
}

type SyncRunners<'w, 's> = Query<
    'w,
    's,
    (
        &'static Runner,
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
    mut commands: Commands,
) {
    let dt = time.delta_secs();
    let run_time = run.as_deref().map_or(0.0, |(s, _)| {
        run_elapsed_seconds(**s, timeline.tick(), fixed.timestep())
    });
    let course = run.as_deref().map(|(_, c)| c);
    let ease = 1.0 - (-14.0 * dt).exp();

    for (runner, state, mut visual, mut tf, mut vis) in &mut runners {
        // Drawn below the course until now, and from now on at a checkpoint.
        if is_later_life(state.life, visual.life) {
            commands.trigger(RunnerFell {
                body: Transform {
                    translation: tf.transform_point(Vec3::Y * RUNNER_HEIGHT * 0.5),
                    rotation: tf.rotation * visual.tumble,
                    scale: Vec3::ONE,
                },
                velocity: visual.velocity,
                color: runner.color,
            });
            visual.life = state.life;
            visual.tumble = Quat::IDENTITY;
            visual.spin = Vec3::ZERO;
        }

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

        // Turn over in the air after a hit, around the middle of the body, and get up on landing.
        if was_hit(visual.stumble, state.stumble) {
            visual.spin = tf.rotation.inverse() * head_over_heels(state.velocity) * HIT_SPIN;
        }
        if state.grounded || state.dive_timer > 0.0 {
            visual.spin = Vec3::ZERO;
            visual.tumble = visual.tumble.slerp(Quat::IDENTITY, ease);
        } else {
            visual.tumble = (Quat::from_scaled_axis(visual.spin * dt) * visual.tumble).normalize();
        }
        visual.stumble = state.stumble;
        visual.velocity = state.velocity;

        // Subtle vertical bounce on the child body during sprinting stride.
        let bob = STRIDE_BOB * visual.stride_phase.sin().abs() * visual.stride_blend;
        if let Ok((mut body_tf, _)) = parts.get_mut(visual.body) {
            body_tf.translation.y = RUNNER_HEIGHT * 0.5 + bob;
            body_tf.rotation = visual.tumble;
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

            let angles = [left_leg_a, right_leg_a, left_arm_a, right_arm_a];
            for ((pivot, entities), angle) in limbs.with_pivots().into_iter().zip(angles) {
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
    use super::{is_later_life, was_hit};
    use crate::config::STUMBLE_DURATION;

    #[test]
    fn a_fall_is_shown_once_even_if_it_is_rolled_back_and_redone() {
        assert!(is_later_life(1, 0));
        assert!(!is_later_life(1, 1));
        assert!(!is_later_life(0, 1), "taken back");
        assert!(is_later_life(0, u16::MAX), "wrapped around");
    }

    #[test]
    fn hazards_knock_runners_over_but_shoves_do_not() {
        assert!(was_hit(0.0, STUMBLE_DURATION));
        assert!(was_hit(0.1, STUMBLE_DURATION), "hit again");
        assert!(!was_hit(STUMBLE_DURATION, STUMBLE_DURATION - 0.01));
        assert!(!was_hit(0.0, 0.22), "only shoved");
    }
}
