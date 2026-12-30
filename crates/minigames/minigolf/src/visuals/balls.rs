//! Golf ball 3D meshes, rolling spin animation, ground contact shadows, and the local player's
//! 1-bounce dotted aim trajectory & color-graded power guide.

use bevy::light::NotShadowCaster;
use bevy::prelude::*;
use lightyear::prelude::input::native::InputMarker;

use super::above_grass;
use crate::PHASE;
use crate::ball::{BallPhase, BallState, GolfBall};
use crate::config::BALL_RADIUS;
use crate::course::{hole_layout, yaw_dir_xz};
use crate::minigolf_input::{GolfCamera, MinigolfInput};
use crate::physics::preview_trajectory;
use crate::round::GolfMatch;
use crate::spectate::Watched;
use smocka_shared::emotes::EmoteAnchor;
use smocka_shared::minigames::effect_materials::EffectMaterials;
use smocka_shared::minigames::lighting::brighter;
use smocka_shared::minigames::model::Model;
use smocka_shared::minigames::outline::OcclusionSilhouette;
use smocka_shared::minigames::world_bar::{
    WorldBar, WorldBarMaterial, WorldBarMesh, spawn_world_bar,
};
use smocka_shared::players::player_color;

const AIM_DOT_COUNT: usize = 18;
const AIM_MIN_DIST: f32 = 1.6;
const AIM_MAX_DIST: f32 = 5.4;
/// Has the balls' shadows drawn after the water, but before everything else you can see through, as
/// they're under all of it.
const SHADOW_DEPTH_BIAS: f32 = -100.0;

/// Cached procedural meshes created once at startup so rounds never leak meshes or materials.
#[derive(Resource)]
pub(super) struct MinigolfSharedAssets {
    pub(super) ball_mesh: Handle<Mesh>,
    pub(super) shadow_mesh: Handle<Mesh>,
    pub(super) shadow_mat: Handle<StandardMaterial>,
    pub(super) dot_mesh: Handle<Mesh>,
    pub(super) particle_mesh: Handle<Mesh>,
}

/// Visual state attached locally to each replicated [`GolfBall`] entity.
#[derive(Component)]
struct BallVisual {
    prev_pos: Vec3,
    spin: Quat,
    shadow: Entity,
}

/// One bead in the local player's 1-bounce dotted aim trajectory.
#[derive(Component)]
struct AimDot(usize);

/// Floating 3D putt-power bar above the local player's ball while charging a shot.
#[derive(Component)]
struct PuttChargeBar;

pub(super) struct BallsVisualsPlugin;

impl Plugin for BallsVisualsPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Startup, init_shared_assets);
        app.add_systems(OnEnter(PHASE), (spawn_aim_dots, spawn_putt_bar));
        app.add_systems(
            Update,
            (
                attach_ball_visuals,
                sync_ball_visuals,
                sync_aim_dots,
                sync_putt_bar,
            )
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
    // Golf ball with a subtle contrasting equatorial stripe so rolling spin is clearly readable.
    let mut ball = Model::default();
    ball.add(
        Sphere::new(BALL_RADIUS).mesh().ico(3).unwrap(),
        Color::WHITE,
        Transform::IDENTITY,
    );
    ball.add(
        Cylinder::new(BALL_RADIUS * 1.015, BALL_RADIUS * 0.24)
            .mesh()
            .resolution(20),
        Color::srgb(0.22, 0.24, 0.28),
        Transform::IDENTITY,
    );
    let ball_mesh = meshes.add(ball.build());

    let shadow_mesh = meshes.add(
        Cylinder::new(BALL_RADIUS * 1.05, 0.004)
            .mesh()
            .resolution(16),
    );
    let shadow_mat = materials.add(StandardMaterial {
        base_color: Color::srgba(0.02, 0.04, 0.03, 0.42),
        unlit: true,
        alpha_mode: AlphaMode::Blend,
        depth_bias: SHADOW_DEPTH_BIAS,
        ..default()
    });
    let dot_mesh = meshes.add(Sphere::new(0.042).mesh().ico(1).unwrap());
    let particle_mesh = meshes.add(Sphere::new(0.05).mesh().ico(0).unwrap());

    commands.insert_resource(MinigolfSharedAssets {
        ball_mesh,
        shadow_mesh,
        shadow_mat,
        dot_mesh,
        particle_mesh,
    });
}

fn spawn_aim_dots(
    shared: Res<MinigolfSharedAssets>,
    mut effect_mats: ResMut<EffectMaterials>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut commands: Commands,
) {
    let mat = effect_mats.guide(&mut materials, Color::WHITE);
    for i in 0..AIM_DOT_COUNT {
        commands.spawn((
            AimDot(i),
            Mesh3d(shared.dot_mesh.clone()),
            MeshMaterial3d(mat.clone()),
            NotShadowCaster,
            Transform::default(),
            Visibility::Hidden,
            DespawnOnExit(PHASE),
        ));
    }
}

fn spawn_putt_bar(
    bar_mesh: Option<Res<WorldBarMesh>>,
    mut bar_materials: Option<ResMut<Assets<WorldBarMaterial>>>,
    mut commands: Commands,
) {
    let (Some(bar_mesh), Some(bar_materials)) = (bar_mesh.as_deref(), bar_materials.as_deref_mut())
    else {
        return;
    };
    let mut bar = WorldBar::new(Vec2::new(0.68, 0.09), power_color(0.0));
    bar.reset_fill(0.0);
    let entity = spawn_world_bar(
        &mut commands,
        bar_mesh,
        bar_materials,
        bar,
        Vec3::ZERO,
        PHASE,
    );
    commands.entity(entity).insert(PuttChargeBar);
}

fn sync_putt_bar(
    golf_match: Option<Single<&GolfMatch>>,
    own_ball: Query<&BallState, With<InputMarker<MinigolfInput>>>,
    mut bars: Query<(&mut WorldBar, &mut Transform, &mut Visibility), With<PuttChargeBar>>,
) {
    let Some(golf_match) = golf_match else {
        return;
    };
    let charging = own_ball.iter().next().and_then(|s| match s.phase {
        BallPhase::Aiming {
            charge,
            canceled: false,
            ..
        } if !golf_match.between_holes && charge > 0.01 => Some((s.position, charge)),
        _ => None,
    });
    for (mut bar, mut tf, mut vis) in &mut bars {
        if let Some((pos, charge)) = charging {
            bar.reset_fill(charge);
            bar.fill_color = power_color(charge);
            tf.translation = pos + Vec3::Y * 0.42;
            vis.set_if_neq(Visibility::Inherited);
        } else {
            vis.set_if_neq(Visibility::Hidden);
        }
    }
}

fn attach_ball_visuals(
    shared: Res<MinigolfSharedAssets>,
    balls: Query<(Entity, &GolfBall, &BallState), Without<BallVisual>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut commands: Commands,
) {
    for (entity, ball, state) in &balls {
        let base = player_color(ball.color).mix(&Color::WHITE, 0.22);
        let mat = materials.add(StandardMaterial {
            base_color: base,
            perceptual_roughness: 0.22,
            reflectance: 0.65,
            clearcoat: 0.85,
            clearcoat_perceptual_roughness: 0.12,
            ..default()
        });
        let shadow = commands
            .spawn((
                Mesh3d(shared.shadow_mesh.clone()),
                MeshMaterial3d(shared.shadow_mat.clone()),
                NotShadowCaster,
                Transform::from_translation(state.position - Vec3::Y * (BALL_RADIUS - 0.005)),
                DespawnOnExit(PHASE),
            ))
            .id();
        commands.entity(entity).insert((
            BallVisual {
                prev_pos: state.position,
                spin: Quat::IDENTITY,
                shadow,
            },
            Mesh3d(shared.ball_mesh.clone()),
            MeshMaterial3d(mat),
            OcclusionSilhouette::new(base.with_alpha(0.76))
                .shallow()
                .with_enabled(false),
            Transform::from_translation(state.position),
            EmoteAnchor::head_3d(ball.owner, 0.75),
        ));
    }
}

type SyncBalls<'w, 's> = Query<
    'w,
    's,
    (
        &'static GolfBall,
        &'static BallState,
        &'static mut BallVisual,
        &'static mut Transform,
        &'static mut Visibility,
        &'static mut OcclusionSilhouette,
        &'static mut EmoteAnchor,
        Has<InputMarker<MinigolfInput>>,
    ),
>;

fn sync_ball_visuals(
    golf_match: Option<Single<&GolfMatch>>,
    watched: Res<Watched>,
    mut balls: SyncBalls,
    mut shadows: Query<(&mut Transform, &mut Visibility), Without<BallVisual>>,
) {
    let hole = golf_match.map(|m| hole_layout(m.hole_index));
    let own_playing = balls.iter().any(|(_, state, .., own)| {
        own && !matches!(state.phase, BallPhase::Sunk | BallPhase::StrokeLimit)
    });

    for (ball, state, mut visual, mut tf, mut vis, mut silhouette, mut anchor, own) in &mut balls {
        let hidden = matches!(state.phase, BallPhase::StrokeLimit);
        let desired_vis = if hidden {
            Visibility::Hidden
        } else {
            Visibility::Inherited
        };
        vis.set_if_neq(desired_vis);
        if anchor.active != !hidden {
            anchor.active = !hidden;
        }

        let show_sil = !hidden && watched.follows(ball, own, own_playing);
        if silhouette.enabled != show_sil {
            silhouette.enabled = show_sil;
        }

        // Integrate visual rolling spin from horizontal displacement.
        let disp = state.position - visual.prev_pos;
        if disp.length_squared() < 4.0 {
            let horiz = Vec3::new(disp.x, 0.0, disp.z);
            let dist = horiz.length();
            if dist > 1e-5 {
                let axis = Vec3::Y.cross(horiz / dist);
                if axis.length_squared() > 1e-6 {
                    let angle = dist / BALL_RADIUS;
                    visual.spin =
                        (Quat::from_axis_angle(axis.normalize(), angle) * visual.spin).normalize();
                }
            }
        }
        visual.prev_pos = state.position;

        tf.translation = above_grass(state.position);
        tf.rotation = visual.spin;

        if let Ok((mut shadow_tf, mut shadow_vis)) = shadows.get_mut(visual.shadow) {
            let show_shadow =
                !hidden && !matches!(state.phase, BallPhase::Sunk | BallPhase::OutOfBounds { .. });
            let ground_y = hole
                .and_then(|h| h.surface_below(state.position.x, state.position.z, state.position.y))
                .map(|(_, y)| y);

            if show_shadow && let Some(y) = ground_y {
                let height_above = (state.position.y - BALL_RADIUS - y).max(0.0);
                let scale = (1.0 - height_above * 0.25).clamp(0.45, 1.0);
                shadow_tf.translation = Vec3::new(state.position.x, y + 0.006, state.position.z);
                shadow_tf.scale = Vec3::splat(scale);
                shadow_vis.set_if_neq(Visibility::Inherited);
            } else {
                shadow_vis.set_if_neq(Visibility::Hidden);
            }
        }
    }
}

/// Map power charge `[0.0, 1.0]` to emerald → amber → fiery red.
pub(super) fn power_color(charge: f32) -> Color {
    let c = charge.clamp(0.0, 1.0);
    if c < 0.5 {
        Color::srgb(0.20, 0.92, 0.36).mix(&Color::srgb(1.0, 0.86, 0.18), c * 2.0)
    } else {
        Color::srgb(1.0, 0.86, 0.18).mix(&Color::srgb(0.98, 0.22, 0.18), (c - 0.5) * 2.0)
    }
}

#[allow(clippy::too_many_arguments)]
fn sync_aim_dots(
    golf_cam: Res<GolfCamera>,
    golf_match: Option<Single<&GolfMatch>>,
    own_ball: Query<&BallState, With<InputMarker<MinigolfInput>>>,
    mut effect_mats: ResMut<EffectMaterials>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut dots: Query<(
        &AimDot,
        &mut Transform,
        &mut Visibility,
        &mut MeshMaterial3d<StandardMaterial>,
    )>,
) {
    let Some(golf_match) = golf_match else {
        return;
    };
    let own_aiming = own_ball.iter().next().and_then(|s| match s.phase {
        BallPhase::Aiming {
            charge, canceled, ..
        } if !golf_match.between_holes => Some((s.position, if canceled { 0.0 } else { charge })),
        _ => None,
    });

    let Some((pos, charge)) = own_aiming else {
        for (_, _, mut vis, _) in &mut dots {
            vis.set_if_neq(Visibility::Hidden);
        }
        return;
    };

    let hole = hole_layout(golf_match.hole_index);
    let max_dist = AIM_MIN_DIST + (AIM_MAX_DIST - AIM_MIN_DIST) * charge;
    let points = preview_trajectory(pos, yaw_dir_xz(golf_cam.yaw), max_dist, hole, AIM_DOT_COUNT);

    // Quantize charge into 16 color buckets so `EffectMaterials` stays tiny & leak-free.
    let quantized = (charge * 16.0).round() / 16.0;
    let bead_color = if charge > 0.01 {
        brighter(power_color(quantized), 2.2)
    } else {
        brighter(Color::srgb(0.95, 0.98, 1.0), 1.9)
    };
    let mat = effect_mats.guide(&mut materials, bead_color);

    for (AimDot(idx), mut tf, mut vis, mut mat_slot) in &mut dots {
        if let Some(&pt) = points.get(*idx) {
            let t = *idx as f32 / AIM_DOT_COUNT as f32;
            let scale = (1.15 - 0.55 * t) * (0.85 + 0.35 * charge);
            tf.translation = pt + Vec3::Y * 0.02;
            tf.scale = Vec3::splat(scale);
            mat_slot.0 = mat.clone();
            vis.set_if_neq(Visibility::Inherited);
        } else {
            vis.set_if_neq(Visibility::Hidden);
        }
    }
}
