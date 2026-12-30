//! Everything that burns in the keep: the Heartfire, which burns lower the worse it's doing, and
//! the beacons.

use std::f32::consts::TAU;

use bevy::light::NotShadowCaster;
use bevy::mesh::{Indices, PrimitiveTopology};
use bevy::prelude::*;
use rand::RngExt;

use crate::PHASE;
use crate::fortress::HEARTFIRE;
use crate::round::Siege;
use smocka_shared::minigames::bursts::{Bursts, SparkSpray};
use smocka_shared::minigames::impact::unfrozen;
use smocka_shared::minigames::lighting::brighter;

const OUTER: Color = Color::srgb(1.0, 0.30, 0.05);
const MIDDLE: Color = Color::srgb(1.0, 0.55, 0.12);
const INNER: Color = Color::srgb(1.0, 0.86, 0.45);
const LIGHT: Color = Color::srgb(1.0, 0.62, 0.28);
/// Where the Heartfire's flames start, over its foot.
const BOWL: f32 = 1.35;

/// A tongue of a flame.
#[derive(Component)]
struct Tongue {
    size: Vec3,
    shift: f32,
    pace: f32,
}

/// Something that shines like a fire, `strong` when it's burning well.
#[derive(Component)]
struct FireLight {
    strong: f32,
    shift: f32,
}

/// Part of the Heartfire, instead of a beacon.
#[derive(Component)]
struct OfHeartfire;

/// Where a fire goes, and how large it is.
#[derive(Component, Clone, Copy)]
pub(super) struct Fire {
    pub size: f32,
    pub shines: bool,
    pub heartfire: bool,
}

pub(super) struct FlamesPlugin;

impl Plugin for FlamesPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(OnEnter(PHASE), light_heartfire);
        app.add_systems(
            Update,
            (light_fires, flicker, throw_embers)
                .run_if(in_state(PHASE))
                .run_if(unfrozen),
        );
    }
}

fn light_heartfire(mut commands: Commands) {
    commands.spawn((
        Fire {
            size: 1.0,
            shines: true,
            heartfire: true,
        },
        Transform::from_translation(HEARTFIRE + Vec3::Y * BOWL),
        Visibility::default(),
        DespawnOnExit(PHASE),
    ));
}

/// A drop standing on its round end, 1 m high and 1 m wide.
fn tongue_mesh() -> Mesh {
    const SIDES: u32 = 7;
    let rings = [
        (0.0, 0.18),
        (0.14, 0.42),
        (0.32, 0.50),
        (0.56, 0.34),
        (0.80, 0.13),
        (1.0, 0.0),
    ];
    let mut positions = Vec::new();
    for (height, radius) in rings {
        for side in 0..SIDES {
            let out = Vec2::from_angle(side as f32 / SIDES as f32 * TAU + height * 1.6) * radius;
            positions.push(Vec3::new(out.x, height, out.y));
        }
    }
    let mut indices = Vec::new();
    for ring in 0..rings.len() as u32 - 1 {
        for side in 0..SIDES {
            let next = (side + 1) % SIDES;
            let (a, b) = (ring * SIDES + side, ring * SIDES + next);
            let (c, d) = (a + SIDES, b + SIDES);
            indices.extend([a, c, b, b, c, d]);
        }
    }
    let normals = vec![Vec3::Y; positions.len()];
    Mesh::new(
        PrimitiveTopology::TriangleList,
        bevy::asset::RenderAssetUsages::RENDER_WORLD,
    )
    .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, positions)
    .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, normals)
    .with_inserted_indices(Indices::U32(indices))
}

/// The shape of a tongue of flame, and its colours from the outside in.
type Tongues = (Handle<Mesh>, [Handle<StandardMaterial>; 3]);

fn light_fires(
    fires: Query<(Entity, &Fire), Added<Fire>>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut made: Local<Option<Tongues>>,
    mut commands: Commands,
) {
    if fires.is_empty() {
        return;
    }
    let (mesh, colors) = made
        .get_or_insert_with(|| {
            let glowing = |color: Color, times: f32, alpha: f32| StandardMaterial {
                base_color: brighter(color, times).with_alpha(alpha),
                unlit: true,
                alpha_mode: AlphaMode::Blend,
                ..default()
            };
            (
                meshes.add(tongue_mesh()),
                [(OUTER, 1.8, 0.55), (MIDDLE, 2.4, 0.75), (INNER, 3.2, 0.95)]
                    .map(|(color, times, alpha)| materials.add(glowing(color, times, alpha))),
            )
        })
        .clone();
    let mut rng = rand::rng();
    for (entity, fire) in &fires {
        let mut parts = Vec::new();
        // Tongues around the middle, and the hottest one in it.
        let around = if fire.heartfire { 6 } else { 2 };
        for layer in 0..3 {
            let count = [around, around.min(3), 1][layer];
            for i in 0..count {
                let out = Vec2::from_angle(i as f32 / count as f32 * TAU + layer as f32)
                    * [0.46, 0.22, 0.0][layer]
                    * fire.size;
                let size = Vec3::new(
                    [0.72, 0.62, 0.46][layer],
                    [1.55, 1.95, 1.35][layer] * rng.random_range(0.85..1.15),
                    [0.72, 0.62, 0.46][layer],
                ) * fire.size;
                let mut tongue = commands.spawn((
                    Tongue {
                        size,
                        shift: rng.random_range(0.0..TAU),
                        pace: rng.random_range(6.0..11.0),
                    },
                    Mesh3d(mesh.clone()),
                    MeshMaterial3d(colors[layer].clone()),
                    Transform::from_xyz(out.x, 0.0, out.y).with_scale(size),
                    NotShadowCaster,
                ));
                if fire.heartfire {
                    tongue.insert(OfHeartfire);
                }
                parts.push(tongue.id());
            }
        }
        if fire.shines {
            let strong = if fire.heartfire { 620_000.0 } else { 62_000.0 };
            let mut light = commands.spawn((
                FireLight {
                    strong,
                    shift: rng.random_range(0.0..TAU),
                },
                PointLight {
                    color: LIGHT,
                    intensity: strong,
                    range: if fire.heartfire { 30.0 } else { 11.0 },
                    radius: 0.2,
                    shadow_maps_enabled: false,
                    ..default()
                },
                Transform::from_xyz(0.0, 1.5 * fire.size, 0.0),
            ));
            if fire.heartfire {
                light.insert(OfHeartfire);
            }
            parts.push(light.id());
        }
        commands.entity(entity).add_children(&parts);
    }
}

/// How well the Heartfire burns with this share of its health left. It's only out with none.
fn burning(share: f32) -> f32 {
    if share <= 0.0 {
        0.0
    } else {
        0.32 + 0.68 * share
    }
}

fn flicker(
    time: Res<Time>,
    siege: Option<Single<&Siege>>,
    mut tongues: Query<(&Tongue, &mut Transform, Has<OfHeartfire>)>,
    mut lights: Query<(&FireLight, &mut PointLight, Has<OfHeartfire>)>,
) {
    let now = time.elapsed_secs();
    let heart = siege.map_or(1.0, |siege| burning(siege.heart / siege.heart_max));
    for (tongue, mut place, heartfire) in &mut tongues {
        let strength = if heartfire { heart } else { 1.0 };
        let beat = now * tongue.pace + tongue.shift;
        let lick = 1.0 + 0.20 * beat.sin() + 0.11 * (beat * 2.3).cos();
        let girth = 1.0 - 0.12 * (beat * 1.4).sin();
        place.scale = tongue.size * Vec3::new(girth, lick, girth) * strength.max(0.001);
        place.rotation = Quat::from_euler(
            EulerRot::XYZ,
            0.10 * (beat * 0.6).sin(),
            now * 0.7 + tongue.shift,
            0.10 * (beat * 0.8).cos(),
        );
    }
    for (light, mut point, heartfire) in &mut lights {
        let strength = if heartfire { heart } else { 1.0 };
        let beat = now * 9.0 + light.shift;
        let wobble = 1.0 + 0.09 * beat.sin() + 0.06 * (beat * 2.7).sin();
        point.intensity = light.strong * strength * wobble;
    }
}

/// Sparks go up from the Heartfire.
fn throw_embers(
    time: Res<Time>,
    siege: Option<Single<&Siege>>,
    mut left: Local<f32>,
    mut bursts: Bursts,
) {
    *left -= time.delta_secs();
    if *left > 0.0 || siege.is_some_and(|siege| siege.heart <= 0.0) {
        return;
    }
    *left = rand::rng().random_range(0.10..0.30);
    bursts.sparks(
        HEARTFIRE + Vec3::Y * (BOWL + 0.8),
        brighter(MIDDLE, 2.6),
        SparkSpray {
            count: 2,
            speed: 2.6,
            gravity: -1.6,
            lasts: 1.1,
        },
    );
}

#[cfg(test)]
mod tests {
    use super::burning;

    #[test]
    fn the_heartfire_burns_lower_as_it_weakens_and_only_goes_out_at_the_end() {
        assert!((burning(1.0) - 1.0).abs() < 1e-6);
        assert!(burning(0.5) < burning(1.0));
        assert!(burning(0.01) > 0.3);
        assert!(burning(0.0).abs() < 1e-6);
    }
}
