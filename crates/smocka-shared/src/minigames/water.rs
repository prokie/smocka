//! Animated stylized water shader built on [`ExtendedMaterial`].
//!
//! Adds dual-scrolling procedural ripples, wave-crest foam wisps, and Fresnel sheen to
//! [`StandardMaterial`] while keeping full PBR lighting, shadows, and `Surroundings` reflections
//! in both forward and deferred rendering.

use bevy::pbr::{ExtendedMaterial, MaterialExtension};
use bevy::prelude::*;
use bevy::render::render_resource::AsBindGroup;
use bevy::shader::ShaderRef;

use super::impact::unfrozen;
use crate::display::DisplaySettings;

/// Path under `assets/` for the shared [`StylizedWater`] WESL fragment shader.
pub const SHADER_ASSET_PATH: &str = "shaders/stylized_water.wesl";

/// Wrap water shader time every hour so floating-point precision stays crisp over long sessions.
const TIME_WRAP_SECS: f32 = 3600.0;

/// [`StandardMaterial`] extended with animated stylized water ripples and foam.
pub type StylizedWaterMaterial = ExtendedMaterial<StandardMaterial, StylizedWater>;

/// Uniform parameters for [`StylizedWaterMaterial`].
#[derive(Asset, AsBindGroup, Reflect, Debug, Clone, Copy, PartialEq)]
pub struct StylizedWater {
    /// `x`: elapsed time (seconds), `y`: spatial wave scale, `z`: wave speed, `w`: foam/Fresnel
    /// strength.
    #[uniform(100)]
    pub params: Vec4,
    /// Linear RGBA deep trough colour.
    #[uniform(101)]
    pub deep_color: Vec4,
    /// Linear RGBA wave-crest foam and highlight colour.
    #[uniform(102)]
    pub foam_color: Vec4,
}

impl StylizedWater {
    /// Deep ocean preset for the Party Board island's surrounding sea.
    pub fn ocean() -> Self {
        Self::new(
            0.22,
            0.55,
            0.55,
            Color::srgb(0.03, 0.11, 0.24),
            Color::srgb(0.56, 0.86, 0.98),
        )
    }

    /// Bright translucent pond/hazard preset for Adventure Minigolf water traps.
    pub fn pond() -> Self {
        Self::new(
            0.75,
            0.95,
            0.65,
            Color::srgb(0.06, 0.34, 0.56),
            Color::srgb(0.76, 0.95, 1.0),
        )
    }

    /// Construct a custom water preset from sRGB `deep` and `foam` colours.
    pub fn new(scale: f32, speed: f32, foam_strength: f32, deep: Color, foam: Color) -> Self {
        Self {
            params: Vec4::new(0.0, scale, speed, foam_strength),
            deep_color: Vec4::from_array(deep.to_linear().to_f32_array()),
            foam_color: Vec4::from_array(foam.to_linear().to_f32_array()),
        }
    }
}

impl MaterialExtension for StylizedWater {
    fn fragment_shader() -> ShaderRef {
        SHADER_ASSET_PATH.into()
    }

    fn deferred_fragment_shader() -> ShaderRef {
        SHADER_ASSET_PATH.into()
    }
}

/// Registers [`StylizedWaterMaterial`] and advances its ripple animation time each frame.
pub struct WaterPlugin;

impl Plugin for WaterPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(MaterialPlugin::<StylizedWaterMaterial>::default());
        app.add_systems(
            Update,
            (advance_water_time.run_if(unfrozen), remake_materials),
        );
    }
}

fn advance_water_time(
    time: Option<Res<Time>>,
    materials: Option<ResMut<Assets<StylizedWaterMaterial>>>,
) {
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

/// Rebuild [`StylizedWaterMaterial`] instances when [`DisplaySettings::high_quality`] flips
/// between forward and deferred rendering mid-game.
fn remake_materials(
    display: Option<Res<DisplaySettings>>,
    materials: Option<ResMut<Assets<StylizedWaterMaterial>>>,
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

    use super::{SHADER_ASSET_PATH, StylizedWater, StylizedWaterMaterial, advance_water_time};
    use crate::minigames::gltf_models::asset_exists;

    #[test]
    fn water_shader_exists_and_presets_are_valid() {
        assert!(asset_exists(SHADER_ASSET_PATH));
        for preset in [StylizedWater::ocean(), StylizedWater::pond()] {
            assert!(preset.params.y > 0.0);
            assert!(preset.params.z > 0.0);
            assert!(preset.params.w > 0.0 && preset.params.w <= 1.0);
        }
    }

    #[test]
    fn water_time_advances_every_frame() {
        let mut app = App::new();
        app.init_resource::<Time>();
        app.init_resource::<Assets<StylizedWaterMaterial>>();
        app.add_systems(Update, advance_water_time);

        let handle = app
            .world_mut()
            .resource_mut::<Assets<StylizedWaterMaterial>>()
            .add(StylizedWaterMaterial {
                base: StandardMaterial::default(),
                extension: StylizedWater::ocean(),
            });

        app.world_mut()
            .resource_mut::<Time>()
            .advance_by(Duration::from_secs_f32(0.5));
        app.update();

        let mat = app
            .world()
            .resource::<Assets<StylizedWaterMaterial>>()
            .get(&handle)
            .unwrap();
        assert!((mat.extension.params.x - 0.5).abs() < 1e-5);
    }
}
