//! Local-only visuals for Blend In: one fixed camera over the whole square, and in `visuals/` the
//! square itself with everything on and around it, the people, what only this player sees (which one
//! is theirs, and where their errand is), the pigeons, the effects and the HUD.
//!
//! Nothing here may tell people more than the host meant them to know. On the host, everyone's
//! [`Person`](super::figure::Person) and [`Errand`](super::errands::Errand) are at hand, so what's
//! drawn from them has to be this player's own.

mod effects;
mod figures;
mod hud;
mod markers;
mod pigeons;
mod scenery;

use bevy::prelude::*;

use super::PHASE;
use super::sounds::BlendInSoundsPlugin;
use super::square::CAMERA_EYE;
use effects::EffectsPlugin;
pub use effects::{BellRang, OwnErrandDone, Pounced};
use figures::FiguresPlugin;
use hud::HudPlugin;
use markers::MarkersPlugin;
use pigeons::PigeonsPlugin;
use scenery::SceneryPlugin;
use smocka_shared::camera::{GameplayCamera, gameplay_camera_3d};
use smocka_shared::minigames::impact::ShakyCamera;
use smocka_shared::minigames::lighting::{
    Glow, arena_shadows, color_grading, fill_light, sunlight,
};
use smocka_shared::minigames::surroundings::Surroundings;

const BACKDROP_COLOR: Color = Color::srgb(0.62, 0.78, 0.60);
const AMBIENT_COLOR: Color = Color::srgb(0.86, 0.92, 1.0);
const AMBIENT_BRIGHTNESS: f32 = 420.0;
const SUN_COLOR: Color = Color::srgb(1.0, 0.94, 0.82);
const SUN_ILLUMINANCE: f32 = 9_500.0;
const SUN_FROM: Vec3 = Vec3::new(-9.0, 17.0, 10.0);
/// On the side of things away from the sun.
const FILL_COLOR: Color = Color::srgb(0.66, 0.78, 1.0);
const FILL_ILLUMINANCE: f32 = 1_700.0;
const FILL_FROM: Vec3 = Vec3::new(12.0, 10.0, 6.0);

/// What brass, water and windows reflect: a summer sky over warm stone.
const SURROUNDINGS: Surroundings = Surroundings {
    sky: Color::srgb(0.46, 0.68, 0.96),
    horizon: Color::srgb(0.86, 0.92, 0.98),
    walls: Color::srgb(0.70, 0.60, 0.48),
    ground: Color::srgb(0.62, 0.55, 0.45),
    wall_height: 0.25,
    sun_glow: Color::linear_rgb(1.0, 0.92, 0.76),
    toward_sun: SUN_FROM,
};

/// What's brighter than this glows: a little more than anything in the sun.
const GLOW: Glow = Glow {
    above: 4.2,
    strength: 0.30,
};

/// What the camera looks at, from [`CAMERA_EYE`].
const CAMERA_TARGET: Vec3 = Vec3::new(0.0, 0.0, -0.45);
/// How far a hard hit can shake it, in metres.
const CAMERA_SHAKE_REACH: f32 = 0.26;
/// How tall the view is, as the tangent of half its angle, on a 16:9 screen. Narrower screens see
/// more above and below, so the square still fits. The player's field of view setting doesn't
/// apply: everyone sees the whole square.
const VIEW_HALF_HEIGHT: f32 = 0.42;
const VIEW_ASPECT: f32 = 16.0 / 9.0;

/// A place on the ground (x, z), `height` metres up.
fn above(ground: Vec2, height: f32) -> Vec3 {
    Vec3::new(ground.x, height, ground.y)
}

/// Turns a model, whose front is towards `+z`, to face `way` over the ground (x, z).
fn facing(way: Vec2) -> Quat {
    Quat::from_rotation_y(way.x.atan2(way.y))
}

/// Lies a flat mesh, such as a circle, on the ground.
fn flat_on_ground() -> Quat {
    Quat::from_rotation_x(-std::f32::consts::FRAC_PI_2)
}

/// Draws the round and plays its sounds. Kept separate from [`BlendInPlugin`](super::BlendInPlugin)
/// so headless tests never touch rendering.
pub struct BlendInVisualsPlugin;

impl Plugin for BlendInVisualsPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            BlendInSoundsPlugin,
            SceneryPlugin,
            FiguresPlugin,
            MarkersPlugin,
            PigeonsPlugin,
            EffectsPlugin,
            HudPlugin,
        ));
        app.add_systems(OnEnter(PHASE), spawn_camera_and_sun);
        app.add_systems(Update, fit_view.run_if(in_state(PHASE)));
    }
}

fn spawn_camera_and_sun(mut commands: Commands) {
    commands.spawn((
        gameplay_camera_3d(PHASE),
        ShakyCamera::reaching(CAMERA_SHAKE_REACH),
        color_grading(0.03, 1.10, 1.05),
        Projection::Perspective(PerspectiveProjection {
            fov: view_angle(VIEW_ASPECT),
            ..default()
        }),
        Camera {
            clear_color: ClearColorConfig::Custom(BACKDROP_COLOR),
            ..default()
        },
        AmbientLight {
            color: AMBIENT_COLOR,
            brightness: AMBIENT_BRIGHTNESS,
            ..default()
        },
        SURROUNDINGS,
        GLOW,
        camera_at_rest(),
    ));
    commands.spawn((
        sunlight(SUN_COLOR, SUN_ILLUMINANCE, SUN_FROM, arena_shadows()),
        DespawnOnExit(PHASE),
    ));
    commands.spawn((
        fill_light(FILL_COLOR, FILL_ILLUMINANCE, FILL_FROM),
        DespawnOnExit(PHASE),
    ));
}

/// The camera when it isn't shaking.
fn camera_at_rest() -> Transform {
    Transform::from_translation(CAMERA_EYE).looking_at(CAMERA_TARGET, Vec3::Y)
}

/// The vertical angle of view that shows the whole square on a screen `aspect` times as wide as
/// tall.
fn view_angle(aspect: f32) -> f32 {
    2.0 * (VIEW_HALF_HEIGHT * (VIEW_ASPECT / aspect).max(1.0)).atan()
}

/// Keep the whole square in view as the window changes shape.
fn fit_view(mut cameras: Query<&mut Projection, With<GameplayCamera>>) {
    for mut projection in &mut cameras {
        let Projection::Perspective(perspective) = projection.as_ref() else {
            continue;
        };
        let angle = view_angle(perspective.aspect_ratio);
        if (perspective.fov - angle).abs() > 1e-4
            && let Projection::Perspective(perspective) = projection.as_mut()
        {
            perspective.fov = angle;
        }
    }
}

#[cfg(test)]
mod tests {
    use bevy::math::{Vec2, Vec3};

    use super::{VIEW_ASPECT, above, camera_at_rest, facing, view_angle};
    use crate::config::FIGURE_HEIGHT;
    use crate::square::{GATES, HALF_SIZE};
    use smocka_shared::minigames::lighting::ARENA_SHADOW_DISTANCE;

    #[test]
    fn the_whole_square_and_its_gates_are_in_view_on_any_screen() {
        let camera = camera_at_rest().to_matrix().inverse();
        let corners = [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)]
            .map(|side| Vec2::from(side) * HALF_SIZE);
        let gates = GATES.map(|gate| gate.at + gate.out * 0.5);
        let seen: Vec<Vec3> = corners
            .into_iter()
            .chain(gates)
            .flat_map(|at| [0.0, FIGURE_HEIGHT + 0.6].map(|height| above(at, height)))
            .map(|point| camera.transform_point3(point))
            .collect();
        for at in &seen {
            assert!(-at.z < ARENA_SHADOW_DISTANCE, "{at} is too far for shadows");
        }
        for aspect in [1.0, 4.0 / 3.0, VIEW_ASPECT, 21.0 / 9.0] {
            let half_height = (view_angle(aspect) * 0.5).tan();
            for at in &seen {
                let (x, y) = (at.x / -at.z, at.y / -at.z);
                assert!(y.abs() < half_height, "{at} at {aspect}");
                assert!(x.abs() < half_height * aspect, "{at} at {aspect}");
            }
        }
    }

    #[test]
    fn models_turn_their_front_the_way_they_face() {
        for way in [Vec2::X, Vec2::NEG_X, Vec2::Y, Vec2::new(0.6, -0.8)] {
            assert!((facing(way) * Vec3::Z).distance(above(way, 0.0)) < 1e-5);
        }
    }
}
