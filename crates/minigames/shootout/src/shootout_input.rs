//! Reading this player's shootout controls into a [`ShootoutInput`] each tick, for the host.

use bevy::ecs::entity::{EntityMapper, MapEntities};
use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use bevy::window::PrimaryWindow;
use bevy_enhanced_input::prelude::{Action, TriggerState};
use lightyear::input::client::InputSystems;
use lightyear::input::server::InputValidationAppExt;
use lightyear::prelude::input::native::{ActionState, InputMarker};
use lightyear::prelude::*;
use serde::{Deserialize, Serialize};

use super::PHASE;
use super::gunner::{Gunner, GunnerState};
use super::mortar::{Mortar, MortarAim};
use smocka_shared::camera::GameplayCamera;
use smocka_shared::controls::{AnalogAxis, actions, analog_vec2, fired, strength};
use smocka_shared::minigames::impact::ShakyCamera;
use smocka_shared::minigames::mark_controlled;
use smocka_shared::minigames::util::normalize_angle;

/// How far the right stick must be pushed to aim (0 to 1). Smaller than
/// [`ACTUATION`](smocka_shared::controls::ACTUATION) so aiming feels responsive, while ignoring
/// drift at rest.
pub const AIM_DEADZONE: f32 = 0.25;

/// How far the mouse cursor must move (in logical pixels) to take aim back from the right stick.
const MOUSE_WAKE_DISTANCE: f32 = 1.0;

/// How far the cursor must be from the gunner's centre (in world units) for mouse aim to pick a
/// direction. Closer than this, the gunner keeps its current aim instead of snapping right.
const MOUSE_MIN_DISTANCE: f32 = 0.5;

/// How near the cursor a mortar's mark slows down (in world units), so it stops there rather than
/// shaking back and forth.
const MARK_SLOWS_WITHIN: f32 = 32.0;

/// What a player is doing with their gunner this tick, or with their paint mortar once they're out:
/// then walking moves its mark, and it doesn't aim or roll.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Default, Reflect)]
pub struct ShootoutInput {
    /// Which way to walk: `+1.0` right, `-1.0` left, `0.0` neither.
    pub walk_x: AnalogAxis,
    /// `+1.0` up the screen, `-1.0` down, `0.0` neither.
    pub walk_y: AnalogAxis,
    /// Which way to aim, in radians anticlockwise from facing right (+x), or `None` to keep the
    /// gunner's current aim.
    pub aim: Option<f32>,
    /// Whether the Fire control is held this tick.
    pub fire: bool,
    /// Whether the Dodge roll control is held this tick.
    pub roll: bool,
}

impl MapEntities for ShootoutInput {
    fn map_entities<M: EntityMapper>(&mut self, _entity_mapper: &mut M) {}
}

impl ShootoutInput {
    /// The input for a player holding these directions and doing nothing else. Opposite directions
    /// at once cancel out.
    pub fn walking(up: bool, down: bool, left: bool, right: bool) -> Self {
        Self {
            walk_x: AnalogAxis::from_actions(right, left),
            walk_y: AnalogAxis::from_actions(up, down),
            ..Self::default()
        }
    }

    /// Build a walking input from analog strengths in `[0.0, 1.0]`.
    pub fn walking_analog(up: f32, down: f32, left: f32, right: f32) -> Self {
        Self {
            walk_x: AnalogAxis::from_strengths(right, left),
            walk_y: AnalogAxis::from_strengths(up, down),
            ..Self::default()
        }
    }

    /// The input for moving in `direction` (up to length 1) and doing nothing else.
    pub fn moving(direction: Vec2) -> Self {
        Self {
            walk_x: AnalogAxis::from_f32(direction.x),
            walk_y: AnalogAxis::from_f32(direction.y),
            ..Self::default()
        }
    }

    /// Which way to walk, clamped to length `<= 1.0`. Preserves partial stick deflection and
    /// arbitrary angles.
    pub fn walk(self) -> Vec2 {
        analog_vec2(self.walk_x, self.walk_y)
    }

    /// The aim angle wrapped into `-π..π`, or `None` if absent or not finite.
    pub fn aim_angle(self) -> Option<f32> {
        self.aim
            .filter(|angle| angle.is_finite())
            .map(normalize_angle)
    }
}

/// Which input is currently aiming this player's gunner, or their paint mortar. Starts on the
/// mouse, switches to the right stick when it's pushed past [`AIM_DEADZONE`] (or, for a mortar, to
/// the move controls), and switches back to the mouse once the cursor moves.
#[derive(Component, Debug, Default, Clone, Copy, PartialEq)]
pub struct AimTracker {
    mode: AimMode,
    /// Where the cursor was last seen in the window (logical pixels), anchored while off the mouse
    /// so even slow cumulative mouse movement wakes mouse aim.
    last_cursor: Option<Vec2>,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
enum AimMode {
    #[default]
    Mouse,
    /// The right stick, or a mortar's move controls.
    Pushed,
}

impl AimTracker {
    /// Work out which way to aim this tick, in radians anticlockwise from +x, or `None` to keep
    /// the gunner's current aim.
    ///
    /// - `stick` is the active right-stick deflection (see [`right_stick`]).
    /// - `cursor_screen` is `Window::cursor_position()`, used to notice when the mouse moves.
    /// - `cursor_world` is the cursor's position in world units, if it's in the window and the
    ///   gameplay camera is ready.
    /// - `gunner_position` is where this player's gunner is in world units.
    pub fn aim(
        &mut self,
        stick: Vec2,
        cursor_screen: Option<Vec2>,
        cursor_world: Option<Vec2>,
        gunner_position: Vec2,
    ) -> Option<f32> {
        if stick.length() >= AIM_DEADZONE {
            self.push(cursor_screen);
            return Some(stick.to_angle());
        }
        self.notice_mouse(cursor_screen);
        match self.mode {
            AimMode::Mouse => {
                let to_cursor = cursor_world? - gunner_position;
                (to_cursor.length() >= MOUSE_MIN_DISTANCE).then(|| to_cursor.to_angle())
            }
            AimMode::Pushed => None,
        }
    }

    /// Work out which way to move a mortar's mark this tick, and how fast, up to length 1: with
    /// the move controls if they're held (`walk`), or else towards the cursor. Once they've been
    /// used, the mark stays where they left it until the mouse moves.
    pub fn steer(
        &mut self,
        walk: Vec2,
        cursor_screen: Option<Vec2>,
        cursor_world: Option<Vec2>,
        mark: Vec2,
    ) -> Vec2 {
        if walk != Vec2::ZERO {
            self.push(cursor_screen);
            return walk;
        }
        self.notice_mouse(cursor_screen);
        match (self.mode, cursor_world) {
            (AimMode::Mouse, Some(cursor)) => {
                ((cursor - mark) / MARK_SLOWS_WITHIN).clamp_length_max(1.0)
            }
            _ => Vec2::ZERO,
        }
    }

    /// Take aim away from the mouse, until it moves away from `cursor_screen`.
    fn push(&mut self, cursor_screen: Option<Vec2>) {
        self.mode = AimMode::Pushed;
        self.last_cursor = cursor_screen;
    }

    /// Give aim back to the mouse if it has moved.
    fn notice_mouse(&mut self, cursor_screen: Option<Vec2>) {
        let cursor_moved = match (cursor_screen, self.last_cursor) {
            (Some(now), Some(previous)) => now.distance(previous) >= MOUSE_WAKE_DISTANCE,
            (Some(_), None) => true,
            (None, _) => false,
        };
        if cursor_moved {
            self.mode = AimMode::Mouse;
            self.last_cursor = cursor_screen;
        } else if cursor_screen.is_none() || self.mode == AimMode::Mouse {
            self.last_cursor = cursor_screen;
        }
    }
}

/// The furthest-pushed right stick across `gamepads`, or `Vec2::ZERO` if none are connected.
pub fn right_stick<'a>(gamepads: impl IntoIterator<Item = &'a Gamepad>) -> Vec2 {
    gamepads
        .into_iter()
        .map(Gamepad::right_stick)
        .max_by(|a, b| a.length_squared().total_cmp(&b.length_squared()))
        .unwrap_or(Vec2::ZERO)
}

/// Buffers this player's input for the host. Nobody else predicts a player's gunner or mortar, so
/// the host doesn't pass inputs on.
pub struct ShootoutInputPlugin;

impl Plugin for ShootoutInputPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(OnEnter(PHASE), spawn_aim_tracker);
        app.add_systems(
            FixedPreUpdate,
            buffer_shootout_input
                .in_set(InputSystems::WriteClientInputs)
                .run_if(in_state(PHASE)),
        );
        app.add_plugins(input::native::InputPlugin::<ShootoutInput>::default());
        app.add_input_validator(
            lightyear::prelude::server::input::authorize_controlled_targets::<
                input::native::NativeStateSequence<ShootoutInput>,
            >,
        );
        app.add_observer(mark_controlled::<Gunner, ShootoutInput>);
        app.add_observer(mark_controlled::<Mortar, ShootoutInput>);
    }
}

/// Spawns this round's local [`AimTracker`], cleaned up when the shootout ends.
fn spawn_aim_tracker(mut commands: Commands) {
    commands.spawn((
        Name::new("AimTracker"),
        AimTracker::default(),
        DespawnOnExit(PHASE),
    ));
}

/// This player's bound shootout actions, read by [`buffer_shootout_input`].
#[derive(SystemParam)]
struct ShootoutActions<'w, 's> {
    up: Single<'w, 's, (&'static Action<actions::Up>, &'static TriggerState)>,
    down: Single<'w, 's, (&'static Action<actions::Down>, &'static TriggerState)>,
    left: Single<'w, 's, (&'static Action<actions::Left>, &'static TriggerState)>,
    right: Single<'w, 's, (&'static Action<actions::Right>, &'static TriggerState)>,
    fire: Single<'w, 's, &'static TriggerState, With<Action<actions::Fire>>>,
    dash: Single<'w, 's, &'static TriggerState, With<Action<actions::Dash>>>,
}

pub struct AimReading {
    stick: Vec2,
    cursor_screen: Option<Vec2>,
    cursor_world: Option<Vec2>,
}

/// The gameplay camera, as it was in the last frame drawn.
type DrawnCamera = (
    &'static Camera,
    &'static GlobalTransform,
    Option<&'static ShakyCamera>,
);

/// The local devices that can aim a gunner: the primary window's cursor (mapped into world units
/// through the gameplay camera) and any connected gamepads' right sticks.
#[derive(SystemParam)]
pub struct AimDevices<'w, 's> {
    window: Option<Single<'w, 's, &'static Window, With<PrimaryWindow>>>,
    camera: Option<Single<'w, 's, DrawnCamera, With<GameplayCamera>>>,
    gamepads: Query<'w, 's, &'static Gamepad>,
}

impl AimDevices<'_, '_> {
    /// This frame's right-stick deflection, cursor position in window pixels, and cursor position
    /// in world units (when inside the window and the gameplay camera is ready). That leaves out
    /// any shake of the camera, so it doesn't throw off this player's aim.
    pub fn read(&self) -> AimReading {
        let cursor_screen = self
            .window
            .as_ref()
            .and_then(|window| window.cursor_position());
        let cursor_world = cursor_screen.and_then(|cursor| {
            let (camera, transform, shaky) = self.camera.as_deref().copied()?;
            let shake = shaky.map_or(Vec3::ZERO, ShakyCamera::offset).truncate();
            let world = camera.viewport_to_world_2d(transform, cursor).ok()?;
            Some(world - shake)
        });
        AimReading {
            stick: right_stick(self.gamepads.iter()),
            cursor_screen,
            cursor_world,
        }
    }
}

/// What this player controls: their gunner, or their mortar once they're out.
type OwnFigure = (
    Option<&'static GunnerState>,
    Option<&'static MortarAim>,
    &'static mut ActionState<ShootoutInput>,
);

/// Only what this player controls has an [`InputMarker`]; a spectator has nothing that does.
fn buffer_shootout_input(
    actions: ShootoutActions,
    mut aim_tracker: Single<&mut AimTracker>,
    aim_devices: AimDevices,
    mut own: Query<OwnFigure, With<InputMarker<ShootoutInput>>>,
) {
    if own.is_empty() {
        return;
    }
    let AimReading {
        stick,
        cursor_screen,
        cursor_world,
    } = aim_devices.read();
    let walking = ShootoutInput::walking_analog(
        strength(actions.up.0, actions.up.1),
        strength(actions.down.0, actions.down.1),
        strength(actions.left.0, actions.left.1),
        strength(actions.right.0, actions.right.1),
    );
    let fire = fired(&actions.fire);
    for (gunner, mortar, mut input) in &mut own {
        input.0 = match (gunner, mortar) {
            (Some(gunner), _) => ShootoutInput {
                aim: aim_tracker.aim(stick, cursor_screen, cursor_world, gunner.position),
                fire,
                roll: fired(&actions.dash),
                ..walking
            },
            (None, Some(mortar)) => {
                let mark = mortar.mark;
                let steer = aim_tracker.steer(walking.walk(), cursor_screen, cursor_world, mark);
                ShootoutInput {
                    fire,
                    ..ShootoutInput::moving(steer)
                }
            }
            (None, None) => ShootoutInput::default(),
        };
    }
}

#[cfg(test)]
mod tests {
    use std::f32::consts::{FRAC_PI_2, PI, TAU};

    use bevy::math::Vec2;
    use bevy::prelude::*;

    use super::{AimTracker, ShootoutInput, right_stick};

    fn close(a: Option<f32>, b: Option<f32>) -> bool {
        match (a, b) {
            (Some(a), Some(b)) => (a - b).abs() < 1e-5,
            (None, None) => true,
            _ => false,
        }
    }

    #[test]
    fn held_directions_walk_that_way_and_opposites_cancel_out() {
        let walk = |up, down, left, right| ShootoutInput::walking(up, down, left, right).walk();
        assert_eq!(walk(true, false, false, false), Vec2::new(0.0, 1.0));
        let diag = walk(false, true, true, false);
        assert!(diag.x < 0.0 && diag.y < 0.0);
        assert!((diag.length() - 1.0).abs() < 1e-4);
        assert_eq!(walk(true, true, false, true), Vec2::new(1.0, 0.0));
        assert_eq!(walk(true, true, true, true), Vec2::ZERO);

        let partial = ShootoutInput::walking_analog(0.0, 0.0, 0.0, 0.5).walk();
        assert!((partial.x - 0.5).abs() < 0.01);
        assert!(partial.y.abs() < 1e-4);
    }

    #[test]
    fn aim_angle_wraps_into_range_and_ignores_non_finite() {
        let with = |aim| ShootoutInput { aim, ..default() }.aim_angle();
        assert!(close(with(Some(TAU + FRAC_PI_2)), Some(FRAC_PI_2)));
        assert!(close(with(Some(PI)), Some(-PI)));
        assert_eq!(with(None), None);
        assert_eq!(with(Some(f32::NAN)), None);
        assert_eq!(with(Some(f32::INFINITY)), None);
    }

    #[test]
    fn mouse_aims_from_the_gunner_to_the_cursor() {
        let mut tracker = AimTracker::default();
        let gunner = Vec2::new(10.0, 20.0);
        let aim = tracker.aim(
            Vec2::ZERO,
            Some(Vec2::new(300.0, 200.0)),
            Some(Vec2::new(10.0, 70.0)),
            gunner,
        );
        assert!(close(aim, Some(FRAC_PI_2)), "{aim:?}");

        // Walking past a stationary cursor keeps tracking it.
        let aim = tracker.aim(
            Vec2::ZERO,
            Some(Vec2::new(300.0, 200.0)),
            Some(Vec2::new(10.0, 70.0)),
            Vec2::new(-40.0, 70.0),
        );
        assert!(close(aim, Some(0.0)), "{aim:?}");

        // Cursor right on top of the gunner keeps its current aim instead of snapping right.
        let aim = tracker.aim(
            Vec2::ZERO,
            Some(Vec2::new(300.0, 200.0)),
            Some(gunner + Vec2::new(0.1, 0.0)),
            gunner,
        );
        assert_eq!(aim, None);
    }

    #[test]
    fn right_stick_aims_past_the_deadzone_and_keeps_aim_when_released() {
        let mut tracker = AimTracker::default();
        let screen = Some(Vec2::new(200.0, 150.0));
        let world = Some(Vec2::new(100.0, 0.0));

        // Slight stick drift doesn't take over from the mouse.
        let aim = tracker.aim(Vec2::new(0.1, 0.1), screen, world, Vec2::ZERO);
        assert!(close(aim, Some(0.0)), "{aim:?}");

        // Pushing the right stick up aims up and takes over from the mouse.
        let aim = tracker.aim(Vec2::new(0.0, 0.8), screen, world, Vec2::ZERO);
        assert!(close(aim, Some(FRAC_PI_2)), "{aim:?}");

        // Releasing the stick keeps its aim instead of snapping back to the resting mouse.
        let aim = tracker.aim(Vec2::ZERO, screen, world, Vec2::ZERO);
        assert_eq!(aim, None);
    }

    #[test]
    fn moving_the_mouse_takes_aim_back_from_the_right_stick() {
        let mut tracker = AimTracker::default();
        let resting = Vec2::new(200.0, 150.0);
        let world = Some(Vec2::new(-100.0, 0.0));

        tracker.aim(Vec2::new(0.0, 1.0), Some(resting), world, Vec2::ZERO);
        // Tiny cumulative movement crosses the wake threshold instead of resetting each tick.
        assert_eq!(
            tracker.aim(
                Vec2::ZERO,
                Some(resting + Vec2::new(0.6, 0.0)),
                world,
                Vec2::ZERO
            ),
            None
        );
        let aim = tracker.aim(
            Vec2::ZERO,
            Some(resting + Vec2::new(1.2, 0.0)),
            world,
            Vec2::ZERO,
        );
        assert!(close(aim, Some(PI)), "{aim:?}");
    }

    #[test]
    fn a_mortars_mark_goes_to_the_cursor_and_stops_there() {
        let mut tracker = AimTracker::default();
        let screen = Some(Vec2::new(300.0, 200.0));
        let cursor = Vec2::new(100.0, 40.0);
        let mut steer = |mark| tracker.steer(Vec2::ZERO, screen, Some(cursor), mark);
        let far = steer(cursor - Vec2::X * 300.0);
        assert!((far - Vec2::X).length() < 1e-5, "{far}");
        let near = steer(cursor - Vec2::Y * 4.0);
        assert!(near.y > 0.0 && near.length() < 0.2, "{near}");
        assert_eq!(steer(cursor), Vec2::ZERO);
        // The cursor is outside the window.
        assert_eq!(
            tracker.steer(Vec2::ZERO, None, None, Vec2::ZERO),
            Vec2::ZERO
        );
    }

    #[test]
    fn a_mortars_mark_stays_where_the_move_controls_left_it_until_the_mouse_moves() {
        let mut tracker = AimTracker::default();
        let resting = Vec2::new(200.0, 150.0);
        let world = Some(Vec2::new(-100.0, 0.0));
        let up = Vec2::Y * 0.5;
        assert_eq!(tracker.steer(up, Some(resting), world, Vec2::ZERO), up);
        assert_eq!(
            tracker.steer(Vec2::ZERO, Some(resting), world, Vec2::ZERO),
            Vec2::ZERO
        );
        let moved = Some(resting + Vec2::X * 5.0);
        let steer = tracker.steer(Vec2::ZERO, moved, world, Vec2::ZERO);
        assert!(steer.x < -0.9, "{steer}");
    }

    #[test]
    fn right_stick_picks_the_furthest_pushed_gamepad() {
        assert_eq!(right_stick(std::iter::empty()), Vec2::ZERO);

        let idle = Gamepad::default();
        let mut active = Gamepad::default();
        active.analog_mut().set(GamepadAxis::RightStickX, 0.0);
        active.analog_mut().set(GamepadAxis::RightStickY, -0.9);
        assert_eq!(right_stick([&idle, &active]), Vec2::new(0.0, -0.9));
    }
}
