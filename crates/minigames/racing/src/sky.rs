//! Racing's sky, drifting cumulus clouds, and distant countryside horizon: a sunlit summer sky
//! gradient with a warm sun glow (hidden when high-quality [`Atmosphere`](bevy::light::Atmosphere)
//! draws the sky), rolling green hills, hazy blue mountain ridges, and slowly orbiting 3D clouds.

use std::f32::consts::{PI, TAU};

use bevy::asset::RenderAssetUsages;
use bevy::light::NotShadowCaster;
use bevy::mesh::{Indices, PrimitiveTopology};
use bevy::prelude::*;
use rand::rngs::StdRng;
use rand::{RngExt, SeedableRng};

use super::PHASE;
use super::camera::FollowRacingCar;
use smocka_shared::camera::GameplayCamera;
use smocka_shared::display::DisplaySettings;
use smocka_shared::minigames::model::Model;
use smocka_shared::minigames::surroundings::Surroundings;

/// How bright the unlit sky dome, clouds, and distant ridges are to compensate for tonemapping.
const SKY_BRIGHTNESS: f32 = 1.48;
const SKY_DISTANCE: f32 = 520.0;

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

/// Slow angular drift speed (rad/s) for the sky's cumulus clouds.
const CLOUD_DRIFT_RAD_PER_SEC: f32 = 0.0045;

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

/// Marker on sky elements that follow the camera's XZ position so they stay at horizon distance.
#[derive(Component)]
struct SkyRig;

/// Marker on the procedural sky dome mesh, hidden when high-quality `Atmosphere` draws the sky.
#[derive(Component)]
struct SkyDome;

/// Marker on the drifting cumulus cloud ring so it slowly orbits overhead.
#[derive(Component)]
struct SkyClouds;

/// Spawns and updates Racing's stylized sky dome, horizon hills, mountain peaks, and drifting clouds.
pub(super) struct RacingSkyPlugin;

impl Plugin for RacingSkyPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(OnEnter(PHASE), spawn_sky);
        app.add_systems(
            Update,
            (sync_sky_dome_visibility, drift_clouds).run_if(in_state(PHASE)),
        );
        app.add_systems(
            PostUpdate,
            keep_sky_around_camera
                .after(FollowRacingCar)
                .before(TransformSystems::Propagate)
                .run_if(in_state(PHASE)),
        );
    }
}

/// Horizon haze light matching the sky dome at `y = 0` so distant grass melts seamlessly into it.
pub(super) fn horizon_light() -> LinearRgba {
    (HORIZON.to_linear() * SKY_BRIGHTNESS).with_alpha(1.0)
}

/// [`DistanceFog`] configured to blend the outer meadow seamlessly into the sky horizon.
pub(super) fn haze() -> DistanceFog {
    DistanceFog {
        color: horizon_light().into(),
        falloff: FogFalloff::Linear {
            start: HAZE_RANGE.0,
            end: HAZE_RANGE.1,
        },
        ..default()
    }
}

fn spawn_sky(
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut commands: Commands,
) {
    let sky_mat = materials.add(StandardMaterial {
        unlit: true,
        fog_enabled: false,
        ..default()
    });
    let mut rng = StdRng::seed_from_u64(0x5241_4345_0001);

    // Inverted sky sphere with azure-to-horizon gradient, golden solar halo, and glowing sun disc.
    commands.spawn((
        SkyRig,
        SkyDome,
        Mesh3d(meshes.add(sky_dome_mesh())),
        MeshMaterial3d(sky_mat.clone()),
        Transform::default(),
        NotShadowCaster,
        DespawnOnExit(PHASE),
    ));

    // Distant mountain silhouette & rolling green countryside hills encircling the circuit.
    commands.spawn((
        SkyRig,
        Mesh3d(meshes.add(horizon_hills(&mut rng).build())),
        MeshMaterial3d(sky_mat.clone()),
        Transform::default(),
        NotShadowCaster,
        DespawnOnExit(PHASE),
    ));

    // Sunlit puffy cumulus clouds drifting slowly around the sky.
    commands.spawn((
        SkyRig,
        SkyClouds,
        Mesh3d(meshes.add(sky_clouds(&mut rng).build())),
        MeshMaterial3d(sky_mat),
        Transform::default(),
        NotShadowCaster,
        DespawnOnExit(PHASE),
    ));
}

fn sync_sky_dome_visibility(
    display: Option<Res<DisplaySettings>>,
    mut domes: Query<&mut Visibility, With<SkyDome>>,
) {
    let wanted = if display
        .map(|display| *display)
        .unwrap_or_default()
        .high_quality
    {
        Visibility::Hidden
    } else {
        Visibility::Inherited
    };
    for mut visibility in &mut domes {
        if *visibility != wanted {
            *visibility = wanted;
        }
    }
}

fn drift_clouds(time: Res<Time>, mut clouds: Query<&mut Transform, With<SkyClouds>>) {
    let angle = time.elapsed_secs() * CLOUD_DRIFT_RAD_PER_SEC;
    for mut transform in &mut clouds {
        transform.rotation = Quat::from_rotation_y(angle);
    }
}

fn keep_sky_around_camera(
    camera: Single<&Transform, (With<GameplayCamera>, Without<SkyRig>)>,
    mut rig: Query<&mut Transform, With<SkyRig>>,
) {
    // Track XZ so the horizon hills stay planted at ground level even during vertical camera shake.
    let anchor = Vec3::new(camera.translation.x, 0.0, camera.translation.z);
    for mut transform in &mut rig {
        transform.translation = anchor;
    }
}

/// Colour of the stylized summer sky looking along unit vector `direction`.
fn sky_color(direction: Vec3) -> LinearRgba {
    let y = direction.y.max(0.0);
    // Rise quickly from horizon haze into rich summer sky blue within the chase camera's band.
    let low_band = (y / 0.26).clamp(0.0, 1.0).powf(0.75);
    let high_band = ((y - 0.20) / 0.80).clamp(0.0, 1.0).powf(0.85);
    let base = HORIZON
        .to_linear()
        .mix(&MID_SKY.to_linear(), low_band)
        .mix(&ZENITH.to_linear(), high_band);
    let near_sun = direction.dot(SUN_FROM.normalize()).max(0.0);
    let wide_glow = 0.22 * near_sun.powi(10) + 0.42 * near_sun.powi(48);
    // Crisp radiant sun disc that peeks past Racing's bloom threshold for a warm solar halo.
    let sun_disc = 2.8 * near_sun.powi(380);
    let warmed = base.mix(&SUN_WARM_GLOW.to_linear(), wide_glow.min(1.0));
    let lit = warmed * SKY_BRIGHTNESS + SUN_COLOR.to_linear() * sun_disc;
    lit.with_alpha(1.0)
}

/// Inverted sphere centered on the sky rig, vertex-colored with [`sky_color`].
fn sky_dome_mesh() -> Mesh {
    const SECTORS: u32 = 56;
    const STACKS: u32 = 36;
    let mut positions = Vec::new();
    let mut colors = Vec::new();
    for stack in 0..=STACKS {
        let (height, across) = (PI * (stack as f32 / STACKS as f32 - 0.5)).sin_cos();
        for sector in 0..=SECTORS {
            let (z, x) = (TAU * sector as f32 / SECTORS as f32).sin_cos();
            let direction = Vec3::new(x * across, height, z * across);
            positions.push(direction * SKY_DISTANCE);
            colors.push(sky_color(direction).to_f32_array());
        }
    }
    let row = SECTORS + 1;
    let indices = (0..STACKS)
        .flat_map(|stack| (0..SECTORS).map(move |sector| stack * row + sector))
        .flat_map(|corner| {
            let above = corner + row;
            [corner, corner + 1, above, corner + 1, above + 1, above]
        })
        .collect();
    let normals: Vec<Vec3> = positions.iter().map(|at| -at.normalize()).collect();
    Mesh::new(
        PrimitiveTopology::TriangleList,
        RenderAssetUsages::RENDER_WORLD,
    )
    .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, positions)
    .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, normals)
    .with_inserted_attribute(Mesh::ATTRIBUTE_COLOR, colors)
    .with_inserted_indices(Indices::U32(indices))
}

/// Two concentric horizon ranges encircling the racing circuit: a distant hazy blue mountain range
/// behind lush rolling countryside hills.
fn horizon_hills(rng: &mut StdRng) -> Model {
    const AROUND: usize = 128;
    const UP: usize = 5;
    let sun_dir = SUN_FROM.normalize();
    let horizon = horizon_light();
    let mut model = Model::default();

    // (distance, peak_height, feet_y, lit_col, shade_col, base_haze, sharp_peaks)
    let layers = [
        (
            415.0_f32,
            70.0_f32,
            -18.0_f32,
            FAR_PEAK_COLOR,
            FAR_PEAK_SHADE,
            0.34_f32,
            true,
        ),
        (
            265.0_f32,
            25.0_f32,
            -10.0_f32,
            NEAR_HILL_GREEN,
            NEAR_HILL_SHADE,
            0.14_f32,
            false,
        ),
    ];

    for (distance, max_height, feet_y, lit_col, shade_col, haziness, sharp) in layers {
        let harmonics: Vec<(f32, f32, f32)> = if sharp {
            [(3, 0.9), (7, 1.0), (13, 0.65), (21, 0.35)]
                .map(|(f, a)| (f as f32, a, rng.random_range(0.0..TAU)))
                .to_vec()
        } else {
            [(3, 1.0), (5, 0.8), (9, 0.55), (15, 0.25)]
                .map(|(f, a)| (f as f32, a, rng.random_range(0.0..TAU)))
                .to_vec()
        };
        let amp_sum: f32 = harmonics.iter().map(|(_, a, _)| a).sum();
        let crest = |turn: f32| {
            let v: f32 = harmonics
                .iter()
                .map(|(freq, amp, shift)| {
                    if sharp {
                        amp * (1.0 - (freq * turn * 0.5 + shift).sin().abs())
                    } else {
                        amp * (0.5 + 0.5 * (freq * turn + shift).sin())
                    }
                })
                .sum();
            max_height * (0.18 + 1.05 * v / amp_sum)
        };

        let corners: Vec<Vec<Vec3>> = (0..AROUND)
            .map(|col| {
                let turn = col as f32 / AROUND as f32 * TAU;
                let top = crest(turn);
                (0..=UP)
                    .map(|row| {
                        let share = row as f32 / UP as f32;
                        let jitter = if row == 0 || row == UP { 0.0 } else { 1.0 };
                        let out = distance
                            + share * max_height * 0.85
                            + jitter * rng.random_range(-0.08..0.08) * max_height;
                        let y = feet_y.lerp(top, share.powf(0.85));
                        Vec3::new(turn.cos() * out, y, turn.sin() * out)
                    })
                    .collect()
            })
            .collect();

        let mut faces = Vec::with_capacity(AROUND * UP * 6);
        for col in 0..AROUND {
            let left = &corners[col];
            let right = &corners[(col + 1) % AROUND];
            for row in 0..UP {
                faces.extend([
                    left[row],
                    right[row],
                    left[row + 1],
                    right[row],
                    right[row + 1],
                    left[row + 1],
                ]);
            }
        }
        let count = faces.len() as u32;
        let mesh = Mesh::new(
            PrimitiveTopology::TriangleList,
            RenderAssetUsages::MAIN_WORLD,
        )
        .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, faces)
        .with_inserted_indices(Indices::U32((0..count).collect()));

        let mut range = Model::default();
        range.add_flat(mesh, Color::WHITE, Transform::IDENTITY);
        let lit_lin = lit_col.to_linear();
        let shade_lin = shade_col.to_linear();
        range.light(|normal| {
            let sun = (normal.dot(sun_dir) * 0.5 + 0.5).clamp(0.0, 1.0);
            shade_lin.mix(&lit_lin, sun) * SKY_BRIGHTNESS
        });
        range.fade_to(horizon, |at| {
            let clear = ((at.y - feet_y * 0.3) / (max_height + 6.0)).clamp(0.0, 1.0);
            1.0_f32.lerp(haziness, clear.powf(0.65))
        });
        model.append(range);
    }

    model
}

/// Sunlit multi-puff cumulus clouds distributed around the 360° sky at chase-camera elevation.
fn sky_clouds(rng: &mut StdRng) -> Model {
    let mut clouds = Model::default();
    let sun_dir = SUN_FROM.normalize();
    let top_lin = CLOUD_TOP.to_linear();
    let shade_lin = CLOUD_SHADE.to_linear();
    let horizon = horizon_light();

    let count = 34usize;
    for i in 0..count {
        let angle = (i as f32 + rng.random_range(-0.30..0.30)) / count as f32 * TAU;
        let dist = rng.random_range(285.0..370.0);
        // Elevation 7°..19° frames lush cumulus clouds directly in Racing's low chase-camera sky.
        let elev = rng.random_range(0.125_f32..0.33_f32);
        let center = Vec3::new(angle.cos() * dist, elev.tan() * dist, angle.sin() * dist);
        let tangent = Vec3::new(-angle.sin(), 0.0, angle.cos());
        let radial = Vec3::new(angle.cos(), 0.0, angle.sin());
        let scale = rng.random_range(0.95..1.65);

        let puffs: &[(f32, f32, f32, Vec3)] = &[
            (0.0, 2.0, 0.0, Vec3::new(16.0, 8.2, 11.5)),
            (-13.5, -0.8, 1.5, Vec3::new(13.0, 6.2, 9.8)),
            (13.8, -0.4, -1.2, Vec3::new(14.0, 6.6, 10.2)),
            (-6.0, 4.8, -1.0, Vec3::new(11.2, 7.2, 9.2)),
            (7.0, 4.2, 1.4, Vec3::new(10.5, 6.8, 9.0)),
            (0.0, -2.4, 0.0, Vec3::new(23.5, 3.6, 12.5)),
        ];

        for &(along, up, depth, radii) in puffs {
            let pos = center + (tangent * along + Vec3::Y * up + radial * depth) * scale;
            let yaw = -angle + PI * 0.5;
            clouds.add(
                Sphere::new(1.0).mesh().ico(2).unwrap(),
                Color::WHITE,
                Transform::from_translation(pos)
                    .with_rotation(Quat::from_rotation_y(yaw))
                    .with_scale(radii * scale),
            );
        }
    }

    // Bright sunlit cumulus tops with crisp cool sky undersides so clouds pop cleanly.
    clouds.light(|normal| {
        let up = (normal.y * 0.5 + 0.5).clamp(0.0, 1.0);
        let sun = (normal.dot(sun_dir) * 0.5 + 0.5).clamp(0.0, 1.0);
        let lit = (up * 0.72 + sun * 0.28).clamp(0.0, 1.0);
        shade_lin.mix(&top_lin, lit) * (SKY_BRIGHTNESS * 1.12)
    });
    clouds.fade_to(horizon, |at| {
        let clear = ((at.y - 24.0) / 48.0).clamp(0.0, 1.0);
        0.24_f32.lerp(0.03, clear)
    });
    clouds
}

#[cfg(test)]
mod tests {
    use bevy::prelude::*;

    use super::{haze, sky_color};

    #[test]
    fn the_haze_meets_the_sky_at_the_horizon() {
        // Away from the sun, where the horizon band isn't warmed by solar glow.
        let sky = sky_color(Vec3::new(-1.0, 0.0, -1.0).normalize());
        let fog = haze().color.to_linear();
        assert!(sky.to_vec3().distance(fog.to_vec3()) < 1e-3);
    }
}
