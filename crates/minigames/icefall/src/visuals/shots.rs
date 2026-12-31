//! Arrows, sparks and slush in the air. Each peer flies them itself, from how each was shot.

use std::f32::consts::{FRAC_PI_2, TAU};

use bevy::light::NotShadowCaster;
use bevy::prelude::*;
use lightyear::prelude::LocalTimeline;
use rand::RngExt;

use crate::PHASE;
use crate::missiles::{Missile, MissileKind};
use smocka_shared::minigames::bursts::{Bursts, PuffBurst, SparkSpray};
use smocka_shared::minigames::impact::unfrozen;
use smocka_shared::minigames::lighting::brighter;
use smocka_shared::minigames::model::Model;

pub(super) const SPARK_COLOR: Color = Color::srgb(0.52, 0.80, 1.0);
pub(super) const ARROW_COLOR: Color = Color::srgb(0.55, 1.0, 0.88);
pub(super) const SLUSH_COLOR: Color = Color::srgb(0.30, 0.82, 1.0);
const BOULDER_COLOR: Color = Color::srgb(0.62, 0.86, 1.0);
/// How fast what's shown catches up with where the missile already is, per second.
const CATCH_UP: f32 = 7.0;

#[derive(Component)]
struct Flying {
    /// How long it's been in the air as it's shown here, in seconds.
    secs: f32,
    spin: f32,
    next_trail: f32,
}

#[derive(Resource)]
struct ShotModels {
    arrow: Handle<Mesh>,
    orb: Handle<Mesh>,
    boulder: Handle<Mesh>,
    streak: Handle<Mesh>,
    wood: Handle<StandardMaterial>,
    spark: Handle<StandardMaterial>,
    slush: Handle<StandardMaterial>,
    ice: Handle<StandardMaterial>,
    arrow_streak: Handle<StandardMaterial>,
    spark_streak: Handle<StandardMaterial>,
    slush_streak: Handle<StandardMaterial>,
}

pub(super) struct ShotsPlugin;

impl Plugin for ShotsPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(OnEnter(PHASE), make_models);
        app.add_systems(OnExit(PHASE), |mut commands: Commands| {
            commands.remove_resource::<ShotModels>();
        });
        app.add_systems(
            Update,
            (show, fly).chain().run_if(in_state(PHASE)).run_if(unfrozen),
        );
    }
}

/// An arrow that points towards `-Z`, with its middle at the origin.
fn arrow_mesh() -> Mesh {
    let mut model = Model::default();
    let along = Quat::from_rotation_x(-FRAC_PI_2);
    model.add(
        Cylinder::new(0.013, 0.74).mesh().resolution(6),
        Color::srgb(0.86, 0.78, 0.62),
        Transform::from_rotation(along),
    );
    model.add_flat(
        Cone::new(0.042, 0.15).mesh().resolution(4),
        Color::srgb(0.90, 0.95, 1.0),
        Transform::from_xyz(0.0, 0.0, -0.43).with_rotation(along),
    );
    for i in 0..3 {
        let turn = Quat::from_rotation_z(i as f32 * TAU / 3.0);
        model.add(
            Cuboid::new(0.008, 0.075, 0.17),
            Color::srgb(0.20, 0.70, 0.68),
            Transform::from_translation(turn * Vec3::Y * 0.042 + Vec3::Z * 0.30)
                .with_rotation(turn),
        );
    }
    model.build()
}

/// A lump of the glacier, about 1 m across.
fn boulder_mesh() -> Mesh {
    let mut model = Model::default();
    for (i, size) in [0.95, 0.78, 0.70, 0.62].into_iter().enumerate() {
        let turn = Quat::from_euler(EulerRot::XYZ, i as f32 * 1.1, i as f32 * 0.7, i as f32);
        let color =
            Color::srgb(0.26, 0.48, 0.74).mix(&Color::srgb(0.74, 0.90, 1.0), i as f32 * 0.3);
        model.add_flat(
            Cuboid::from_length(size),
            color,
            Transform::from_translation(turn * Vec3::X * 0.10 * i as f32).with_rotation(turn),
        );
    }
    model.build()
}

fn make_models(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
) {
    let mut glowing = |color: Color, times: f32, alpha: f32| {
        materials.add(StandardMaterial {
            base_color: brighter(color, times).with_alpha(alpha),
            unlit: true,
            alpha_mode: if alpha < 1.0 {
                AlphaMode::Add
            } else {
                AlphaMode::Opaque
            },
            ..default()
        })
    };
    let models = ShotModels {
        arrow: meshes.add(arrow_mesh()),
        orb: meshes.add(Sphere::new(1.0).mesh().ico(2).expect("a coarse sphere")),
        boulder: meshes.add(boulder_mesh()),
        streak: meshes.add(Cone::new(1.0, 1.0).mesh().resolution(8)),
        spark: glowing(SPARK_COLOR, 4.5, 1.0),
        slush: glowing(SLUSH_COLOR, 2.2, 1.0),
        arrow_streak: glowing(ARROW_COLOR, 1.2, 0.30),
        spark_streak: glowing(SPARK_COLOR, 2.0, 0.42),
        slush_streak: glowing(SLUSH_COLOR, 1.2, 0.30),
        ice: materials.add(StandardMaterial {
            perceptual_roughness: 0.25,
            emissive: LinearRgba::rgb(0.05, 0.13, 0.24),
            ..default()
        }),
        wood: materials.add(StandardMaterial {
            perceptual_roughness: 0.7,
            emissive: LinearRgba::rgb(0.08, 0.16, 0.14),
            ..default()
        }),
    };
    commands.insert_resource(models);
}

fn show(
    missiles: Query<(Entity, &Missile), Added<Missile>>,
    models: Option<Res<ShotModels>>,
    mut commands: Commands,
) {
    let Some(models) = models else {
        return;
    };
    for (entity, missile) in &missiles {
        let (mesh, material, size) = match missile.kind {
            MissileKind::Arrow => (&models.arrow, &models.wood, 1.0),
            MissileKind::Spark => (&models.orb, &models.spark, 0.13),
            MissileKind::Slush => (&models.orb, &models.slush, 0.21),
            MissileKind::Boulder => (&models.boulder, &models.ice, 1.15),
        };
        let (streak, wide, long) = match missile.kind {
            MissileKind::Arrow => (&models.arrow_streak, 0.030, 2.3),
            MissileKind::Spark => (&models.spark_streak, 0.17, 1.8),
            MissileKind::Slush => (&models.slush_streak, 0.22, 1.2),
            MissileKind::Boulder => (&models.slush_streak, 0.72, 4.0),
        };
        let mut flying = commands.entity(entity);
        flying.insert((
            Flying {
                secs: 0.0,
                spin: 0.0,
                next_trail: 0.0,
            },
            pointing(missile, 0.0),
            Visibility::default(),
        ));
        flying.with_children(|parts| {
            parts.spawn((
                Mesh3d(mesh.clone()),
                MeshMaterial3d(material.clone()),
                Transform::from_scale(Vec3::splat(size)),
                NotShadowCaster,
            ));
            // It thins out behind.
            parts.spawn((
                Mesh3d(models.streak.clone()),
                MeshMaterial3d(streak.clone()),
                Transform::from_xyz(0.0, 0.0, long * 0.5)
                    .with_rotation(Quat::from_rotation_x(FRAC_PI_2))
                    .with_scale(Vec3::new(wide, long, wide)),
                NotShadowCaster,
            ));
            if missile.kind == MissileKind::Spark {
                parts.spawn(PointLight {
                    color: SPARK_COLOR,
                    intensity: 60_000.0,
                    range: 7.0,
                    shadow_maps_enabled: false,
                    ..default()
                });
            }
        });
    }
}

/// Where a missile is `secs` after it was shot, looking along its way.
fn pointing(missile: &Missile, secs: f32) -> Transform {
    let place = Transform::from_translation(missile.at(secs));
    match Dir3::new(missile.heading(secs)) {
        Ok(way) if way.y.abs() < 0.999 => place.looking_to(way, Vec3::Y),
        _ => place,
    }
}

fn fly(
    time: Res<Time>,
    fixed: Res<Time<Fixed>>,
    timeline: Res<LocalTimeline>,
    mut missiles: Query<(&Missile, &mut Flying, &mut Transform)>,
    mut bursts: Bursts,
) {
    let dt = time.delta_secs();
    let mut rng = rand::rng();
    for (missile, mut flying, mut place) in &mut missiles {
        let ticks = (timeline.tick() - missile.fired).max(0) as f32 + fixed.overstep_fraction();
        let already = ticks * fixed.timestep().as_secs_f32();
        // News of a shot arrives late, but it's still seen to leave the bow.
        let behind = (already - flying.secs - dt).max(0.0);
        flying.secs += dt + behind * (CATCH_UP * dt).min(1.0);
        flying.spin += dt * 9.0;
        *place = pointing(missile, flying.secs);
        let slow = if missile.kind == MissileKind::Boulder {
            0.25
        } else {
            1.0
        };
        place.rotation *= Quat::from_rotation_z(flying.spin * slow);
        flying.next_trail -= dt;
        if flying.next_trail > 0.0 {
            continue;
        }
        match missile.kind {
            MissileKind::Arrow => flying.next_trail = f32::INFINITY,
            MissileKind::Spark => {
                flying.next_trail = rng.random_range(0.03..0.07);
                let spray = SparkSpray {
                    count: 1,
                    speed: 1.6,
                    gravity: 2.0,
                    lasts: 0.30,
                };
                bursts.sparks(place.translation, brighter(SPARK_COLOR, 3.0), spray);
            }
            MissileKind::Slush => {
                flying.next_trail = rng.random_range(0.05..0.10);
                let puff = PuffBurst {
                    count: 1,
                    speed: 0.3,
                    spread_y: -0.3,
                    drag: 2.0,
                    lift: 0.0,
                    scale: (0.22, 0.55),
                    lasts: 0.40,
                };
                bursts.puffs(place.translation, SLUSH_COLOR.with_alpha(0.30), puff);
            }
            MissileKind::Boulder => {
                flying.next_trail = rng.random_range(0.03..0.06);
                let puff = PuffBurst {
                    count: 1,
                    speed: 0.5,
                    spread_y: -0.4,
                    drag: 2.0,
                    lift: 0.0,
                    scale: (0.6, 1.5),
                    lasts: 0.6,
                };
                bursts.puffs(place.translation, BOULDER_COLOR.with_alpha(0.26), puff);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lightyear::prelude::Tick;

    #[test]
    fn missiles_look_where_they_go() {
        let missile = Missile {
            kind: MissileKind::Arrow,
            from: Vec3::new(1.0, 6.0, -1.0),
            velocity: Vec3::new(3.0, 2.0, -40.0),
            drop: 5.0,
            fired: Tick(0),
        };
        for secs in [0.0, 0.5, 1.5] {
            let place = pointing(&missile, secs);
            let way = missile.heading(secs).normalize();
            assert!(place.forward().dot(way) > 0.999);
            assert!(place.translation.distance(missile.at(secs)) < 1e-5);
        }
    }
}
