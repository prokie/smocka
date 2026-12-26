//! The 3D paddles and ball of Pong and Pong Royale. A paddle has the outline its
//! [`PaddleShape`] bounces the ball off, stands in its player's colour, and wears its player's
//! [`PaddleSkin`](super::paddle_skin::PaddleSkin) on top.

use bevy::asset::RenderAssetUsages;
use bevy::ecs::system::SystemParam;
use bevy::light::NotShadowCaster;
use bevy::mesh::{Indices, PrimitiveTopology};
use bevy::prelude::*;
use lightyear::prelude::{DisableReplicateHierarchy, PeerId};

use super::bursts::{Bursts, in_state_any_minigame};
use super::impact::unfrozen;
use super::lighting::brighter;
use super::model::{Model, surface};
use super::paddle_skin::{PlayerPaddleSkin, skin_of};
use super::pong_paddle::{PADDLE_SPRITE_HEIGHT, PADDLE_SPRITE_WIDTH, PaddleShape};
use super::tabletop::{WORLD_SCALE, flat_on_table, to_world};
use crate::players::{Player, player_color};

/// How tall a paddle is, in metres.
pub(super) const PADDLE_HEIGHT: f32 = 0.36;
/// How wide the slanted edge round its top is, in world units, and how much brighter than the
/// rest: enough to glow.
const EDGE: f32 = 0.9;
const EDGE_GLOW: f32 = 3.2;
/// How many flat pieces a curved front is made of.
const CURVE_STEPS: usize = 16;
/// How far above the paddle each layer of its skin lies, in metres.
const SKIN_LAYER: f32 = 0.004;
/// Base paddle length (in world units) the skin sprites in `tools/make_art.py` are authored for.
const PADDLE_SPRITE_BASE_LENGTH: f32 = 48.0;

const BALL_COLOR: Color = Color::srgb(0.94, 0.98, 1.0);
const BALL_GLOW: f32 = 6.0;
/// The ball lights up the table around it, in lumens, as far as this, in metres.
const BALL_LIGHT: f32 = 26_000.0;
const BALL_LIGHT_RANGE: f32 = 4.0;

/// The streak behind the ball: a light every so many metres, each this many seconds. So the faster
/// the ball, the longer it is.
const STREAK_COLOR: Color = Color::srgba(0.42, 0.70, 1.0, 0.30);
const STREAK_GLOW: f32 = 3.0;
/// How wide it starts and ends, as shares of the ball's width.
const STREAK_WIDTH: (f32, f32) = (1.9, 0.5);
const STREAK_STEP: f32 = 0.055;
const STREAK_LASTS: f32 = 0.22;
/// A ball that moved further than this in a frame, in metres, was served again from the centre.
const STREAK_LONGEST_STEP: f32 = 1.6;

/// Draws the streak behind a [`Ball`](spawn_ball_model).
pub(super) struct PaddleModelPlugin;

impl Plugin for PaddleModelPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            leave_streaks.run_if(in_state_any_minigame).run_if(unfrozen),
        );
    }
}

/// The outline of one solid stretch of a paddle from above, clockwise, in world units: `+x` is the
/// way the front looks. The front comes first, then as many points along the back.
fn outline(shape: PaddleShape, pad: (f32, f32), length: f32, thickness: f32) -> Vec<Vec2> {
    let steps = match shape {
        PaddleShape::Classic | PaddleShape::Split => 1,
        // Its tip is at the middle.
        PaddleShape::Wedge => 2,
        PaddleShape::Bumper => CURVE_STEPS,
    };
    let along = |step: usize| pad.1.lerp(pad.0, step as f32 / steps as f32);
    let front = (0..=steps).map(|step| {
        let along = along(step);
        Vec2::new(shape.front_face_inward(along, length, thickness), along)
    });
    let back = (0..=steps)
        .rev()
        .map(|step| Vec2::new(-thickness / 2.0, along(step)));
    front.chain(back).collect()
}

/// `outline`, this much further in on every side.
fn inset(outline: &[Vec2], by: f32) -> Vec<Vec2> {
    let (low, high) = outline
        .iter()
        .fold((f32::MAX, f32::MIN), |(low, high), point| {
            (low.min(point.y), high.max(point.y))
        });
    let front = outline.len() / 2;
    outline
        .iter()
        .enumerate()
        .map(|(index, point)| {
            let x = if index < front { -by } else { by };
            Vec2::new(point.x + x, point.y.clamp(low + by, high - by))
        })
        .collect()
}

/// A flat lid on an [`outline`], at `height`.
fn lid(outline: &[Vec2], height: f32) -> Mesh {
    let last = outline.len() as u32 - 1;
    // Each stretch of the front with the one of the back behind it.
    let indices = (0..last / 2)
        .flat_map(|front| {
            let back = last - front;
            [back, back - 1, front + 1, back, front + 1, front]
        })
        .collect();
    let positions: Vec<Vec3> = outline
        .iter()
        .map(|&point| to_world(point, height))
        .collect();
    Mesh::new(
        PrimitiveTopology::TriangleList,
        RenderAssetUsages::MAIN_WORLD,
    )
    .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, positions)
    .with_inserted_indices(Indices::U32(indices))
}

/// A paddle of `shape`, facing `+x`, in white, with a brighter edge round its top.
fn paddle_mesh(shape: PaddleShape, length: f32, thickness: f32) -> Mesh {
    let mut model = Model::default();
    for pad in shape.pads(length) {
        let outline = outline(shape, pad, length, thickness);
        let top = inset(&outline, EDGE);
        let ring = |points: &[Vec2], height: f32| -> Vec<Vec3> {
            points
                .iter()
                .map(|&point| to_world(point, height))
                .collect()
        };
        let shoulder = PADDLE_HEIGHT - EDGE * WORLD_SCALE;
        let sides = surface(&[ring(&outline, 0.0), ring(&outline, shoulder)]);
        let edge = surface(&[ring(&outline, shoulder), ring(&top, PADDLE_HEIGHT)]);
        model.add_flat(sides, Color::WHITE, Transform::IDENTITY);
        model.add_flat(edge, brighter(Color::WHITE, EDGE_GLOW), Transform::IDENTITY);
        model.add_flat(lid(&top, PADDLE_HEIGHT), Color::WHITE, Transform::IDENTITY);
    }
    model.build()
}

/// What a paddle entity needs to be drawn.
#[derive(Debug, Clone, Copy)]
pub(super) struct PaddleLook {
    pub(super) owner: PeerId,
    /// Index into [`player_color`].
    pub(super) color: u8,
    pub(super) shape: PaddleShape,
    /// How long and thick the minigame's paddles are, in world units.
    pub(super) length: f32,
    pub(super) thickness: f32,
}

/// Draws paddles.
#[derive(SystemParam)]
pub(super) struct PaddleModels<'w, 's> {
    commands: Commands<'w, 's>,
    assets: Res<'w, AssetServer>,
    meshes: ResMut<'w, Assets<Mesh>>,
    materials: ResMut<'w, Assets<StandardMaterial>>,
    players: Query<'w, 's, (&'static Player, &'static PlayerPaddleSkin)>,
}

impl PaddleModels<'_, '_> {
    /// Draw the paddle entity `paddle` at `place`, which turns `+x` to where its front looks.
    pub(super) fn dress(&mut self, paddle: Entity, look: PaddleLook, place: Transform) {
        let color = player_color(look.color);
        self.commands.entity(paddle).insert((
            Mesh3d(
                self.meshes
                    .add(paddle_mesh(look.shape, look.length, look.thickness)),
            ),
            MeshMaterial3d(self.materials.add(StandardMaterial {
                base_color: color,
                perceptual_roughness: 0.30,
                metallic: 0.15,
                clearcoat: 0.4,
                clearcoat_perceptual_roughness: 0.2,
                ..default()
            })),
            place,
        ));
        let skin = skin_of(look.owner, &self.players);
        // A skin without art is the player's colour all over, like the model.
        let Some(art) = skin.art(look.shape) else {
            return;
        };
        let height_scale =
            look.shape.half_length(look.length) / look.shape.half_length(PADDLE_SPRITE_BASE_LENGTH);
        let size =
            Vec2::new(PADDLE_SPRITE_WIDTH, PADDLE_SPRITE_HEIGHT * height_scale) * WORLD_SCALE;
        let picture = self.meshes.add(Rectangle::from_size(size));
        let layers = [
            (skin.color_layer(look.shape), color, 1.0),
            (art, Color::WHITE, 2.0),
        ];
        for (image, tint, layer) in layers {
            let material = self.materials.add(StandardMaterial {
                base_color: tint,
                base_color_texture: Some(self.assets.load(image)),
                perceptual_roughness: 0.6,
                alpha_mode: AlphaMode::Blend,
                // Later layers are drawn over earlier ones.
                depth_bias: layer,
                ..default()
            });
            self.commands.spawn((
                Mesh3d(picture.clone()),
                MeshMaterial3d(material),
                NotShadowCaster,
                Transform::from_xyz(0.0, PADDLE_HEIGHT + layer * SKIN_LAYER, 0.0)
                    .with_rotation(flat_on_table()),
                ChildOf(paddle),
                // The paddle is replicated: keep this on this peer.
                DisableReplicateHierarchy,
            ));
        }
    }
}

/// On a ball: where its streak has got to.
#[derive(Component, Debug, Default)]
struct Streak(Option<Vec3>);

/// Draw the ball entity `ball`, `size` world units wide, as a glowing ball that lights the table.
/// Something else has to move it: see [`ball_height`].
pub(super) fn spawn_ball_model(
    commands: &mut Commands,
    meshes: &mut Assets<Mesh>,
    materials: &mut Assets<StandardMaterial>,
    ball: Entity,
    size: f32,
) {
    commands.entity(ball).insert((
        Streak::default(),
        Mesh3d(meshes.add(Sphere::new(ball_height(size)).mesh().uv(24, 16))),
        MeshMaterial3d(materials.add(StandardMaterial {
            base_color: brighter(BALL_COLOR, BALL_GLOW),
            unlit: true,
            ..default()
        })),
        NotShadowCaster,
        PointLight {
            color: BALL_COLOR,
            intensity: BALL_LIGHT,
            range: BALL_LIGHT_RANGE,
            shadow_maps_enabled: false,
            ..default()
        },
        Transform::from_translation(to_world(Vec2::ZERO, ball_height(size))),
    ));
}

/// How high above the table the middle of a ball `size` world units wide is: it lies on it.
pub(super) fn ball_height(size: f32) -> f32 {
    size * 0.5 * WORLD_SCALE
}

/// Leave a streak behind every ball that moves.
fn leave_streaks(mut balls: Query<(&Transform, &mut Streak)>, mut bursts: Bursts) {
    for (transform, mut streak) in &mut balls {
        let to = transform.translation;
        let from = streak.0.unwrap_or(to);
        let distance = from.distance(to);
        if streak.0.is_none() || distance > STREAK_LONGEST_STEP {
            streak.0 = Some(to);
            continue;
        }
        let lights = (distance / STREAK_STEP) as usize;
        if lights == 0 {
            continue;
        }
        let color = brighter(STREAK_COLOR, STREAK_GLOW);
        // It lies on the table, so it's as high as its radius.
        let size = (to.y * STREAK_WIDTH.0, to.y * STREAK_WIDTH.1);
        for light in 1..=lights {
            let at = from.lerp(to, light as f32 * STREAK_STEP / distance);
            bursts.light(at, color, size, STREAK_LASTS);
        }
        streak.0 = Some(from.lerp(to, lights as f32 * STREAK_STEP / distance));
    }
}

#[cfg(test)]
mod tests {
    use bevy::prelude::*;

    use super::{EDGE, inset, lid, outline};
    use crate::minigames::model::{Model, surface};
    use crate::minigames::pong_paddle::PaddleShape;
    use crate::minigames::tabletop::to_world;

    const LENGTH: f32 = 48.0;
    const THICKNESS: f32 = 8.0;

    #[test]
    fn a_paddle_has_the_outline_the_ball_bounces_off() {
        for shape in PaddleShape::ALL {
            for pad in shape.pads(LENGTH) {
                let outline = outline(shape, pad, LENGTH, THICKNESS);
                let (front, back) = outline.split_at(outline.len() / 2);
                for point in front {
                    let face = shape.front_face_inward(point.y, LENGTH, THICKNESS);
                    assert!((point.x - face).abs() < 1e-4, "{shape:?} at {point}");
                }
                for point in back {
                    assert!((point.x + THICKNESS / 2.0).abs() < 1e-4, "{shape:?}");
                }
                assert!((front[0].y - pad.1).abs() < 1e-4);
                assert!((front[front.len() - 1].y - pad.0).abs() < 1e-4);
            }
            let reach = shape.half_length(LENGTH);
            let pads = shape.pads(LENGTH);
            assert!(
                (pads[0].0 + reach).abs() < 1e-4 && (pads[pads.len() - 1].1 - reach).abs() < 1e-4
            );
        }
    }

    #[test]
    fn a_paddles_sides_and_top_face_outwards() {
        for shape in PaddleShape::ALL {
            for pad in shape.pads(LENGTH) {
                let outline = outline(shape, pad, LENGTH, THICKNESS);
                let top = inset(&outline, EDGE);
                let ring = |points: &[Vec2], height: f32| -> Vec<Vec3> {
                    points.iter().map(|&at| to_world(at, height)).collect()
                };
                let mut sides = Model::default();
                let skin = surface(&[ring(&outline, 0.0), ring(&top, 0.3)]);
                sides.add_flat(skin, Color::WHITE, Transform::IDENTITY);
                let middle = to_world(Vec2::new(0.0, (pad.0 + pad.1) / 2.0), 0.0);
                for (at, normal) in sides.positions.iter().zip(&sides.normals) {
                    assert!((*at - middle).dot(*normal) > 0.0, "{shape:?} at {at}");
                }
                let mut cap = Model::default();
                cap.add_flat(lid(&top, 0.3), Color::WHITE, Transform::IDENTITY);
                assert!(
                    cap.normals.iter().all(|normal| normal.y > 0.99),
                    "{shape:?}"
                );
            }
        }
    }
}
