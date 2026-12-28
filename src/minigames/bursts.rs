//! Short-lived effects for the minigames played on a table (see [`tabletop`](super::tabletop)):
//! light that swells and fades, rings that spread over the table, and bits that fly off. All local
//! to each peer, and made of [`EffectMaterials`], so any number of them add few materials.

use std::f32::consts::TAU;

use bevy::asset::RenderAssetUsages;
use bevy::ecs::system::SystemParam;
use bevy::light::NotShadowCaster;
use bevy::mesh::{Indices, PrimitiveTopology};
use bevy::prelude::*;
use rand::RngExt;

use super::effect_materials::EffectMaterials;
use super::impact::unfrozen;
use super::tabletop::{facing, flat_on_table};
use crate::camera::GameplayCamera;
use crate::session::SessionPhase;

const GRAVITY: f32 = 14.0;
const SHARD_SIZE: f32 = 0.075;
const SPARK_SIZE: Vec3 = Vec3::new(0.22, 0.032, 0.032);
const CONFETTI_SIZE: Vec3 = Vec3::new(0.14, 0.08, 0.012);
const CONFETTI_DRAG: f32 = 2.8;
const CONFETTI_GRAVITY: f32 = 3.6;
/// Fixed festive palette for [`Bursts::confetti`], keeping [`EffectMaterials`] bounded.
const CONFETTI_COLORS: [Color; 6] = [
    Color::srgb(1.0, 0.84, 0.20),
    Color::srgb(1.0, 0.36, 0.42),
    Color::srgb(0.22, 0.88, 0.96),
    Color::srgb(0.36, 0.92, 0.44),
    Color::srgb(0.92, 0.40, 0.96),
    Color::srgb(0.38, 0.66, 1.0),
];
/// How thick a ring is, as a share of its radius.
const RING_THICKNESS: f32 = 0.03;
/// How much of a light is left this far from its middle, as a share of its radius. It ends in
/// nothing for a bit, so its edge never shows.
const LIGHT_FALLOFF: [(f32, f32); 6] = [
    (0.0, 1.0),
    (0.2, 0.86),
    (0.45, 0.42),
    (0.7, 0.13),
    (0.94, 0.0),
    (1.0, 0.0),
];
const LIGHT_CORNERS: u32 = 32;

/// The shapes every effect is made of, one metre in radius or length.
#[derive(Resource)]
struct BurstMeshes {
    light: Handle<Mesh>,
    ring: Handle<Mesh>,
    sheet: Handle<Mesh>,
    shard: Handle<Mesh>,
    puff: Handle<Mesh>,
    spark: Handle<Mesh>,
    confetti: Handle<Mesh>,
}

/// Marks everything `Bursts` shows. It despawns by itself within about a second, so how many there
/// are goes up and down with what just happened in the game.
#[derive(Component, Default)]
pub struct BurstEffect;

/// Something that changes size as it fades away.
#[derive(Component)]
#[require(BurstEffect)]
struct Fading {
    age: f32,
    lasts: f32,
    /// Its scale at the start and at the end.
    scale: (Vec3, Vec3),
    color: Color,
}

/// A bit that flies off and falls.
#[derive(Component)]
#[require(BurstEffect)]
struct Shard {
    age: f32,
    lasts: f32,
    velocity: Vec3,
    spin: Vec3,
}

/// A short-lived dynamic [`PointLight`] that fades quadratically and despawns.
#[derive(Component)]
#[require(BurstEffect)]
struct FadingLight {
    age: f32,
    lasts: f32,
    peak_intensity: f32,
}

/// A soft radial billboard puff that drifts with drag, expands/shrinks, and fades out.
#[derive(Component)]
#[require(BurstEffect)]
struct Puff {
    age: f32,
    lasts: f32,
    velocity: Vec3,
    drag: f32,
    lift: f32,
    scale: (f32, f32),
    color: Color,
}

/// A fast directional glowing spark aligned along its velocity vector.
#[derive(Component)]
#[require(BurstEffect)]
struct Spark {
    age: f32,
    lasts: f32,
    velocity: Vec3,
    drag: f32,
    gravity: f32,
}

/// A flat celebratory confetti piece that bursts upward, then flutters gently downward.
#[derive(Component)]
#[require(BurstEffect)]
struct Confetti {
    age: f32,
    lasts: f32,
    velocity: Vec3,
    spin: Vec3,
    flutter_phase: f32,
    flutter_speed: f32,
    flutter_amp: f32,
}

/// How [`Bursts::shards`] throws them.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Throw {
    pub(crate) count: usize,
    /// How fast the fastest go, in metres per second.
    pub(crate) speed: f32,
    /// The way they mostly go, as a direction in the simulation, or zero for every way.
    pub(crate) towards: Vec2,
    /// How long they last, in seconds.
    pub(crate) lasts: f32,
}

/// Parameters for [`Bursts::puffs`].
#[derive(Debug, Clone, Copy)]
pub(crate) struct PuffBurst {
    pub(crate) count: usize,
    /// Outward launch speed in metres per second.
    pub(crate) speed: f32,
    /// Upward launch bias in metres per second.
    pub(crate) spread_y: f32,
    /// Exponential air-drag rate per second.
    pub(crate) drag: f32,
    /// Vertical acceleration in metres per second squared (positive rises, negative falls).
    pub(crate) lift: f32,
    /// Starting and ending billboard diameter in metres.
    pub(crate) scale: (f32, f32),
    /// Lifetime in seconds.
    pub(crate) lasts: f32,
}

/// Parameters for [`Bursts::sparks`].
#[derive(Debug, Clone, Copy)]
pub(crate) struct SparkSpray {
    pub(crate) count: usize,
    /// Peak launch speed in metres per second.
    pub(crate) speed: f32,
    /// Downward gravity in metres per second squared.
    pub(crate) gravity: f32,
    /// Lifetime in seconds.
    pub(crate) lasts: f32,
}

/// Animates what [`Bursts`] shows.
pub(super) struct BurstsPlugin;

impl Plugin for BurstsPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Startup, load_meshes);
        app.add_systems(
            Update,
            (
                animate_fading,
                animate_shards,
                animate_fading_lights,
                animate_puffs,
                animate_sparks,
                animate_confetti,
            )
                .run_if(in_state_any_minigame.or_else(in_state(SessionPhase::Board)))
                .run_if(unfrozen),
        );
        app.add_systems(
            PostUpdate,
            billboard_puffs
                .before(TransformSystems::Propagate)
                .run_if(in_state_any_minigame.or_else(in_state(SessionPhase::Board)))
                .run_if(unfrozen),
        );
    }
}

pub(super) fn in_state_any_minigame(phase: Option<Res<State<SessionPhase>>>) -> bool {
    phase.is_some_and(|phase| phase.get().is_minigame())
}

/// A round patch of light lying flat, brightest in the middle.
fn light_mesh() -> Mesh {
    let (mut positions, mut colors, mut indices) = (Vec::new(), Vec::new(), Vec::new());
    for (ring, (out, left)) in LIGHT_FALLOFF.into_iter().enumerate() {
        for corner in 0..LIGHT_CORNERS {
            let angle = corner as f32 / LIGHT_CORNERS as f32 * TAU;
            positions.push(facing(angle) * Vec3::X * out);
            colors.push([1.0, 1.0, 1.0, left]);
            if ring > 0 {
                let outer = ring as u32 * LIGHT_CORNERS;
                let inner = outer - LIGHT_CORNERS;
                let next = (corner + 1) % LIGHT_CORNERS;
                indices.extend([inner + corner, outer + corner, outer + next]);
                indices.extend([inner + corner, outer + next, inner + next]);
            }
        }
    }
    Mesh::new(
        PrimitiveTopology::TriangleList,
        RenderAssetUsages::RENDER_WORLD,
    )
    .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, positions)
    .with_inserted_attribute(Mesh::ATTRIBUTE_COLOR, colors)
    .with_inserted_indices(Indices::U32(indices))
}

/// A soft radial disk on the XY plane (unit diameter) for camera-facing billboard puffs.
pub(crate) fn puff_mesh() -> Mesh {
    let corners = 20u32;
    let (mut positions, mut colors, mut indices) = (Vec::new(), Vec::new(), Vec::new());
    for (ring, (out, left)) in LIGHT_FALLOFF.into_iter().enumerate() {
        let radius = out * 0.5;
        for corner in 0..corners {
            let angle = corner as f32 / corners as f32 * TAU;
            positions.push(Vec3::new(angle.cos() * radius, angle.sin() * radius, 0.0));
            colors.push([1.0, 1.0, 1.0, left]);
            if ring > 0 {
                let outer = ring as u32 * corners;
                let inner = outer - corners;
                let next = (corner + 1) % corners;
                indices.extend([inner + corner, outer + corner, outer + next]);
                indices.extend([inner + corner, outer + next, inner + next]);
            }
        }
    }
    Mesh::new(
        PrimitiveTopology::TriangleList,
        RenderAssetUsages::RENDER_WORLD,
    )
    .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, positions)
    .with_inserted_attribute(Mesh::ATTRIBUTE_COLOR, colors)
    .with_inserted_indices(Indices::U32(indices))
}

fn load_meshes(mut commands: Commands, mut meshes: ResMut<Assets<Mesh>>) {
    commands.insert_resource(BurstMeshes {
        light: meshes.add(light_mesh()),
        ring: meshes.add(
            Torus {
                major_radius: 1.0,
                minor_radius: RING_THICKNESS,
            }
            .mesh()
            .minor_resolution(6)
            .major_resolution(48),
        ),
        sheet: meshes.add(Rectangle::from_length(1.0)),
        shard: meshes.add(Cuboid::from_length(SHARD_SIZE)),
        puff: meshes.add(puff_mesh()),
        spark: meshes.add(Cuboid::from_size(SPARK_SIZE)),
        confetti: meshes.add(Cuboid::from_size(CONFETTI_SIZE)),
    });
}

/// Shows effects in the minigame being played. Give it a colour [`brighter`](super::lighting::brighter)
/// than white for it to glow.
#[derive(SystemParam)]
pub(crate) struct Bursts<'w, 's> {
    commands: Commands<'w, 's>,
    phase: Option<Res<'w, State<SessionPhase>>>,
    meshes: Option<Res<'w, BurstMeshes>>,
    materials: ResMut<'w, Assets<StandardMaterial>>,
    shared: ResMut<'w, EffectMaterials>,
}

impl Bursts<'_, '_> {
    /// A soft light at `at` that goes from the first `radius` to the second as it fades.
    pub(crate) fn light(&mut self, at: Vec3, color: Color, radius: (f32, f32), lasts: f32) {
        let Some(light) = self.meshes.as_ref().map(|meshes| meshes.light.clone()) else {
            return;
        };
        let scale = (Vec3::splat(radius.0), Vec3::splat(radius.1));
        self.fading(light, Transform::from_translation(at), scale, color, lasts);
    }

    /// A ring lying at `at` that spreads from the first `radius` to the second as it fades.
    pub(crate) fn ring(&mut self, at: Vec3, color: Color, radius: (f32, f32), lasts: f32) {
        let Some(ring) = self.meshes.as_ref().map(|meshes| meshes.ring.clone()) else {
            return;
        };
        let scale = (Vec3::splat(radius.0), Vec3::splat(radius.1));
        self.fading(ring, Transform::from_translation(at), scale, color, lasts);
    }

    /// A flash over a stretch of the table, `size` metres large, with its middle at `at`.
    pub(super) fn sheet(&mut self, at: Vec3, color: Color, size: Vec2, lasts: f32) {
        let Some(sheet) = self.meshes.as_ref().map(|meshes| meshes.sheet.clone()) else {
            return;
        };
        let place = Transform::from_translation(at).with_rotation(flat_on_table());
        let size = size.extend(1.0);
        self.fading(sheet, place, (size, size), color, lasts);
    }

    fn fading(
        &mut self,
        mesh: Handle<Mesh>,
        place: Transform,
        scale: (Vec3, Vec3),
        color: Color,
        lasts: f32,
    ) {
        let Some(phase) = &self.phase else {
            return;
        };
        let material = self.shared.fading(&mut self.materials, color, 1.0);
        self.commands.spawn((
            Fading {
                age: 0.0,
                lasts,
                scale,
                color,
            },
            Mesh3d(mesh),
            MeshMaterial3d(material),
            NotShadowCaster,
            place.with_scale(scale.0),
            DespawnOnExit(*phase.get()),
        ));
    }

    /// A short-lived dynamic [`PointLight`] at `at` that casts `color` across nearby surfaces and
    /// fades out over `lasts` seconds.
    pub(crate) fn flash_light(
        &mut self,
        at: Vec3,
        color: Color,
        intensity: f32,
        range: f32,
        lasts: f32,
    ) {
        let Some(phase) = &self.phase else {
            return;
        };
        spawn_flash_light(
            &mut self.commands,
            *phase.get(),
            at,
            color,
            intensity,
            range,
            lasts,
        );
    }

    /// Bits of `color` thrown from `at`.
    pub(crate) fn shards(&mut self, at: Vec3, color: Color, throw: Throw) {
        let (Some(phase), Some(meshes)) = (&self.phase, &self.meshes) else {
            return;
        };
        let material = self.shared.glowing(&mut self.materials, color);
        let towards = Vec3::new(throw.towards.x, 0.0, -throw.towards.y).normalize_or_zero();
        let mut rng = rand::rng();
        for _ in 0..throw.count {
            let out = Vec2::from_angle(rng.random_range(0.0..TAU));
            let way = Vec3::new(out.x, rng.random_range(0.5..1.4), out.y) * 0.75 + towards;
            self.commands.spawn((
                Shard {
                    age: 0.0,
                    lasts: throw.lasts * rng.random_range(0.6..1.0),
                    velocity: way * throw.speed * rng.random_range(0.25..0.75),
                    spin: Vec3::from_array([0; 3].map(|_| rng.random_range(-11.0..11.0))),
                },
                Mesh3d(meshes.shard.clone()),
                MeshMaterial3d(material.clone()),
                NotShadowCaster,
                Transform::from_translation(at),
                DespawnOnExit(*phase.get()),
            ));
        }
    }

    /// Soft camera-facing puffs of `color` (smoke, mist, snow clouds, dust) billowing from `at`.
    pub(crate) fn puffs(&mut self, at: Vec3, color: Color, burst: PuffBurst) {
        let (Some(phase), Some(meshes)) = (&self.phase, &self.meshes) else {
            return;
        };
        let material = self.shared.fading(&mut self.materials, color, 1.0);
        let mut rng = rand::rng();
        for _ in 0..burst.count {
            let angle = rng.random_range(0.0..TAU);
            let horiz = Vec2::from_angle(angle) * rng.random_range(0.35..1.0);
            let velocity = Vec3::new(
                horiz.x * burst.speed,
                burst.spread_y * rng.random_range(0.45..1.15),
                horiz.y * burst.speed,
            );
            let jitter = Vec3::new(
                rng.random_range(-0.12..0.12),
                rng.random_range(-0.06..0.08),
                rng.random_range(-0.12..0.12),
            );
            let scale_var = rng.random_range(0.8..1.2);
            let scale = (burst.scale.0 * scale_var, burst.scale.1 * scale_var);
            self.commands.spawn((
                Puff {
                    age: 0.0,
                    lasts: burst.lasts * rng.random_range(0.7..1.15),
                    velocity,
                    drag: burst.drag,
                    lift: burst.lift,
                    scale,
                    color,
                },
                Mesh3d(meshes.puff.clone()),
                MeshMaterial3d(material.clone()),
                NotShadowCaster,
                Transform::from_translation(at + jitter).with_scale(Vec3::splat(scale.0)),
                DespawnOnExit(*phase.get()),
            ));
        }
    }

    /// Fast directional glowing sparks spraying from `at`.
    pub(crate) fn sparks(&mut self, at: Vec3, color: Color, spray: SparkSpray) {
        let (Some(phase), Some(meshes)) = (&self.phase, &self.meshes) else {
            return;
        };
        let material = self.shared.glowing(&mut self.materials, color);
        let mut rng = rand::rng();
        for _ in 0..spray.count {
            let angle = rng.random_range(0.0..TAU);
            let dir = Vec3::new(angle.cos(), rng.random_range(0.25..1.25), angle.sin())
                .normalize_or(Vec3::Y);
            let velocity = dir * (spray.speed * rng.random_range(0.45..1.15));
            self.commands.spawn((
                Spark {
                    age: 0.0,
                    lasts: spray.lasts * rng.random_range(0.6..1.1),
                    velocity,
                    drag: 1.6,
                    gravity: spray.gravity,
                },
                Mesh3d(meshes.spark.clone()),
                MeshMaterial3d(material.clone()),
                NotShadowCaster,
                Transform::from_translation(at)
                    .with_rotation(Quat::from_rotation_arc(Vec3::X, dir)),
                DespawnOnExit(*phase.get()),
            ));
        }
    }

    /// Celebratory fluttering confetti launched upward from `at` in a fixed festive palette
    /// (optionally mixed with `accent`).
    pub(crate) fn confetti(&mut self, at: Vec3, count: usize, speed: f32, accent: Option<Color>) {
        let (Some(phase), Some(meshes)) = (&self.phase, &self.meshes) else {
            return;
        };
        let mut rng = rand::rng();
        for index in 0..count {
            let color = match accent {
                Some(accent) if index % 3 == 0 => accent,
                _ => CONFETTI_COLORS[index % CONFETTI_COLORS.len()],
            };
            let material = self.shared.lit(&mut self.materials, color, 0.55);
            let angle = rng.random_range(0.0..TAU);
            let radial = rng.random_range(0.25..1.0);
            let velocity = Vec3::new(
                angle.cos() * radial * speed * 0.72,
                rng.random_range(0.65..1.25) * speed,
                angle.sin() * radial * speed * 0.72,
            );
            let spin = Vec3::new(
                rng.random_range(-9.0..9.0),
                rng.random_range(-7.0..7.0),
                rng.random_range(-9.0..9.0),
            );
            self.commands.spawn((
                Confetti {
                    age: 0.0,
                    lasts: rng.random_range(1.15..1.75),
                    velocity,
                    spin,
                    flutter_phase: rng.random_range(0.0..TAU),
                    flutter_speed: rng.random_range(5.5..9.5),
                    flutter_amp: rng.random_range(0.45..1.15),
                },
                Mesh3d(meshes.confetti.clone()),
                MeshMaterial3d(material),
                NotShadowCaster,
                Transform::from_translation(at).with_rotation(Quat::from_euler(
                    EulerRot::XYZ,
                    rng.random_range(0.0..TAU),
                    rng.random_range(0.0..TAU),
                    rng.random_range(0.0..TAU),
                )),
                DespawnOnExit(*phase.get()),
            ));
        }
    }
}

/// Spawn a short-lived dynamic [`PointLight`] at `at` that casts `color` across nearby surfaces
/// and fades quadratically over `lasts` seconds, despawning automatically on completion or when
/// leaving `phase`.
pub(crate) fn spawn_flash_light(
    commands: &mut Commands,
    phase: SessionPhase,
    at: Vec3,
    color: Color,
    intensity: f32,
    range: f32,
    lasts: f32,
) {
    commands.spawn((
        FadingLight {
            age: 0.0,
            lasts,
            peak_intensity: intensity,
        },
        PointLight {
            color,
            intensity,
            range,
            shadow_maps_enabled: false,
            ..default()
        },
        Transform::from_translation(at),
        DespawnOnExit(phase),
    ));
}

fn animate_fading(
    time: Res<Time>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut shared: ResMut<EffectMaterials>,
    mut fading: Query<(
        Entity,
        &mut Fading,
        &mut Transform,
        &mut MeshMaterial3d<StandardMaterial>,
    )>,
    mut commands: Commands,
) {
    for (entity, mut fading, mut transform, mut material) in &mut fading {
        fading.age += time.delta_secs();
        let progress = fading.age / fading.lasts;
        if progress >= 1.0 {
            commands.entity(entity).despawn();
            continue;
        }
        // Fast, then slower.
        let changed = 1.0 - (1.0 - progress).powi(3);
        transform.scale = fading.scale.0.lerp(fading.scale.1, changed);
        let faded = shared.fading(&mut materials, fading.color, 1.0 - progress);
        material.set_if_neq(MeshMaterial3d(faded));
    }
}

fn animate_shards(
    time: Res<Time>,
    mut shards: Query<(Entity, &mut Shard, &mut Transform)>,
    mut commands: Commands,
) {
    let dt = time.delta_secs();
    for (entity, mut shard, mut transform) in &mut shards {
        shard.age += dt;
        if shard.age >= shard.lasts {
            commands.entity(entity).despawn();
            continue;
        }
        shard.velocity.y -= GRAVITY * dt;
        transform.translation += shard.velocity * dt;
        transform.rotate_local(Quat::from_scaled_axis(shard.spin * dt));
        transform.scale = Vec3::splat(1.0 - (shard.age / shard.lasts).powi(2));
    }
}

fn animate_fading_lights(
    time: Res<Time>,
    mut lights: Query<(Entity, &mut FadingLight, &mut PointLight)>,
    mut commands: Commands,
) {
    let dt = time.delta_secs();
    for (entity, mut fading, mut light) in &mut lights {
        fading.age += dt;
        let progress = fading.age / fading.lasts;
        if progress >= 1.0 {
            commands.entity(entity).despawn();
            continue;
        }
        light.intensity = fading.peak_intensity * (1.0 - progress).powi(2);
    }
}

fn animate_puffs(
    time: Res<Time>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut shared: ResMut<EffectMaterials>,
    mut puffs: Query<(
        Entity,
        &mut Puff,
        &mut Transform,
        &mut MeshMaterial3d<StandardMaterial>,
    )>,
    mut commands: Commands,
) {
    let dt = time.delta_secs();
    for (entity, mut puff, mut transform, mut material) in &mut puffs {
        puff.age += dt;
        let progress = puff.age / puff.lasts;
        if progress >= 1.0 {
            commands.entity(entity).despawn();
            continue;
        }
        let damp = (-puff.drag * dt).exp();
        puff.velocity *= damp;
        puff.velocity.y += puff.lift * dt;
        transform.translation += puff.velocity * dt;

        let eased = 1.0 - (1.0 - progress).powi(2);
        transform.scale = Vec3::splat(puff.scale.0.lerp(puff.scale.1, eased));
        let faded = shared.fading(&mut materials, puff.color, 1.0 - progress);
        material.set_if_neq(MeshMaterial3d(faded));
    }
}

fn billboard_puffs(
    cameras: Query<&GlobalTransform, With<GameplayCamera>>,
    mut puffs: Query<&mut Transform, With<Puff>>,
) {
    let Some(camera_tf) = cameras.iter().next() else {
        return;
    };
    let (_, cam_rot, _) = camera_tf.to_scale_rotation_translation();
    for mut transform in &mut puffs {
        transform.rotation = cam_rot;
    }
}

fn animate_sparks(
    time: Res<Time>,
    mut sparks: Query<(Entity, &mut Spark, &mut Transform)>,
    mut commands: Commands,
) {
    let dt = time.delta_secs();
    for (entity, mut spark, mut transform) in &mut sparks {
        spark.age += dt;
        let progress = spark.age / spark.lasts;
        if progress >= 1.0 {
            commands.entity(entity).despawn();
            continue;
        }
        let damp = (-spark.drag * dt).exp();
        spark.velocity *= damp;
        spark.velocity.y -= spark.gravity * dt;
        transform.translation += spark.velocity * dt;
        if let Some(dir) = spark.velocity.try_normalize() {
            transform.rotation = Quat::from_rotation_arc(Vec3::X, dir);
        }
        let fade = 1.0 - progress;
        let stretch = (spark.velocity.length() * 0.22).clamp(0.45, 1.8) * fade;
        transform.scale = Vec3::new(stretch, fade, fade);
    }
}

fn animate_confetti(
    time: Res<Time>,
    mut pieces: Query<(Entity, &mut Confetti, &mut Transform)>,
    mut commands: Commands,
) {
    let dt = time.delta_secs();
    for (entity, mut piece, mut transform) in &mut pieces {
        piece.age += dt;
        let progress = piece.age / piece.lasts;
        if progress >= 1.0 {
            commands.entity(entity).despawn();
            continue;
        }
        let damp = (-CONFETTI_DRAG * dt).exp();
        piece.velocity *= damp;
        piece.velocity.y -= CONFETTI_GRAVITY * dt;
        let phase = piece.flutter_phase + piece.age * piece.flutter_speed;
        let flutter = Vec3::new(phase.sin(), 0.0, (phase * 0.7).cos()) * piece.flutter_amp;
        transform.translation += (piece.velocity + flutter) * dt;
        transform.rotate_local(Quat::from_scaled_axis(piece.spin * dt));
        if progress > 0.75 {
            let shrink = 1.0 - (progress - 0.75) / 0.25;
            transform.scale = Vec3::splat(shrink.max(0.01));
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use bevy::ecs::system::RunSystemOnce;
    use bevy::prelude::*;

    use super::{
        BurstEffect, Bursts, Confetti, Fading, FadingLight, Puff, PuffBurst, Shard, Spark,
        SparkSpray, Throw, animate_confetti, animate_fading, animate_fading_lights, animate_puffs,
        animate_shards, animate_sparks, billboard_puffs, load_meshes,
    };
    use crate::camera::GameplayCamera;
    use crate::minigames::Minigame;
    use crate::minigames::effect_materials::EffectMaterials;
    use crate::session::SessionPhase;

    #[test]
    fn bursts_share_materials_and_clean_up_after_themselves() {
        let mut world = World::new();
        world.init_resource::<Assets<Mesh>>();
        world.init_resource::<Assets<StandardMaterial>>();
        world.init_resource::<EffectMaterials>();
        world.insert_resource(State::new(SessionPhase::Playing(Minigame::TwoPlayerPong)));
        world.init_resource::<Time>();
        world.run_system_once(load_meshes).unwrap();
        let burst = |mut bursts: Bursts| {
            for _ in 0..5 {
                bursts.light(Vec3::ZERO, Color::WHITE, (0.1, 0.5), 0.3);
                bursts.ring(Vec3::ZERO, Color::WHITE, (0.1, 0.5), 0.3);
                bursts.sheet(Vec3::ZERO, Color::WHITE, Vec2::ONE, 0.3);
            }
            bursts.flash_light(Vec3::ZERO, Color::WHITE, 50_000.0, 6.0, 0.3);
            let throw = Throw {
                count: 12,
                speed: 5.0,
                towards: Vec2::X,
                lasts: 0.5,
            };
            bursts.shards(Vec3::ZERO, Color::WHITE, throw);
        };
        world.run_system_once(burst).unwrap();
        assert_eq!(world.query::<&Fading>().iter(&world).count(), 15);
        assert_eq!(world.query::<&Shard>().iter(&world).count(), 12);
        assert_eq!(world.query::<&FadingLight>().iter(&world).count(), 1);
        assert_eq!(world.query::<&BurstEffect>().iter(&world).count(), 28);
        assert_eq!(world.resource::<Assets<StandardMaterial>>().len(), 2);

        for _ in 0..6 {
            world
                .resource_mut::<Time>()
                .advance_by(Duration::from_millis(100));
            world.run_system_once(animate_fading).unwrap();
            world.run_system_once(animate_shards).unwrap();
            world.run_system_once(animate_fading_lights).unwrap();
        }
        assert_eq!(world.query::<&Fading>().iter(&world).count(), 0);
        assert_eq!(world.query::<&Shard>().iter(&world).count(), 0);
        assert_eq!(world.query::<&FadingLight>().iter(&world).count(), 0);
        assert_eq!(world.query::<&BurstEffect>().iter(&world).count(), 0);
    }

    #[test]
    fn puffs_sparks_and_confetti_billboard_share_materials_and_despawn() {
        let mut world = World::new();
        world.init_resource::<Assets<Mesh>>();
        world.init_resource::<Assets<StandardMaterial>>();
        world.init_resource::<EffectMaterials>();
        world.insert_resource(State::new(SessionPhase::Board));
        world.init_resource::<Time>();
        world.run_system_once(load_meshes).unwrap();

        let cam_rot = Quat::from_euler(EulerRot::YXZ, 0.7, -0.4, 0.0);
        world.spawn((
            GameplayCamera,
            GlobalTransform::from(Transform::from_rotation(cam_rot)),
        ));

        let spawn = |mut bursts: Bursts| {
            bursts.puffs(
                Vec3::ZERO,
                Color::srgba(0.9, 0.95, 1.0, 0.7),
                PuffBurst {
                    count: 6,
                    speed: 2.0,
                    spread_y: 1.5,
                    drag: 2.5,
                    lift: 0.6,
                    scale: (0.2, 0.7),
                    lasts: 0.4,
                },
            );
            bursts.sparks(
                Vec3::ZERO,
                Color::linear_rgb(8.0, 4.0, 0.5),
                SparkSpray {
                    count: 10,
                    speed: 6.0,
                    gravity: 14.0,
                    lasts: 0.35,
                },
            );
            bursts.confetti(Vec3::ZERO, 24, 5.0, Some(Color::srgb(0.2, 0.9, 0.9)));
        };
        world.run_system_once(spawn).unwrap();
        assert_eq!(world.query::<&Puff>().iter(&world).count(), 6);
        assert_eq!(world.query::<&Spark>().iter(&world).count(), 10);
        assert_eq!(world.query::<&Confetti>().iter(&world).count(), 24);
        assert_eq!(world.query::<&BurstEffect>().iter(&world).count(), 40);
        // 1 puff + 1 spark + at most 7 confetti (6 palette + 1 accent) = <= 9 materials.
        assert!(world.resource::<Assets<StandardMaterial>>().len() <= 9);

        world.run_system_once(billboard_puffs).unwrap();
        for tf in world
            .query_filtered::<&Transform, With<Puff>>()
            .iter(&world)
        {
            assert!(tf.rotation.angle_between(cam_rot) < 1e-4);
        }

        for _ in 0..25 {
            world
                .resource_mut::<Time>()
                .advance_by(Duration::from_millis(100));
            world.run_system_once(animate_puffs).unwrap();
            world.run_system_once(animate_sparks).unwrap();
            world.run_system_once(animate_confetti).unwrap();
        }
        assert_eq!(world.query::<&Puff>().iter(&world).count(), 0);
        assert_eq!(world.query::<&Spark>().iter(&world).count(), 0);
        assert_eq!(world.query::<&Confetti>().iter(&world).count(), 0);
        assert_eq!(world.query::<&BurstEffect>().iter(&world).count(), 0);
    }
}
