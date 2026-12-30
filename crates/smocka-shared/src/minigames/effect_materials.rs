//! Materials for every 3D minigame's short-lived effects: puffs that fade, and bits that fly off.
//!
//! Everything that looks the same shares one, so a burst of effects is drawn together and makes
//! no new materials. A puff fades by moving on to the next of a few materials, each fainter than
//! the last (see [`EffectMaterials::fading`]), instead of changing one of its own every frame.

use std::collections::HashMap;

use bevy::prelude::*;

/// How many materials a puff goes through as it fades. They only last a fraction of a second, so
/// the steps don't show.
const FADE_STEPS: u8 = 8;

/// The materials made so far. There are only as many as there are colours to show, times
/// `FADE_STEPS` for those that fade, so they're kept for the next round.
#[derive(Resource, Debug, Default)]
pub struct EffectMaterials(HashMap<Look, Handle<StandardMaterial>>);

/// What tells one material from another. A colour is the bits of its linear red, green, blue and
/// alpha, and so is a share, as floats can't be looked up.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Look {
    /// See-through, at a step from 1 (nearly gone) to [`FADE_STEPS`].
    Fading([u32; 4], u8),
    Glowing([u32; 4]),
    Guide([u32; 4]),
    /// With the share of its colour it keeps in the shade.
    Lit([u32; 4], u32),
}

fn bits(color: Color) -> [u32; 4] {
    color.to_linear().to_f32_array().map(f32::to_bits)
}

impl EffectMaterials {
    /// For a puff of `color` with `left` (from 1 to 0) of its time left: fainter the less that is,
    /// whatever the light.
    pub fn fading(
        &mut self,
        materials: &mut Assets<StandardMaterial>,
        color: Color,
        left: f32,
    ) -> Handle<StandardMaterial> {
        let step = (left * f32::from(FADE_STEPS))
            .ceil()
            .clamp(1.0, f32::from(FADE_STEPS)) as u8;
        self.get(materials, Look::Fading(bits(color), step), || {
            // Halfway through the step.
            let strength = (f32::from(step) - 0.5) / f32::from(FADE_STEPS);
            StandardMaterial {
                base_color: color.with_alpha(color.alpha() * strength),
                unlit: true,
                alpha_mode: AlphaMode::Blend,
                ..default()
            }
        })
    }

    /// For bits that are `color` whatever the light.
    pub fn glowing(
        &mut self,
        materials: &mut Assets<StandardMaterial>,
        color: Color,
    ) -> Handle<StandardMaterial> {
        self.get(materials, Look::Glowing(bits(color)), || StandardMaterial {
            base_color: color,
            unlit: true,
            ..default()
        })
    }

    /// For marks that aren't really there, like where a shot will go: `color` whatever the light, and
    /// without any shadow.
    ///
    /// [`NotShadowCaster`](bevy::light::NotShadowCaster) only keeps something out of the shadow
    /// maps. The contact shadows and ambient occlusion of
    /// [`DisplaySettings::high_quality`](crate::display::DisplaySettings::high_quality) are made from
    /// the depth of everything solid, so this counts as see-through to stay out of that. What else is
    /// see-through and lies under it needs a negative [`StandardMaterial::depth_bias`], or it may be
    /// drawn over it.
    pub fn guide(
        &mut self,
        materials: &mut Assets<StandardMaterial>,
        color: Color,
    ) -> Handle<StandardMaterial> {
        self.get(materials, Look::Guide(bits(color)), || StandardMaterial {
            base_color: color,
            unlit: true,
            alpha_mode: AlphaMode::Blend,
            ..default()
        })
    }

    /// For bits of `color` in the minigame's own light, which keep at least `shine` (from 0 to 1)
    /// of it in the shade, where they'd be hard to see.
    pub fn lit(
        &mut self,
        materials: &mut Assets<StandardMaterial>,
        color: Color,
        shine: f32,
    ) -> Handle<StandardMaterial> {
        let look = Look::Lit(bits(color), shine.to_bits());
        self.get(materials, look, || StandardMaterial {
            base_color: color,
            emissive: color.to_linear() * shine,
            ..default()
        })
    }

    /// Number of cached effect materials currently retained.
    pub fn len(&self) -> usize {
        self.0.len()
    }

    /// Whether no effect materials have been cached yet.
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    fn get(
        &mut self,
        materials: &mut Assets<StandardMaterial>,
        look: Look,
        make: impl FnOnce() -> StandardMaterial,
    ) -> Handle<StandardMaterial> {
        self.0
            .entry(look)
            .or_insert_with(|| materials.add(make()))
            .clone()
    }
}

#[cfg(test)]
mod tests {
    use bevy::prelude::*;

    use super::{EffectMaterials, FADE_STEPS};

    const SMOKE: Color = Color::srgba(0.5, 0.5, 0.5, 0.8);

    #[test]
    fn effects_that_look_the_same_share_a_material() {
        let mut materials = Assets::<StandardMaterial>::default();
        let mut effects = EffectMaterials::default();
        let puff = effects.fading(&mut materials, SMOKE, 1.0);
        assert_eq!(effects.fading(&mut materials, SMOKE, 0.99), puff);
        assert_ne!(effects.fading(&mut materials, Color::WHITE, 1.0), puff);
        assert_ne!(effects.glowing(&mut materials, SMOKE), puff);
        let bit = effects.lit(&mut materials, SMOKE, 0.0);
        assert_ne!(effects.glowing(&mut materials, SMOKE), bit);
        assert_ne!(effects.lit(&mut materials, SMOKE, 0.5), bit);
        assert_eq!(effects.lit(&mut materials, SMOKE, 0.0), bit);
        assert_eq!(materials.len(), 5);
    }

    #[test]
    fn guides_stay_out_of_the_depth_that_contact_shadows_are_made_from() {
        let mut materials = Assets::<StandardMaterial>::default();
        let mut effects = EffectMaterials::default();
        let guide = effects.guide(&mut materials, Color::WHITE);
        assert_eq!(effects.guide(&mut materials, Color::WHITE), guide);
        assert_ne!(effects.glowing(&mut materials, Color::WHITE), guide);

        let guide = materials.get(&guide).unwrap();
        assert_eq!(guide.alpha_mode, AlphaMode::Blend);
        assert_eq!(guide.base_color, Color::WHITE, "as bright as a solid one");
    }

    #[test]
    fn a_puff_fades_through_a_few_materials_and_the_next_one_reuses_them() {
        let mut materials = Assets::<StandardMaterial>::default();
        let mut effects = EffectMaterials::default();
        for _puff in 0..3 {
            let mut last = SMOKE.alpha();
            for frame in 0..=60 {
                let left = 1.0 - frame as f32 / 60.0;
                let material = effects.fading(&mut materials, SMOKE, left);
                let alpha = materials.get(&material).unwrap().base_color.alpha();
                assert!(alpha <= last && alpha > 0.0, "{alpha} after {last}");
                last = alpha;
            }
            assert!(last < 0.1 * SMOKE.alpha());
        }
        assert_eq!(materials.len(), usize::from(FADE_STEPS));
    }
}
