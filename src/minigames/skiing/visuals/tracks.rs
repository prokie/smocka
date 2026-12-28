//! The tracks skis leave in the snow: two grooves behind each skier, fading out after a while.
//! Local to each peer, from where it draws the skiers.

use bevy::asset::RenderAssetUsages;
use bevy::camera::visibility::NoFrustumCulling;
use bevy::light::NotShadowCaster;
use bevy::mesh::{Indices, PrimitiveTopology};
use bevy::prelude::*;

use super::{Drawn, FollowSkiers};
use crate::minigames::skiing::PHASE;
use crate::minigames::skiing::skier::Skier;
use crate::minigames::skiing::slope::Course;

/// How far apart a track's points are, in metres.
const STEP: f32 = 0.7;
/// How many points a skier's track has before the oldest go.
const POINTS: usize = 170;
/// A skier further than this from their last point was moved there (by a rollback, say).
const MAX_STEP: f32 = 4.0;
/// How far each ski is from the skier's middle, and half as wide as its groove.
const SKI: f32 = 0.17;
const HALF_WIDTH: f32 = 0.045;
/// Just above the snow.
const LIFT: f32 = 0.035;
const COLOR: Color = Color::srgb(0.45, 0.58, 0.80);
const ALPHA: f32 = 0.5;

/// A place a skier has been.
#[derive(Debug, Clone, Copy)]
struct Point {
    position: Vec3,
    /// To the skier's right.
    right: Vec3,
    /// Whether the skis were on the snow all the way here from the last point.
    joined: bool,
}

/// A skier's track.
#[derive(Component)]
struct Track {
    skier: Entity,
    points: Vec<Point>,
    in_air: bool,
}

/// Marker on a skier with a [`Track`].
#[derive(Component)]
struct HasTrack;

/// Draws the tracks.
pub(super) struct TracksPlugin;

impl Plugin for TracksPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Update, start_tracks.run_if(in_state(PHASE)));
        app.add_systems(PostUpdate, extend_tracks.in_set(FollowSkiers));
    }
}

pub(super) fn track_material() -> StandardMaterial {
    StandardMaterial {
        alpha_mode: AlphaMode::Blend,
        perceptual_roughness: 1.0,
        reflectance: 0.0,
        ..default()
    }
}

fn start_tracks(
    skiers: Query<Entity, (With<Skier>, Without<HasTrack>)>,
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
) {
    for skier in &skiers {
        commands.entity(skier).insert(HasTrack);
        commands.spawn((
            Track {
                skier,
                points: Vec::with_capacity(POINTS + 1),
                in_air: false,
            },
            Mesh3d(meshes.add(track_mesh(&[]))),
            MeshMaterial3d(materials.add(track_material())),
            NotShadowCaster,
            // It keeps changing shape.
            NoFrustumCulling,
            DespawnOnExit(PHASE),
        ));
    }
}

fn extend_tracks(
    course: Option<Single<&Course>>,
    skiers: Query<&Drawn>,
    mut tracks: Query<(&mut Track, &Mesh3d)>,
    mut meshes: ResMut<Assets<Mesh>>,
) {
    let Some(course) = course else {
        return;
    };
    for (mut track, mesh) in &mut tracks {
        // Stays when its skier leaves.
        let Ok(Drawn(state)) = skiers.get(track.skier) else {
            continue;
        };
        if !state.grounded || state.tumble > 0.0 {
            track.in_air = true;
            continue;
        }
        let position = course.on_surface(state.position.x, state.down());
        let gone = track
            .points
            .last()
            .map_or(MAX_STEP, |last| last.position.distance(position));
        if gone < STEP {
            continue;
        }
        let joined = !track.in_air && gone < MAX_STEP;
        track.in_air = false;
        let (across, along) = state.heading.sin_cos();
        track.points.push(Point {
            position,
            right: Vec3::new(along, 0.0, across),
            joined,
        });
        if track.points.len() > POINTS {
            track.points.remove(0);
        }
        if let Some(mut mesh) = meshes.get_mut(&mesh.0) {
            *mesh = track_mesh(&track.points);
        }
    }
}

fn track_mesh(points: &[Point]) -> Mesh {
    let mut positions = Vec::with_capacity(points.len() * 4);
    let mut colors = Vec::with_capacity(points.len() * 4);
    let mut indices = Vec::with_capacity(points.len() * 12);
    for (index, point) in points.iter().enumerate() {
        // The oldest are the faintest.
        let share = (index as f32 / POINTS as f32 * 3.0).min(1.0);
        for out in [
            -SKI - HALF_WIDTH,
            -SKI + HALF_WIDTH,
            SKI - HALF_WIDTH,
            SKI + HALF_WIDTH,
        ] {
            positions.push(point.position + point.right * out + Vec3::Y * LIFT);
            colors.push(COLOR.with_alpha(ALPHA * share).to_linear().to_f32_array());
        }
        if index == 0 || !point.joined {
            continue;
        }
        let now = index as u32 * 4;
        for left in [now, now + 2] {
            let before = left - 4;
            indices.extend([before, before + 1, left, before + 1, left + 1, left]);
        }
    }
    let normals = vec![Vec3::Y; positions.len()];
    Mesh::new(
        PrimitiveTopology::TriangleList,
        RenderAssetUsages::default(),
    )
    .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, positions)
    .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, normals)
    .with_inserted_attribute(Mesh::ATTRIBUTE_COLOR, colors)
    .with_inserted_indices(Indices::U32(indices))
}

#[cfg(test)]
mod tests {
    use bevy::prelude::*;

    use super::{Point, track_mesh};

    #[test]
    fn a_track_has_a_gap_where_the_skier_was_in_the_air() {
        let point = |down: f32, joined| Point {
            position: Vec3::new(0.0, 0.0, -down),
            right: Vec3::X,
            joined,
        };
        let triangles = |points: &[Point]| track_mesh(points).indices().unwrap().len() / 3;
        assert_eq!(triangles(&[]), 0);
        let whole = [point(0.0, false), point(1.0, true), point(2.0, true)];
        assert_eq!(triangles(&whole), 8);
        let jumped = [point(0.0, false), point(1.0, true), point(9.0, false)];
        assert_eq!(triangles(&jumped), 4);
    }
}
