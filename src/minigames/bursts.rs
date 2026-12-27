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
use crate::session::SessionPhase;

const GRAVITY: f32 = 14.0;
const SHARD_SIZE: f32 = 0.075;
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

/// Animates what [`Bursts`] shows.
pub(super) struct BurstsPlugin;

impl Plugin for BurstsPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Startup, load_meshes);
        app.add_systems(
            Update,
            (animate_fading, animate_shards, animate_fading_lights)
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

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use bevy::ecs::system::RunSystemOnce;
    use bevy::prelude::*;

    use super::{
        BurstEffect, Bursts, Fading, FadingLight, Shard, Throw, animate_fading,
        animate_fading_lights, animate_shards, load_meshes,
    };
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
}
