//! 3D runner characters (`minigames/dodge/runner.glb` with procedural fallback), jump squash &
//! stretch, forward air-dive tilt, respawn blink, and projected ground contact shadows.

use std::f32::consts::FRAC_PI_2;

use bevy::light::NotShadowCaster;
use bevy::prelude::*;
use lightyear::prelude::{DisableReplicateHierarchy, LocalTimeline};

use crate::minigames::countdown::StartTick;
use crate::minigames::gltf_models::{MaterialFinish, TeamColorTint, attach_glb_or_mesh};
use crate::minigames::model::Model;
use crate::minigames::obstacle_course::PHASE;
use crate::minigames::obstacle_course::config::{RUNNER_HEIGHT, RUNNER_RADIUS};
use crate::minigames::obstacle_course::course::BuiltCourse;
use crate::minigames::obstacle_course::movement::run_elapsed_seconds;
use crate::minigames::obstacle_course::runner::{Runner, RunnerState};
use crate::players::player_color;

const RUNNER_GLB: &str = "minigames/dodge/runner.glb";
/// Height of `runner.glb` in its own model space (centered at the origin, `-0.75..+0.75`).
const RUNNER_GLB_HEIGHT: f32 = 1.5;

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
    shadow: Entity,
}

pub(super) struct RunnersVisualsPlugin;

impl Plugin for RunnersVisualsPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Startup, init_shared_assets);
        app.add_systems(
            Update,
            (attach_runner_visuals, sync_runner_visuals)
                .chain()
                .run_if(in_state(PHASE)),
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
                Transform::from_xyz(0.0, RUNNER_HEIGHT * 0.5, 0.0)
                    .with_scale(Vec3::splat(RUNNER_HEIGHT / RUNNER_GLB_HEIGHT)),
                Visibility::Inherited,
                DisableReplicateHierarchy,
            ))
            .id();
        commands
            .entity(entity)
            .insert((
                RunnerVisual { shadow },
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
        &'static RunnerVisual,
        &'static mut Transform,
        &'static mut Visibility,
    ),
>;

fn sync_runner_visuals(
    timeline: Res<LocalTimeline>,
    fixed: Res<Time<Fixed>>,
    run: Option<Single<(&StartTick, &BuiltCourse)>>,
    mut runners: SyncRunners,
    mut shadows: Query<(&mut Transform, &mut Visibility), Without<RunnerVisual>>,
) {
    let run_time = run.as_deref().map_or(0.0, |(s, _)| {
        run_elapsed_seconds(**s, timeline.tick(), fixed.timestep())
    });
    let course = run.as_deref().map(|(_, c)| c);

    for (state, visual, mut tf, mut vis) in &mut runners {
        // Blink during brief respawn grace.
        let blink_off =
            state.respawn_flash > 0.0 && ((state.respawn_flash * 14.0) as u32).is_multiple_of(2);
        vis.set_if_neq(if blink_off {
            Visibility::Hidden
        } else {
            Visibility::Inherited
        });

        // Facing: `runner.glb` faces +X in Dodge, so rotate +90° around Y to align with -Z forward.
        let base_rot = Quat::from_rotation_y(state.facing + FRAC_PI_2);
        let tilt = if state.dive_timer > 0.0 {
            Quat::from_rotation_z(-0.85)
        } else if state.stumble > 0.0 {
            Quat::from_rotation_z((state.stumble * 24.0).sin() * 0.35)
        } else {
            Quat::IDENTITY
        };

        let stretch = (state.velocity.y * 0.015).clamp(-0.14, 0.22);
        let horiz_sq = 1.0 - stretch * 0.45;

        tf.translation = state.position;
        tf.rotation = base_rot * tilt;
        tf.scale = Vec3::new(horiz_sq, 1.0 + stretch, horiz_sq);

        // Project shadow onto the highest platform beneath the runner.
        if let Ok((mut s_tf, mut s_vis)) = shadows.get_mut(visual.shadow) {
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
