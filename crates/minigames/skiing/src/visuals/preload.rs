//! One of each kind of thing skiing draws, to have the shaders made before it starts (see
//! [`shader_preload`](smocka_shared::minigames::shader_preload)). What's missing here still gets
//! drawn, but only appears some time after skiing has started.

use bevy::camera::visibility::NoFrustumCulling;
use bevy::light::NotShadowCaster;
use bevy::prelude::*;
use rand::SeedableRng;
use rand::rngs::StdRng;

use super::effects::SnowAssets;
use super::{avalanche, camera, scenery, skier_model, tracks};
use crate::config::{Obstacles, RunLength};
use crate::slope::{Course, Slope};
use smocka_shared::camera::preload_camera_3d;
use smocka_shared::minigames::bursts::puff_mesh;
use smocka_shared::minigames::effect_materials::EffectMaterials;
use smocka_shared::minigames::model::Model;
use smocka_shared::minigames::surface_grain::SurfaceGrainMaterial;
use smocka_shared::minigames::wind_sway::WindSwayMaterial;

#[allow(clippy::too_many_arguments)]
pub(super) fn one_of_each(
    In(root): In<Entity>,
    assets: Res<AssetServer>,
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut grain_materials: ResMut<Assets<SurfaceGrainMaterial>>,
    mut wind_materials: ResMut<Assets<WindSwayMaterial>>,
    mut effects: ResMut<EffectMaterials>,
) {
    let part_of_scene = (ChildOf(root), NoFrustumCulling);
    commands.spawn((
        ChildOf(root),
        preload_camera_3d(),
        camera::look(),
        Transform::from_xyz(0.0, 2.0, 5.0).looking_at(Vec3::Y, Vec3::Y),
    ));
    commands.spawn((ChildOf(root), scenery::sun()));
    commands.spawn((ChildOf(root), scenery::light_from_opposite()));

    let course = Course::new(Slope {
        seed: 0,
        length: RunLength::Short,
        obstacles: Obstacles::Few,
        avalanche: false,
    });
    let mut rng = StdRng::seed_from_u64(0);
    let snow = meshes.add(scenery::snow_mesh(
        &course,
        0.0..4.0,
        &[-1.0, 1.0],
        &mut rng,
    ));
    for material in [scenery::groomed_snow(None), scenery::deep_snow(None)] {
        commands.spawn((
            part_of_scene.clone(),
            Mesh3d(snow.clone()),
            MeshMaterial3d(grain_materials.add(material)),
        ));
    }

    let mut model = Model::default();
    model.add(Cuboid::from_length(0.5), Color::WHITE, Transform::default());
    let model = meshes.add(model.build());
    commands.spawn((
        part_of_scene.clone(),
        Mesh3d(model.clone()),
        MeshMaterial3d(wind_materials.add(scenery::swaying())),
    ));
    commands.spawn((
        part_of_scene.clone(),
        Mesh3d(model.clone()),
        MeshMaterial3d(materials.add(scenery::painted())),
    ));
    let glowing = effects.glowing(&mut materials, Color::WHITE);
    for material in [
        materials.add(scenery::sky()),
        materials.add(tracks::track_material()),
        glowing,
    ] {
        commands.spawn((
            part_of_scene.clone(),
            Mesh3d(model.clone()),
            MeshMaterial3d(material),
            NotShadowCaster,
        ));
    }

    let ball = meshes.add(avalanche::ball());
    commands.spawn((
        part_of_scene.clone(),
        Mesh3d(ball.clone()),
        MeshMaterial3d(materials.add(avalanche::ball_material())),
    ));
    let snow = SnowAssets::new(&mut meshes, &mut materials, &mut effects);
    let landing = effects.fading(&mut materials, Color::WHITE, 1.0);
    for (mesh, material) in [
        (ball, materials.add(avalanche::cloud_material())),
        (snow.puff, snow.puff_material),
        (snow.flake, snow.flake_material),
        (meshes.add(puff_mesh()), landing),
    ] {
        commands.spawn((
            part_of_scene.clone(),
            Mesh3d(mesh),
            MeshMaterial3d(material),
            NotShadowCaster,
        ));
    }

    let skier = skier_model::spawn_parts(
        &mut commands,
        &assets,
        &mut meshes,
        &mut materials,
        Color::WHITE,
    );
    commands.entity(skier.body).insert(ChildOf(root));
}
