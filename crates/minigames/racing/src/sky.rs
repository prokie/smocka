//! Racing's sky, drifting cumulus clouds, and distant countryside horizon, powered by
//! [`smocka_shared::minigames::sky::SkyDome`].

use bevy::prelude::*;

use smocka_shared::minigames::sky::{HorizonLayer, SkyClouds, SkyDome};
use smocka_shared::minigames::surroundings::Surroundings;

/// How bright the unlit sky dome, clouds, and distant ridges are to compensate for tonemapping.
const SKY_BRIGHTNESS: f32 = 1.48;

/// Vibrant summer azure overhead transitioning swiftly into crisp sunlit sky blue at the horizon.
pub(super) const ZENITH: Color = Color::srgb(0.06, 0.30, 0.80);
const MID_SKY: Color = Color::srgb(0.11, 0.48, 0.92);
pub(super) const HORIZON: Color = Color::srgb(0.50, 0.78, 0.98);
/// Fallback camera clear colour matching the mid-sky before the dome draws.
pub(super) const CLEAR_SKY_COLOR: Color = Color::srgb(0.20, 0.56, 0.94);

/// Direction toward the afternoon sun (ahead and to the right of the starting straight, ~16° up).
pub(super) const SUN_FROM: Vec3 = Vec3::new(34.0, 10.2, 11.0);
pub(super) const SUN_COLOR: Color = Color::srgb(1.0, 0.95, 0.84);
const SUN_WARM_GLOW: Color = Color::srgb(1.0, 0.90, 0.68);
const CLOUD_TOP: Color = Color::srgb(1.0, 1.0, 0.99);
const CLOUD_SHADE: Color = Color::srgb(0.62, 0.76, 0.95);

const NEAR_HILL_GREEN: Color = Color::srgb(0.22, 0.58, 0.24);
const NEAR_HILL_SHADE: Color = Color::srgb(0.13, 0.38, 0.24);
const FAR_PEAK_COLOR: Color = Color::srgb(0.28, 0.48, 0.70);
const FAR_PEAK_SHADE: Color = Color::srgb(0.20, 0.34, 0.56);

/// Distance range over which the meadow and distant scenery fade into the horizon haze.
pub(super) const HAZE_RANGE: (f32, f32) = (44.0, 165.0);

/// What glossy car paint reflects: vibrant azure sky, sunlit horizon, green hills, and meadow.
pub(super) const SURROUNDINGS: Surroundings = Surroundings {
    sky: ZENITH,
    horizon: HORIZON,
    walls: Color::srgb(0.26, 0.50, 0.28),
    ground: Color::srgb(0.36, 0.58, 0.34),
    wall_height: 0.12,
    sun_glow: Color::linear_rgb(1.8, 1.55, 1.25),
    toward_sun: SUN_FROM,
};

const HORIZON_LAYERS: &[HorizonLayer] = &[
    HorizonLayer {
        distance: 415.0,
        max_height: 70.0,
        feet_y: -18.0,
        lit_color: FAR_PEAK_COLOR,
        shade_color: FAR_PEAK_SHADE,
        haziness: 0.34,
        sharp_peaks: true,
    },
    HorizonLayer {
        distance: 265.0,
        max_height: 25.0,
        feet_y: -10.0,
        lit_color: NEAR_HILL_GREEN,
        shade_color: NEAR_HILL_SHADE,
        haziness: 0.14,
        sharp_peaks: false,
    },
];

/// Procedural summer sky dome, distant hills/mountains, and slowly orbiting cumulus clouds.
pub(super) const SKY_DOME: SkyDome = SkyDome {
    zenith: ZENITH,
    mid_sky: MID_SKY,
    horizon: HORIZON,
    ground: Color::srgb(0.26, 0.50, 0.28),
    sun_color: SUN_WARM_GLOW,
    toward_sun: SUN_FROM,
    brightness: SKY_BRIGHTNESS,
    horizon_seed: 0x5241_4345_0001,
    horizon_layers: HORIZON_LAYERS,
    clouds: Some(SkyClouds {
        count: 34,
        distance: (285.0, 370.0),
        elevation: (0.125, 0.33),
        top_color: CLOUD_TOP,
        shade_color: CLOUD_SHADE,
        drift_rad_per_sec: 0.0045,
        seed: 0x5241_4345_0002,
    }),
};

/// [`DistanceFog`] configured to blend the outer meadow seamlessly into the sky horizon.
pub(super) fn haze() -> DistanceFog {
    DistanceFog {
        color: SKY_DOME.horizon_light(),
        falloff: FogFalloff::Linear {
            start: HAZE_RANGE.0,
            end: HAZE_RANGE.1,
        },
        ..default()
    }
}

#[cfg(test)]
mod tests {
    use bevy::prelude::*;

    use super::{SKY_DOME, haze};

    #[test]
    fn the_haze_meets_the_sky_at_the_horizon() {
        // Away from the sun, where the horizon band isn't warmed by solar glow.
        let sky = SKY_DOME.color(Vec3::new(-1.0, 0.0, -1.0).normalize());
        let fog = haze().color.to_linear();
        assert!(sky.to_vec3().distance(fog.to_vec3()) < 1e-3);
    }
}
