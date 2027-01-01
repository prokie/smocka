//! Builds things in the 3D minigames out of simple rounded shapes: 3D Shooter's players, guns and
//! backdrops, and Skiing's skiers and forest. A [`Model`] is any number of shapes in any colours,
//! drawn as one mesh: the colours are at its corners, so models can share one white material.

use std::f32::consts::{FRAC_PI_2, PI, TAU};

use bevy::asset::RenderAssetUsages;
use bevy::mesh::{Indices, PrimitiveTopology, VertexAttributeValues};
use bevy::prelude::*;

/// The most light [`Model::shade`] takes away, at the bottom.
const DEEPEST_SHADE: f32 = 0.35;

/// Shapes in any colours, to draw as one mesh.
#[derive(Default, Clone)]
pub struct Model {
    pub positions: Vec<Vec3>,
    pub normals: Vec<Vec3>,
    colors: Vec<LinearRgba>,
    pub indices: Vec<u32>,
}

impl Model {
    /// Add `shape`, all in `color`, moved to `at`. `at` can stretch it, but not mirror it. If it has
    /// colours at its corners, as the shade baked into Blender models, they're multiplied with
    /// `color`.
    pub fn add(&mut self, shape: impl Into<Mesh>, color: impl Into<LinearRgba>, at: Transform) {
        let shape: Mesh = shape.into();
        let points = |attribute| shape.attribute(attribute).and_then(|v| v.as_float3());
        let (Some(positions), Some(normals), Some(indices)) = (
            points(Mesh::ATTRIBUTE_POSITION),
            points(Mesh::ATTRIBUTE_NORMAL),
            shape.indices(),
        ) else {
            error!("A model has a shape without corners, normals or triangles");
            return;
        };
        let first = self.positions.len() as u32;
        self.positions
            .extend(positions.iter().map(|&p| at.transform_point(p.into())));
        self.normals.extend(
            normals
                .iter()
                .map(|&n| (at.rotation * (Vec3::from(n) / at.scale)).normalize_or_zero()),
        );
        let color = color.into().with_alpha(1.0);
        if let Some(VertexAttributeValues::Float32x4(own)) = shape.attribute(Mesh::ATTRIBUTE_COLOR)
        {
            self.colors.extend(
                own.iter()
                    .map(|&own| tinted(color, LinearRgba::from_f32_array(own))),
            );
        }
        self.colors.resize(self.positions.len(), color);
        self.indices
            .extend(indices.iter().map(|index| first + index as u32));
    }

    /// Add `shape` with every triangle flat, for things with hard edges.
    pub fn add_flat(
        &mut self,
        shape: impl Into<Mesh>,
        color: impl Into<LinearRgba>,
        at: Transform,
    ) {
        let mut shape: Mesh = shape.into();
        shape.duplicate_vertices();
        shape.compute_flat_normals();
        let corners = shape.count_vertices() as u32;
        shape.insert_indices(Indices::U32((0..corners).collect()));
        self.add(shape, color, at);
    }

    /// Add a stick from `from` to `to`.
    pub fn add_stick(&mut self, from: Vec3, to: Vec3, radius: f32, color: impl Into<LinearRgba>) {
        let along = to - from;
        let Some(direction) = along.try_normalize() else {
            return;
        };
        self.add(
            Cylinder::new(radius, along.length()).mesh().resolution(10),
            color,
            Transform {
                translation: (from + to) / 2.0,
                rotation: Quat::from_rotation_arc(Vec3::Y, direction),
                ..default()
            },
        );
    }

    /// Add `shape`, with its own colours multiplied with `color`, moved to `at` as in [`add`].
    ///
    /// [`add`]: Self::add
    pub fn add_model(&mut self, shape: &Model, color: LinearRgba, at: Transform) {
        let first = self.positions.len() as u32;
        self.positions
            .extend(shape.positions.iter().map(|&p| at.transform_point(p)));
        self.normals.extend(
            shape
                .normals
                .iter()
                .map(|&n| (at.rotation * (n / at.scale)).normalize_or_zero()),
        );
        self.colors
            .extend(shape.colors.iter().map(|&own| tinted(color, own)));
        self.indices
            .extend(shape.indices.iter().map(|index| first + index));
    }

    /// Add everything in `other`.
    pub fn append(&mut self, other: Model) {
        let first = self.positions.len() as u32;
        self.positions.extend(other.positions);
        self.normals.extend(other.normals);
        self.colors.extend(other.colors);
        self.indices
            .extend(other.indices.into_iter().map(|index| first + index));
    }

    /// Shine `light` on it, given which way each corner looks. For models drawn without light.
    pub fn light(&mut self, light: impl Fn(Vec3) -> LinearRgba) {
        for (normal, color) in self.normals.iter().zip(&mut self.colors) {
            *color = tinted(*color, light(*normal));
        }
    }

    /// Mix `color` into it, as much as `amount` says at each corner, from 0 to 1: haze painted on
    /// things far away.
    pub fn fade_to(&mut self, color: LinearRgba, amount: impl Fn(Vec3) -> f32) {
        for (position, own) in self.positions.iter().zip(&mut self.colors) {
            *own = own.mix(&color, amount(*position)).with_alpha(1.0);
        }
    }

    /// Darken it towards the bottom, where less light would reach: fully at height `bottom`, not at
    /// all from `top` up.
    pub fn shade(&mut self, bottom: f32, top: f32) {
        for (position, color) in self.positions.iter().zip(&mut self.colors) {
            let height = ((position.y - bottom) / (top - bottom)).clamp(0.0, 1.0);
            *color = (*color * (1.0 - DEEPEST_SHADE * (1.0 - height))).with_alpha(1.0);
        }
    }

    /// The same model, `width` thicker all round. Drawn from the inside in one colour, it's an
    /// outline.
    pub fn thickened(&self, width: f32) -> Self {
        let mut thick = self.clone();
        for (position, normal) in thick.positions.iter_mut().zip(&self.normals) {
            *position += *normal * width;
        }
        thick.colors.fill(LinearRgba::WHITE);
        thick
    }

    pub fn build(self) -> Mesh {
        let colors: Vec<[f32; 4]> = self
            .colors
            .iter()
            .map(|color| color.to_f32_array())
            .collect();
        Mesh::new(
            PrimitiveTopology::TriangleList,
            RenderAssetUsages::RENDER_WORLD,
        )
        .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, self.positions)
        .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, self.normals)
        .with_inserted_attribute(Mesh::ATTRIBUTE_COLOR, colors)
        .with_inserted_indices(Indices::U32(self.indices))
    }
}

/// `color` seen in `light`, or through glass of that colour.
fn tinted(color: LinearRgba, light: LinearRgba) -> LinearRgba {
    LinearRgba::rgb(
        color.red * light.red,
        color.green * light.green,
        color.blue * light.blue,
    )
}

/// A ball stretched to any size, and squared off towards a box as much as wanted (a
/// superellipsoid).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rounded {
    /// Half its size.
    pub half: Vec3,
    /// How round it is seen from the side, and from above: 1 like a ball, towards 0 like a box.
    pub upright: f32,
    pub around: f32,
}

impl Rounded {
    pub const fn new(half: Vec3, upright: f32, around: f32) -> Self {
        Self {
            half,
            upright,
            around,
        }
    }

    pub const fn ball(half: Vec3) -> Self {
        Self::new(half, 1.0, 1.0)
    }

    /// The point on its front (towards `-Z`) at (`x`, `y`) from its middle, and which way the
    /// surface looks there. Points past its edge get the nearest edge.
    pub fn front(self, x: f32, y: f32) -> (Vec3, Vec3) {
        let (upright, around) = (2.0 / self.upright, 2.0 / self.around);
        let at = (Vec3::new(x, y, 0.0) / self.half).clamp(Vec3::NEG_ONE, Vec3::ONE);
        // How much of its width is left at this height, then of its depth this far to the side.
        let level = (1.0 - at.y.abs().powf(upright)).powf(self.upright / 2.0);
        let across = (at.x.abs() / level.max(1e-3)).min(1.0);
        let depth = level * (1.0 - across.powf(around)).powf(self.around / 2.0);
        let point = Vec3::new(at.x, at.y, -depth) * self.half;

        let slope = |along: f32, power: f32| along.signum() * along.abs().powf(power - 1.0);
        let level_slope = level.max(1e-3).powf(upright - around);
        let normal = Vec3::new(
            slope(at.x, around) * level_slope,
            slope(at.y, upright),
            -depth.powf(around - 1.0) * level_slope,
        ) / self.half;
        (point, normal.normalize_or(Vec3::NEG_Z))
    }
}

impl Rounded {
    /// A piece of its front that sticks out by `lift`: everything within `size` of (`x`, `y`) from
    /// its middle, as an ellipse. For things painted on it.
    pub fn patch(self, x: f32, y: f32, size: Vec2, lift: f32) -> Mesh {
        const RINGS: usize = 7;
        const POINTS: usize = 28;
        let (rings, normals): (Vec<Vec<Vec3>>, Vec<Vec<Vec3>>) = (0..=RINGS)
            .map(|ring| {
                let out = size * (1.0 - ring as f32 / RINGS as f32);
                (0..POINTS)
                    .map(|point| {
                        // Clockwise from above for a ring lying down is counter-clockwise seen
                        // from the front once it's stood up.
                        let (sin, cos) = (TAU * point as f32 / POINTS as f32).sin_cos();
                        let (at, normal) = self.front(x + out.x * cos, y + out.y * sin);
                        (at + normal * lift, normal)
                    })
                    .unzip()
            })
            .unzip();
        surface(&rings).with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, normals.concat())
    }
}

impl From<Rounded> for Mesh {
    fn from(shape: Rounded) -> Self {
        let (sectors, stacks) = match shape.half.max_element() {
            ..0.04 => (12, 8),
            0.04..0.2 => (24, 14),
            _ => (40, 24),
        };
        let power = |wave: f32, power: f32| wave.signum() * wave.abs().powf(power);
        let mut rings = Vec::new();
        let mut normals = Vec::new();
        for stack in 0..=stacks {
            let (sin_up, cos_up) = (PI * stack as f32 / stacks as f32 - FRAC_PI_2).sin_cos();
            let mut ring = Vec::new();
            for sector in 0..sectors {
                let (sin, cos) = (TAU * sector as f32 / sectors as f32).sin_cos();
                let point = |upright: f32, around: f32| {
                    let level = power(cos_up.max(0.0), upright);
                    Vec3::new(
                        level * power(cos, around),
                        power(sin_up, upright),
                        level * power(sin, around),
                    )
                };
                ring.push(point(shape.upright, shape.around) * shape.half);
                let normal = point(2.0 - shape.upright, 2.0 - shape.around) / shape.half;
                normals.push(normal.normalize_or(Vec3::Y));
            }
            rings.push(ring);
        }
        surface(&rings).with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, normals)
    }
}

/// A closed skin over `rings` of points, from the bottom one to the top. Every ring has as many
/// points, clockwise seen from above. Has no normals yet.
pub fn surface(rings: &[Vec<Vec3>]) -> Mesh {
    let around = rings.first().map_or(0, Vec::len) as u32;
    let indices = (1..rings.len() as u32)
        .flat_map(|ring| (0..around).map(move |point| (ring - 1, point)))
        .flat_map(|(ring, point)| {
            let next = (point + 1) % around;
            let [here, beside] = [point, next].map(|point| ring * around + point);
            let [above, above_beside] = [here, beside].map(|point| point + around);
            [here, above, beside, beside, above, above_beside]
        })
        .collect();
    Mesh::new(
        PrimitiveTopology::TriangleList,
        RenderAssetUsages::MAIN_WORLD,
    )
    .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, rings.concat())
    .with_inserted_indices(Indices::U32(indices))
}

#[cfg(test)]
mod tests {
    use bevy::prelude::*;

    use super::{Model, Rounded};

    const SHAPES: [Rounded; 3] = [
        Rounded::ball(Vec3::new(0.4, 0.8, 0.3)),
        Rounded::new(Vec3::new(0.4, 0.8, 0.3), 0.6, 0.9),
        Rounded::new(Vec3::new(0.4, 0.8, 0.3), 0.3, 0.25),
    ];

    #[test]
    fn shapes_face_outwards_wherever_they_are_put() {
        let at = Transform::from_xyz(3.0, -2.0, 1.0)
            .with_rotation(Quat::from_euler(EulerRot::XYZ, 0.4, 1.9, -0.7))
            .with_scale(Vec3::new(0.5, 2.0, 1.0));
        let mut model = Model::default();
        for shape in SHAPES {
            model.add(shape, LinearRgba::WHITE, at);
        }
        model.add_flat(Cone::new(1.0, 2.0), LinearRgba::WHITE, at);
        for shape in SHAPES {
            let patch = shape.patch(0.05, 0.1, Vec2::new(0.2, 0.3), 0.01);
            model.add(patch, LinearRgba::WHITE, at);
        }
        for corners in model.indices.chunks(3) {
            let [a, b, c] = [0, 1, 2].map(|corner| corners[corner] as usize);
            let [p, q, r] = [a, b, c].map(|corner| model.positions[corner]);
            let facing = (q - p).cross(r - p);
            // Rings close to a point at the top and bottom, leaving triangles with no area.
            if facing.length() < 1e-5 {
                continue;
            }
            let normal = model.normals[a] + model.normals[b] + model.normals[c];
            assert!(facing.dot(normal) > 0.0, "{p} {q} {r} looks inwards");
        }
    }

    #[test]
    fn things_put_on_the_front_touch_the_surface() {
        for shape in SHAPES {
            for (x, y) in [(0.0, 0.0), (0.14, 0.5), (-0.25, 0.3), (0.1, -0.6)] {
                let (point, normal) = shape.front(x, y);
                assert!(point.xy().distance(Vec2::new(x, y)) < 1e-5);
                assert!(point.z < 0.0 && normal.z < 0.0);
                // It's on the surface: just outside is past it, just inside isn't.
                let inside = |point: Vec3| {
                    let at = (point / shape.half).abs();
                    let level = at.x.powf(2.0 / shape.around) + at.z.powf(2.0 / shape.around);
                    level.powf(shape.around / shape.upright) + at.y.powf(2.0 / shape.upright) < 1.0
                };
                assert!(!inside(point + normal * 0.002), "{shape:?} at {x}, {y}");
                assert!(inside(point - normal * 0.002), "{shape:?} at {x}, {y}");
            }
        }
    }
}
