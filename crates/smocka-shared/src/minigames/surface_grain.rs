//! Procedural world-space surface grain built on [`ExtendedMaterial`].
//!
//! Adds subtle albedo and roughness breakup to flat stone, wall, and sand surfaces while keeping
//! full PBR lighting, shadows, and `Surroundings` reflections
//! in both forward and deferred rendering.

use bevy::pbr::{ExtendedMaterial, MaterialExtension};
use bevy::prelude::*;
use bevy::render::render_resource::AsBindGroup;
use bevy::shader::ShaderRef;

use crate::display::DisplaySettings;

/// Path under `assets/` for the shared [`SurfaceGrain`] WESL fragment shader.
pub const SHADER_ASSET_PATH: &str = "shaders/surface_grain.wesl";

/// [`StandardMaterial`] extended with procedural world-space [`SurfaceGrain`].
pub type SurfaceGrainMaterial = ExtendedMaterial<StandardMaterial, SurfaceGrain>;

/// Subtle world-space gradient noise parameters extending [`StandardMaterial`].
#[derive(Asset, AsBindGroup, Reflect, Debug, Clone, Copy, PartialEq)]
pub struct SurfaceGrain {
    /// `x`: world-space frequency, `y`: albedo variation, `z`: roughness variation, `w`: optional
    /// high-frequency micro-sparkle strength (for snow/ice).
    #[uniform(100)]
    pub params: Vec4,
}

impl SurfaceGrain {
    pub const fn new(scale: f32, color_strength: f32, roughness_strength: f32) -> Self {
        Self {
            params: Vec4::new(scale, color_strength, roughness_strength, 0.0),
        }
    }

    pub fn with_sparkle(mut self, sparkle: f32) -> Self {
        self.params.w = sparkle;
        self
    }

    pub const fn stone() -> Self {
        Self::new(1.6, 0.08, 0.08)
    }

    pub const fn wall() -> Self {
        Self::new(1.2, 0.10, 0.09)
    }

    pub const fn sand() -> Self {
        Self::new(2.8, 0.07, 0.06)
    }

    pub const fn turf() -> Self {
        Self::new(2.2, 0.06, 0.08)
    }

    pub const fn snow() -> Self {
        Self {
            params: Vec4::new(1.4, 0.04, 0.07, 0.55),
        }
    }

    pub const fn clay() -> Self {
        Self::new(2.4, 0.07, 0.08)
    }

    pub const fn grass() -> Self {
        Self::new(1.5, 0.07, 0.09)
    }
}

impl MaterialExtension for SurfaceGrain {
    fn fragment_shader() -> ShaderRef {
        SHADER_ASSET_PATH.into()
    }

    fn deferred_fragment_shader() -> ShaderRef {
        SHADER_ASSET_PATH.into()
    }
}

/// Registers [`SurfaceGrainMaterial`] for forward and deferred 3D rendering.
pub struct SurfaceGrainPlugin;

impl Plugin for SurfaceGrainPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(MaterialPlugin::<SurfaceGrainMaterial>::default());
        app.add_systems(Update, remake_materials);
    }
}

/// Rebuild [`SurfaceGrainMaterial`] instances when [`DisplaySettings::high_quality`] flips
/// between forward and deferred rendering mid-game.
fn remake_materials(
    display: Option<Res<DisplaySettings>>,
    materials: Option<ResMut<Assets<SurfaceGrainMaterial>>>,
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
    use super::{SHADER_ASSET_PATH, SurfaceGrain};
    use crate::minigames::gltf_models::asset_exists;

    #[test]
    fn surface_grain_shader_exists_and_presets_are_valid() {
        assert!(asset_exists(SHADER_ASSET_PATH));
        for preset in [
            SurfaceGrain::stone(),
            SurfaceGrain::wall(),
            SurfaceGrain::sand(),
            SurfaceGrain::turf(),
            SurfaceGrain::snow(),
            SurfaceGrain::clay(),
            SurfaceGrain::grass(),
        ] {
            assert!(preset.params.x > 0.0);
            assert!(preset.params.y > 0.0 && preset.params.y < 0.25);
            assert!(preset.params.z > 0.0 && preset.params.z < 0.25);
            assert!(preset.params.w >= 0.0 && preset.params.w <= 1.0);
        }
        assert!(SurfaceGrain::snow().params.w > 0.0);
    }
}
