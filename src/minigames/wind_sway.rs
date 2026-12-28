//! Vertex-shader wind sway built on [`ExtendedMaterial`].
//!
//! Displaces tree crowns, baked slope pines, and hanging cloth banners gently in world XZ using a
//! world-space phase so nearby props sway organically out of sync, while keeping full PBR lighting,
//! shadows, and deferred prepass in sync.

use bevy::pbr::{ExtendedMaterial, MaterialExtension};
use bevy::prelude::*;
use bevy::render::render_resource::AsBindGroup;
use bevy::shader::ShaderRef;

use super::impact::unfrozen;
use crate::display::DisplaySettings;

/// Path under `assets/` for the forward [`WindSway`] WESL vertex shader.
pub const VERTEX_SHADER_PATH: &str = "shaders/wind_sway.wesl";
/// Path under `assets/` for the prepass/shadow/deferred [`WindSway`] WESL vertex shader.
pub const PREPASS_VERTEX_SHADER_PATH: &str = "shaders/wind_sway_prepass.wesl";

/// Wrap wind shader time every hour so floating-point precision stays crisp over long sessions.
const TIME_WRAP_SECS: f32 = 3600.0;

/// [`StandardMaterial`] extended with procedural vertex-shader wind sway.
pub type WindSwayMaterial = ExtendedMaterial<StandardMaterial, WindSway>;

/// Uniform parameters for [`WindSwayMaterial`].
#[derive(Asset, AsBindGroup, Reflect, Debug, Clone, Copy, PartialEq)]
pub struct WindSway {
    /// `x`: elapsed time (seconds), `y`: sway amplitude (metres), `z`: frequency (rad/s),
    /// `w`: height pin mode (`> 0` pins base `y <= 0` for trees; `< 0` pins top `y >= 0` for
    /// hanging banners; `0.0` applies uniform subtle sway for world-baked meshes).
    #[uniform(100)]
    pub params: Vec4,
}

impl WindSway {
    /// Construct a custom wind preset.
    pub const fn new(amplitude: f32, frequency: f32, pin_scale: f32) -> Self {
        Self {
            params: Vec4::new(0.0, amplitude, frequency, pin_scale),
        }
    }

    /// Subtle uniform sway for world-baked Skiing pines and gate flags.
    pub const fn pine() -> Self {
        Self::new(0.085, 1.75, 0.0)
    }

    /// Base-pinned gentle crown sway for Party Board and Racing trees.
    pub const fn tree() -> Self {
        Self::new(0.075, 1.6, 0.55)
    }

    /// Top-pinned cloth ripple for Medieval Melee wall banners.
    pub const fn banner() -> Self {
        Self::new(0.095, 2.3, -0.65)
    }
}

impl MaterialExtension for WindSway {
    fn vertex_shader() -> ShaderRef {
        VERTEX_SHADER_PATH.into()
    }

    fn prepass_vertex_shader() -> ShaderRef {
        PREPASS_VERTEX_SHADER_PATH.into()
    }
}

/// Marker placed alongside [`WorldAssetRoot`] so [`WindSwayPlugin`] wraps every spawned descendant
/// `StandardMaterial` into a [`WindSwayMaterial`] once the `.glb` scene finishes spawning.
#[derive(Component, Debug, Clone, Copy)]
pub struct WindSwayTarget(pub WindSway);

/// Registers [`WindSwayMaterial`], advances wind time, and upgrades [`WindSwayTarget`] scenes.
pub struct WindSwayPlugin;

impl Plugin for WindSwayPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(MaterialPlugin::<WindSwayMaterial>::default());
        app.add_systems(
            Update,
            (
                attach_wind_sway_to_scenes,
                advance_wind_time.run_if(unfrozen),
                remake_materials,
            ),
        );
    }
}

fn attach_wind_sway_to_scenes(
    targets: Query<(Entity, &WindSwayTarget)>,
    children: Query<&Children>,
    mesh_mats: Query<&MeshMaterial3d<StandardMaterial>, With<Mesh3d>>,
    std_materials: Option<Res<Assets<StandardMaterial>>>,
    mut wind_materials: Option<ResMut<Assets<WindSwayMaterial>>>,
    mut commands: Commands,
) {
    let (Some(std_materials), Some(wind_materials)) =
        (std_materials.as_deref(), wind_materials.as_deref_mut())
    else {
        return;
    };
    for (root, target) in &targets {
        let mut stack = vec![root];
        let mut found_any = false;
        while let Some(entity) = stack.pop() {
            if let Ok(mat_handle) = mesh_mats.get(entity)
                && let Some(base) = std_materials.get(&mat_handle.0)
            {
                let wrapped = wind_materials.add(WindSwayMaterial {
                    base: base.clone(),
                    extension: target.0,
                });
                commands
                    .entity(entity)
                    .remove::<MeshMaterial3d<StandardMaterial>>()
                    .insert(MeshMaterial3d(wrapped));
                found_any = true;
            }
            if let Ok(kids) = children.get(entity) {
                stack.extend(kids.iter());
            }
        }
        if found_any {
            commands.entity(root).remove::<WindSwayTarget>();
        }
    }
}

fn advance_wind_time(time: Option<Res<Time>>, materials: Option<ResMut<Assets<WindSwayMaterial>>>) {
    let dt = time.map_or(0.0, |t| t.delta_secs());
    if dt <= 0.0 {
        return;
    }
    let Some(mut materials) = materials else {
        return;
    };
    for (_, material) in materials.iter_mut() {
        material.extension.params.x = (material.extension.params.x + dt) % TIME_WRAP_SECS;
    }
}

/// Rebuild [`WindSwayMaterial`] instances when [`DisplaySettings::high_quality`] flips between
/// forward and deferred rendering mid-game.
fn remake_materials(
    display: Option<Res<DisplaySettings>>,
    materials: Option<ResMut<Assets<WindSwayMaterial>>>,
    mut made_for: Local<Option<bool>>,
) {
    let wanted = display
        .map(|display| *display)
        .unwrap_or_default()
        .high_quality;
    let changed = made_for
        .replace(wanted)
        .is_some_and(|before| before != wanted);
    if changed && let Some(mut materials) = materials {
        for _ in materials.iter_mut() {}
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use bevy::prelude::*;

    use super::{
        PREPASS_VERTEX_SHADER_PATH, VERTEX_SHADER_PATH, WindSway, WindSwayMaterial, WindSwayTarget,
        advance_wind_time, attach_wind_sway_to_scenes,
    };
    use crate::minigames::gltf_models::asset_exists;

    #[test]
    fn wind_shaders_exist_and_presets_are_valid() {
        assert!(asset_exists(VERTEX_SHADER_PATH));
        assert!(asset_exists(PREPASS_VERTEX_SHADER_PATH));
        for preset in [WindSway::pine(), WindSway::tree(), WindSway::banner()] {
            assert!(preset.params.y > 0.0 && preset.params.y < 0.3);
            assert!(preset.params.z > 0.0);
        }
        assert!(WindSway::tree().params.w > 0.0);
        assert!(WindSway::banner().params.w < 0.0);
    }

    #[test]
    fn wind_target_wraps_descendant_materials_and_advances_time() {
        let mut app = App::new();
        app.init_resource::<Time>();
        app.init_resource::<Assets<StandardMaterial>>();
        app.init_resource::<Assets<WindSwayMaterial>>();
        app.add_systems(
            Update,
            (attach_wind_sway_to_scenes, advance_wind_time).chain(),
        );

        let base_mat = app
            .world_mut()
            .resource_mut::<Assets<StandardMaterial>>()
            .add(StandardMaterial::default());
        let root = app.world_mut().spawn(WindSwayTarget(WindSway::tree())).id();
        let child = app
            .world_mut()
            .spawn((Mesh3d::default(), MeshMaterial3d(base_mat), ChildOf(root)))
            .id();

        app.world_mut()
            .resource_mut::<Time>()
            .advance_by(Duration::from_secs_f32(0.4));
        app.update();

        assert!(app.world().get::<WindSwayTarget>(root).is_none());
        assert!(
            app.world()
                .get::<MeshMaterial3d<StandardMaterial>>(child)
                .is_none()
        );
        let handle = app
            .world()
            .get::<MeshMaterial3d<WindSwayMaterial>>(child)
            .expect("child should be upgraded to WindSwayMaterial");
        let mat = app
            .world()
            .resource::<Assets<WindSwayMaterial>>()
            .get(&handle.0)
            .unwrap();
        assert!((mat.extension.params.x - 0.4).abs() < 1e-5);
    }
}
