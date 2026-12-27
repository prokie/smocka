//! Light from all around: a camera's [`Surroundings`] shine on everything it sees, and are what
//! shiny things reflect. With [`DisplaySettings::high_quality`] on they replace the camera's
//! [`AmbientLight`], which is the same from every side. They light the floor just as brightly, so the
//! setting changes the light's shape, not how bright the minigame is.
//!
//! They also replace its [`ScreenSpaceReflections`], which are grainy on anything but a mirror.

use bevy::asset::RenderAssetUsages;
use bevy::light::{EnvironmentMapLight, GeneratedEnvironmentMapLight};
use bevy::pbr::ScreenSpaceReflections;
use bevy::pbr::generate::generate_environment_map_light;
use bevy::prelude::*;
use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat};

use crate::display::DisplaySettings;

/// The width of each side of the cube the surroundings are painted on, in pixels. Has to be a power
/// of two. They have no fine detail, so it can be small.
const SIZE: u32 = 64;
/// How gradually the ground, the walls and the sky turn into each other, as a part of the height.
const EDGE: f32 = 0.05;
/// The most frames a camera stays [`Hidden`]. It takes about three, but a GPU that can't make the
/// light never does.
const MOST_FRAMES_HIDDEN: u8 = 10;

/// What's around a minigame, on its 3D camera next to its [`AmbientLight`]. Only how the colours
/// compare matters: the [`AmbientLight`] says how [bright](brightness) they are together.
#[derive(Component, Debug, Clone, Copy, PartialEq)]
pub struct Surroundings {
    /// The sky straight up.
    pub sky: Color,
    /// The sky just above the walls.
    pub horizon: Color,
    pub walls: Color,
    pub ground: Color,
    /// How high up the walls reach, from 0 (level with the camera) to 1 (straight up).
    pub wall_height: f32,
    /// What the sky is brighter by around the sun, and where that is.
    pub sun_glow: Color,
    pub toward_sun: Vec3,
}

impl Surroundings {
    /// The colour seen in `direction`, which is a unit vector.
    fn seen(&self, direction: Vec3) -> LinearRgba {
        let height = direction.y;
        let sky = self
            .horizon
            .to_linear()
            .mix(&self.sky.to_linear(), smooth(self.wall_height, 1.0, height));
        let near_sun = direction
            .dot(self.toward_sun.normalize_or_zero())
            .max(0.0)
            .powi(12);
        let sky = sky + self.sun_glow.to_linear() * near_sun;
        let above_ground = self.walls.to_linear().mix(
            &sky,
            smooth(self.wall_height - EDGE, self.wall_height + EDGE, height),
        );
        self.ground
            .to_linear()
            .mix(&above_ground, smooth(-EDGE, EDGE, height))
    }

    /// A cube map of what's [seen](Self::seen) each way, which lights the floor with a brightness of 1.
    fn cube_map(&self) -> Image {
        let mut pixels = Vec::with_capacity((6 * SIZE * SIZE) as usize);
        let (mut on_floor, mut total) = (0.0, 0.0);
        for face in 0..6 {
            for y in 0..SIZE {
                for x in 0..SIZE {
                    let at = (Vec2::new(x as f32, y as f32) + 0.5) / SIZE as f32 * 2.0 - 1.0;
                    let direction = cube_direction(face, at);
                    // Pixels in a face's corners cover less of the view.
                    let covers = direction.length_squared().powf(-1.5);
                    let direction = direction.normalize();
                    let color = self.seen(direction);
                    // The floor gets the most light from straight above, and none from below.
                    let reaches_floor = covers * direction.y.max(0.0);
                    on_floor += color.luminance() * reaches_floor;
                    total += reaches_floor;
                    pixels.push(((x, y, face), color));
                }
            }
        }
        let scale = if on_floor > 0.0 {
            total / on_floor
        } else {
            0.0
        };
        let mut image = Image::new_fill(
            Extent3d {
                width: SIZE,
                height: SIZE,
                depth_or_array_layers: 6,
            },
            TextureDimension::D2,
            &[0; 8],
            TextureFormat::Rgba16Float,
            RenderAssetUsages::default(),
        );
        for ((x, y, face), color) in pixels {
            let color = (color * scale).with_alpha(1.0);
            image
                .set_color_at_3d(x, y, face, color.into())
                .expect("every pixel is in the image, and its format can be painted");
        }
        image
    }
}

/// 0 up to `from`, 1 past `to`, and a smooth curve in between. With nothing in between, as for the
/// sky over walls that reach straight up, it's a step.
fn smooth(from: f32, to: f32, value: f32) -> f32 {
    if to <= from {
        return if value < from { 0.0 } else { 1.0 };
    }
    let t = ((value - from) / (to - from)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// The direction in the world of a point on a cube map's `face`, from -1 to 1 across and down it.
/// Cube maps are left-handed, so `z` is the other way round than in a cube map's own directions.
fn cube_direction(face: u32, at: Vec2) -> Vec3 {
    let Vec2 { x, y } = at;
    match face {
        0 => Vec3::new(1.0, -y, x),
        1 => Vec3::new(-1.0, -y, -x),
        2 => Vec3::new(x, 1.0, -y),
        3 => Vec3::new(x, -1.0, y),
        4 => Vec3::new(x, -y, -1.0),
        _ => Vec3::new(-x, -y, 1.0),
    }
}

/// How brightly `ambient` lights something white. Its colour dims it too.
fn brightness(ambient: &AmbientLight) -> f32 {
    ambient.brightness * ambient.color.to_linear().luminance()
}

/// On a camera its [`Surroundings`] light: how bright its [`AmbientLight`] was, to go back to.
#[derive(Component)]
struct ReplacedAmbient(f32);

/// On a camera that draws nothing until its light is ready, and for how many more frames at most.
///
/// Each way to light a minigame needs shaders of its own, which take the GPU's driver a while the
/// first time. Drawing even one frame without the light would have it make the shaders for that
/// first, and leave the screen empty for over a second longer.
#[derive(Component)]
struct Hidden(u8);

/// Reads the [`Surroundings`] of cameras. Change them before this for it to apply the same frame.
#[derive(SystemSet, Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct SurroundingsSystems;

/// Lights cameras by their [`Surroundings`] while [`DisplaySettings::high_quality`] is on.
pub struct SurroundingsPlugin;

impl Plugin for SurroundingsPlugin {
    fn build(&self, app: &mut App) {
        // Every frame, so it also applies to a minigame that just started.
        app.add_systems(
            Update,
            // The light Bevy makes can be drawn from the next frame on, so that's when what it
            // replaces goes.
            (drop_what_is_replaced, light_by_surroundings)
                .chain()
                .in_set(SurroundingsSystems)
                .before(generate_environment_map_light),
        );
    }
}

/// Cameras that have [`Surroundings`], or still have the light of some they had.
type SurroundedCameras<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        Option<Ref<'static, Surroundings>>,
        &'static mut Camera,
        &'static mut AmbientLight,
        Option<&'static ReplacedAmbient>,
    ),
    Or<(With<Surroundings>, With<ReplacedAmbient>)>,
>;

/// Cameras lit by their [`Surroundings`], or about to be once Bevy has made an
/// [`EnvironmentMapLight`] from them.
type LitCameras<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static mut Camera,
        Option<&'static mut Hidden>,
        &'static mut AmbientLight,
        Has<EnvironmentMapLight>,
        Has<ScreenSpaceReflections>,
    ),
    With<ReplacedAmbient>,
>;

fn light_by_surroundings(
    display: Option<Res<DisplaySettings>>,
    mut cameras: SurroundedCameras,
    images: Option<ResMut<Assets<Image>>>,
    mut commands: Commands,
) {
    let Some(mut images) = images else {
        return;
    };
    let high_quality = display
        .map(|display| *display)
        .unwrap_or_default()
        .high_quality;
    for (entity, surroundings, mut camera, mut ambient, replaced) in &mut cameras {
        let wanted = surroundings.filter(|_| high_quality);
        let outdated = wanted.as_ref().is_none_or(|wanted| wanted.is_changed());
        if let Some(&ReplacedAmbient(brightness)) = replaced
            && outdated
        {
            ambient.brightness = brightness;
            camera.is_active = true;
            let mut entity = commands.entity(entity);
            entity.remove::<(
                Hidden,
                ReplacedAmbient,
                GeneratedEnvironmentMapLight,
                EnvironmentMapLight,
            )>();
            if high_quality {
                entity.insert(ScreenSpaceReflections::default());
            }
        }
        if let Some(surroundings) = wanted
            && (outdated || replaced.is_none())
        {
            camera.is_active = false;
            commands.entity(entity).insert((
                Hidden(MOST_FRAMES_HIDDEN),
                ReplacedAmbient(ambient.brightness),
                GeneratedEnvironmentMapLight {
                    environment_map: images.add(surroundings.cube_map()),
                    intensity: brightness(&ambient),
                    ..default()
                },
            ));
        }
    }
}

/// Bevy adds the [`EnvironmentMapLight`] itself, once it has made one from the surroundings, and the
/// camera can draw with it. On a GPU that can't do that it never does, and the camera keeps what it
/// had.
fn drop_what_is_replaced(mut cameras: LitCameras, mut commands: Commands) {
    for (entity, mut camera, hidden, mut ambient, lit, reflects_screen) in &mut cameras {
        if let Some(mut hidden) = hidden {
            hidden.0 = hidden.0.saturating_sub(1);
            if lit || hidden.0 == 0 {
                camera.is_active = true;
                commands.entity(entity).remove::<Hidden>();
            }
        }
        if !lit {
            continue;
        }
        if ambient.brightness > 0.0 {
            ambient.brightness = 0.0;
        }
        if reflects_screen {
            commands.entity(entity).remove::<ScreenSpaceReflections>();
        }
    }
}

#[cfg(test)]
mod tests {
    use bevy::light::{EnvironmentMapLight, GeneratedEnvironmentMapLight};
    use bevy::pbr::ScreenSpaceReflections;
    use bevy::prelude::*;

    use super::{MOST_FRAMES_HIDDEN, SIZE, Surroundings, SurroundingsPlugin, cube_direction};
    use crate::display::DisplaySettings;

    const YARD: Surroundings = Surroundings {
        sky: Color::linear_rgb(0.1, 0.2, 0.9),
        horizon: Color::linear_rgb(0.8, 0.6, 0.4),
        walls: Color::linear_rgb(0.1, 0.1, 0.1),
        ground: Color::linear_rgb(0.4, 0.3, 0.2),
        wall_height: 0.3,
        sun_glow: Color::BLACK,
        toward_sun: Vec3::X,
    };

    #[test]
    fn walls_stand_between_the_ground_and_the_sky() {
        let close = |seen: LinearRgba, color: Color| {
            let (seen, color) = (seen.to_vec3(), color.to_linear().to_vec3());
            assert!(seen.distance(color) < 1e-3, "{seen} should be {color}");
        };
        close(YARD.seen(Vec3::Y), YARD.sky);
        close(YARD.seen(Vec3::NEG_Y), YARD.ground);
        close(
            YARD.seen(Vec3::new(0.0, 0.15, -1.0).normalize()),
            YARD.walls,
        );
    }

    #[test]
    fn the_sky_glows_only_around_the_sun() {
        let sunny = Surroundings {
            sun_glow: Color::WHITE,
            toward_sun: Vec3::new(2.0, 2.0, 0.0),
            ..YARD
        };
        let toward = Vec3::new(1.0, 1.0, 0.0).normalize();
        let away = Vec3::new(-1.0, 1.0, 0.0).normalize();
        assert!(sunny.seen(toward).luminance() > YARD.seen(toward).luminance() + 0.9);
        assert!((sunny.seen(away).luminance() - YARD.seen(away).luminance()).abs() < 1e-3);
    }

    #[test]
    fn walls_of_any_height_can_be_seen() {
        for wall_height in [0.0, 0.5, 1.0] {
            let walled = Surroundings {
                wall_height,
                ..YARD
            };
            for direction in [Vec3::Y, Vec3::NEG_Y, Vec3::X, Vec3::new(0.6, 0.8, 0.0)] {
                let seen = walled.seen(direction).to_vec3();
                assert!(seen.is_finite(), "{wall_height}, {direction}: {seen}");
            }
        }
    }

    #[test]
    fn surroundings_light_the_floor_with_a_brightness_of_one() {
        // However bright the colours are, as only how they compare matters.
        for times in [0.1, 1.0, 7.0] {
            let bright = |color: Color| Color::from(color.to_linear() * times);
            let map = Surroundings {
                sky: bright(YARD.sky),
                horizon: bright(YARD.horizon),
                walls: bright(YARD.walls),
                ground: bright(YARD.ground),
                ..YARD
            }
            .cube_map();
            let (mut light, mut total) = (0.0, 0.0);
            for face in 0..6 {
                for y in 0..SIZE {
                    for x in 0..SIZE {
                        let at = (Vec2::new(x as f32, y as f32) + 0.5) / SIZE as f32 * 2.0 - 1.0;
                        let direction = cube_direction(face, at);
                        let reaches_floor = direction.length_squared().powf(-1.5)
                            * direction.normalize().y.max(0.0);
                        let color = map.get_color_at_3d(x, y, face).unwrap().to_linear();
                        light += color.luminance() * reaches_floor;
                        total += reaches_floor;
                    }
                }
            }
            assert!((light / total - 1.0).abs() < 0.01, "{}", light / total);
        }
    }

    #[test]
    fn surroundings_replace_the_ambient_light_only_in_high_quality() {
        let mut app = App::new();
        app.init_resource::<Assets<Image>>();
        app.add_plugins(SurroundingsPlugin);
        let ambient = AmbientLight {
            brightness: 420.0,
            ..default()
        };
        let camera = app.world_mut().spawn((YARD, ambient)).id();
        let brightness = |app: &App| app.world().get::<AmbientLight>(camera).unwrap().brightness;
        let set = |app: &mut App, high_quality| {
            app.insert_resource(DisplaySettings {
                high_quality,
                ..default()
            });
            // As `LightingPlugin` does.
            let mut camera = app.world_mut().entity_mut(camera);
            if high_quality {
                camera.insert(ScreenSpaceReflections::default());
            } else {
                camera.remove::<ScreenSpaceReflections>();
            }
            app.update();
        };
        let has_map = |app: &App| {
            let world = app.world();
            world.get::<GeneratedEnvironmentMapLight>(camera).is_some()
        };
        let reflects_screen =
            |app: &App| app.world().get::<ScreenSpaceReflections>(camera).is_some();
        let draws = |app: &App| app.world().get::<Camera>(camera).unwrap().is_active;

        // Off by default.
        app.update();
        assert!(!has_map(&app) && draws(&app));
        assert_eq!(brightness(&app).to_bits(), 420.0_f32.to_bits());

        // Nothing goes until Bevy has made the light that replaces it, nor is anything drawn.
        set(&mut app, true);
        app.update();
        assert!(has_map(&app) && !draws(&app));
        assert_eq!(brightness(&app).to_bits(), 420.0_f32.to_bits());
        assert!(reflects_screen(&app));

        let light = EnvironmentMapLight {
            diffuse_map: default(),
            specular_map: default(),
            intensity: 420.0,
            rotation: Quat::IDENTITY,
            affects_lightmapped_mesh_diffuse: true,
        };
        app.world_mut().entity_mut(camera).insert(light);
        app.update();
        assert!(draws(&app));
        assert_eq!(brightness(&app).to_bits(), 0.0_f32.to_bits());
        assert!(!reflects_screen(&app));

        set(&mut app, false);
        assert!(!has_map(&app));
        assert!(app.world().get::<EnvironmentMapLight>(camera).is_none());
        assert_eq!(brightness(&app).to_bits(), 420.0_f32.to_bits());
        assert!(!reflects_screen(&app));

        // An arena without surroundings gets everything back.
        set(&mut app, true);
        app.world_mut().entity_mut(camera).remove::<Surroundings>();
        app.update();
        assert!(!has_map(&app) && draws(&app));
        assert_eq!(brightness(&app).to_bits(), 420.0_f32.to_bits());
        assert!(reflects_screen(&app));
    }

    #[test]
    fn surroundings_are_as_bright_as_a_coloured_ambient_light() {
        let mut app = App::new();
        app.init_resource::<Assets<Image>>();
        app.add_plugins(SurroundingsPlugin);
        app.insert_resource(DisplaySettings {
            high_quality: true,
            ..default()
        });
        let ambient = AmbientLight {
            color: Color::linear_rgb(0.5, 0.5, 0.5),
            brightness: 400.0,
            ..default()
        };
        let camera = app.world_mut().spawn((YARD, ambient)).id();
        app.update();
        let map = app.world().get::<GeneratedEnvironmentMapLight>(camera);
        let intensity = map.unwrap().intensity;
        assert!((intensity - 200.0).abs() < 0.1, "{intensity}");
    }

    #[test]
    fn a_gpu_that_cannot_make_the_light_draws_with_the_ambient_one() {
        let mut app = App::new();
        app.init_resource::<Assets<Image>>();
        app.add_plugins(SurroundingsPlugin);
        app.insert_resource(DisplaySettings {
            high_quality: true,
            ..default()
        });
        let camera = app.world_mut().spawn((YARD, AmbientLight::default())).id();
        let draws = |app: &App| app.world().get::<Camera>(camera).unwrap().is_active;
        app.update();
        assert!(!draws(&app));
        // Without a renderer nothing makes the light, just like on such a GPU.
        for _ in 0..MOST_FRAMES_HIDDEN {
            app.update();
        }
        assert!(draws(&app));
        assert!(app.world().get::<AmbientLight>(camera).unwrap().brightness > 0.0);
    }
}
