//! Pigeons, pecking about until someone walks up to them. They're each peer's own, and take off for
//! players and townsfolk alike.

use std::f32::consts::TAU;
use std::ops::Range;

use bevy::prelude::*;
use rand::{Rng, RngExt};

use super::{above, facing};
use crate::PHASE;
use crate::figure::FigureState;
use crate::square::random_spot;
use smocka_shared::minigames::gltf_models::load_glb_mesh;
use smocka_shared::minigames::impact::unfrozen;

const PIGEONS: usize = 9;
/// They take off when someone is this near, in metres, for somewhere where nobody is.
const SHY: f32 = 1.05;
const ROOM: f32 = 2.2;
/// How fast they fly, how high, and how often they beat their wings per second.
const FLY_SPEED: f32 = 5.5;
const FLY_HEIGHT: Range<f32> = 2.2..3.6;
const WING_BEATS: f32 = 9.0;
/// How long they peck in one place before they hop on, in seconds, and how far.
const PECK: Range<f32> = 0.6..3.2;
const HOP: Range<f32> = 0.15..0.5;

#[derive(Component)]
struct Pigeon {
    at: Vec2,
    way: Vec2,
    doing: Flight,
    /// So they don't all do the same at once.
    offset: f32,
}

enum Flight {
    /// Pecking, until this many seconds from now.
    Pecking { left: f32 },
    Flying {
        from: Vec2,
        to: Vec2,
        height: f32,
        /// From 0 to 1.
        progress: f32,
    },
}

#[derive(Resource)]
struct PigeonModels {
    standing: Handle<Mesh>,
    flying: Handle<Mesh>,
}

/// Lets them loose.
pub(super) struct PigeonsPlugin;

impl Plugin for PigeonsPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(OnEnter(PHASE), spawn_pigeons);
        app.add_systems(OnExit(PHASE), |mut commands: Commands| {
            commands.remove_resource::<PigeonModels>();
        });
        app.add_systems(
            Update,
            be_a_pigeon
                .run_if(in_state(PHASE))
                .run_if(resource_exists::<PigeonModels>)
                .run_if(unfrozen),
        );
    }
}

fn spawn_pigeons(
    assets: Res<AssetServer>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut commands: Commands,
) {
    // The town does without if they're missing.
    let (Some(standing), Some(flying)) = (
        load_glb_mesh(&assets, "minigames/blend_in/pigeon.glb"),
        load_glb_mesh(&assets, "minigames/blend_in/pigeon_flying.glb"),
    ) else {
        return;
    };
    let material = materials.add(StandardMaterial {
        perceptual_roughness: 0.75,
        ..default()
    });
    let mut rng = rand::rng();
    // In two groups, as pigeons are.
    let groups = [random_spot(&mut rng), random_spot(&mut rng)];
    for index in 0..PIGEONS {
        let near = groups[index % groups.len()];
        let at = near + Vec2::from_angle(rng.random_range(0.0..TAU)) * rng.random_range(0.2..1.1);
        commands.spawn((
            Pigeon {
                at,
                way: Vec2::from_angle(rng.random_range(0.0..TAU)),
                doing: Flight::Pecking {
                    left: rng.random_range(PECK),
                },
                offset: rng.random_range(0.0..TAU),
            },
            Mesh3d(standing.clone()),
            MeshMaterial3d(material.clone()),
            Transform::from_translation(above(at, 0.0)),
            DespawnOnExit(PHASE),
        ));
    }
    commands.insert_resource(PigeonModels { standing, flying });
}

fn be_a_pigeon(
    time: Res<Time>,
    models: Res<PigeonModels>,
    people: Query<&FigureState>,
    mut pigeons: Query<(&mut Pigeon, &mut Transform, &mut Mesh3d)>,
) {
    let (now, dt) = (time.elapsed_secs(), time.delta_secs());
    let is_near = |at: Vec2, near: f32| {
        people
            .iter()
            .any(|person| person.position.distance_squared(at) < near * near)
    };
    let mut rng = rand::rng();
    for (mut pigeon, mut transform, mut mesh) in &mut pigeons {
        let shape = match pigeon.step(dt, is_near, &mut rng) {
            Some(height) => {
                let beat = (now * WING_BEATS * TAU + pigeon.offset).sin();
                *transform = Transform::from_translation(above(pigeon.at, height))
                    .with_rotation(facing(pigeon.way) * Quat::from_rotation_x(-0.25))
                    .with_scale(Vec3::new(1.0 - 0.35 * beat.max(0.0), 1.0 + 0.5 * beat, 1.0));
                &models.flying
            }
            None => {
                // Down for a crumb, every now and then.
                let nod = ((now * 5.0 + pigeon.offset).sin() - 0.35).max(0.0);
                *transform = Transform::from_translation(above(pigeon.at, 0.0))
                    .with_rotation(facing(pigeon.way) * Quat::from_rotation_x(nod * 0.75));
                &models.standing
            }
        };
        if mesh.0 != *shape {
            mesh.0 = shape.clone();
        }
    }
}

impl Pigeon {
    /// What it does in the next `dt` seconds. Returns how high up it is if it's flying. `is_near`
    /// says whether someone is that near to a place.
    fn step(
        &mut self,
        dt: f32,
        is_near: impl Fn(Vec2, f32) -> bool,
        rng: &mut impl Rng,
    ) -> Option<f32> {
        match &mut self.doing {
            Flight::Pecking { left } => {
                *left -= dt;
                if is_near(self.at, SHY) {
                    let to = (0..12)
                        .map(|_| random_spot(rng))
                        .find(|spot| !is_near(*spot, ROOM) && spot.distance(self.at) > ROOM)
                        .unwrap_or_else(|| random_spot(rng));
                    self.doing = Flight::Flying {
                        from: self.at,
                        to,
                        height: rng.random_range(FLY_HEIGHT),
                        progress: 0.0,
                    };
                    self.way = (to - self.at).normalize_or(self.way);
                } else if *left <= 0.0 {
                    *left = rng.random_range(PECK);
                    let way = self
                        .way
                        .rotate(Vec2::from_angle(rng.random_range(-1.4..1.4)));
                    let to = self.at + way * rng.random_range(HOP);
                    self.way = way;
                    if crate::square::is_walkable(to) {
                        self.at = to;
                    }
                }
                None
            }
            Flight::Flying {
                from,
                to,
                height,
                progress,
            } => {
                *progress += dt * FLY_SPEED / from.distance(*to).max(1.0);
                self.at = from.lerp(*to, progress.min(1.0));
                let up = *height * (progress.min(1.0) * std::f32::consts::PI).sin();
                if *progress >= 1.0 {
                    self.doing = Flight::Pecking {
                        left: rng.random_range(PECK),
                    };
                    return None;
                }
                Some(up)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use bevy::prelude::*;
    use rand::SeedableRng;
    use rand::rngs::StdRng;

    use super::{Flight, Pigeon, ROOM};

    #[test]
    fn a_pigeon_flies_off_from_people_and_lands_somewhere_else() {
        let mut rng = StdRng::seed_from_u64(1);
        let start = Vec2::new(-2.0, 3.0);
        let mut pigeon = Pigeon {
            at: start,
            way: Vec2::X,
            doing: Flight::Pecking { left: 9.0 },
            offset: 0.0,
        };
        let nobody = |_: Vec2, _: f32| false;
        assert_eq!(pigeon.step(0.1, nobody, &mut rng), None);
        assert_eq!(pigeon.at, start);

        let someone = |at: Vec2, near: f32| at.distance(start) < near;
        pigeon.step(0.1, someone, &mut rng);
        let heights: Vec<f32> = (0..200)
            .map_while(|_| pigeon.step(0.05, someone, &mut rng))
            .collect();
        assert!(heights.iter().any(|height| *height > 1.5), "{heights:?}");
        assert!(matches!(pigeon.doing, Flight::Pecking { .. }));
        assert!(pigeon.at.distance(start) > ROOM);
    }
}
