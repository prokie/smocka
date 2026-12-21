//! Paint splats left where paint balls hit the arena.
//!
//! Each is a flat square just off the surface. Bevy's own decals would wrap around corners, but
//! need a depth prepass or bindless textures; instead a splat is moved in from the edges of the
//! face it's on, so it never hangs in the air (see [`fit_on_face`]).

use std::collections::VecDeque;
use std::f32::consts::TAU;

use bevy::light::NotShadowCaster;
use bevy::prelude::*;
use rand::RngExt;

use crate::minigames::shooter3d::PHASE;
use crate::minigames::shooter3d::arena::{ArenaId, ArenaLayout, Block};
use crate::minigames::shooter3d::config::PAINT_BALL_RADIUS;
use crate::minigames::shooter3d::shots::PaintBallWallHit;
use crate::players::{PLAYER_COLORS, player_color};

/// A paint splat drawn white, tinted with the shooter's colour.
const SPLAT_IMAGE: &str = "minigames/shootout/paint_splat.png";
/// How wide a splat is, give or take a fifth (metres).
const SPLAT_SIZE: f32 = 0.5;
/// How much of its colour a splat keeps in the shade, from 0 to 1.
const SPLAT_GLOW: f32 = 0.25;
/// The most splats at once: the oldest goes first.
const MAX_SPLATS: usize = 200;
/// How far off the surface the lowest splat is, and how much further each one after it, so
/// overlapping ones don't flicker (metres).
const SPLAT_LIFT: f32 = 0.004;
const SPLAT_LIFT_STEP: f32 = 0.0001;
/// How far from a face a hit still counts as on it (metres).
const FACE_TOLERANCE: f32 = 0.05;

/// What splats are made of, and the ones there are, oldest first.
#[derive(Resource)]
struct PaintSplats {
    mesh: Handle<Mesh>,
    /// One for each of [`PLAYER_COLORS`], so splats of a colour draw together.
    materials: Vec<Handle<StandardMaterial>>,
    live: VecDeque<Entity>,
    /// How many there have been this round.
    count: usize,
}

/// Leaves paint where balls hit the arena.
pub(super) struct PaintSplatsPlugin;

impl Plugin for PaintSplatsPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(OnEnter(PHASE), prepare_splats);
        app.add_systems(OnExit(PHASE), |mut commands: Commands| {
            commands.remove_resource::<PaintSplats>();
        });
        app.add_observer(splat_on_wall_hit);
    }
}

fn prepare_splats(
    assets: Res<AssetServer>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut commands: Commands,
) {
    let image: Handle<Image> = assets.load(SPLAT_IMAGE);
    let materials = (0..PLAYER_COLORS.len())
        .map(|color| {
            materials.add(StandardMaterial {
                base_color: player_color(color as u8),
                emissive: player_color(color as u8).to_linear() * SPLAT_GLOW,
                base_color_texture: Some(image.clone()),
                // Nothing to sort, unlike blending. Not `AlphaToCoverage`: Bevy 0.20.1 scales up its
                // alpha far past 1 and multiplies `emissive` by it, which turns splats white.
                alpha_mode: AlphaMode::Mask(0.5),
                perceptual_roughness: 0.5,
                ..default()
            })
        })
        .collect();
    commands.insert_resource(PaintSplats {
        mesh: meshes.add(Rectangle::from_length(1.0)),
        materials,
        live: VecDeque::new(),
        count: 0,
    });
}

fn splat_on_wall_hit(
    hit: On<PaintBallWallHit>,
    splats: Option<ResMut<PaintSplats>>,
    arena: Option<Single<&ArenaId>>,
    mut commands: Commands,
) {
    let Some(mut splats) = splats else {
        return;
    };
    if splats.live.len() >= MAX_SPLATS
        && let Some(oldest) = splats.live.pop_front()
    {
        commands.entity(oldest).despawn();
    }
    let mut rng = rand::rng();
    let size = SPLAT_SIZE * rng.random_range(0.8..=1.2);
    // The ball's centre is its radius away from what it touches.
    let contact = hit.position - hit.normal * PAINT_BALL_RADIUS;
    let (center, normal) = arena
        .and_then(|arena| fit_on_face(arena.layout(), contact, hit.normal, size / 2.0))
        .unwrap_or((contact, hit.normal));
    let lift = SPLAT_LIFT + SPLAT_LIFT_STEP * (splats.count % MAX_SPLATS) as f32;
    let rotation = Quat::from_rotation_arc(Vec3::Z, normal)
        * Quat::from_rotation_z(rng.random_range(0.0..TAU));
    let entity = commands
        .spawn((
            Mesh3d(splats.mesh.clone()),
            MeshMaterial3d(
                splats.materials[usize::from(hit.color) % splats.materials.len()].clone(),
            ),
            Transform {
                translation: center + normal * lift,
                rotation,
                scale: Vec3::splat(size),
            },
            NotShadowCaster,
            DespawnOnExit(PHASE),
        ))
        .id();
    splats.live.push_back(entity);
    splats.count += 1;
}

/// Where to put a round splat of `radius` for a ball that touched `layout` at `contact`, hitting a
/// surface that faces about `normal`: its centre and the exact way its face looks. As close to
/// `contact` as it can be without reaching over the face's edges. `None` if there's no face there.
fn fit_on_face(
    layout: &ArenaLayout,
    contact: Vec3,
    normal: Vec3,
    radius: f32,
) -> Option<(Vec3, Vec3)> {
    let blocks = layout.blocks().flat_map(Block::faces);
    let ramps = layout.ramps.iter().flat_map(|ramp| ramp.faces());
    let (face, facing) = blocks
        .chain(ramps)
        .filter_map(|face| {
            let facing = face_normal(&face);
            let on_plane = (contact - face[0]).dot(facing).abs() < FACE_TOLERANCE;
            let inside = edges(&face, facing)
                .all(|(corner, inward)| (contact - corner).dot(inward) > -FACE_TOLERANCE);
            (on_plane && inside).then_some((face, facing))
        })
        // A ball on an edge touches both faces: take the one it hit more squarely.
        .max_by(|(_, a), (_, b)| a.dot(normal).total_cmp(&b.dot(normal)))?;

    let mut center = contact - facing * (contact - face[0]).dot(facing);
    // Moving in from one edge can bring it closer to another where they meet at a sharp angle, so
    // go round a few times.
    for _ in 0..4 {
        for (corner, inward) in edges(&face, facing) {
            let room = (center - corner).dot(inward);
            if room < radius {
                center += inward * (radius - room);
            }
        }
    }
    Some((center, facing))
}

/// Which way a flat face looks, given its corners counter-clockwise from the front.
fn face_normal(face: &[Vec3]) -> Vec3 {
    (face[1] - face[0]).cross(face[2] - face[0]).normalize()
}

/// Each edge of a face looking towards `facing`: a corner on it, and the way in from it.
fn edges(face: &[Vec3], facing: Vec3) -> impl Iterator<Item = (Vec3, Vec3)> {
    face.iter().enumerate().map(move |(index, &corner)| {
        let next = face[(index + 1) % face.len()];
        (corner, facing.cross(next - corner).normalize())
    })
}

#[cfg(test)]
mod tests {
    use bevy::prelude::*;

    use super::{MAX_SPLATS, PaintSplats, fit_on_face, splat_on_wall_hit};
    use crate::minigames::shooter3d::arena::COURTYARD;
    use crate::minigames::shooter3d::shots::PaintBallWallHit;

    const RADIUS: f32 = 0.25;

    fn assert_fits(contact: Vec3, normal: Vec3, center: Vec3, facing: Vec3) {
        let (got, looks) = fit_on_face(&COURTYARD, contact, normal, RADIUS).unwrap();
        assert!(got.distance(center) < 1e-3, "{got}, not {center}");
        assert!(looks.distance(facing) < 1e-3, "{looks}, not {facing}");
    }

    #[test]
    fn a_splat_in_the_middle_of_a_face_stays_where_the_ball_hit() {
        // On the floor, and on the north side of the block in the middle.
        let floor = Vec3::new(3.0, 0.0, 5.0);
        assert_fits(floor, Vec3::Y, floor, Vec3::Y);
        let side = Vec3::new(0.3, 1.0, -2.5);
        assert_fits(side, Vec3::NEG_Z, side, Vec3::NEG_Z);
    }

    #[test]
    fn a_splat_near_an_edge_moves_in_onto_the_face() {
        // The block in the middle spans x -1.5..1.5, y 0..2.2 and z -2.5..2.5. A ball that clips
        // its top corner hits neither face squarely, but the top more so.
        assert_fits(
            Vec3::new(1.5, 2.2, 0.0),
            Vec3::new(0.5, 0.8, 0.0).normalize(),
            Vec3::new(1.5 - RADIUS, 2.2, 0.0),
            Vec3::Y,
        );
        assert_fits(
            Vec3::new(1.5, 2.2, 0.0),
            Vec3::new(0.8, 0.5, 0.0).normalize(),
            Vec3::new(1.5, 2.2 - RADIUS, 0.0),
            Vec3::X,
        );
    }

    #[test]
    fn a_splat_on_a_ramp_lies_along_its_slope() {
        for ramp in COURTYARD.ramps {
            // The middle of the slope is the middle of its bounding box.
            let center = ramp.center();
            let (got, facing) = fit_on_face(&COURTYARD, center, Vec3::Y, RADIUS).unwrap();
            assert!(got.distance(center) < 1e-3, "{got}, not {center}");
            assert!(facing.y > 0.5 && facing.y < 0.999, "{facing}");
        }
    }

    #[test]
    fn nothing_to_paint_in_mid_air() {
        let air = Vec3::new(3.0, 3.0, 5.0);
        assert_eq!(fit_on_face(&COURTYARD, air, Vec3::Y, RADIUS), None);
    }

    #[test]
    fn the_oldest_splats_make_room() {
        let mut world = World::new();
        world.insert_resource(PaintSplats {
            mesh: Handle::default(),
            materials: vec![Handle::default()],
            live: default(),
            count: 0,
        });
        world.add_observer(splat_on_wall_hit);
        for _ in 0..MAX_SPLATS + 5 {
            world.trigger(PaintBallWallHit {
                position: Vec3::new(3.0, 0.1, 5.0),
                normal: Vec3::Y,
                color: 7,
            });
            world.flush();
        }
        assert_eq!(world.resource::<PaintSplats>().live.len(), MAX_SPLATS);
        assert_eq!(world.query::<&Mesh3d>().iter(&world).count(), MAX_SPLATS);
    }
}
