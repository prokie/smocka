//! Marks on the ground where something is about to come down, or up; the ice that does, the holes
//! that are left; and embers on their way home.

use std::f32::consts::{PI, TAU};

use bevy::light::NotShadowCaster;
use bevy::prelude::*;
use lightyear::prelude::{LocalTimeline, Tick};
use rand::RngExt;

use crate::PHASE;
use crate::embers::{Ember, EmberKind, FLIGHT_SECS, LASTS_SECS};
use crate::happenings::{Happened, Happening};
use crate::hazards::{Hazard, HazardKind, PIT_RADIUS};
use smocka_shared::minigames::bursts::{Bursts, PuffBurst, SparkSpray};
use smocka_shared::minigames::impact::unfrozen;
use smocka_shared::minigames::lighting::brighter;
use smocka_shared::minigames::model::Model;

const ICE_MARK: Color = Color::srgb(0.45, 0.85, 1.0);
const PIT_MARK: Color = Color::srgb(1.0, 0.45, 0.25);
const SNOW: Color = Color::srgba(0.90, 0.95, 1.0, 0.45);
/// How far over the ground marks lie.
const OVER_GROUND: f32 = 0.07;
/// From how high up ice falls, and for how long it's seen to, in seconds.
const ICE_FROM: f32 = 24.0;
const ICE_FALLS_SECS: f32 = 0.55;
/// How long a hole stays open, and how long it takes to fill up, in seconds.
const HOLE_SECS: f32 = 6.0;
const FILLS_SECS: f32 = 1.2;
/// For how long an ember blinks before it goes out, in seconds.
const FADES_SECS: f32 = 5.0;

pub(super) const fn ember_color(kind: EmberKind) -> Color {
    match kind {
        EmberKind::Blaze => Color::srgb(1.0, 0.42, 0.12),
        EmberKind::Warmth => Color::srgb(0.45, 1.0, 0.50),
        EmberKind::SecondWind => Color::srgb(0.45, 0.78, 1.0),
    }
}

/// The part of a mark that fills up as its moment nears.
#[derive(Component)]
struct Filling;

/// The block of ice over its mark.
#[derive(Component)]
struct Falling;

/// Where something dug its way up, and how long ago, in seconds.
#[derive(Component)]
struct Hole(f32);

/// What's drawn of an ember, and how long until it next lets go of a spark, in seconds.
#[derive(Component, Default)]
struct Glimmer(f32);

#[derive(Resource)]
struct HazardModels {
    disc: Handle<Mesh>,
    rim: Handle<Mesh>,
    ice: Handle<Mesh>,
    hole: Handle<Mesh>,
    ember: Handle<Mesh>,
    ice_material: Handle<StandardMaterial>,
    hole_material: Handle<StandardMaterial>,
    ice_mark: [Handle<StandardMaterial>; 2],
    pit_mark: [Handle<StandardMaterial>; 2],
    embers: [Handle<StandardMaterial>; 3],
}

pub(super) struct HazardVisualsPlugin;

impl Plugin for HazardVisualsPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(OnEnter(PHASE), make_models);
        app.add_systems(OnExit(PHASE), |mut commands: Commands| {
            commands.remove_resource::<HazardModels>();
        });
        app.add_observer(open_hole);
        app.add_systems(
            Update,
            (
                mark_hazards,
                (fill_marks, drop_ice, shake_pits),
                (close_holes, show_embers, fly_embers).chain(),
            )
                .chain()
                .run_if(in_state(PHASE))
                .run_if(unfrozen),
        );
    }
}

/// Icicles grown together, tips down, as they'd hang from the falls: 2.6 m tall, with the lowest
/// tip at the origin.
fn ice_mesh() -> Mesh {
    let mut model = Model::default();
    let down = Quat::from_rotation_x(PI);
    for (x, z, tall, wide, shade) in [
        (0.0, 0.0, 2.6, 0.52, 0.35),
        (0.42, 0.10, 1.8, 0.34, 0.55),
        (-0.36, 0.26, 1.9, 0.34, 0.20),
        (-0.08, -0.42, 1.6, 0.36, 0.75),
        (0.28, -0.34, 1.2, 0.26, 0.50),
    ] {
        let color = Color::srgb(0.30, 0.56, 0.84).mix(&Color::srgb(0.84, 0.95, 1.0), shade);
        model.add_flat(
            Cone::new(wide, tall).mesh().resolution(6),
            color,
            Transform::from_xyz(x, 2.6 - tall * 0.5, z).with_rotation(down),
        );
    }
    model.add_flat(
        Cylinder::new(0.72, 0.30).mesh().resolution(7),
        Color::srgb(0.90, 0.95, 1.0),
        Transform::from_xyz(0.0, 2.66, 0.0),
    );
    model.build()
}

/// Broken slabs around a dark hole, 1 m from the middle to the rim.
fn hole_mesh() -> Mesh {
    let mut model = Model::default();
    model.add(
        Cylinder::new(0.92, 0.02).mesh().resolution(20),
        Color::srgb(0.012, 0.018, 0.035),
        Transform::from_xyz(0.0, 0.02, 0.0),
    );
    for i in 0..11 {
        let turn = Quat::from_rotation_y(i as f32 * TAU / 11.0 + 0.12 * (i % 3) as f32);
        let tall = 0.26 + 0.13 * ((i * 7) % 5) as f32 / 4.0;
        let shade = ((i * 3) % 4) as f32 / 3.0;
        let color = Color::srgb(0.34, 0.42, 0.55).mix(&Color::srgb(0.84, 0.90, 0.98), shade);
        model.add_flat(
            Cuboid::new(0.44, tall, 0.17),
            color,
            Transform::from_translation(turn * Vec3::new(0.0, tall * 0.30, 0.98))
                .with_rotation(turn * Quat::from_rotation_x(0.55)),
        );
    }
    model.build()
}

fn make_models(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
) {
    let flat = Quat::from_rotation_x(-PI / 2.0);
    let disc = Mesh::from(Circle::new(1.0).mesh().resolution(40)).rotated_by(flat);
    let rim = Mesh::from(Annulus::new(0.93, 1.0).mesh().resolution(48)).rotated_by(flat);
    let mut mark = |color: Color| {
        [(1.0, 0.26), (2.4, 0.95)].map(|(times, alpha)| {
            materials.add(StandardMaterial {
                base_color: brighter(color, times).with_alpha(alpha),
                unlit: true,
                alpha_mode: AlphaMode::Blend,
                // Over the rune-like cracks in the ice, which are see-through as well.
                depth_bias: 40.0,
                ..default()
            })
        })
    };
    let (ice_mark, pit_mark) = (mark(ICE_MARK), mark(PIT_MARK));
    let models = HazardModels {
        disc: meshes.add(disc),
        rim: meshes.add(rim),
        ice: meshes.add(ice_mesh()),
        hole: meshes.add(hole_mesh()),
        ember: meshes.add(Sphere::new(1.0).mesh().ico(1).expect("a coarse sphere")),
        ice_material: materials.add(StandardMaterial {
            perceptual_roughness: 0.18,
            emissive: LinearRgba::rgb(0.05, 0.14, 0.26),
            ..default()
        }),
        hole_material: materials.add(StandardMaterial {
            perceptual_roughness: 0.95,
            ..default()
        }),
        ice_mark,
        pit_mark,
        embers: EmberKind::ALL.map(|kind| {
            materials.add(StandardMaterial {
                base_color: brighter(ember_color(kind), 5.0),
                unlit: true,
                ..default()
            })
        }),
    };
    commands.insert_resource(models);
}

fn mark_hazards(
    hazards: Query<(Entity, &Hazard), Added<Hazard>>,
    models: Option<Res<HazardModels>>,
    mut commands: Commands,
) {
    let Some(models) = models else {
        return;
    };
    for (entity, hazard) in &hazards {
        let [fill, edge] = match hazard.kind {
            HazardKind::Ice | HazardKind::Boulder => &models.ice_mark,
            HazardKind::Pit => &models.pit_mark,
        };
        commands
            .entity(entity)
            .insert((
                Transform::from_translation(hazard.at + Vec3::Y * OVER_GROUND),
                Visibility::default(),
            ))
            .with_children(|parts| {
                parts.spawn((
                    Mesh3d(models.rim.clone()),
                    MeshMaterial3d(edge.clone()),
                    Transform::from_scale(Vec3::splat(hazard.radius)),
                    NotShadowCaster,
                ));
                parts.spawn((
                    Filling,
                    Mesh3d(models.disc.clone()),
                    MeshMaterial3d(fill.clone()),
                    Transform::from_scale(Vec3::splat(0.01)),
                    NotShadowCaster,
                ));
                if hazard.kind == HazardKind::Ice {
                    parts.spawn((
                        Falling,
                        Mesh3d(models.ice.clone()),
                        MeshMaterial3d(models.ice_material.clone()),
                        Transform::from_xyz(0.0, ICE_FROM, 0.0),
                        Visibility::Hidden,
                    ));
                }
            });
    }
}

/// How far `tick` and what has passed since are from when a hazard is due, in seconds.
fn secs_left(hazard: &Hazard, tick: Tick, fixed: &Time<Fixed>) -> f32 {
    ((hazard.due - tick) as f32 - fixed.overstep_fraction()) * fixed.timestep().as_secs_f32()
}

fn fill_marks(
    timeline: Res<LocalTimeline>,
    hazards: Query<&Hazard>,
    mut fillings: Query<(&ChildOf, &mut Transform), With<Filling>>,
) {
    for (of, mut place) in &mut fillings {
        if let Ok(hazard) = hazards.get(of.parent()) {
            let share = hazard.nears(timeline.tick()).max(0.01);
            place.scale = Vec3::splat(hazard.radius * share);
        }
    }
}

fn drop_ice(
    fixed: Res<Time<Fixed>>,
    timeline: Res<LocalTimeline>,
    hazards: Query<&Hazard>,
    mut blocks: Query<(&ChildOf, &mut Transform, &mut Visibility), With<Falling>>,
) {
    for (of, mut place, mut visibility) in &mut blocks {
        let Ok(hazard) = hazards.get(of.parent()) else {
            continue;
        };
        let left = secs_left(hazard, timeline.tick(), &fixed);
        let falls = left < ICE_FALLS_SECS;
        visibility.set_if_neq(if falls {
            Visibility::Inherited
        } else {
            Visibility::Hidden
        });
        // Faster and faster, and there when it's due.
        let fallen = 1.0 - (left / ICE_FALLS_SECS).clamp(0.0, 1.0);
        place.translation.y = ICE_FROM * (1.0 - fallen * fallen) - 0.5 * fallen;
        place.rotation = Quat::from_rotation_y(hazard.at.x * 3.0 + hazard.at.z);
    }
}

/// Snow jumps over the spot something digs its way up to.
fn shake_pits(
    time: Res<Time>,
    timeline: Res<LocalTimeline>,
    hazards: Query<&Hazard>,
    mut left: Local<f32>,
    mut bursts: Bursts,
) {
    *left -= time.delta_secs();
    if *left > 0.0 {
        return;
    }
    *left = 0.07;
    let mut rng = rand::rng();
    for hazard in hazards.iter().filter(|h| h.kind == HazardKind::Pit) {
        let nears = hazard.nears(timeline.tick());
        let out = Vec2::from_angle(rng.random_range(0.0..TAU));
        let out = out * rng.random_range(0.0..hazard.radius);
        let at = hazard.at + Vec3::new(out.x, 0.15, out.y);
        let puff = PuffBurst {
            count: 1,
            speed: 0.8 + 1.4 * nears,
            spread_y: 1.0 + 1.6 * nears,
            drag: 2.4,
            lift: 0.6,
            scale: (0.25, 0.6 + 0.7 * nears),
            lasts: 0.6,
        };
        bursts.puffs(at, SNOW, puff);
    }
}

fn open_hole(trigger: On<Happened>, models: Option<Res<HazardModels>>, mut commands: Commands) {
    let (Happening::PitOpened { at }, Some(models)) = (trigger.event().0, models) else {
        return;
    };
    commands.spawn((
        Hole(0.0),
        Mesh3d(models.hole.clone()),
        MeshMaterial3d(models.hole_material.clone()),
        Transform::from_translation(at).with_scale(Vec3::splat(PIT_RADIUS)),
        DespawnOnExit(PHASE),
    ));
}

fn close_holes(
    time: Res<Time>,
    mut holes: Query<(Entity, &mut Hole, &mut Transform)>,
    mut commands: Commands,
) {
    for (entity, mut hole, mut place) in &mut holes {
        hole.0 += time.delta_secs();
        let filled = ((hole.0 - HOLE_SECS) / FILLS_SECS).clamp(0.0, 1.0);
        if filled >= 1.0 {
            commands.entity(entity).despawn();
            continue;
        }
        place.scale = Vec3::splat(PIT_RADIUS * (1.0 - filled * filled).max(0.01));
    }
}

fn show_embers(
    embers: Query<(Entity, &Ember), Added<Ember>>,
    models: Option<Res<HazardModels>>,
    mut commands: Commands,
) {
    let Some(models) = models else {
        return;
    };
    for (entity, ember) in &embers {
        let index = EmberKind::ALL.iter().position(|kind| *kind == ember.kind);
        let material = models.embers[index.unwrap_or(0)].clone();
        commands
            .entity(entity)
            .insert((
                Glimmer::default(),
                Transform::from_translation(ember.from),
                Visibility::default(),
            ))
            .with_children(|parts| {
                parts.spawn((
                    Mesh3d(models.ember.clone()),
                    MeshMaterial3d(material),
                    Transform::from_scale(Vec3::splat(0.17)),
                    NotShadowCaster,
                ));
                parts.spawn(PointLight {
                    color: ember_color(ember.kind),
                    intensity: 110_000.0,
                    range: 7.0,
                    shadow_maps_enabled: false,
                    ..default()
                });
            });
    }
}

/// They hover where they came down, and blink before they go out.
fn fly_embers(
    time: Res<Time>,
    fixed: Res<Time<Fixed>>,
    timeline: Res<LocalTimeline>,
    mut embers: Query<(&Ember, &mut Glimmer, &mut Transform, &mut Visibility)>,
    mut bursts: Bursts,
) {
    let now = time.elapsed_secs();
    let mut rng = rand::rng();
    for (ember, mut glimmer, mut place, mut visibility) in &mut embers {
        let ticks = (timeline.tick() - ember.born).max(0) as f32 + fixed.overstep_fraction();
        let secs = ticks * fixed.timestep().as_secs_f32();
        let shift = ember.to.x + ember.to.z;
        let landed = (secs / FLIGHT_SECS).min(1.0);
        let hover = 0.62 + 0.13 * (now * 2.6 + shift).sin();
        place.translation = ember.at(secs) + Vec3::Y * hover * landed;
        let pulse = 1.0 + 0.16 * (now * 7.0 + shift).sin();
        place.scale = Vec3::splat(pulse);
        let left = FLIGHT_SECS + LASTS_SECS - secs;
        let on = left > FADES_SECS || (now * 9.0).sin() > -0.35;
        visibility.set_if_neq(if on {
            Visibility::Inherited
        } else {
            Visibility::Hidden
        });
        glimmer.0 -= time.delta_secs();
        if glimmer.0 <= 0.0 {
            glimmer.0 = if landed < 1.0 { 0.025 } else { 0.14 };
            let spray = SparkSpray {
                count: 1,
                speed: 1.2,
                gravity: -1.6,
                lasts: rng.random_range(0.4..0.9),
            };
            bursts.sparks(
                place.translation,
                brighter(ember_color(ember.kind), 3.2),
                spray,
            );
        }
    }
}
