//! How every 3D minigame is lit: [`sunlight`] that casts the shadows, a dim [`fill_light`] for
//! what's in the shade, and a [`Glow`] around bright things. [`DisplaySettings`] turns shadows and
//! glow on and off, also while playing.

use bevy::anti_alias::contrast_adaptive_sharpening::ContrastAdaptiveSharpening;
use bevy::anti_alias::smaa::Smaa;
use bevy::camera::Hdr;
use bevy::core_pipeline::prepass::{DeferredPrepass, DepthPrepass, MotionVectorPrepass, NormalPrepass};
use bevy::light::atmosphere::ScatteringMedium;
use bevy::light::{Atmosphere, CascadeShadowConfig, CascadeShadowConfigBuilder, SunDisk};
use bevy::pbr::{
    AtmosphereSettings, ContactShadows, DefaultOpaqueRendererMethod, ScreenSpaceAmbientOcclusion,
    ScreenSpaceReflections,
};
use bevy::post_process::bloom::{Bloom, BloomCompositeMode, BloomPrefilter};
use bevy::post_process::motion_blur::MotionBlur;
use bevy::prelude::*;
use bevy::render::view::{ColorGrading, ColorGradingGlobal, ColorGradingSection};

use crate::camera::GameplayCamera;
use crate::display::DisplaySettings;

/// How far from the camera [`arena_shadows`] reach, in metres.
pub const ARENA_SHADOW_DISTANCE: f32 = 30.0;
/// The nearer part of them, which gets a sharper shadow map of its own.
const ARENA_SHARP_SHADOW_DISTANCE: f32 = 22.0;

/// On a minigame's camera: what's brighter than `above` glows, unless [`DisplaySettings::glow`] is
/// off.
///
/// White in full sunlight is about `illuminance / 3000`. Keep `above` over that, and only what's
/// [made brighter](brighter) glows, while the rest stays sharp.
#[derive(Component, Debug, Clone, Copy, PartialEq)]
pub struct Glow {
    pub above: f32,
    /// How strong it is, from 0 to 1. A bright scene needs more for it to show.
    pub strength: f32,
}

impl Glow {
    fn bloom(self) -> Bloom {
        Bloom {
            intensity: self.strength,
            prefilter: BloomPrefilter {
                threshold: self.above,
                threshold_softness: 0.15,
            },
            composite_mode: BloomCompositeMode::Additive,
            ..Bloom::NATURAL
        }
    }
}

/// Marker on [`sunlight`], the only light that casts shadows.
#[derive(Component)]
struct Sun;

/// Marker on a 3D [`GameplayCamera`] that currently has High Quality rendering effects attached.
#[derive(Component)]
struct HighQualityApplied;

/// Marker on an open-sky 3D [`GameplayCamera`] that should render a procedural [`Atmosphere`] when
/// [`DisplaySettings::high_quality`] is enabled.
#[derive(Component, Debug, Clone, Copy, Default)]
pub struct OpenSky;

/// Opt-in per-object [`MotionBlur`] on a 3D [`GameplayCamera`] while
/// [`DisplaySettings::high_quality`] is enabled.
#[derive(Component, Debug, Clone, Copy)]
pub struct SpeedBlur {
    pub shutter_angle: f32,
    pub samples: u32,
}

#[derive(Component)]
struct EarthAtmosphere;

#[derive(Resource)]
struct SharedEarthMedium(Handle<ScatteringMedium>);

/// Applies [`DisplaySettings`] to every [`Glow`], all [`sunlight`], and 3D High Quality effects.
pub struct LightingPlugin;

impl Plugin for LightingPlugin {
    fn build(&self, app: &mut App) {
        // Every frame, so it also applies to a minigame that just started.
        app.add_systems(
            Update,
            (
                apply_glow,
                apply_shadows,
                apply_high_quality,
                apply_atmosphere,
                remake_materials,
            ),
        );
    }
}

fn apply_glow(
    display: Option<Res<DisplaySettings>>,
    cameras: Query<(Entity, &Glow, Has<Bloom>)>,
    mut commands: Commands,
) {
    let wanted = display.map(|display| *display).unwrap_or_default().glow;
    for (camera, glow, glows) in &cameras {
        if wanted && !glows {
            commands.entity(camera).insert(glow.bloom());
        } else if glows && !wanted {
            commands.entity(camera).remove::<(Bloom, Hdr)>();
        }
    }
}

fn apply_shadows(
    display: Option<Res<DisplaySettings>>,
    mut suns: Query<&mut DirectionalLight, With<Sun>>,
) {
    let display = display.map(|display| *display).unwrap_or_default();
    let contact = display.shadows && display.high_quality;
    for mut sun in &mut suns {
        if sun.shadow_maps_enabled != display.shadows {
            sun.shadow_maps_enabled = display.shadows;
        }
        if sun.contact_shadows_enabled != contact {
            sun.contact_shadows_enabled = contact;
        }
    }
}

type HighQualityCameras<'w, 's> = Query<
    'w,
    's,
    (Entity, Has<HighQualityApplied>, Option<&'static SpeedBlur>),
    (With<GameplayCamera>, With<Camera3d>),
>;

/// Toggle SSAO, contact shadows, screen-space reflections, SMAA, CAS
/// (`ContrastAdaptiveSharpening`), optional [`MotionBlur`] ([`SpeedBlur`]), and deferred opaque
/// rendering on 3D gameplay cameras according to [`DisplaySettings::high_quality`].
fn apply_high_quality(
    display: Option<Res<DisplaySettings>>,
    mut opaque_method: Option<ResMut<DefaultOpaqueRendererMethod>>,
    cameras: HighQualityCameras,
    mut commands: Commands,
) {
    let wanted = display
        .map(|display| *display)
        .unwrap_or_default()
        .high_quality;
    if let Some(method) = opaque_method.as_deref_mut() {
        if wanted {
            method.set_to_deferred();
        } else {
            method.set_to_forward();
        }
    }
    for (camera, applied, speed_blur) in &cameras {
        if wanted && !applied {
            let mut entity = commands.entity(camera);
            entity.insert((
                HighQualityApplied,
                Msaa::Off,
                Smaa::default(),
                ContrastAdaptiveSharpening {
                    sharpening_strength: 0.35,
                    ..default()
                },
                ScreenSpaceAmbientOcclusion::default(),
                ScreenSpaceReflections::default(),
                ContactShadows::default(),
            ));
            if let Some(blur) = speed_blur {
                entity.insert(MotionBlur {
                    shutter_angle: blur.shutter_angle,
                    samples: blur.samples,
                });
            }
        } else if applied && !wanted {
            commands
                .entity(camera)
                .remove::<(
                    HighQualityApplied,
                    Smaa,
                    ContrastAdaptiveSharpening,
                    ScreenSpaceAmbientOcclusion,
                    ScreenSpaceReflections,
                    ContactShadows,
                    MotionBlur,
                    MotionVectorPrepass,
                    DepthPrepass,
                    NormalPrepass,
                    DeferredPrepass,
                )>()
                .insert(Msaa::default());
        }
    }
}

/// Have every material made again when [`DisplaySettings::high_quality`] changes while playing. Each
/// is made for either forward or deferred rendering, whichever was on at the time. With the other,
/// glossy paint turns grey, or nothing is drawn at all.
fn remake_materials(
    display: Option<Res<DisplaySettings>>,
    materials: Option<ResMut<Assets<StandardMaterial>>>,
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
        debug!("Remaking {} materials", materials.len());
        // Going through them this way marks them as changed.
        for _ in materials.iter_mut() {}
    }
}

type OpenSkyCameras<'w, 's> = Query<
    'w,
    's,
    (Entity, Has<AtmosphereSettings>),
    (With<GameplayCamera>, With<Camera3d>, With<OpenSky>),
>;

/// Attach procedural [`Atmosphere`] scattering to [`OpenSky`] 3D cameras while
/// [`DisplaySettings::high_quality`] is enabled.
fn apply_atmosphere(
    display: Option<Res<DisplaySettings>>,
    mediums: Option<ResMut<Assets<ScatteringMedium>>>,
    shared: Option<Res<SharedEarthMedium>>,
    open_sky_cameras: OpenSkyCameras,
    any_atmo_cameras: Query<Entity, (With<GameplayCamera>, With<AtmosphereSettings>)>,
    atmospheres: Query<Entity, With<EarthAtmosphere>>,
    mut commands: Commands,
) {
    let wanted = display
        .map(|display| *display)
        .unwrap_or_default()
        .high_quality;
    if wanted && !open_sky_cameras.is_empty() {
        for (camera, has_atmo) in &open_sky_cameras {
            if !has_atmo {
                commands.entity(camera).insert(AtmosphereSettings::default());
            }
        }
        if atmospheres.is_empty() {
            let medium = if let Some(shared) = shared {
                Some(shared.0.clone())
            } else if let Some(mut mediums) = mediums {
                let handle = mediums.add(ScatteringMedium::earth(256, 256));
                commands.insert_resource(SharedEarthMedium(handle.clone()));
                Some(handle)
            } else {
                None
            };
            if let Some(medium) = medium {
                commands.spawn((EarthAtmosphere, Atmosphere::earth(medium)));
            }
        }
    } else {
        for camera in &any_atmo_cameras {
            commands.entity(camera).remove::<AtmosphereSettings>();
        }
        for atmosphere in &atmospheres {
            commands.entity(atmosphere).despawn();
        }
    }
}

/// A minigame's main light, shining from `from` towards the middle. It casts `shadows`, unless
/// [`DisplaySettings::shadows`] is off.
pub fn sunlight(
    color: Color,
    illuminance: f32,
    from: Vec3,
    shadows: CascadeShadowConfig,
) -> impl Bundle {
    (
        Sun,
        DirectionalLight {
            color,
            illuminance,
            ..default()
        },
        SunDisk::EARTH,
        shadows,
        Transform::from_translation(from).looking_at(Vec3::ZERO, Vec3::Y),
    )
}

/// Shadows for a camera that moves through its world. They reach `distance` metres from it, and
/// are sharpest nearer than `sharp`.
pub fn shadows(sharp: f32, distance: f32) -> CascadeShadowConfig {
    CascadeShadowConfigBuilder {
        first_cascade_far_bound: sharp,
        maximum_distance: distance,
        ..default()
    }
    .build()
}

/// Shadows for a small arena that a camera sees all of from one place. Bevy's own reach 150 m, in
/// four shadow maps. These end just past the arena, so they need only two, both sharper.
pub fn arena_shadows() -> CascadeShadowConfig {
    CascadeShadowConfigBuilder {
        num_cascades: 2,
        first_cascade_far_bound: ARENA_SHARP_SHADOW_DISTANCE,
        maximum_distance: ARENA_SHADOW_DISTANCE,
        ..default()
    }
    .build()
}

/// A dim light shining from `from` towards the middle, so that the sides [`sunlight`] doesn't reach
/// keep their shape. It casts no shadows, which makes it nearly free.
pub fn fill_light(color: Color, illuminance: f32, from: Vec3) -> impl Bundle {
    (
        DirectionalLight {
            color,
            illuminance,
            shadow_maps_enabled: false,
            ..default()
        },
        Transform::from_translation(from).looking_at(Vec3::ZERO, Vec3::Y),
    )
}

/// Subtle filmic [`ColorGrading`] for a 3D minigame camera: color `temperature` (`+` warm,
/// `-` cool), `post_saturation` after tonemapping, and midtone `contrast`.
pub fn color_grading(temperature: f32, post_saturation: f32, contrast: f32) -> ColorGrading {
    ColorGrading {
        global: ColorGradingGlobal {
            temperature,
            post_saturation,
            ..default()
        },
        midtones: ColorGradingSection {
            contrast,
            ..default()
        },
        ..default()
    }
}

/// `color`, `times` as bright: brighter than white, it [glows](Glow). Just as see-through as
/// before.
pub fn brighter(color: Color, times: f32) -> Color {
    let color = color.to_linear();
    (color * times).with_alpha(color.alpha).into()
}

#[cfg(test)]
mod tests {
    use bevy::camera::Hdr;
    use bevy::post_process::bloom::Bloom;
    use bevy::prelude::*;

    use super::{Glow, LightingPlugin, arena_shadows, brighter, fill_light, sunlight};
    use crate::display::DisplaySettings;

    const GLOW: Glow = Glow {
        above: 4.0,
        strength: 0.35,
    };

    #[test]
    fn glow_and_shadows_follow_the_display_settings() {
        let mut app = App::new();
        app.add_plugins(LightingPlugin);
        let world = app.world_mut();
        let camera = world.spawn(GLOW).id();
        let plain_camera = world.spawn(Camera::default()).id();
        let sun = world
            .spawn(sunlight(Color::WHITE, 1.0, Vec3::Y, arena_shadows()))
            .id();
        let fill = world.spawn(fill_light(Color::WHITE, 1.0, Vec3::ONE)).id();
        let casts = |app: &App, light| {
            let light = app.world().get::<DirectionalLight>(light);
            light.unwrap().shadow_maps_enabled
        };

        // On by default.
        app.update();
        assert!(app.world().get::<Bloom>(camera).is_some());
        assert!(app.world().get::<Bloom>(plain_camera).is_none());
        assert!(casts(&app, sun));
        assert!(!casts(&app, fill), "only the sun casts shadows");

        app.insert_resource(DisplaySettings {
            glow: false,
            shadows: false,
            ..default()
        });
        app.update();
        assert!(app.world().get::<Bloom>(camera).is_none());
        let hdr = app.world().get::<Hdr>(camera);
        assert!(hdr.is_none(), "the UI needn't match it");
        assert!(!casts(&app, sun));

        app.insert_resource(DisplaySettings::default());
        app.update();
        assert!(app.world().get::<Bloom>(camera).is_some());
        assert!(casts(&app, sun));
        assert!(!casts(&app, fill), "turning shadows on is for the sun only");
    }

    #[test]
    fn brighter_keeps_how_see_through_a_color_is() {
        let color = brighter(Color::linear_rgba(0.5, 0.25, 0.0, 0.4), 6.0).to_linear();
        assert_eq!(color, LinearRgba::new(3.0, 1.5, 0.0, 0.4));
    }

    #[test]
    fn color_grading_sets_temperature_saturation_and_midtone_contrast() {
        use bevy::render::view::ColorGrading;

        let graded = super::color_grading(0.04, 1.08, 1.06);
        let default = ColorGrading::default();
        assert!((graded.global.temperature - 0.04).abs() < 1e-6);
        assert!((graded.global.post_saturation - 1.08).abs() < 1e-6);
        assert!((graded.midtones.contrast - 1.06).abs() < 1e-6);
        assert!((graded.global.exposure - default.global.exposure).abs() < 1e-6);
        assert_eq!(graded.shadows, default.shadows);
        assert_eq!(graded.highlights, default.highlights);
    }

    #[test]
    fn materials_are_remade_only_when_high_quality_changes() {
        let mut app = App::new();
        app.add_plugins((TaskPoolPlugin::default(), AssetPlugin::default()));
        app.init_asset::<StandardMaterial>();
        app.add_plugins(LightingPlugin);
        let material = app
            .world_mut()
            .resource_mut::<Assets<StandardMaterial>>()
            .add(StandardMaterial::default());
        let remade = |app: &mut App, high_quality, glow| {
            app.insert_resource(DisplaySettings {
                high_quality,
                glow,
                ..default()
            });
            app.update();
            let mut events = app
                .world_mut()
                .resource_mut::<Messages<AssetEvent<StandardMaterial>>>();
            events.drain().any(|event| event.is_modified(&material))
        };
        assert!(!remade(&mut app, false, true), "it was just made");
        assert!(remade(&mut app, true, true));
        assert!(!remade(&mut app, true, false), "only the glow changed");
        assert!(remade(&mut app, false, false));
    }

    #[test]
    fn high_quality_toggles_ssao_ssr_contact_shadows_smaa_and_msaa_on_3d_cameras() {
        use bevy::anti_alias::contrast_adaptive_sharpening::ContrastAdaptiveSharpening;
        use bevy::anti_alias::smaa::Smaa;
        use bevy::pbr::{
            ContactShadows, DefaultOpaqueRendererMethod, ScreenSpaceAmbientOcclusion,
            ScreenSpaceReflections,
        };

        use crate::camera::GameplayCamera;

        let mut app = App::new();
        app.init_resource::<DefaultOpaqueRendererMethod>();
        app.add_plugins(LightingPlugin);
        let world = app.world_mut();
        let cam = world.spawn((GameplayCamera, Camera3d::default())).id();
        let sun = world
            .spawn(sunlight(Color::WHITE, 1.0, Vec3::Y, arena_shadows()))
            .id();
        let fill = world.spawn(fill_light(Color::WHITE, 1.0, Vec3::ONE)).id();
        let casts_shadow = |app: &App, light| {
            app.world()
                .get::<DirectionalLight>(light)
                .unwrap()
                .shadow_maps_enabled
        };
        let casts_contact = |app: &App, light| {
            app.world()
                .get::<DirectionalLight>(light)
                .unwrap()
                .contact_shadows_enabled
        };

        // Off by default.
        app.update();
        assert!(
            app.world()
                .get::<ScreenSpaceAmbientOcclusion>(cam)
                .is_none()
        );
        assert!(app.world().get::<ScreenSpaceReflections>(cam).is_none());
        assert!(app.world().get::<ContactShadows>(cam).is_none());
        assert!(app.world().get::<Smaa>(cam).is_none());
        assert!(
            app.world()
                .get::<ContrastAdaptiveSharpening>(cam)
                .is_none()
        );
        assert!(!casts_contact(&app, sun));
        assert!(!casts_contact(&app, fill));

        // Turn High Quality on (with shadows enabled by default).
        app.insert_resource(DisplaySettings {
            high_quality: true,
            ..default()
        });
        app.update();
        assert!(
            app.world()
                .get::<ScreenSpaceAmbientOcclusion>(cam)
                .is_some()
        );
        assert!(app.world().get::<ScreenSpaceReflections>(cam).is_some());
        assert!(app.world().get::<ContactShadows>(cam).is_some());
        assert!(app.world().get::<Smaa>(cam).is_some());
        assert!(
            app.world()
                .get::<ContrastAdaptiveSharpening>(cam)
                .is_some()
        );
        assert_eq!(*app.world().get::<Msaa>(cam).unwrap(), Msaa::Off);
        assert!(casts_contact(&app, sun));
        assert!(!casts_contact(&app, fill));

        // Turn shadows off while High Quality stays on.
        app.insert_resource(DisplaySettings {
            high_quality: true,
            shadows: false,
            ..default()
        });
        app.update();
        assert!(!casts_shadow(&app, sun));
        assert!(!casts_contact(&app, sun));

        // Turn High Quality back off with shadows enabled again.
        app.insert_resource(DisplaySettings {
            high_quality: false,
            shadows: true,
            ..default()
        });
        app.update();
        assert!(
            app.world()
                .get::<ScreenSpaceAmbientOcclusion>(cam)
                .is_none()
        );
        assert!(app.world().get::<ScreenSpaceReflections>(cam).is_none());
        assert!(app.world().get::<ContactShadows>(cam).is_none());
        assert!(app.world().get::<Smaa>(cam).is_none());
        assert!(
            app.world()
                .get::<ContrastAdaptiveSharpening>(cam)
                .is_none()
        );
        assert_eq!(*app.world().get::<Msaa>(cam).unwrap(), Msaa::default());
        assert!(casts_shadow(&app, sun));
        assert!(!casts_contact(&app, sun));
    }

    #[test]
    fn open_sky_cameras_get_atmosphere_only_in_high_quality() {
        use bevy::light::atmosphere::ScatteringMedium;
        use bevy::pbr::AtmosphereSettings;

        use super::{EarthAtmosphere, OpenSky};
        use crate::camera::GameplayCamera;

        let mut app = App::new();
        app.init_resource::<Assets<ScatteringMedium>>();
        app.add_plugins(LightingPlugin);
        let world = app.world_mut();
        let sky_cam = world
            .spawn((GameplayCamera, Camera3d::default(), OpenSky))
            .id();
        let plain_cam = world.spawn((GameplayCamera, Camera3d::default())).id();
        let atmo_count = |app: &mut App| {
            app.world_mut()
                .query_filtered::<(), With<EarthAtmosphere>>()
                .iter(app.world())
                .count()
        };

        // Off by default.
        app.update();
        assert!(app.world().get::<AtmosphereSettings>(sky_cam).is_none());
        assert!(app.world().get::<AtmosphereSettings>(plain_cam).is_none());
        assert_eq!(atmo_count(&mut app), 0);

        // Enabled in high quality for OpenSky cameras only.
        app.insert_resource(DisplaySettings {
            high_quality: true,
            ..default()
        });
        app.update();
        assert!(app.world().get::<AtmosphereSettings>(sky_cam).is_some());
        assert!(app.world().get::<AtmosphereSettings>(plain_cam).is_none());
        assert_eq!(atmo_count(&mut app), 1);

        // Removed again when high quality is disabled.
        app.insert_resource(DisplaySettings {
            high_quality: false,
            ..default()
        });
        app.update();
        assert!(app.world().get::<AtmosphereSettings>(sky_cam).is_none());
        assert!(app.world().get::<AtmosphereSettings>(plain_cam).is_none());
        assert_eq!(atmo_count(&mut app), 0);
    }

    #[test]
    fn speed_blur_toggles_motion_blur_only_on_opt_in_cameras_in_high_quality() {
        use bevy::core_pipeline::prepass::MotionVectorPrepass;
        use bevy::post_process::motion_blur::MotionBlur;

        use super::SpeedBlur;
        use crate::camera::GameplayCamera;

        let mut app = App::new();
        app.add_plugins(LightingPlugin);
        let world = app.world_mut();
        let blur_cam = world
            .spawn((
                GameplayCamera,
                Camera3d::default(),
                SpeedBlur {
                    shutter_angle: 0.35,
                    samples: 2,
                },
            ))
            .id();
        let plain_cam = world.spawn((GameplayCamera, Camera3d::default())).id();

        app.update();
        assert!(app.world().get::<MotionBlur>(blur_cam).is_none());
        assert!(app.world().get::<MotionBlur>(plain_cam).is_none());

        app.insert_resource(DisplaySettings {
            high_quality: true,
            ..default()
        });
        app.update();
        let blur = app
            .world()
            .get::<MotionBlur>(blur_cam)
            .expect("SpeedBlur camera gets MotionBlur");
        assert!((blur.shutter_angle - 0.35).abs() < 1e-6);
        assert_eq!(blur.samples, 2);
        assert!(app.world().get::<MotionVectorPrepass>(blur_cam).is_some());
        assert!(app.world().get::<MotionBlur>(plain_cam).is_none());

        app.insert_resource(DisplaySettings {
            high_quality: false,
            ..default()
        });
        app.update();
        assert!(app.world().get::<MotionBlur>(blur_cam).is_none());
        assert!(app.world().get::<MotionVectorPrepass>(blur_cam).is_none());
    }
}
