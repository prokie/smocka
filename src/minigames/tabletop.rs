//! What the 3D minigames played on a table share: Pong, Pong Royale and Curve Fever. Each is
//! simulated flat, in the world units of the virtual screen, and only drawn in 3D: `(x, y)` is at
//! `(x, 0, -y)` on the table, scaled by [`WORLD_SCALE`].
//!
//! [`table_camera`] looks down at the whole table, [`spawn_table_lights`] lights it (see
//! [`lighting`](super::lighting)), and [`pinned`] puts UI over a point on it.

use std::f32::consts::FRAC_PI_2;

use bevy::camera::CameraUpdateSystems;
use bevy::light::NotShadowCaster;
use bevy::picking::Pickable;
use bevy::prelude::*;
use bevy::ui::UiSystems;

use super::impact::{ShakeCameras, ShakyCamera};
use super::lighting::{Glow, arena_shadows, brighter, color_grading, fill_light, sunlight};
use super::model::Model;
use super::surroundings::Surroundings;
use crate::camera::{GameplayCamera, gameplay_camera_3d};
use crate::session::SessionPhase;

/// Metres per world unit of the simulation. The virtual screen's 640×360 units are 19.2×10.8 m.
pub(super) const WORLD_SCALE: f32 = 0.03;

const AMBIENT_COLOR: Color = Color::srgb(0.72, 0.80, 1.0);
const AMBIENT_BRIGHTNESS: f32 = 260.0;
/// A lamp over the table. Dimmer than in the other 3D minigames, so what glows stands out.
const LAMP_COLOR: Color = Color::srgb(1.0, 0.97, 0.93);
const LAMP_ILLUMINANCE: f32 = 6_000.0;
const LAMP_FROM: Vec3 = Vec3::new(-6.0, 20.0, 7.0);
/// On the side of things away from the lamp.
const FILL_COLOR: Color = Color::srgb(0.46, 0.60, 1.0);
const FILL_ILLUMINANCE: f32 = 1_500.0;
const FILL_FROM: Vec3 = Vec3::new(11.0, 8.0, 5.0);

/// What the paddles, rails and table reflect: a dim room under the lamp. The [`table_camera`] adds
/// the glow of the minigame's own neon around it.
const ROOM_SURROUNDINGS: Surroundings = Surroundings {
    sky: Color::srgb(0.46, 0.54, 0.80),
    horizon: Color::srgb(0.32, 0.38, 0.60),
    walls: Color::BLACK,
    ground: Color::srgb(0.27, 0.32, 0.50),
    wall_height: 0.1,
    sun_glow: Color::linear_rgb(0.6, 0.56, 0.5),
    toward_sun: LAMP_FROM,
};

/// What's brighter than this glows: a little more than white in the lamp's light.
const GLOW: Glow = Glow {
    above: 2.6,
    strength: 0.3,
};

/// How far a hard hit can shake the camera, in metres.
const SHAKE_REACH: f32 = 0.26;
/// The screen shape [`TableView::half_height`] is for.
const VIEW_ASPECT: f32 = 16.0 / 9.0;

/// The frames in the dark under a table: how much larger than it they are on every side, and how
/// far down, in metres.
const DEPTHS: [(f32, f32); 4] = [(1.6, -4.5), (3.0, -9.0), (4.8, -14.5), (7.0, -21.0)];
const DEPTHS_THICKNESS: f32 = 0.08;
/// They fade into the dark between these distances from the camera, in metres. Everything on the
/// table is nearer.
const DEPTHS_FADE: (f32, f32) = (29.0, 54.0);

/// The space a [`pinned`] label is centred in, in pixels.
const PIN_WIDTH: f32 = 260.0;

/// Where `position` in the simulation is, `height` metres above the table.
pub(super) fn to_world(position: Vec2, height: f32) -> Vec3 {
    Vec3::new(position.x * WORLD_SCALE, height, -position.y * WORLD_SCALE)
}

/// The simulation's position for something drawn at `at`, whatever its height.
pub(super) fn from_world(at: Vec3) -> Vec2 {
    Vec2::new(at.x, -at.z) / WORLD_SCALE
}

/// Turns something that points along `+x` to `angle`, in radians anticlockwise seen from above, as
/// in the simulation.
pub(super) fn facing(angle: f32) -> Quat {
    Quat::from_rotation_y(angle)
}

/// Lies a flat mesh, such as a circle or a rectangle, on the table. Its `+y` points away from the
/// camera, like the simulation's.
pub(super) fn flat_on_table() -> Quat {
    Quat::from_rotation_x(-FRAC_PI_2)
}

/// How much of the table a [`table_camera`] sees. The player's field of view setting doesn't
/// apply: everyone sees all of it.
#[derive(Component, Debug, Clone, Copy, PartialEq)]
pub(super) struct TableView {
    /// How tall the view is, as the tangent of half its angle, on a 16:9 screen. Narrower screens
    /// see more above and below, so the table still fits.
    half_height: f32,
    /// Shows this share of it: less than 1 is closer up.
    pub(super) zoom: f32,
}

impl TableView {
    pub(super) const fn new(half_height: f32) -> Self {
        Self {
            half_height,
            zoom: 1.0,
        }
    }

    /// The vertical angle of view on a screen `aspect` times as wide as tall.
    fn angle(self, aspect: f32) -> f32 {
        2.0 * (self.half_height * self.zoom * (VIEW_ASPECT / aspect).max(1.0)).atan()
    }
}

/// Keeps every [`TableView`] fit to the window, and [`pinned`] labels in their place.
pub(super) struct TabletopPlugin;

impl Plugin for TabletopPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            PostUpdate,
            (
                fit_views.in_set(FitViews).before(CameraUpdateSystems),
                place_pinned
                    .in_set(PlacePinned)
                    .after(ShakeCameras)
                    .after(CameraUpdateSystems)
                    .before(UiSystems::Layout),
            ),
        );
    }
}

/// When cameras are fit to their [`TableView`], in `PostUpdate`: systems that zoom run before this.
#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
pub(super) struct FitViews;

/// When [`Pinned`] labels are placed, in `PostUpdate`: systems that move one run before this.
#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
pub(super) struct PlacePinned;

/// The camera for the minigame played in `phase`, at `place` in front of `backdrop`. What shines on
/// the table reflects its `neon`.
pub(super) fn table_camera(
    phase: SessionPhase,
    place: Transform,
    view: TableView,
    backdrop: Color,
    neon: Color,
) -> impl Bundle {
    (
        gameplay_camera_3d(phase),
        ShakyCamera::reaching(SHAKE_REACH),
        color_grading(0.03, 1.08, 1.05),
        view,
        Projection::Perspective(PerspectiveProjection {
            fov: view.angle(VIEW_ASPECT),
            aspect_ratio: VIEW_ASPECT,
            ..default()
        }),
        Camera {
            clear_color: ClearColorConfig::Custom(backdrop),
            ..default()
        },
        AmbientLight {
            color: AMBIENT_COLOR,
            brightness: AMBIENT_BRIGHTNESS,
            ..default()
        },
        Surroundings {
            walls: neon,
            ..ROOM_SURROUNDINGS
        },
        DistanceFog {
            color: backdrop,
            falloff: FogFalloff::Linear {
                start: DEPTHS_FADE.0,
                end: DEPTHS_FADE.1,
            },
            ..default()
        },
        GLOW,
        place,
    )
}

/// Light the table of the minigame played in `phase`.
pub(super) fn spawn_table_lights(commands: &mut Commands, phase: SessionPhase) {
    commands.spawn((
        sunlight(LAMP_COLOR, LAMP_ILLUMINANCE, LAMP_FROM, arena_shadows()),
        DespawnOnExit(phase),
    ));
    commands.spawn((
        fill_light(FILL_COLOR, FILL_ILLUMINANCE, FILL_FROM),
        DespawnOnExit(phase),
    ));
}

/// Shared semi-gloss lacquered material for neon tabletops, catching moving lights and
/// screen-space reflections cleanly without washing out colours.
pub(super) fn table_solid_material() -> StandardMaterial {
    StandardMaterial {
        perceptual_roughness: 0.28,
        reflectance: 0.55,
        metallic: 0.08,
        clearcoat: 0.35,
        clearcoat_perceptual_roughness: 0.22,
        ..default()
    }
}

/// The parts of a table that never move, in one mesh for each way they're lit.
#[derive(Default)]
pub(super) struct Table {
    /// In the table's own light.
    pub(super) solid: Model,
    /// As bright as its colours, whatever the light. [`Table::add_neon`] makes it glow.
    pub(super) neon: Model,
}

impl Table {
    /// Add a box of `size` with its middle at `at`, in the table's own light.
    pub(super) fn add_box(&mut self, size: Vec3, color: Color, at: Vec3) {
        self.solid.add(
            Cuboid::from_size(size),
            color,
            Transform::from_translation(at),
        );
    }

    /// Add a box of `size` with its middle at `at`, `glow` times as bright as `color`.
    pub(super) fn add_neon(&mut self, size: Vec3, color: Color, glow: f32, at: Vec3) {
        self.neon.add(
            Cuboid::from_size(size),
            brighter(color, glow),
            Transform::from_translation(at),
        );
    }

    /// Add frames in `color` going down into the dark, under a table of `size` metres.
    pub(super) fn add_depths(&mut self, size: Vec2, color: Color) {
        for (wider, down) in DEPTHS {
            let half = size * 0.5 + wider;
            let along_x = Vec3::new(2.0 * half.x, DEPTHS_THICKNESS, DEPTHS_THICKNESS);
            let along_z = Vec3::new(DEPTHS_THICKNESS, DEPTHS_THICKNESS, 2.0 * half.y);
            for side in [-1.0, 1.0] {
                self.add_neon(along_x, color, 1.0, Vec3::new(0.0, down, side * half.y));
                self.add_neon(along_z, color, 1.0, Vec3::new(side * half.x, down, 0.0));
            }
        }
    }

    /// Put it in the world of the minigame played in `phase`.
    pub(super) fn spawn(
        self,
        commands: &mut Commands,
        meshes: &mut Assets<Mesh>,
        materials: &mut Assets<StandardMaterial>,
        phase: SessionPhase,
    ) {
        // The colours are the models' own.
        let solid = materials.add(table_solid_material());
        let neon = materials.add(StandardMaterial {
            unlit: true,
            ..default()
        });
        commands.spawn((
            Mesh3d(meshes.add(self.solid.build())),
            MeshMaterial3d(solid),
            Transform::default(),
            DespawnOnExit(phase),
        ));
        commands.spawn((
            Mesh3d(meshes.add(self.neon.build())),
            MeshMaterial3d(neon),
            NotShadowCaster,
            Transform::default(),
            DespawnOnExit(phase),
        ));
    }
}

fn fit_views(mut cameras: Query<(&TableView, &mut Projection)>) {
    for (view, mut projection) in &mut cameras {
        let Projection::Perspective(perspective) = projection.as_ref() else {
            continue;
        };
        let angle = view.angle(perspective.aspect_ratio);
        if (perspective.fov - angle).abs() > 1e-5
            && let Projection::Perspective(perspective) = projection.as_mut()
        {
            perspective.fov = angle;
        }
    }
}

/// On a UI node that stays over a point in the world. Made by [`pinned`].
#[derive(Component, Debug, Clone, Copy, PartialEq)]
pub(super) struct Pinned {
    pub(super) at: Vec3,
}

/// A place on screen for UI over the point `at`, in the minigame played in `phase`: its children
/// are centred on that point.
pub(super) fn pinned(phase: SessionPhase, at: Vec3) -> impl Bundle {
    (
        Pinned { at },
        DespawnOnExit(phase),
        // Until it has been placed.
        Visibility::Hidden,
        Pickable::IGNORE,
        // No height, so its children stick out as far above the point as below it.
        Node {
            position_type: PositionType::Absolute,
            width: px(PIN_WIDTH),
            height: px(0),
            justify_content: JustifyContent::Center,
            align_items: AlignItems::Center,
            ..default()
        },
    )
}

fn place_pinned(
    camera: Option<Single<(&Camera, &Transform), With<GameplayCamera>>>,
    mut labels: Query<(&Pinned, &mut Node, &mut Visibility)>,
) {
    let Some(camera) = camera else {
        return;
    };
    let (camera, place) = *camera;
    // Its `GlobalTransform` is still the last frame's. It has no parent, so it's this.
    let place = GlobalTransform::from(*place);
    for (label, mut node, mut visibility) in &mut labels {
        let Ok(at) = camera.world_to_viewport(&place, label.at) else {
            visibility.set_if_neq(Visibility::Hidden);
            continue;
        };
        let margin = 8.0;
        let mut left_px = at.x - PIN_WIDTH * 0.5;
        if let Some(viewport) = camera.logical_viewport_size() {
            let max_left = (viewport.x - PIN_WIDTH - margin).max(margin);
            left_px = left_px.clamp(margin, max_left);
        }
        let (left, top) = (px(left_px), px(at.y));
        if (node.left, node.top) != (left, top) {
            (node.left, node.top) = (left, top);
        }
        visibility.set_if_neq(Visibility::Inherited);
    }
}

/// Panics unless a camera at `place` sees all of a table between the simulation's `min` and `max`,
/// up to `height` metres above it, on any screen, in reach of the shadows and clear of the fog.
#[cfg(test)]
pub(super) fn assert_table_in_view(
    place: Transform,
    view: TableView,
    [min, max]: [Vec2; 2],
    height: f32,
) {
    use super::lighting::ARENA_SHADOW_DISTANCE;

    let camera = place.to_matrix().inverse();
    let corners = [min, max, Vec2::new(min.x, max.y), Vec2::new(max.x, min.y)];
    for corner in corners.into_iter().flat_map(|corner| {
        [0.0, height].map(|height| camera.transform_point3(to_world(corner, height)))
    }) {
        assert!(-corner.z < ARENA_SHADOW_DISTANCE, "{corner}: no shadows");
        assert!(corner.length() < DEPTHS_FADE.0, "{corner} fades");
        for aspect in [1.0, 4.0 / 3.0, VIEW_ASPECT, 21.0 / 9.0] {
            let half_height = (view.angle(aspect) * 0.5).tan();
            let (x, y) = (corner.x / -corner.z, corner.y / -corner.z);
            assert!(y.abs() < half_height, "{corner} at {aspect}: {y}");
            assert!(x.abs() < half_height * aspect, "{corner} at {aspect}: {x}");
        }
    }
}

#[cfg(test)]
mod tests {
    use std::f32::consts::{FRAC_PI_2, PI};

    use bevy::prelude::*;

    use super::{
        PIN_WIDTH, Pinned, TableView, VIEW_ASPECT, facing, fit_views, flat_on_table, from_world,
        place_pinned, table_camera, to_world,
    };
    use crate::camera::GameplayCamera;
    use crate::minigames::Minigame;
    use crate::session::SessionPhase;

    #[test]
    fn the_table_is_the_simulation_seen_from_above() {
        let position = Vec2::new(120.0, -45.0);
        assert!(from_world(to_world(position, 0.7)).distance(position) < 1e-3);
        for angle in [0.0, 0.4, FRAC_PI_2, PI, -1.2] {
            let expected = to_world(Vec2::from_angle(angle), 0.0).normalize();
            assert!(expected.distance(facing(angle) * Vec3::X) < 1e-5, "{angle}");
        }
        // A picture lying on the table isn't mirrored, and is the right way up.
        assert!((flat_on_table() * Vec3::X).distance(Vec3::X) < 1e-5);
        assert!((flat_on_table() * Vec3::Y).distance(to_world(Vec2::Y, 0.0).normalize()) < 1e-5);
        assert!((flat_on_table() * Vec3::Z).distance(Vec3::Y) < 1e-5);
    }

    #[test]
    fn narrow_screens_and_zooming_out_see_more() {
        let view = TableView::new(0.4);
        assert_eq!(view.angle(21.0 / 9.0), view.angle(VIEW_ASPECT));
        assert!(view.angle(1.0) > view.angle(VIEW_ASPECT));
        let closer = TableView { zoom: 0.9, ..view };
        assert!(closer.angle(VIEW_ASPECT) < view.angle(VIEW_ASPECT));
    }

    #[test]
    fn table_camera_starts_with_the_view_aspect_so_fit_views_does_not_widen_frame_one() {
        use bevy::ecs::system::RunSystemOnce;

        let view = TableView::new(0.285);
        let mut world = World::new();
        let camera = world
            .spawn(table_camera(
                SessionPhase::Playing(Minigame::TwoPlayerPong),
                Transform::IDENTITY,
                view,
                Color::BLACK,
                Color::WHITE,
            ))
            .id();
        world.run_system_once(fit_views).unwrap();
        let Projection::Perspective(perspective) = world.get::<Projection>(camera).unwrap() else {
            panic!("expected perspective projection");
        };
        assert!((perspective.fov - view.angle(VIEW_ASPECT)).abs() < 1e-6);
        assert!((perspective.aspect_ratio - VIEW_ASPECT).abs() < 1e-6);
    }

    #[test]
    fn place_pinned_keeps_labels_inside_the_viewport() {
        use bevy::camera::{ComputedCameraValues, RenderTargetInfo, Viewport};
        use bevy::ecs::system::RunSystemOnce;

        let mut world = World::new();
        let size = UVec2::new(1280, 720);
        let view = TableView::new(0.253);
        let cam_transform = Transform::from_translation(Vec3::new(0.0, 19.0, 9.6))
            .looking_at(Vec3::new(0.0, 0.0, 0.45), Vec3::Y);
        let mut projection = Projection::Perspective(PerspectiveProjection {
            fov: view.angle(VIEW_ASPECT),
            aspect_ratio: VIEW_ASPECT,
            ..default()
        });
        projection.update(size.x as f32, size.y as f32);
        let camera = Camera {
            computed: ComputedCameraValues {
                clip_from_view: projection.get_clip_from_view(),
                target_info: Some(RenderTargetInfo {
                    physical_size: size,
                    scale_factor: 1.0,
                }),
                ..default()
            },
            viewport: Some(Viewport {
                physical_size: size,
                ..default()
            }),
            ..default()
        };
        world.spawn((GameplayCamera, camera, projection, cam_transform));
        // Far to the right edge so the un-clamped label would extend beyond 1280 px.
        let label = world
            .spawn((
                Pinned {
                    at: to_world(Vec2::new(280.0, 0.0), 0.0),
                },
                Node::default(),
                Visibility::Hidden,
            ))
            .id();
        world.run_system_once(place_pinned).unwrap();
        let Val::Px(left) = world.get::<Node>(label).unwrap().left else {
            panic!("expected pixel left");
        };
        assert!(
            left + PIN_WIDTH <= 1280.0 - 8.0 + 1e-3,
            "label overflows right edge: left={left}"
        );
    }
}
