//! What boosts look like in 3D: raised glowing boost pads on the track, flickering exhaust flames
//! behind a boosted car, and translucent wind streaks beside a car in a slipstream (see
//! [`slipstream`](super::slipstream)). Local to each peer, from the track's data and the car
//! states it sees, so nothing extra is sent.

use std::f32::consts::{FRAC_PI_2, FRAC_PI_4, TAU};

use bevy::light::NotShadowCaster;
use bevy::prelude::*;
use lightyear::prelude::DisableReplicateHierarchy;
use lightyear::prelude::input::native::InputMarker;

use super::PHASE;
use super::RacingInput;
use super::car::{Car, CarState};
use super::config::CAR_LENGTH;
use super::track::TrackId;
use super::visuals::{WORLD_SCALE, car_rotation, to_world};
use smocka_shared::minigames::bursts::{Bursts, PuffBurst, SparkSpray};
use smocka_shared::minigames::effect_materials::EffectMaterials;
use smocka_shared::minigames::impact::unfrozen;
use smocka_shared::minigames::lighting::brighter;

const PAD_BASE_COLOR: Color = Color::srgb(0.11, 0.14, 0.22);
const PAD_CHEVRON_COLOR: Color = Color::srgba(1.0, 0.72, 0.18, 0.92);
const FLAME_COLOR: Color = Color::srgb(1.0, 0.62, 0.14);
/// How much brighter than their colours the pads' arrows and the flames are, to glow.
const PAD_CHEVRON_GLOW: f32 = 9.0;
const FLAME_GLOW: f32 = 13.0;
const SLIPSTREAM_COLOR: Color = Color::srgba(0.82, 0.94, 1.0, 0.55);

const PAD_Y: f32 = 0.025;
const FLAME_OFFSET: Vec3 = Vec3::new(-(CAR_LENGTH * 0.5 + 4.0) * WORLD_SCALE, 0.14, 0.0);
const STREAK_X: f32 = -0.35;
const STREAK_Y: f32 = 0.18;
const STREAK_Z: f32 = 0.36;

/// The flame flickers between this much shorter and longer, this many times a second.
const FLICKER: f32 = 0.22;
const FLICKER_HZ: f32 = 9.0;
const PAD_PULSE_HZ: f32 = 3.2;

/// One of the track's 3D boost pads.
#[derive(Component)]
struct BoostPadVisual;

/// Shared glowing chevron material on boost pads so they pulse together.
#[derive(Resource)]
struct BoostAssets {
    pad_chevron_mat: Handle<StandardMaterial>,
    flame_mesh: Handle<Mesh>,
    flame_mat: Handle<StandardMaterial>,
    streak_mesh: Handle<Mesh>,
    streak_mat: Handle<StandardMaterial>,
}

/// The flame cone behind a car, shown while it's boosted.
#[derive(Component)]
struct Flame;

/// The wind streaks beside a car, shown while it's in a slipstream.
#[derive(Component)]
struct SlipstreamStreaks;

/// Draws 3D boost pads and boosted cars. Added by
/// [`RacingVisualsPlugin`](super::RacingVisualsPlugin).
pub struct BoostVisualsPlugin;

impl Plugin for BoostVisualsPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(OnEnter(PHASE), load_boost_assets);
        app.add_systems(OnExit(PHASE), |mut commands: Commands| {
            commands.remove_resource::<BoostAssets>();
        });
        app.add_systems(
            Update,
            (
                spawn_boost_pads,
                attach_car_boost_visuals,
                show_boosts,
                emit_boost_trails.run_if(unfrozen),
                log_own_slipstream,
            )
                .run_if(in_state(PHASE)),
        );
    }
}

fn load_boost_assets(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut effects: ResMut<EffectMaterials>,
) {
    commands.insert_resource(BoostAssets {
        pad_chevron_mat: materials.add(StandardMaterial {
            base_color: brighter(PAD_CHEVRON_COLOR, PAD_CHEVRON_GLOW),
            unlit: true,
            alpha_mode: AlphaMode::Blend,
            ..default()
        }),
        flame_mesh: meshes.add(Cone::new(0.11, 0.44).mesh().resolution(12)),
        flame_mat: effects.glowing(&mut materials, brighter(FLAME_COLOR, FLAME_GLOW)),
        streak_mesh: meshes.add(Cuboid::new(1.05, 0.03, 0.06)),
        streak_mat: materials.add(StandardMaterial {
            base_color: SLIPSTREAM_COLOR,
            unlit: true,
            alpha_mode: AlphaMode::Blend,
            ..default()
        }),
    });
}

/// Draw the race's 3D boost pads once its [`TrackId`] is known.
fn spawn_boost_pads(
    track: Option<Single<&TrackId>>,
    assets: Option<Res<BoostAssets>>,
    drawn: Query<(), With<BoostPadVisual>>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut commands: Commands,
) {
    let (Some(track), Some(assets)) = (track.map(|track| **track), assets) else {
        return;
    };
    if !drawn.is_empty() {
        return;
    }
    let pads = track.track().boost_pads();
    debug!(
        "Drawing the {} track's {} 3D boost pads",
        track.name(),
        pads.len()
    );
    let base_mat = materials.add(StandardMaterial {
        base_color: PAD_BASE_COLOR,
        perceptual_roughness: 0.45,
        metallic: 0.25,
        ..default()
    });
    let bar_mesh = meshes.add(Cuboid::new(0.32, 0.03, 0.09));
    for pad in pads {
        let size = pad.size() * WORLD_SCALE;
        let root = commands
            .spawn((
                BoostPadVisual,
                DespawnOnExit(PHASE),
                Mesh3d(meshes.add(Cuboid::new(size.x, 0.04, size.y))),
                MeshMaterial3d(base_mat.clone()),
                NotShadowCaster,
                Transform::from_translation(to_world(pad.center(), PAD_Y))
                    .with_rotation(car_rotation(pad.heading())),
            ))
            .id();

        // Three glowing chevron arrows pointing along +X.
        for offset_x in [-0.36_f32, 0.0, 0.36] {
            for side in [-1.0_f32, 1.0] {
                commands.spawn((
                    Mesh3d(bar_mesh.clone()),
                    MeshMaterial3d(assets.pad_chevron_mat.clone()),
                    NotShadowCaster,
                    Transform::from_xyz(offset_x, 0.025, side * 0.115)
                        .with_rotation(Quat::from_rotation_y(side * FRAC_PI_4)),
                    ChildOf(root),
                ));
            }
        }
    }
}

/// Marker on cars that already have their local boost flame and slipstream streaks attached.
#[derive(Component)]
struct HasBoostVisuals;

fn attach_car_boost_visuals(
    cars: Query<Entity, (With<Car>, Without<HasBoostVisuals>)>,
    assets: Option<Res<BoostAssets>>,
    mut commands: Commands,
) {
    let Some(assets) = assets else {
        return;
    };
    for entity in &cars {
        commands.entity(entity).insert(HasBoostVisuals);
        let flame = commands
            .spawn((
                Flame,
                DisableReplicateHierarchy,
                Mesh3d(assets.flame_mesh.clone()),
                MeshMaterial3d(assets.flame_mat.clone()),
                NotShadowCaster,
                Transform::from_translation(FLAME_OFFSET)
                    .with_rotation(Quat::from_rotation_z(FRAC_PI_2)),
                Visibility::Hidden,
                children![(
                    DisableReplicateHierarchy,
                    PointLight {
                        color: FLAME_COLOR,
                        intensity: 24_000.0,
                        range: 4.5,
                        shadow_maps_enabled: false,
                        ..default()
                    },
                    Transform::from_xyz(0.0, 0.25, 0.0),
                )],
            ))
            .id();
        let streaks = commands
            .spawn((
                SlipstreamStreaks,
                DisableReplicateHierarchy,
                Transform::default(),
                Visibility::Hidden,
                children![
                    (
                        Mesh3d(assets.streak_mesh.clone()),
                        MeshMaterial3d(assets.streak_mat.clone()),
                        NotShadowCaster,
                        Transform::from_xyz(STREAK_X, STREAK_Y, -STREAK_Z),
                        DisableReplicateHierarchy,
                    ),
                    (
                        Mesh3d(assets.streak_mesh.clone()),
                        MeshMaterial3d(assets.streak_mat.clone()),
                        NotShadowCaster,
                        Transform::from_xyz(STREAK_X, STREAK_Y, STREAK_Z),
                        DisableReplicateHierarchy,
                    ),
                ],
            ))
            .id();
        commands.entity(entity).add_children(&[flame, streaks]);
    }
}

fn visibility(shown: bool) -> Visibility {
    if shown {
        Visibility::Inherited
    } else {
        Visibility::Hidden
    }
}

type StreaksOnly = (With<SlipstreamStreaks>, Without<Flame>);

fn show_boosts(
    time: Res<Time>,
    assets: Option<Res<BoostAssets>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    cars: Query<&CarState, With<Car>>,
    mut flames: Query<(&ChildOf, &mut Visibility, &mut Transform), With<Flame>>,
    mut streaks: Query<(&ChildOf, &mut Visibility), StreaksOnly>,
) {
    let elapsed = time.elapsed_secs();
    let flicker = 1.0 + FLICKER * (elapsed * FLICKER_HZ * TAU).sin();
    for (car, mut shown, mut transform) in &mut flames {
        let Ok(state) = cars.get(car.parent()) else {
            continue;
        };
        shown.set_if_neq(visibility(state.boost > 0.0));
        transform.scale = Vec3::new(1.0, flicker, 1.0);
    }
    for (car, mut shown) in &mut streaks {
        let Ok(state) = cars.get(car.parent()) else {
            continue;
        };
        shown.set_if_neq(visibility(state.draft > 0.0 && state.boost <= 0.0));
    }
    if let Some(assets) = assets
        && let Some(mut mat) = materials.get_mut(&assets.pad_chevron_mat)
    {
        let pulse = 0.5 + 0.5 * (elapsed * PAD_PULSE_HZ * TAU).sin();
        mat.base_color.set_alpha(0.55 + 0.42 * pulse);
    }
}

/// Emit rate-limited exhaust smoke puffs and occasional hot sparks behind boosted cars.
fn emit_boost_trails(
    time: Res<Time>,
    cars: Query<&CarState, With<Car>>,
    mut bursts: Bursts,
    mut since_emit: Local<f32>,
) {
    *since_emit += time.delta_secs();
    if *since_emit < 0.09 {
        return;
    }
    *since_emit = 0.0;
    for state in &cars {
        if state.boost <= 0.0 {
            continue;
        }
        let dir = Vec2::from_angle(state.heading);
        let tail_2d = state.position - dir * (CAR_LENGTH * 0.55);
        let at = to_world(tail_2d, 0.16);
        bursts.puffs(
            at,
            Color::srgba(0.95, 0.85, 0.72, 0.45),
            PuffBurst {
                count: 1,
                speed: 0.9,
                spread_y: 0.55,
                drag: 3.0,
                lift: 0.8,
                scale: (0.14, 0.48),
                lasts: 0.38,
            },
        );
        bursts.sparks(
            at,
            brighter(FLAME_COLOR, 8.0),
            SparkSpray {
                count: 2,
                speed: 3.4,
                gravity: 11.0,
                lasts: 0.24,
            },
        );
    }
}

/// Log when your own car gets into a slipstream, so each peer's log shows what it saw.
fn log_own_slipstream(
    own_car: Query<&CarState, With<InputMarker<RacingInput>>>,
    mut was_drafting: Local<bool>,
) {
    let drafting = own_car.single().is_ok_and(|state| state.draft > 0.0);
    if drafting && !*was_drafting {
        debug!("Your car is in a slipstream");
    }
    *was_drafting = drafting;
}
