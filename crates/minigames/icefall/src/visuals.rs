//! Local-only 3D visuals, sound and HUD for Icefall Keep: the camera over the hero's shoulder, the
//! night sky that turns to dawn, the keep and its waterfall, everyone in it, and what happens to
//! them.

mod avalanche;
mod effects;
mod figures;
mod flames;
mod hud;
mod keep;
mod labels;
mod shots;
mod sky;
mod snowfall;

pub use figures::{AttackSeen, Stomped, StrikeSeen, hero_model};

use avian3d::physics_transform::PhysicsTransformSystems;
use avian3d::prelude::{SpatialQuery, SpatialQueryFilter};
use bevy::input::mouse::{AccumulatedMouseScroll, MouseScrollPixelsPerLine};
use bevy::prelude::*;
use bevy::window::{CursorOptions, PrimaryWindow};
use lightyear::prelude::LocalTimeline;
use lightyear::prelude::input::native::InputMarker;

use super::PHASE;
use super::body::{Hero, HeroState, Vitals, aim_origin, look_rotation};
use super::fortress::KeepLayer;
use super::keep_input::{KeepInput, LookAngles};
use super::sounds::KeepSoundsPlugin;
use super::spectate::Watched;
use smocka_shared::camera::{
    BASE_VIGNETTE_INTENSITY, GameplayCamera, PlayerFov, VignetteBase, apply_cursor_grab,
    gameplay_camera_3d, release_cursor,
};
use smocka_shared::display::DisplaySettings;
use smocka_shared::minigames::countdown::StartTick;
use smocka_shared::minigames::impact::{ShakeCameras, ShakyCamera};
use smocka_shared::ui::MenuOverlay;

const SHAKE_ANGLE: f32 = 2.6_f32.to_radians();
/// How far behind the shoulder the camera is until the player zooms, and how near and far they can.
const CAMERA_DISTANCE: f32 = 4.0;
const NEAREST_ZOOM: f32 = 1.8;
const FARTHEST_ZOOM: f32 = 9.0;
/// How many times the distance it is after one notch of the scroll wheel towards the hero.
const ZOOM_NOTCH: f32 = 0.86;
/// How fast it glides to where it was zoomed, as an exponential rate (per second).
const ZOOM_RATE: f32 = 12.0;
/// How near the camera gets with something in the way.
const CAMERA_MIN_DISTANCE: f32 = 0.6;
const CAMERA_WALL_MARGIN: f32 = 0.3;
/// Where the camera is before there's a hero to follow, and what it looks at: the whole keep, from
/// out on the lake.
const WAITING_FROM: Vec3 = Vec3::new(-11.0, 6.5, -23.0);
const WAITING_AT: Vec3 = Vec3::new(0.0, 9.0, 24.0);
/// For how much of the countdown the camera stays there, and how long it takes to reach the hero.
const LINGER_SECS: f32 = 0.7;
const SWOOP_SECS: f32 = 1.7;
/// Below this share of their health, the edges of a hero's screen go red.
const LOW_HEALTH: f32 = 0.35;
const LOW_HEALTH_COLOR: Color = Color::srgb(0.20, 0.02, 0.03);
const DOWN_COLOR: Color = Color::srgb(0.05, 0.10, 0.20);

/// Local-only visuals, sound and HUD for Icefall Keep.
pub struct IcefallVisualsPlugin;

impl Plugin for IcefallVisualsPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            KeepSoundsPlugin,
            sky::SkyPlugin,
            snowfall::SnowfallPlugin,
            keep::KeepPlugin,
            flames::FlamesPlugin,
            figures::FiguresPlugin,
            labels::LabelsPlugin,
            shots::ShotsPlugin,
            effects::EffectsPlugin,
            avalanche::AvalanchePlugin,
            hud::HudPlugin,
        ));
        app.init_resource::<Zoom>();
        app.add_systems(OnEnter(PHASE), spawn_camera);
        app.add_systems(OnExit(PHASE), release_cursor);
        app.add_systems(
            Update,
            (grab_cursor, zoom, warn_at_the_edges).run_if(in_state(PHASE)),
        );
        app.add_systems(
            PostUpdate,
            follow_hero
                .in_set(FollowHero)
                .after(PhysicsTransformSystems::PositionToTransform)
                .before(ShakeCameras)
                .run_if(in_state(PHASE)),
        );
    }
}

/// Local only: how far behind the shoulder this player likes the camera. It stays that way from one
/// night to the next.
#[derive(Resource, Debug, Clone, Copy, PartialEq)]
struct Zoom {
    wanted: f32,
    now: f32,
}

impl Default for Zoom {
    fn default() -> Self {
        Self {
            wanted: CAMERA_DISTANCE,
            now: CAMERA_DISTANCE,
        }
    }
}

/// When the camera is put in its place, in `PostUpdate`.
#[derive(SystemSet, Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct FollowHero;

fn spawn_camera(display: Option<Res<DisplaySettings>>, mut commands: Commands) {
    let fov = display.map(|d| *d).unwrap_or_default().fov_radians();
    commands.spawn((
        gameplay_camera_3d(PHASE),
        PlayerFov,
        ShakyCamera::turning(SHAKE_ANGLE),
        sky::look(),
        Projection::Perspective(PerspectiveProjection {
            fov,
            near: 0.05,
            ..default()
        }),
        Transform::from_translation(WAITING_FROM).looking_at(WAITING_AT, Vec3::Y),
    ));
}

/// The mouse turns the view of whoever plays.
fn grab_cursor(
    mut window: Option<Single<(&Window, &mut CursorOptions), With<PrimaryWindow>>>,
    overlays: Query<(), MenuOverlay>,
    own: Query<(), (With<Hero>, With<InputMarker<KeepInput>>)>,
) {
    let Some((window, cursor)) = window.as_deref_mut() else {
        return;
    };
    let grab = window.focused && overlays.is_empty() && !own.is_empty();
    apply_cursor_grab(cursor, grab);
}

/// How far away the camera is after scrolling `lines` from `distance`: up is closer.
fn zoomed(distance: f32, lines: f32) -> f32 {
    (distance * ZOOM_NOTCH.powf(lines)).clamp(NEAREST_ZOOM, FARTHEST_ZOOM)
}

/// The scroll wheel moves the camera closer and further away. In a menu it scrolls that instead.
fn zoom(
    time: Res<Time>,
    scroll: Res<AccumulatedMouseScroll>,
    pixels_per_line: Res<MouseScrollPixelsPerLine>,
    overlays: Query<(), MenuOverlay>,
    mut zoom: ResMut<Zoom>,
) {
    let lines = scroll.to_lines(&pixels_per_line).delta.y;
    let mut next = *zoom;
    if lines != 0.0 && overlays.is_empty() {
        next.wanted = zoomed(next.wanted, lines);
    }
    next.now
        .smooth_nudge(&next.wanted, ZOOM_RATE, time.delta_secs());
    zoom.set_if_neq(next);
}

/// What the edges of the screen look like for a hero with these [`Vitals`].
fn edges(vitals: Option<Vitals>, now: f32) -> VignetteBase {
    let Some(vitals) = vitals else {
        return VignetteBase::DEFAULT;
    };
    if !vitals.is_up() {
        return VignetteBase {
            intensity: 0.62,
            color: DOWN_COLOR,
        };
    }
    let share = vitals.health / vitals.max.max(1.0);
    if share >= LOW_HEALTH {
        return VignetteBase::DEFAULT;
    }
    let severity = 1.0 - share / LOW_HEALTH;
    let pulse = 0.5 + 0.5 * (now * 5.0).sin();
    let color = LOW_HEALTH_COLOR.to_linear() * severity;
    VignetteBase {
        intensity: BASE_VIGNETTE_INTENSITY + severity * (0.24 + 0.10 * pulse),
        color: color.with_alpha(1.0).into(),
    }
}

fn warn_at_the_edges(
    time: Res<Time>,
    own: Query<&Vitals, With<InputMarker<KeepInput>>>,
    mut cameras: Query<&mut VignetteBase, With<GameplayCamera>>,
) {
    let wanted = edges(own.iter().next().copied(), time.elapsed_secs());
    for mut base in &mut cameras {
        if (base.intensity - wanted.intensity).abs() > 1e-5 || base.color != wanted.color {
            *base = wanted;
        }
    }
}

/// How far the camera has come from [`WAITING_FROM`] to the hero, `secs` before play starts, when
/// it counts down for `countdown` seconds.
fn swoop(secs_left: f32, countdown: f32) -> f32 {
    let since = countdown - secs_left - LINGER_SECS.min(countdown * 0.3);
    let t = (since / SWOOP_SECS.min(countdown * 0.6).max(1e-3)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// How long the countdown lasts as it's shown here. Whoever joins later sees the end of the swoop,
/// or none of it.
const SWOOP_COUNTDOWN_SECS: f32 = 3.0;

#[allow(clippy::too_many_arguments)]
fn follow_hero(
    fixed: Res<Time<Fixed>>,
    timeline: Res<LocalTimeline>,
    look: Res<LookAngles>,
    zoom: Res<Zoom>,
    watched: Res<Watched>,
    space: SpatialQuery,
    start: Option<Single<&StartTick>>,
    heroes: Query<(&Hero, &HeroState, &Transform, Has<InputMarker<KeepInput>>)>,
    mut camera: Single<&mut Transform, (With<GameplayCamera>, Without<Hero>)>,
) {
    let Some((_, state, place, own)) = heroes
        .iter()
        .find(|(hero, ..)| Some(hero.owner) == watched.0)
    else {
        return;
    };
    let (yaw, pitch) = if own && look.initialized {
        (look.yaw, look.pitch)
    } else {
        (state.yaw, state.pitch)
    };
    let rotation = look_rotation(yaw, pitch);
    let from = aim_origin(place.translation, yaw);
    let back = rotation * Vec3::Z;
    // Straight back from where shots start, so that they go where the crosshair is.
    let filter = SpatialQueryFilter::from_mask(KeepLayer::Keep);
    let room = Dir3::new(back)
        .ok()
        .and_then(|way| space.cast_ray(from, way, zoom.now, true, &filter))
        .map_or(zoom.now, |hit| {
            (hit.distance - CAMERA_WALL_MARGIN).clamp(CAMERA_MIN_DISTANCE, zoom.now)
        });
    let behind = Transform::from_translation(from + back * room).with_rotation(rotation);

    let secs_left = start.map_or(0.0, |start| {
        let ticks = start.0 - timeline.tick();
        (ticks as f32 - fixed.overstep_fraction()) * fixed.timestep().as_secs_f32()
    });
    let share = if secs_left > 0.0 {
        swoop(secs_left, SWOOP_COUNTDOWN_SECS)
    } else {
        1.0
    };
    **camera = if share >= 1.0 {
        behind
    } else {
        let waiting = Transform::from_translation(WAITING_FROM).looking_at(WAITING_AT, Vec3::Y);
        // Up and over the wall rather than through it.
        let arc = Vec3::Y * 9.0 * (share * std::f32::consts::PI).sin();
        Transform {
            translation: waiting.translation.lerp(behind.translation, share) + arc,
            rotation: waiting.rotation.slerp(behind.rotation, share),
            scale: Vec3::ONE,
        }
    };
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use bevy::ecs::system::RunSystemOnce;
    use bevy::input::mouse::MouseScrollUnit;
    use smocka_shared::ui::OverlayMenu;

    use super::*;
    use crate::body::look_direction;

    #[test]
    fn the_wheel_zooms_within_limits_and_leaves_menus_alone() {
        let mut world = World::new();
        world.init_resource::<Zoom>();
        world.init_resource::<MouseScrollPixelsPerLine>();
        let mut time = Time::<()>::default();
        time.advance_by(Duration::from_secs(1));
        world.insert_resource(time);
        let scroll = |world: &mut World, unit, y| {
            world.insert_resource(AccumulatedMouseScroll {
                unit,
                delta: Vec2::new(0.0, y),
            });
            world.run_system_once(zoom).unwrap();
            *world.resource::<Zoom>()
        };

        let closer = scroll(&mut world, MouseScrollUnit::Line, 1.0);
        assert!(closer.wanted < CAMERA_DISTANCE);
        assert!((closer.now - closer.wanted).abs() < 1e-3, "it glides there");
        // A touchpad scrolls by pixels.
        let back = scroll(&mut world, MouseScrollUnit::Pixel, -100.0);
        assert!((back.wanted - CAMERA_DISTANCE).abs() < 1e-3);
        assert_eq!(
            scroll(&mut world, MouseScrollUnit::Line, 50.0).wanted,
            NEAREST_ZOOM
        );
        let far = scroll(&mut world, MouseScrollUnit::Line, -50.0);
        assert_eq!(far.wanted, FARTHEST_ZOOM);

        world.spawn(OverlayMenu);
        assert_eq!(
            scroll(&mut world, MouseScrollUnit::Line, 5.0).wanted,
            FARTHEST_ZOOM
        );
    }

    #[test]
    fn the_crosshair_points_along_the_way_shots_go() {
        let center = Vec3::new(3.0, 0.9, 8.0);
        for (yaw, pitch) in [(0.0, 0.0), (1.2, -0.5), (-2.4, 0.4)] {
            let from = aim_origin(center, yaw);
            let camera = from + look_rotation(yaw, pitch) * Vec3::Z * CAMERA_DISTANCE;
            let far = from + look_direction(yaw, pitch) * 30.0;
            let sight = (far - camera).normalize();
            assert!(sight.dot(look_direction(yaw, pitch)) > 0.9999);
        }
    }

    #[test]
    fn the_swoop_ends_before_play_starts() {
        assert!(swoop(3.0, 3.0).abs() < 1e-5);
        let halfway = swoop(1.5, 3.0);
        assert!((0.1..0.9).contains(&halfway), "{halfway}");
        assert!((swoop(0.0, 3.0) - 1.0).abs() < 1e-5);
    }

    #[test]
    fn the_edges_of_the_screen_warn_the_weak() {
        let vitals = |health| Vitals {
            health,
            ..Vitals::full(100.0)
        };
        assert_eq!(edges(None, 0.0), VignetteBase::DEFAULT);
        assert_eq!(edges(Some(vitals(80.0)), 0.0), VignetteBase::DEFAULT);
        assert!(edges(Some(vitals(10.0)), 0.0).intensity > BASE_VIGNETTE_INTENSITY);
        assert_eq!(edges(Some(vitals(0.0)), 0.0).color, DOWN_COLOR);
    }
}
