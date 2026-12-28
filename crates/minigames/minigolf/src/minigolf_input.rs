//! Reading Adventure Minigolf controls into [`MinigolfInput`] each tick, plus local camera orbit
//! angles (mouse, gamepad right stick, and keyboard/left-stick aiming).

use bevy::ecs::entity::{EntityMapper, MapEntities};
use bevy::ecs::system::SystemParam;
use bevy::input::mouse::AccumulatedMouseMotion;
use bevy::prelude::*;
use bevy::window::{CursorGrabMode, CursorOptions, PrimaryWindow};
use bevy_enhanced_input::prelude::{Action, TriggerState};
use lightyear::input::client::InputSystems;
use lightyear::input::server::InputValidationAppExt;
use lightyear::prelude::input::InputConfig;
use lightyear::prelude::input::native::{ActionState, InputMarker};
use lightyear::prelude::*;
use serde::{Deserialize, Serialize};

use super::PHASE;
use super::ball::GolfBall;
use super::config::{
    DEFAULT_PITCH, KEY_AIM_SPEED, KEY_PITCH_SPEED, MAX_PITCH, MIN_PITCH, MOUSE_SENSITIVITY,
    STICK_LOOK_DEADZONE, STICK_LOOK_SPEED,
};
use super::course::{hole_layout, normalize_angle};
use super::round::GolfMatch;
use smocka_shared::controls::{AimSettings, actions, fired, strength};
use smocka_shared::minigames::mark_controlled;
use smocka_shared::ui::MenuOverlay;

/// One tick of a player's Adventure Minigolf controls.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Default, Reflect)]
pub struct MinigolfInput {
    /// Horizontal aim angle in radians (`0.0` = `-Z` forward).
    pub aim_yaw: f32,
    /// True while holding the Charge / Putt button (`Fire`).
    pub charging: bool,
    /// True while holding Cancel (`Block`) to abort a charge without spending a stroke.
    pub cancel: bool,
}

impl MapEntities for MinigolfInput {
    fn map_entities<M: EntityMapper>(&mut self, _entity_mapper: &mut M) {}
}

impl MinigolfInput {
    /// Sanitized aim yaw wrapped to `(-π, π]`, or `None` if non-finite.
    pub fn yaw_angle(self) -> Option<f32> {
        self.aim_yaw
            .is_finite()
            .then(|| normalize_angle(self.aim_yaw))
    }
}

/// Local only: instant camera orbit and aim angles unaffected by Lightyear rollbacks.
#[derive(Resource, Debug, Clone, Copy, PartialEq)]
pub struct GolfCamera {
    pub yaw: f32,
    pub pitch: f32,
    pub overview: bool,
    /// Which hole's `tee_yaw` last seeded this camera.
    pub initialized_hole: Option<u8>,
}

impl Default for GolfCamera {
    fn default() -> Self {
        Self {
            yaw: 0.0,
            pitch: DEFAULT_PITCH,
            overview: false,
            initialized_hole: None,
        }
    }
}

impl GolfCamera {
    /// Reset aim and pitch to face the new hole's tee direction.
    pub fn seed_for_hole(&mut self, hole_index: u8, tee_yaw: f32) {
        self.yaw = normalize_angle(tee_yaw);
        self.pitch = DEFAULT_PITCH;
        self.overview = false;
        self.initialized_hole = Some(hole_index);
    }

    /// Apply mouse pixel delta using shared [`AimSettings`].
    pub fn apply_mouse_delta(&mut self, delta: Vec2, aim: AimSettings) {
        let scale = MOUSE_SENSITIVITY * aim.mouse_scale();
        let y_sign = if aim.invert_y { 1.0 } else { -1.0 };
        self.yaw = normalize_angle(self.yaw - delta.x * scale);
        self.pitch = (self.pitch + y_sign * delta.y * scale).clamp(MIN_PITCH, MAX_PITCH);
    }

    /// Apply gamepad right-stick deflection using shared [`AimSettings`].
    pub fn apply_stick(&mut self, stick: Vec2, dt: f32, aim: AimSettings) {
        if stick.length() < STICK_LOOK_DEADZONE {
            return;
        }
        let speed = STICK_LOOK_SPEED * aim.gamepad_scale();
        let y_sign = if aim.invert_y { -1.0 } else { 1.0 };
        self.yaw = normalize_angle(self.yaw - stick.x * speed * dt);
        self.pitch = (self.pitch + y_sign * stick.y * speed * dt).clamp(MIN_PITCH, MAX_PITCH);
    }
}

/// Buffers this player's minigolf input (rebroadcast to all predicting participants) and updates
/// the local [`GolfCamera`].
pub struct MinigolfInputPlugin;

impl Plugin for MinigolfInputPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<GolfCamera>();
        app.add_systems(OnExit(PHASE), reset_camera);
        app.add_systems(
            Update,
            (seed_camera_for_hole, update_golf_camera)
                .chain()
                .run_if(in_state(PHASE)),
        );
        app.add_systems(
            FixedPreUpdate,
            buffer_minigolf_input
                .in_set(InputSystems::WriteClientInputs)
                .run_if(in_state(PHASE)),
        );
        app.add_plugins(input::native::InputPlugin::<MinigolfInput> {
            config: InputConfig {
                rebroadcast_inputs: true,
                ..default()
            },
        });
        app.add_input_validator(
            lightyear::prelude::server::input::authorize_controlled_targets::<
                input::native::NativeStateSequence<MinigolfInput>,
            >,
        );
        app.add_observer(mark_controlled::<GolfBall, MinigolfInput>);
    }
}

fn reset_camera(mut cam: ResMut<GolfCamera>) {
    *cam = GolfCamera::default();
}

fn seed_camera_for_hole(golf_match: Option<Single<&GolfMatch>>, mut cam: ResMut<GolfCamera>) {
    let Some(golf_match) = golf_match else {
        return;
    };
    if cam.initialized_hole != Some(golf_match.hole_index) {
        let hole = hole_layout(golf_match.hole_index);
        cam.seed_for_hole(golf_match.hole_index, hole.tee_yaw);
    }
}

#[derive(SystemParam)]
struct CameraActions<'w, 's> {
    left: Option<Single<'w, 's, (&'static Action<actions::Left>, &'static TriggerState)>>,
    right: Option<Single<'w, 's, (&'static Action<actions::Right>, &'static TriggerState)>>,
    up: Option<Single<'w, 's, (&'static Action<actions::Up>, &'static TriggerState)>>,
    down: Option<Single<'w, 's, (&'static Action<actions::Down>, &'static TriggerState)>>,
    jump: Option<Single<'w, 's, &'static TriggerState, With<Action<actions::Jump>>>>,
}

#[allow(clippy::too_many_arguments)]
fn update_golf_camera(
    time: Res<Time>,
    aim: Option<Res<AimSettings>>,
    motion: Res<AccumulatedMouseMotion>,
    gamepads: Query<&Gamepad>,
    cursor: Query<&CursorOptions, With<PrimaryWindow>>,
    overlays: Query<(), MenuOverlay>,
    actions: CameraActions,
    mut cam: ResMut<GolfCamera>,
) {
    if !overlays.is_empty() {
        cam.overview = false;
        return;
    }
    let dt = time.delta_secs();
    let aim = aim.as_deref().copied().unwrap_or_default();

    let grabbed = cursor
        .iter()
        .next()
        .is_some_and(|opts| opts.grab_mode != CursorGrabMode::None);
    if grabbed && motion.delta != Vec2::ZERO {
        cam.apply_mouse_delta(motion.delta, aim);
    }
    for gamepad in &gamepads {
        let stick = Vec2::new(
            gamepad.get(GamepadAxis::RightStickX).unwrap_or(0.0),
            gamepad.get(GamepadAxis::RightStickY).unwrap_or(0.0),
        );
        cam.apply_stick(stick, dt, aim);
    }

    let left_s = actions
        .left
        .as_deref()
        .copied()
        .map_or(0.0, |(a, s)| strength(a, s));
    let right_s = actions
        .right
        .as_deref()
        .copied()
        .map_or(0.0, |(a, s)| strength(a, s));
    let turn = left_s - right_s;
    if turn.abs() > 1e-4 {
        cam.yaw = normalize_angle(cam.yaw + turn * KEY_AIM_SPEED * dt);
    }

    let up_s = actions
        .up
        .as_deref()
        .copied()
        .map_or(0.0, |(a, s)| strength(a, s));
    let down_s = actions
        .down
        .as_deref()
        .copied()
        .map_or(0.0, |(a, s)| strength(a, s));
    let tilt = down_s - up_s;
    if tilt.abs() > 1e-4 {
        cam.pitch = (cam.pitch + tilt * KEY_PITCH_SPEED * dt).clamp(MIN_PITCH, MAX_PITCH);
    }

    cam.overview = actions.jump.as_deref().copied().is_some_and(fired);
}

#[derive(SystemParam)]
struct PuttActions<'w, 's> {
    fire: Option<Single<'w, 's, &'static TriggerState, With<Action<actions::Fire>>>>,
    block: Option<Single<'w, 's, &'static TriggerState, With<Action<actions::Block>>>>,
}

fn buffer_minigolf_input(
    actions: PuttActions,
    cam: Res<GolfCamera>,
    overlays: Query<(), MenuOverlay>,
    mut balls: Query<&mut ActionState<MinigolfInput>, With<InputMarker<MinigolfInput>>>,
) {
    let menu_open = !overlays.is_empty();
    let charging = !menu_open && actions.fire.as_deref().copied().is_some_and(fired);
    let cancel = !menu_open && actions.block.as_deref().copied().is_some_and(fired);

    for mut action_state in &mut balls {
        action_state.0 = MinigolfInput {
            aim_yaw: cam.yaw,
            charging,
            cancel,
        };
    }
}
