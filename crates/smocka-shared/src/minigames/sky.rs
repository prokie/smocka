//! Procedural sky domes, drifting sunlit cumulus clouds, and distant horizon mountain/hill ridges
//! for outdoor 3D minigames.
//!
//! Attach [`SkyDome`] to a 3D [`GameplayCamera`], or the [`MenuBackdropCamera`], to surround it with:
//! - a smooth three-stop sky gradient (`horizon` → `mid_sky` → `zenith`, plus a below-horizon
//!   `ground` blend) with a warm solar halo and glowing sun disc,
//! - optional concentric distant mountain/hill silhouettes ([`HorizonLayer`]) painted with
//!   directional sunlight and blended into the horizon haze, and
//! - optional slowly orbiting 3D multi-puff cumulus clouds ([`SkyClouds`]).
//!
//! When paired with [`OpenSky`], [`SkyPlugin`] automatically hides the sky dome mesh (and its
//! sun disc) while high-quality [`Atmosphere`](bevy::light::Atmosphere) scattering renders the
//! sky, while keeping horizon silhouettes and drifting clouds visible in both quality modes.
//! Cameras without [`OpenSky`] (such as a floating sky course with no ground below) keep the sky
//! dome in both quality modes.

use std::f32::consts::{PI, TAU};

use bevy::asset::RenderAssetUsages;
use bevy::camera::visibility::{NoFrustumCulling, RenderLayers};
use bevy::light::NotShadowCaster;
use bevy::mesh::{Indices, PrimitiveTopology};
use bevy::prelude::*;
use rand::rngs::StdRng;
use rand::{RngExt, SeedableRng};

use super::impact::ShakeCameras;
use super::lighting::OpenSky;
use super::model::Model;
use super::surroundings::SurroundingsSystems;
use crate::camera::{GameplayCamera, MenuBackdropCamera};
use crate::display::DisplaySettings;

/// Radius of the sky dome sphere around the camera (metres). Well inside the default 1000 m far
/// plane and well beyond every arena, course, and distance-fog range.
const SKY_DISTANCE: f32 = 520.0;
/// Distance from the camera to the glowing sun disc (metres), just inside the sky dome.
const SUN_DISTANCE: f32 = 495.0;
/// Radius of the sun disc sphere at [`SUN_DISTANCE`] (metres; ~1.4° half-angle).
const SUN_RADIUS: f32 = 12.0;
/// Brightness multiplier for the sun disc so its core stays luminous and blooms gently.
const SUN_DISC_BRIGHTNESS: f32 = 5.0;
/// Tessellation of the sky sphere around the horizon and from nadir to zenith.
const SKY_SECTORS: u32 = 64;
const SKY_STACKS: u32 = 40;

/// One concentric ring of distant hills or sharp mountain peaks encircling the horizon.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HorizonLayer {
    /// Horizontal radius from the camera (metres).
    pub distance: f32,
    /// Peak height above `y = 0` (metres).
    pub max_height: f32,
    /// Base elevation below `y = 0` (metres) so the feet never float above the horizon.
    pub feet_y: f32,
    /// Sun-facing surface colour.
    pub lit_color: Color,
    /// Shaded surface colour facing away from the sun.
    pub shade_color: Color,
    /// Residual atmospheric haze blend at the crest (`0.0` crisp, `1.0` fully hazed).
    pub haziness: f32,
    /// `true` for sharp alpine peaks; `false` for soft rolling hills.
    pub sharp_peaks: bool,
}

/// Configuration for slowly orbiting sunlit multi-puff 3D cumulus clouds around the sky.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SkyClouds {
    /// Number of cloud clusters distributed around the 360° sky.
    pub count: usize,
    /// Minimum and maximum horizontal distance from the camera (metres).
    pub distance: (f32, f32),
    /// Minimum and maximum elevation angles above the horizon (radians).
    pub elevation: (f32, f32),
    /// Sunlit upper cloud colour.
    pub top_color: Color,
    /// Shaded underside cloud colour.
    pub shade_color: Color,
    /// Angular drift speed around `+Y` (radians per second).
    pub drift_rad_per_sec: f32,
    /// Deterministic RNG seed for cloud placement.
    pub seed: u64,
}

/// Procedural sky dome, optional distant horizon silhouettes, and optional drifting cumulus clouds
/// attached to a 3D [`GameplayCamera`] or the [`MenuBackdropCamera`].
#[derive(Component, Debug, Clone, Copy, PartialEq)]
pub struct SkyDome {
    /// Sky colour straight overhead (`+Y`).
    pub zenith: Color,
    /// Vibrant mid-elevation sky colour so lower camera bands stay rich and blue.
    pub mid_sky: Color,
    /// Sky colour along the horizon (`y = 0`).
    pub horizon: Color,
    /// Colour straight underneath (`-Y`), blended smoothly below the horizon.
    pub ground: Color,
    /// Colour of the atmospheric sun glow and sun disc.
    pub sun_color: Color,
    /// World-space direction toward the sun (need not be normalized).
    pub toward_sun: Vec3,
    /// Linear brightness multiplier compensating for `AgX` tonemapping on unlit sky colours.
    pub brightness: f32,
    /// Deterministic RNG seed for distant [`horizon_layers`](Self::horizon_layers).
    pub horizon_seed: u64,
    /// Optional concentric distant mountain/hill rings encircling the horizon.
    pub horizon_layers: &'static [HorizonLayer],
    /// Optional orbiting 3D cumulus clouds.
    pub clouds: Option<SkyClouds>,
}

impl SkyDome {
    /// Linear RGB colour of this sky in unit `direction`.
    pub fn color(&self, direction: Vec3) -> LinearRgba {
        let base = if direction.y >= 0.0 {
            let y = direction.y;
            let low_band = (y / 0.26).clamp(0.0, 1.0).powf(0.75);
            let high_band = ((y - 0.20) / 0.80).clamp(0.0, 1.0).powf(0.85);
            self.horizon
                .to_linear()
                .mix(&self.mid_sky.to_linear(), low_band)
                .mix(&self.zenith.to_linear(), high_band)
        } else {
            let down = (-direction.y).powf(0.55);
            self.horizon.to_linear().mix(&self.ground.to_linear(), down)
        };
        let sun_dir = self.toward_sun.normalize_or_zero();
        let near_sun = direction.dot(sun_dir).max(0.0);
        let above_horizon = ((direction.y + 0.15) / 0.25).clamp(0.0, 1.0);
        let halo = (0.26 * near_sun.powi(10) + 0.48 * near_sun.powi(72)) * above_horizon;
        let lit = base.mix(&self.sun_color.to_linear(), halo.min(1.0)) * self.brightness;
        lit.with_alpha(1.0)
    }

    /// Horizon colour as drawn on the dome (away from the sun), for matching `DistanceFog`.
    pub fn horizon_light(&self) -> Color {
        (self.horizon.to_linear() * self.brightness)
            .with_alpha(1.0)
            .into()
    }

    /// Inward-facing vertex-coloured sphere mesh representing this sky.
    fn mesh(&self) -> Mesh {
        let mut positions = Vec::with_capacity(((SKY_STACKS + 1) * (SKY_SECTORS + 1)) as usize);
        let mut colors = Vec::with_capacity(positions.capacity());
        for stack in 0..=SKY_STACKS {
            let (height, across) = (PI * (stack as f32 / SKY_STACKS as f32 - 0.5)).sin_cos();
            for sector in 0..=SKY_SECTORS {
                let (z, x) = (TAU * sector as f32 / SKY_SECTORS as f32).sin_cos();
                let direction = Vec3::new(x * across, height, z * across);
                positions.push(direction * SKY_DISTANCE);
                colors.push(self.color(direction).to_f32_array());
            }
        }
        let row = SKY_SECTORS + 1;
        let indices = (0..SKY_STACKS)
            .flat_map(|stack| (0..SKY_SECTORS).map(move |sector| stack * row + sector))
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

    /// Build the distant horizon mountain/hill mesh from [`Self::horizon_layers`].
    fn horizon_mesh(&self) -> Option<Mesh> {
        if self.horizon_layers.is_empty() {
            return None;
        }
        const AROUND: usize = 128;
        const UP: usize = 5;
        let mut rng = StdRng::seed_from_u64(self.horizon_seed);
        let sun_dir = self.toward_sun.normalize_or_zero();
        let horizon = self.horizon_light().to_linear();
        let mut model = Model::default();

        for layer in self.horizon_layers {
            let harmonics: [(f32, f32, f32); 4] = if layer.sharp_peaks {
                [(3, 0.9), (7, 1.0), (13, 0.65), (21, 0.35)]
                    .map(|(f, a)| (f as f32, a, rng.random_range(0.0..TAU)))
            } else {
                [(3, 1.0), (5, 0.8), (9, 0.55), (15, 0.25)]
                    .map(|(f, a)| (f as f32, a, rng.random_range(0.0..TAU)))
            };
            let amp_sum: f32 = harmonics.iter().map(|(_, a, _)| a).sum();
            let crest = |turn: f32| {
                let v: f32 = harmonics
                    .iter()
                    .map(|(freq, amp, shift)| {
                        if layer.sharp_peaks {
                            amp * (1.0 - (freq * turn * 0.5 + shift).sin().abs())
                        } else {
                            amp * (0.5 + 0.5 * (freq * turn + shift).sin())
                        }
                    })
                    .sum();
                layer.max_height * (0.18 + 1.05 * v / amp_sum)
            };

            let corners: Vec<Vec<Vec3>> = (0..AROUND)
                .map(|col| {
                    let turn = col as f32 / AROUND as f32 * TAU;
                    let top = crest(turn);
                    (0..=UP)
                        .map(|row| {
                            let share = row as f32 / UP as f32;
                            let jitter = if row == 0 || row == UP { 0.0 } else { 1.0 };
                            let out = layer.distance
                                + share * layer.max_height * 0.85
                                + jitter * rng.random_range(-0.08..0.08) * layer.max_height;
                            let y = layer.feet_y.lerp(top, share.powf(0.85));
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
            let lit_lin = layer.lit_color.to_linear();
            let shade_lin = layer.shade_color.to_linear();
            range.light(|normal| {
                let sun = (normal.dot(sun_dir) * 0.5 + 0.5).clamp(0.0, 1.0);
                shade_lin.mix(&lit_lin, sun) * self.brightness
            });
            range.fade_to(horizon, |at| {
                let clear =
                    ((at.y - layer.feet_y * 0.3) / (layer.max_height + 6.0)).clamp(0.0, 1.0);
                1.0_f32.lerp(layer.haziness, clear.powf(0.65))
            });
            model.append(range);
        }

        Some(model.build())
    }

    /// Build the sunlit multi-puff cumulus cloud ring mesh from [`Self::clouds`].
    fn clouds_mesh(&self) -> Option<(Mesh, f32)> {
        let cfg = self.clouds?;
        if cfg.count == 0 {
            return None;
        }
        let mut rng = StdRng::seed_from_u64(cfg.seed);
        let mut clouds = Model::default();
        let sun_dir = self.toward_sun.normalize_or_zero();
        let top_lin = cfg.top_color.to_linear();
        let shade_lin = cfg.shade_color.to_linear();
        let horizon = self.horizon_light().to_linear();

        let puffs: &[(f32, f32, f32, Vec3)] = &[
            (0.0, 2.0, 0.0, Vec3::new(16.0, 8.2, 11.5)),
            (-13.5, -0.8, 1.5, Vec3::new(13.0, 6.2, 9.8)),
            (13.8, -0.4, -1.2, Vec3::new(14.0, 6.6, 10.2)),
            (-6.0, 4.8, -1.0, Vec3::new(11.2, 7.2, 9.2)),
            (7.0, 4.2, 1.4, Vec3::new(10.5, 6.8, 9.0)),
            (0.0, -2.4, 0.0, Vec3::new(23.5, 3.6, 12.5)),
        ];

        for i in 0..cfg.count {
            let angle = (i as f32 + rng.random_range(-0.30..0.30)) / cfg.count as f32 * TAU;
            let dist = rng.random_range(cfg.distance.0..=cfg.distance.1);
            let elev = rng.random_range(cfg.elevation.0..=cfg.elevation.1);
            let center = Vec3::new(angle.cos() * dist, elev.tan() * dist, angle.sin() * dist);
            let tangent = Vec3::new(-angle.sin(), 0.0, angle.cos());
            let radial = Vec3::new(angle.cos(), 0.0, angle.sin());
            let scale = rng.random_range(0.95..1.65);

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

        clouds.light(|normal| {
            let up = (normal.y * 0.5 + 0.5).clamp(0.0, 1.0);
            let sun = (normal.dot(sun_dir) * 0.5 + 0.5).clamp(0.0, 1.0);
            let lit = (up * 0.72 + sun * 0.28).clamp(0.0, 1.0);
            shade_lin.mix(&top_lin, lit) * (self.brightness * 1.12)
        });
        clouds.fade_to(horizon, |at| {
            let clear = ((at.y - 24.0) / 48.0).clamp(0.0, 1.0);
            0.22_f32.lerp(0.03, clear)
        });

        Some((clouds.build(), cfg.drift_rad_per_sec))
    }
}

/// How a spawned sky part anchors to its camera.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SkyAnchor {
    /// Follow the camera's full 3D position (sky dome, floating-sky clouds).
    CameraFull,
    /// Follow the camera's XZ position at `y = 0` so hills stay planted on the ground.
    GroundLevel,
}

/// Marker on every entity spawned for a camera's [`SkyDome`] (dome, horizon ridges, clouds).
#[derive(Component, Debug, Clone, Copy)]
struct SkyPart {
    camera: Entity,
    anchor: SkyAnchor,
}

/// Marker on the sky dome sphere entity, hidden whenever high-quality `Atmosphere` renders instead.
#[derive(Component, Debug, Clone, Copy)]
struct SkyDomeSphere;

/// Marker on the drifting cloud ring mesh.
#[derive(Component, Debug, Clone, Copy)]
struct DriftingClouds {
    drift_rad_per_sec: f32,
}

/// Cached spawned entities on a camera so [`SkyDome`] changes rebuild cleanly.
#[derive(Component, Debug, Clone)]
struct SpawnedSky(Vec<Entity>);

/// Spawns, animates, positions, hides, and cleans up [`SkyDome`] visuals for 3D cameras.
pub struct SkyPlugin;

impl Plugin for SkyPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (sync_sky_domes, sync_sky_dome_visibility, drift_sky_clouds)
                .chain()
                .after(SurroundingsSystems),
        );
        app.add_systems(
            PostUpdate,
            keep_sky_around_camera
                .after(ShakeCameras)
                .before(TransformSystems::Propagate),
        );
    }
}

/// Whether `camera` is currently rendered by Bevy's high-quality procedural atmosphere instead of
/// its [`SkyDome`] sphere.
fn uses_atmosphere(high_quality: bool, open_sky: bool, camera: &Camera) -> bool {
    high_quality && open_sky && camera.is_active
}

/// Cameras that can have a [`SkyDome`].
type DrawsSky = Or<(With<GameplayCamera>, With<MenuBackdropCamera>)>;

type SkyDomeCameras<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        Ref<'static, SkyDome>,
        &'static Camera,
        &'static Transform,
        Has<OpenSky>,
        Option<&'static SpawnedSky>,
        Option<&'static RenderLayers>,
    ),
    DrawsSky,
>;

fn anchor_position(cam_pos: Vec3, anchor: SkyAnchor) -> Vec3 {
    match anchor {
        SkyAnchor::CameraFull => cam_pos,
        SkyAnchor::GroundLevel => Vec3::new(cam_pos.x, 0.0, cam_pos.z),
    }
}

fn sync_sky_domes(
    display: Option<Res<DisplaySettings>>,
    cameras: SkyDomeCameras,
    parts: Query<(Entity, &SkyPart)>,
    mut meshes: Option<ResMut<Assets<Mesh>>>,
    mut materials: Option<ResMut<Assets<StandardMaterial>>>,
    mut commands: Commands,
) {
    // Despawn any sky part whose camera is gone or no longer carries a SkyDome.
    for (part_entity, part) in &parts {
        if cameras.get(part.camera).is_err() {
            commands.entity(part_entity).despawn();
        }
    }

    let (Some(meshes), Some(materials)) = (meshes.as_deref_mut(), materials.as_deref_mut()) else {
        return;
    };

    let high_quality = display
        .map(|display| *display)
        .unwrap_or_default()
        .high_quality;

    for (camera_entity, sky, camera, cam_transform, open_sky, existing, layers) in &cameras {
        let already_spawned = existing.is_some_and(|s| s.0.iter().all(|&e| parts.contains(e)));
        if already_spawned && !sky.is_changed() {
            continue;
        }
        if let Some(old) = existing {
            for &entity in &old.0 {
                if parts.contains(entity) {
                    commands.entity(entity).despawn();
                }
            }
        }

        // Only for this camera, if it has a layer to itself.
        let layers = layers.cloned().unwrap_or_default();
        let sky_material = materials.add(StandardMaterial {
            base_color: Color::WHITE,
            unlit: true,
            fog_enabled: false,
            ..default()
        });

        let dome_visibility = if uses_atmosphere(high_quality, open_sky, camera) {
            Visibility::Hidden
        } else {
            Visibility::Inherited
        };

        let mut spawned = Vec::with_capacity(3);

        // Inverted sky sphere + child sun disc (hidden when high-quality Atmosphere takes over).
        let dome_entity = commands
            .spawn((
                SkyPart {
                    camera: camera_entity,
                    anchor: SkyAnchor::CameraFull,
                },
                SkyDomeSphere,
                Mesh3d(meshes.add(sky.mesh())),
                MeshMaterial3d(sky_material.clone()),
                Transform::from_translation(cam_transform.translation),
                dome_visibility,
                layers.clone(),
                NotShadowCaster,
                NoFrustumCulling,
            ))
            .id();
        spawned.push(dome_entity);

        let sun_dir = sky.toward_sun.normalize_or_zero();
        if sun_dir.length_squared() > 0.5 && sun_dir.y > -0.05 {
            let sun_color: Color = (sky.sun_color.to_linear() * SUN_DISC_BRIGHTNESS)
                .with_alpha(1.0)
                .into();
            let sun_material = materials.add(StandardMaterial {
                base_color: sun_color,
                unlit: true,
                fog_enabled: false,
                ..default()
            });
            commands.spawn((
                ChildOf(dome_entity),
                Mesh3d(meshes.add(Sphere::new(SUN_RADIUS).mesh().uv(20, 12))),
                MeshMaterial3d(sun_material),
                Transform::from_translation(sun_dir * SUN_DISTANCE),
                layers.clone(),
                NotShadowCaster,
                NoFrustumCulling,
            ));
        }

        // Distant mountain/hill silhouette rings (visible in both standard and high quality).
        if let Some(horizon_mesh) = sky.horizon_mesh() {
            let anchor = SkyAnchor::GroundLevel;
            let horizon_entity = commands
                .spawn((
                    SkyPart {
                        camera: camera_entity,
                        anchor,
                    },
                    Mesh3d(meshes.add(horizon_mesh)),
                    MeshMaterial3d(sky_material.clone()),
                    Transform::from_translation(anchor_position(cam_transform.translation, anchor)),
                    Visibility::default(),
                    layers.clone(),
                    NotShadowCaster,
                    NoFrustumCulling,
                ))
                .id();
            spawned.push(horizon_entity);
        }

        // Orbiting 3D cumulus cloud ring (visible in both standard and high quality).
        if let Some((clouds_mesh, drift_rad_per_sec)) = sky.clouds_mesh() {
            let anchor = if sky.horizon_layers.is_empty() {
                SkyAnchor::CameraFull
            } else {
                SkyAnchor::GroundLevel
            };
            let clouds_entity = commands
                .spawn((
                    SkyPart {
                        camera: camera_entity,
                        anchor,
                    },
                    DriftingClouds { drift_rad_per_sec },
                    Mesh3d(meshes.add(clouds_mesh)),
                    MeshMaterial3d(sky_material),
                    Transform::from_translation(anchor_position(cam_transform.translation, anchor)),
                    Visibility::default(),
                    layers,
                    NotShadowCaster,
                    NoFrustumCulling,
                ))
                .id();
            spawned.push(clouds_entity);
        }

        commands.entity(camera_entity).insert(SpawnedSky(spawned));
    }
}

fn sync_sky_dome_visibility(
    display: Option<Res<DisplaySettings>>,
    cameras: Query<(&Camera, Has<OpenSky>), DrawsSky>,
    mut domes: Query<(&SkyPart, &mut Visibility), With<SkyDomeSphere>>,
) {
    let high_quality = display
        .map(|display| *display)
        .unwrap_or_default()
        .high_quality;
    for (part, mut visibility) in &mut domes {
        let Ok((camera, open_sky)) = cameras.get(part.camera) else {
            continue;
        };
        let wanted = if uses_atmosphere(high_quality, open_sky, camera) {
            Visibility::Hidden
        } else {
            Visibility::Inherited
        };
        if *visibility != wanted {
            *visibility = wanted;
        }
    }
}

fn drift_sky_clouds(time: Option<Res<Time>>, mut clouds: Query<(&DriftingClouds, &mut Transform)>) {
    let Some(time) = time else {
        return;
    };
    let elapsed = time.elapsed_secs();
    for (cfg, mut transform) in &mut clouds {
        transform.rotation = Quat::from_rotation_y(elapsed * cfg.drift_rad_per_sec);
    }
}

fn keep_sky_around_camera(
    cameras: Query<&Transform, (DrawsSky, Without<SkyPart>)>,
    mut parts: Query<(&SkyPart, &mut Transform)>,
) {
    for (part, mut transform) in &mut parts {
        if let Ok(cam_transform) = cameras.get(part.camera) {
            transform.translation = anchor_position(cam_transform.translation, part.anchor);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use bevy::camera::visibility::RenderLayers;
    use bevy::mesh::{Indices, VertexAttributeValues};
    use bevy::prelude::*;

    use super::{
        DriftingClouds, HorizonLayer, SkyClouds, SkyDome, SkyDomeSphere, SkyPart, SkyPlugin,
    };
    use crate::camera::{GameplayCamera, MENU_SCENE_LAYER, MenuBackdropCamera};
    use crate::display::DisplaySettings;
    use crate::minigames::lighting::OpenSky;

    const SAMPLE_HORIZON: &[HorizonLayer] = &[HorizonLayer {
        distance: 400.0,
        max_height: 70.0,
        feet_y: -16.0,
        lit_color: Color::srgb(0.32, 0.50, 0.72),
        shade_color: Color::srgb(0.20, 0.34, 0.54),
        haziness: 0.36,
        sharp_peaks: true,
    }];

    const SAMPLE_CLOUDS: SkyClouds = SkyClouds {
        count: 6,
        distance: (280.0, 350.0),
        elevation: (0.16, 0.36),
        top_color: Color::srgb(1.0, 1.0, 0.99),
        shade_color: Color::srgb(0.64, 0.78, 0.96),
        drift_rad_per_sec: 0.01,
        seed: 0x534B_5901,
    };

    const SAMPLE_SKY: SkyDome = SkyDome {
        zenith: Color::srgb(0.08, 0.34, 0.84),
        mid_sky: Color::srgb(0.16, 0.50, 0.92),
        horizon: Color::srgb(0.76, 0.88, 0.98),
        ground: Color::srgb(0.24, 0.36, 0.24),
        sun_color: Color::srgb(1.0, 0.95, 0.84),
        toward_sun: Vec3::new(16.0, 26.0, 12.0),
        brightness: 1.45,
        horizon_seed: 0x534B_5902,
        horizon_layers: SAMPLE_HORIZON,
        clouds: Some(SAMPLE_CLOUDS),
    };

    #[test]
    fn sky_color_blends_smoothly_from_ground_through_horizon_to_zenith_and_sun() {
        let zenith = SAMPLE_SKY.color(Vec3::Y);
        let horizon = SAMPLE_SKY.color(Vec3::new(-1.0, 0.0, 0.0));
        let ground = SAMPLE_SKY.color(Vec3::NEG_Y);
        let toward_sun = SAMPLE_SKY.color(SAMPLE_SKY.toward_sun.normalize());
        let away_from_sun = SAMPLE_SKY.color(
            Vec3::new(
                -SAMPLE_SKY.toward_sun.x,
                SAMPLE_SKY.toward_sun.y,
                -SAMPLE_SKY.toward_sun.z,
            )
            .normalize(),
        );

        let expected_horizon = SAMPLE_SKY.horizon_light().to_linear();
        assert!(horizon.to_vec3().distance(expected_horizon.to_vec3()) < 1e-3);
        assert!(zenith.blue > zenith.red, "zenith should be blue");
        assert!(ground.green > ground.blue, "ground should be grassy");
        assert!(
            toward_sun.luminance() > away_from_sun.luminance(),
            "sky around the sun should glow brighter"
        );
    }

    #[test]
    fn sky_mesh_triangles_face_inward_toward_the_camera() {
        let mesh = SAMPLE_SKY.mesh();
        let Some(VertexAttributeValues::Float32x3(positions)) =
            mesh.attribute(Mesh::ATTRIBUTE_POSITION)
        else {
            panic!("expected Float32x3 positions");
        };
        let Some(Indices::U32(indices)) = mesh.indices() else {
            panic!("expected U32 indices");
        };
        let mut checked = 0usize;
        for &[i0, i1, i2] in indices.as_chunks::<3>().0 {
            let a = Vec3::from_array(positions[i0 as usize]);
            let b = Vec3::from_array(positions[i1 as usize]);
            let c = Vec3::from_array(positions[i2 as usize]);
            let normal = (b - a).cross(c - a);
            if normal.length_squared() < 1e-4 {
                continue;
            }
            let centroid = (a + b + c) / 3.0;
            assert!(
                normal.dot(centroid) < 0.0,
                "sky dome triangle should face inward toward the camera"
            );
            checked += 1;
        }
        assert!(checked > 1000);
    }

    fn sky_test_app() -> App {
        let mut app = App::new();
        app.init_resource::<Assets<Mesh>>();
        app.init_resource::<Assets<StandardMaterial>>();
        app.add_plugins(SkyPlugin);
        app
    }

    #[test]
    fn open_sky_hides_only_the_dome_in_high_quality_while_clouds_and_horizon_stay_visible() {
        let mut app = sky_test_app();
        let open_cam = app
            .world_mut()
            .spawn((
                GameplayCamera,
                Camera::default(),
                Transform::from_xyz(10.0, 2.0, -5.0),
                OpenSky,
                SAMPLE_SKY,
            ))
            .id();
        let sky_only_cam = app
            .world_mut()
            .spawn((
                GameplayCamera,
                Camera::default(),
                Transform::from_xyz(-4.0, 8.0, 12.0),
                SkyDome {
                    horizon_layers: &[],
                    ..SAMPLE_SKY
                },
            ))
            .id();

        let dome_visibility = |app: &mut App, cam: Entity| {
            app.world_mut()
                .query_filtered::<(&SkyPart, &Visibility), With<SkyDomeSphere>>()
                .iter(app.world())
                .find(|(part, _)| part.camera == cam)
                .map(|(_, vis)| *vis)
        };
        let clouds_visibility = |app: &mut App, cam: Entity| {
            app.world_mut()
                .query_filtered::<(&SkyPart, &Visibility), With<DriftingClouds>>()
                .iter(app.world())
                .find(|(part, _)| part.camera == cam)
                .map(|(_, vis)| *vis)
        };
        let part_count = |app: &mut App, cam: Entity| {
            app.world_mut()
                .query::<&SkyPart>()
                .iter(app.world())
                .filter(|part| part.camera == cam)
                .count()
        };

        // Standard quality: domes, horizon ridges, and clouds are spawned and visible.
        app.update();
        assert_eq!(part_count(&mut app, open_cam), 3);
        assert_eq!(part_count(&mut app, sky_only_cam), 2);
        assert_eq!(
            dome_visibility(&mut app, open_cam),
            Some(Visibility::Inherited)
        );
        assert_eq!(
            dome_visibility(&mut app, sky_only_cam),
            Some(Visibility::Inherited)
        );

        // High quality: OpenSky hides only its sky dome sphere; clouds stay visible, and
        // non-OpenSky cameras keep their dome visible too.
        app.insert_resource(DisplaySettings {
            high_quality: true,
            ..default()
        });
        app.update();
        assert_eq!(
            dome_visibility(&mut app, open_cam),
            Some(Visibility::Hidden)
        );
        assert_eq!(
            clouds_visibility(&mut app, open_cam),
            Some(Visibility::Inherited)
        );
        assert_eq!(
            dome_visibility(&mut app, sky_only_cam),
            Some(Visibility::Inherited)
        );

        // Back to standard quality: OpenSky dome reappears.
        app.insert_resource(DisplaySettings {
            high_quality: false,
            ..default()
        });
        app.update();
        assert_eq!(
            dome_visibility(&mut app, open_cam),
            Some(Visibility::Inherited)
        );

        // Despawning a camera cleans up all its sky parts (dome, horizon, clouds).
        app.world_mut().entity_mut(open_cam).despawn();
        app.update();
        assert_eq!(part_count(&mut app, open_cam), 0);
        assert_eq!(part_count(&mut app, sky_only_cam), 2);
    }

    #[test]
    fn sky_parts_follow_camera_and_clouds_drift() {
        let mut app = sky_test_app();
        let mut time = Time::<()>::default();
        time.advance_by(Duration::from_secs(10));
        app.insert_resource(time);

        let cam = app
            .world_mut()
            .spawn((
                GameplayCamera,
                Camera::default(),
                Transform::from_xyz(1.0, 2.0, 3.0),
                SAMPLE_SKY,
            ))
            .id();
        app.update();

        let moved = Vec3::new(42.0, 9.5, -18.0);
        app.world_mut()
            .get_mut::<Transform>(cam)
            .unwrap()
            .translation = moved;
        app.update();

        let dome_pos = app
            .world_mut()
            .query_filtered::<(&SkyPart, &Transform), With<SkyDomeSphere>>()
            .iter(app.world())
            .find(|(part, _)| part.camera == cam)
            .map(|(_, tf)| tf.translation);
        assert_eq!(dome_pos, Some(moved));

        let clouds_tf = app
            .world_mut()
            .query_filtered::<(&SkyPart, &Transform), With<DriftingClouds>>()
            .iter(app.world())
            .find(|(part, _)| part.camera == cam)
            .map(|(_, tf)| *tf)
            .expect("clouds spawned");
        assert_eq!(clouds_tf.translation, Vec3::new(42.0, 0.0, -18.0));
        assert!(
            clouds_tf.rotation.angle_between(Quat::IDENTITY) > 0.05,
            "clouds should drift over time"
        );
    }

    #[test]
    fn the_menus_sky_is_only_drawn_behind_the_menus() {
        let mut app = sky_test_app();
        let layer = RenderLayers::layer(MENU_SCENE_LAYER);
        app.world_mut().spawn((
            MenuBackdropCamera,
            Camera::default(),
            Transform::default(),
            layer.clone(),
            SAMPLE_SKY,
        ));
        app.update();

        let mut drawn = app
            .world_mut()
            .query_filtered::<Option<&RenderLayers>, With<Mesh3d>>();
        let layers: Vec<_> = drawn.iter(app.world()).collect();
        assert_eq!(
            layers.len(),
            4,
            "the dome, the sun, the hills and the clouds"
        );
        assert!(layers.into_iter().all(|on| on == Some(&layer)));
    }

    #[test]
    fn sky_dome_hands_off_to_atmosphere_when_surroundings_activates_camera() {
        use bevy::light::EnvironmentMapLight;
        use bevy::light::atmosphere::ScatteringMedium;
        use bevy::pbr::AtmosphereSettings;

        use crate::minigames::lighting::LightingPlugin;
        use crate::minigames::surroundings::{Surroundings, SurroundingsPlugin};

        let mut app = App::new();
        app.init_resource::<Assets<Image>>();
        app.init_resource::<Assets<Mesh>>();
        app.init_resource::<Assets<StandardMaterial>>();
        app.init_resource::<Assets<ScatteringMedium>>();
        app.add_plugins((SurroundingsPlugin, LightingPlugin, SkyPlugin));

        let surroundings = Surroundings {
            sky: Color::linear_rgb(0.2, 0.5, 0.9),
            horizon: Color::linear_rgb(0.8, 0.85, 0.95),
            walls: Color::linear_rgb(0.3, 0.4, 0.3),
            ground: Color::linear_rgb(0.2, 0.5, 0.2),
            wall_height: 0.2,
            sun_glow: Color::WHITE,
            toward_sun: Vec3::Y,
        };
        let cam = app
            .world_mut()
            .spawn((
                GameplayCamera,
                Camera3d::default(),
                OpenSky,
                SAMPLE_SKY,
                surroundings,
                AmbientLight::default(),
            ))
            .id();

        let dome_visibility = |app: &mut App| {
            app.world_mut()
                .query_filtered::<(&SkyPart, &Visibility), With<SkyDomeSphere>>()
                .iter(app.world())
                .find(|(part, _)| part.camera == cam)
                .map(|(_, vis)| *vis)
        };

        // Standard quality: sky dome is visible and atmosphere is off.
        app.update();
        assert_eq!(dome_visibility(&mut app), Some(Visibility::Inherited));
        assert!(app.world().get::<AtmosphereSettings>(cam).is_none());

        // Turn high quality on: once surroundings finishes baking, atmosphere attaches and dome hides.
        app.insert_resource(DisplaySettings {
            high_quality: true,
            ..default()
        });
        app.update();
        app.world_mut()
            .entity_mut(cam)
            .insert(EnvironmentMapLight::default());
        app.update();
        assert!(app.world().get::<AtmosphereSettings>(cam).is_some());
        assert_eq!(dome_visibility(&mut app), Some(Visibility::Hidden));
    }
}
