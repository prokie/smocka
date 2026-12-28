//! This player's controls: which keys, gamepad buttons and stick directions do what in each
//! minigame.
//!
//! They're read with [`bevy_enhanced_input`] on this machine only. Each minigame turns its actions
//! into its own small input ([`PongInput`](crate::minigames::two_player_pong::PongInput),
//! [`RacingInput`](crate::minigames::racing::RacingInput),
//! [`ShootoutInput`](crate::minigames::shootout::ShootoutInput),
//! [`RoyaleInput`](crate::minigames::pong_royale::RoyaleInput),
//! [`SumoInput`](crate::minigames::sumo::SumoInput),
//! [`CurveInput`](crate::minigames::curvefever::CurveInput),
//! [`DodgeInput`](crate::minigames::dodge::DodgeInput),
//! [`SkiInput`](crate::minigames::skiing::SkiInput),
//! [`MeleeInput`](crate::minigames::melee::MeleeInput),
//! [`MinigolfInput`](crate::minigames::minigolf::MinigolfInput),
//! [`CourseInput`](crate::minigames::obstacle_course::CourseInput)) and sends that to the host, so the network
//! never sees which controls anyone uses.
//!
//! Players change them on the main menu's Controls screen, and they're remembered between launches
//! (see [`Controls::load`]).

use std::collections::BTreeMap;

use bevy::input::gamepad::{GamepadConnection, GamepadConnectionEvent};
use bevy::input::mouse::MouseMotion;
use bevy::prelude::*;
use bevy_enhanced_input::prelude::{
    Accumulation, Action, ActionOf, ActionSettings, Binding, BindingOf, Clamp, ContextActivity,
    DeadZone, DeadZoneKind, Down, EnhancedInputPlugin, InputAction, InputContextAppExt, Negate,
    TriggerState,
};
use serde::de::IntoDeserializer;
use serde::{Deserialize, Deserializer, Serialize};

use crate::minigames::Minigame;
use crate::session::SessionPhase;
use crate::ui::MenuOverlay;

/// How far a gamepad trigger must be pressed, or a stick pushed, to count. Keys are either fully
/// pressed or not.
pub const ACTUATION: f32 = 0.5;
/// Deadzone applied to analog stick movement and steering bindings, remapped smoothly from
/// `[STICK_DEADZONE, 1.0]` to `[0.0, 1.0]`.
pub const STICK_DEADZONE: f32 = 0.15;

/// One quantized analog movement/steering axis in `[-1.0, 1.0]`, packed into a single `i8`
/// (`-127..=127`) for compact, deterministic, `NaN`-free network replication.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Default, Reflect)]
#[serde(transparent)]
pub struct AnalogAxis(i8);

impl AnalogAxis {
    pub const ZERO: Self = Self(0);
    pub const FULL: Self = Self(127);
    pub const NEG_FULL: Self = Self(-127);

    /// Quantize a float in `[-1.0, 1.0]`; non-finite values become [`Self::ZERO`].
    pub fn from_f32(value: f32) -> Self {
        if !value.is_finite() {
            return Self::ZERO;
        }
        Self((value.clamp(-1.0, 1.0) * 127.0).round() as i8)
    }

    /// Quantize opposite digital buttons into `-1.0`, `0.0`, or `1.0`.
    pub fn from_actions(positive: bool, negative: bool) -> Self {
        Self((i8::from(positive) - i8::from(negative)) * 127)
    }

    /// Combine opposite analog strengths in `[0.0, 1.0]` into one signed axis.
    pub fn from_strengths(positive: f32, negative: f32) -> Self {
        Self::from_f32(positive.clamp(0.0, 1.0) - negative.clamp(0.0, 1.0))
    }

    /// Unpack to `[-1.0, 1.0]`, clamping `-128` to `-1.0`.
    pub fn as_f32(self) -> f32 {
        f32::from(self.0.clamp(-127, 127)) / 127.0
    }

    /// Whether the quantized axis is exactly zero.
    pub fn is_zero(self) -> bool {
        self.0 == 0
    }
}

/// Combine two [`AnalogAxis`] values into a movement vector clamped to length `<= 1.0`.
/// Preserves partial stick deflection and full 360° angles while keeping keyboard diagonals unit
/// length.
pub fn analog_vec2(x: AnalogAxis, y: AnalogAxis) -> Vec2 {
    Vec2::new(x.as_f32(), y.as_f32()).clamp_length_max(1.0)
}
/// Stick deflection needed to switch [`InputDevice`] to [`InputDevice::Gamepad`] (above typical
/// drift).
const DEVICE_STICK_THRESHOLD: f32 = 0.35;
/// Squared mouse motion delta (in logical pixels) needed to switch [`InputDevice`] back to
/// [`InputDevice::KeyboardMouse`].
const DEVICE_MOUSE_MOTION_SQ: f32 = 4.0;

/// Whether the player most recently used keyboard/mouse or a gamepad, used for context-sensitive
/// HUD hints and gating controller rumble.
#[derive(Resource, Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum InputDevice {
    #[default]
    KeyboardMouse,
    Gamepad,
}

/// A column of bindings on the Controls screen. Each action has at most one control in each: two
/// keys or mouse buttons, and one gamepad button or stick direction.
///
/// Only the screen has columns: [`Controls`] keeps (and saves) a plain list per action, and which
/// column a control is in follows from its device and its place among those of that device.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum BindingColumn {
    /// The first key or mouse button.
    Primary,
    /// The second key or mouse button.
    Alt,
    /// The gamepad button or stick direction.
    Gamepad,
}

impl BindingColumn {
    /// Every column, from the left.
    pub const ALL: [BindingColumn; 3] = [
        BindingColumn::Primary,
        BindingColumn::Alt,
        BindingColumn::Gamepad,
    ];

    /// Its header on the Controls screen, also used in logs.
    pub fn name(self) -> &'static str {
        match self {
            BindingColumn::Primary => "Primary",
            BindingColumn::Alt => "Alt",
            BindingColumn::Gamepad => "Gamepad",
        }
    }
}

/// Lowest allowed mouse or gamepad look sensitivity (percentage of default).
pub const MIN_SENSITIVITY_PERCENT: u16 = 10;
/// Highest allowed mouse or gamepad look sensitivity (percentage of default).
pub const MAX_SENSITIVITY_PERCENT: u16 = 300;
/// Default look sensitivity (100% = 1.0× base turn rate).
pub const DEFAULT_SENSITIVITY_PERCENT: u16 = 100;
/// Percentage points changed per "-" / "+" click on the Controls screen.
pub const SENSITIVITY_STEP_PERCENT: i32 = 10;

/// Which look sensitivity slider is being adjusted on the Controls screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AimControl {
    /// Mouse look sensitivity.
    MouseSensitivity,
    /// Gamepad right-stick look sensitivity.
    GamepadSensitivity,
}

impl AimControl {
    pub const ALL: [AimControl; 2] = [AimControl::MouseSensitivity, AimControl::GamepadSensitivity];

    /// The label shown on the Controls screen and in logs.
    pub fn name(self) -> &'static str {
        match self {
            AimControl::MouseSensitivity => "Mouse sensitivity",
            AimControl::GamepadSensitivity => "Gamepad look",
        }
    }
}

/// Local aiming preferences, shared by [`AimSettings::GAMES`] (mouse and gamepad look speed, plus vertical axis
/// inversion). Saved between launches in `settings.toml`; headless tests keep defaults.
#[derive(Resource, Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
#[serde(default)]
pub struct AimSettings {
    /// Mouse look sensitivity as a percentage of the default (`10..=300`, default `100`).
    pub mouse_sensitivity: u16,
    /// Gamepad right-stick look sensitivity as a percentage of the default (`10..=300`, default
    /// `100`).
    pub gamepad_sensitivity: u16,
    /// Invert vertical (pitch) look for both mouse and right stick.
    pub invert_y: bool,
}

impl Default for AimSettings {
    fn default() -> Self {
        Self {
            mouse_sensitivity: DEFAULT_SENSITIVITY_PERCENT,
            gamepad_sensitivity: DEFAULT_SENSITIVITY_PERCENT,
            invert_y: false,
        }
    }
}

impl AimSettings {
    /// The minigames with a camera the player aims, which all use these settings.
    pub const GAMES: [Minigame; 3] = [Minigame::Shooter3d, Minigame::Melee, Minigame::Minigolf];

    /// Current percentage value of `control`.
    pub fn get(self, control: AimControl) -> u16 {
        match control {
            AimControl::MouseSensitivity => self.mouse_sensitivity,
            AimControl::GamepadSensitivity => self.gamepad_sensitivity,
        }
    }

    fn get_mut(&mut self, control: AimControl) -> &mut u16 {
        match control {
            AimControl::MouseSensitivity => &mut self.mouse_sensitivity,
            AimControl::GamepadSensitivity => &mut self.gamepad_sensitivity,
        }
    }

    /// Multiplier applied to base mouse look sensitivity (`0.1..=3.0`).
    pub fn mouse_scale(self) -> f32 {
        f32::from(
            self.mouse_sensitivity
                .clamp(MIN_SENSITIVITY_PERCENT, MAX_SENSITIVITY_PERCENT),
        ) / 100.0
    }

    /// Multiplier applied to base gamepad right-stick look speed (`0.1..=3.0`).
    pub fn gamepad_scale(self) -> f32 {
        f32::from(
            self.gamepad_sensitivity
                .clamp(MIN_SENSITIVITY_PERCENT, MAX_SENSITIVITY_PERCENT),
        ) / 100.0
    }

    /// Clamp out-of-range sensitivity values that may have been edited by hand in `settings.toml`.
    pub fn sanitized(self) -> Self {
        Self {
            mouse_sensitivity: self
                .mouse_sensitivity
                .clamp(MIN_SENSITIVITY_PERCENT, MAX_SENSITIVITY_PERCENT),
            gamepad_sensitivity: self
                .gamepad_sensitivity
                .clamp(MIN_SENSITIVITY_PERCENT, MAX_SENSITIVITY_PERCENT),
            invert_y: self.invert_y,
        }
    }
}

/// How a sensitivity percentage reads on the Controls screen, e.g. `"100%"`.
pub fn sensitivity_label(percent: u16) -> String {
    format!("{percent}%")
}

/// Command: step one [`AimControl`] sensitivity by `steps * SENSITIVITY_STEP_PERCENT`, clamped to
/// `MIN_SENSITIVITY_PERCENT..=MAX_SENSITIVITY_PERCENT`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ChangeAimSensitivity {
    pub control: AimControl,
    pub steps: i32,
}

impl Command for ChangeAimSensitivity {
    type Out = ();

    fn apply(self, world: &mut World) {
        let Some(mut aim) = world.get_resource_mut::<AimSettings>() else {
            error!(
                "Can't change {}: there are no aim settings",
                self.control.name()
            );
            return;
        };
        let value = aim.get_mut(self.control);
        let before = *value;
        let delta = self.steps.saturating_mul(SENSITIVITY_STEP_PERCENT);
        let after = i32::from(before).saturating_add(delta).clamp(
            i32::from(MIN_SENSITIVITY_PERCENT),
            i32::from(MAX_SENSITIVITY_PERCENT),
        ) as u16;
        if after == before {
            debug!(
                "{} stays at {}",
                self.control.name(),
                sensitivity_label(before)
            );
            return;
        }
        info!(
            "{} {} -> {}",
            self.control.name(),
            sensitivity_label(before),
            sensitivity_label(after)
        );
        *value = after;
    }
}

/// Command: flip [`AimSettings::invert_y`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ToggleInvertY;

impl Command for ToggleInvertY {
    type Out = ();

    fn apply(self, world: &mut World) {
        let Some(mut aim) = world.get_resource_mut::<AimSettings>() else {
            error!("Can't toggle Invert Y: there are no aim settings");
            return;
        };
        let before = aim.invert_y;
        aim.invert_y = !before;
        info!(
            "Invert Y {} -> {}",
            if before { "On" } else { "Off" },
            if aim.invert_y { "On" } else { "Off" }
        );
    }
}

/// The key that leaves a session, and cancels picking a control. It can't be bound to anything.
pub const RESERVED_KEY: KeyCode = KeyCode::Escape;

/// Something a player can do, named the same in every minigame that has it. A minigame lists the
/// verbs it uses, and what to call them there, in its
/// [`MinigameInfo::controls`](crate::minigames::MinigameInfo::controls). A verb has the same
/// default controls in every minigame (see [`Verb::default_controls`]).
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[serde(rename_all = "snake_case")]
pub enum Verb {
    /// Move up the screen.
    Up,
    /// Move down the screen.
    Down,
    /// Move left, or turn anticlockwise.
    Left,
    /// Move right, or turn clockwise.
    Right,
    /// Speed up.
    Throttle,
    /// Slow down, then reverse once stopped.
    Brake,
    /// Shoot.
    Fire,
    /// Short forward burst / ram dash.
    Dash,
    /// Jump.
    Jump,
    /// Raise shield or weapon to block / parry.
    Block,
    /// Pick up a weapon or shield from an arena rack.
    Interact,
}

impl Verb {
    /// What it's bound to until the player changes it: WASD and the arrow keys, mouse click for
    /// firing, and a gamepad's left stick and triggers.
    pub const fn default_controls(self) -> &'static [Control] {
        const fn key(key: KeyCode) -> Control {
            Control::Key(key)
        }
        const fn stick(axis: GamepadAxis, positive: bool) -> Control {
            Control::Stick { axis, positive }
        }
        match self {
            Verb::Up => {
                const {
                    &[
                        key(KeyCode::KeyW),
                        key(KeyCode::ArrowUp),
                        stick(GamepadAxis::LeftStickY, true),
                    ]
                }
            }
            Verb::Down => {
                const {
                    &[
                        key(KeyCode::KeyS),
                        key(KeyCode::ArrowDown),
                        stick(GamepadAxis::LeftStickY, false),
                    ]
                }
            }
            Verb::Left => {
                const {
                    &[
                        key(KeyCode::KeyA),
                        key(KeyCode::ArrowLeft),
                        stick(GamepadAxis::LeftStickX, false),
                    ]
                }
            }
            Verb::Right => {
                const {
                    &[
                        key(KeyCode::KeyD),
                        key(KeyCode::ArrowRight),
                        stick(GamepadAxis::LeftStickX, true),
                    ]
                }
            }
            Verb::Throttle => {
                const {
                    &[
                        key(KeyCode::KeyW),
                        key(KeyCode::ArrowUp),
                        Control::Button(GamepadButton::RightTrigger2),
                    ]
                }
            }
            Verb::Brake => {
                const {
                    &[
                        key(KeyCode::KeyS),
                        key(KeyCode::ArrowDown),
                        Control::Button(GamepadButton::LeftTrigger2),
                    ]
                }
            }
            Verb::Fire => {
                const {
                    &[
                        Control::Mouse(MouseButton::Left),
                        Control::Button(GamepadButton::RightTrigger2),
                    ]
                }
            }
            Verb::Dash => {
                const {
                    &[
                        key(KeyCode::Space),
                        key(KeyCode::ShiftLeft),
                        Control::Button(GamepadButton::South),
                    ]
                }
            }
            Verb::Jump => const { &[key(KeyCode::Space), Control::Button(GamepadButton::South)] },
            Verb::Block => {
                const {
                    &[
                        Control::Mouse(MouseButton::Right),
                        Control::Button(GamepadButton::LeftTrigger2),
                    ]
                }
            }
            Verb::Interact => const { &[key(KeyCode::KeyE), Control::Button(GamepadButton::West)] },
        }
    }
}

/// One thing a minigame lets players do, as its
/// [`MinigameInfo::controls`](crate::minigames::MinigameInfo::controls) lists it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ControlInfo {
    pub verb: Verb,
    /// What the Controls screen calls it in this minigame, such as `Steer left` for racing's
    /// [`Verb::Left`].
    pub name: &'static str,
}

/// Something a player can do in one minigame, and so bind controls to. One control can do one
/// thing per minigame.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ControlAction {
    pub game: Minigame,
    pub verb: Verb,
}

impl ControlAction {
    pub const fn new(game: Minigame, verb: Verb) -> Self {
        Self { game, verb }
    }

    /// Every action of every minigame, in the order the Controls screen lists them.
    pub fn all() -> impl Iterator<Item = ControlAction> {
        Minigame::ALL.into_iter().flat_map(Self::of)
    }

    /// `game`'s actions, in the order the Controls screen lists them.
    pub fn of(game: Minigame) -> impl Iterator<Item = ControlAction> {
        game.info()
            .controls
            .iter()
            .map(move |control| ControlAction::new(game, control.verb))
    }

    /// How its minigame lists it, or `None` if its minigame has no such action.
    fn info(self) -> Option<&'static ControlInfo> {
        self.game
            .info()
            .controls
            .iter()
            .find(|control| control.verb == self.verb)
    }

    /// What the Controls screen calls it: see [`ControlInfo::name`].
    pub fn name(self) -> &'static str {
        self.info().map_or("?", |control| control.name)
    }
}

/// One input an action can be bound to.
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
pub enum Control {
    Key(KeyCode),
    /// A mouse button.
    Mouse(MouseButton),
    /// A gamepad button. Triggers count from [`ACTUATION`].
    Button(GamepadButton),
    /// Pushing a gamepad stick at least [`ACTUATION`] along `axis`: towards positive values (right
    /// or up) if `positive`, otherwise the other way.
    Stick {
        axis: GamepadAxis,
        positive: bool,
    },
}

impl Control {
    /// Whether it's on a gamepad, rather than the keyboard or mouse.
    pub fn is_gamepad(self) -> bool {
        match self {
            Control::Key(_) | Control::Mouse(_) => false,
            Control::Button(_) | Control::Stick { .. } => true,
        }
    }

    /// What the Controls screen calls it, short enough for its buttons: `W`, `Up`, `Mouse left`,
    /// `Pad RT`, `LStick left`.
    pub fn name(self) -> String {
        match self {
            Control::Key(key) => key_name(key),
            Control::Mouse(button) => mouse_name(button),
            Control::Button(button) => format!("Pad {}", button_name(button)),
            Control::Stick { axis, positive } => stick_name(axis, positive),
        }
    }
}

fn mouse_name(button: MouseButton) -> String {
    let name = match button {
        MouseButton::Left => "Mouse left",
        MouseButton::Right => "Mouse right",
        MouseButton::Middle => "Mouse middle",
        MouseButton::Back => "Mouse back",
        MouseButton::Forward => "Mouse fwd",
        MouseButton::Other(number) => return format!("Mouse #{number}"),
    };
    name.into()
}

fn key_name(key: KeyCode) -> String {
    let name = match key {
        KeyCode::ArrowUp => "Up",
        KeyCode::ArrowDown => "Down",
        KeyCode::ArrowLeft => "Left",
        KeyCode::ArrowRight => "Right",
        KeyCode::ShiftLeft => "LShift",
        KeyCode::ShiftRight => "RShift",
        KeyCode::ControlLeft => "LCtrl",
        KeyCode::ControlRight => "RCtrl",
        KeyCode::AltLeft => "LAlt",
        KeyCode::AltRight => "RAlt",
        KeyCode::SuperLeft => "LSuper",
        KeyCode::SuperRight => "RSuper",
        KeyCode::Unidentified(_) => "Unknown key",
        _ => {
            // "KeyW" -> "W", "Digit1" -> "1", "Numpad8" -> "Num 8", "Space" stays "Space".
            let name = format!("{key:?}");
            return match (name.strip_prefix("Key"), name.strip_prefix("Digit")) {
                (Some(letter), _) if letter.len() == 1 => letter.into(),
                (_, Some(digit)) if digit.len() == 1 => digit.into(),
                _ => match name.strip_prefix("Numpad") {
                    Some(rest) => format!("Num {rest}"),
                    None => name,
                },
            };
        }
    };
    name.into()
}

/// Xbox-style names, the ones most PC players know.
fn button_name(button: GamepadButton) -> String {
    let name = match button {
        GamepadButton::South => "A",
        GamepadButton::East => "B",
        GamepadButton::North => "Y",
        GamepadButton::West => "X",
        GamepadButton::LeftTrigger => "LB",
        GamepadButton::RightTrigger => "RB",
        GamepadButton::LeftTrigger2 => "LT",
        GamepadButton::RightTrigger2 => "RT",
        GamepadButton::Select => "Back",
        GamepadButton::Start => "Start",
        GamepadButton::Mode => "Guide",
        GamepadButton::LeftThumb => "L3",
        GamepadButton::RightThumb => "R3",
        GamepadButton::DPadUp => "D-up",
        GamepadButton::DPadDown => "D-down",
        GamepadButton::DPadLeft => "D-left",
        GamepadButton::DPadRight => "D-right",
        GamepadButton::Other(number) => return format!("#{number}"),
        other => return format!("{other:?}"),
    };
    name.into()
}

fn stick_name(axis: GamepadAxis, positive: bool) -> String {
    let (stick, horizontal) = match axis {
        GamepadAxis::LeftStickX => ("LStick", true),
        GamepadAxis::LeftStickY => ("LStick", false),
        GamepadAxis::RightStickX => ("RStick", true),
        GamepadAxis::RightStickY => ("RStick", false),
        other => return format!("Pad {other:?}{}", if positive { "+" } else { "-" }),
    };
    let direction = match (horizontal, positive) {
        (true, true) => "right",
        (true, false) => "left",
        (false, true) => "up",
        (false, false) => "down",
    };
    format!("{stick} {direction}")
}

/// This player's controls for every action, up to one per [`BindingColumn`] each. Defaults until
/// the main menu loads the saved ones (see [`Controls::load`]), so headless tests always play with
/// the defaults.
///
/// Saved as a table per minigame with a list of controls per [`Verb`]. Reading one fills in the
/// defaults for actions it's missing (such as ones added since), skips actions that no longer
/// exist, and also reads the flat table, one list per action, that versions up to 0.1.7 saved.
#[derive(Resource, Serialize, Debug, Clone, PartialEq, Eq)]
#[serde(transparent)]
pub struct Controls(BTreeMap<Minigame, BTreeMap<Verb, Vec<Control>>>);

impl Default for Controls {
    /// Every action's [`Verb::default_controls`].
    fn default() -> Self {
        let mut controls = Self(BTreeMap::new());
        for game in Minigame::ALL {
            controls.reset(game);
        }
        controls
    }
}

impl<'de> Deserialize<'de> for Controls {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        /// One entry of the saved table.
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum Entry {
            /// A minigame's controls, by verb.
            Game(BTreeMap<String, Vec<Control>>),
            /// One action's controls, as versions up to 0.1.7 saved them.
            Legacy(Vec<Control>),
        }

        let mut controls = Controls::default();
        let mut migrated = false;
        for (key, entry) in BTreeMap::<String, Entry>::deserialize(deserializer)? {
            match entry {
                Entry::Game(verbs) => {
                    let Some(game) = parse_key::<Minigame>(&key) else {
                        warn!("Ignoring saved controls for unknown minigame {key:?}");
                        continue;
                    };
                    for (verb, bound) in verbs {
                        match parse_key::<Verb>(&verb).map(|verb| ControlAction::new(game, verb)) {
                            Some(action) if action.info().is_some() => {
                                *controls.get_mut(action) = bound;
                            }
                            _ => warn!("Ignoring saved controls for unknown action {key}.{verb}"),
                        }
                    }
                }
                Entry::Legacy(bound) => match legacy_action(&key) {
                    Some(action) if action.info().is_some() => {
                        *controls.get_mut(action) = bound;
                        migrated = true;
                    }
                    _ => warn!("Ignoring saved controls for unknown action {key:?}"),
                },
            }
        }
        if migrated {
            info!("Read controls saved by an older version; the next save updates them");
        }
        Ok(controls)
    }
}

/// `key` read as a `T` named by it, such as `"Racing"` as [`Minigame::Racing`].
fn parse_key<'a, T: Deserialize<'a>>(key: &'a str) -> Option<T> {
    T::deserialize(IntoDeserializer::<serde::de::value::Error>::into_deserializer(key)).ok()
}

/// The action a key of the flat controls table that versions up to 0.1.7 saved stands for.
fn legacy_action(key: &str) -> Option<ControlAction> {
    let (game, verb) = match key {
        "paddle_up" => (Minigame::TwoPlayerPong, Verb::Up),
        "paddle_down" => (Minigame::TwoPlayerPong, Verb::Down),
        "throttle" => (Minigame::Racing, Verb::Throttle),
        "brake" => (Minigame::Racing, Verb::Brake),
        "steer_left" => (Minigame::Racing, Verb::Left),
        "steer_right" => (Minigame::Racing, Verb::Right),
        "move_up" => (Minigame::Shootout, Verb::Up),
        "move_down" => (Minigame::Shootout, Verb::Down),
        "move_left" => (Minigame::Shootout, Verb::Left),
        "move_right" => (Minigame::Shootout, Verb::Right),
        "fire" => (Minigame::Shootout, Verb::Fire),
        "royale_left" => (Minigame::PongRoyale, Verb::Left),
        "royale_right" => (Minigame::PongRoyale, Verb::Right),
        "sumo_throttle" => (Minigame::Sumo, Verb::Up),
        "sumo_brake" => (Minigame::Sumo, Verb::Down),
        "sumo_steer_left" => (Minigame::Sumo, Verb::Left),
        "sumo_steer_right" => (Minigame::Sumo, Verb::Right),
        _ => return None,
    };
    Some(ControlAction::new(game, verb))
}

impl Controls {
    /// Put each of `game`'s actions back to its [`Verb::default_controls`], leaving other
    /// minigames' controls alone.
    pub fn reset(&mut self, game: Minigame) {
        for action in ControlAction::of(game) {
            *self.get_mut(action) = action.verb.default_controls().to_vec();
        }
    }

    /// The controls bound to `action`, in the order of their [`BindingColumn`]s.
    pub fn get(&self, action: ControlAction) -> &[Control] {
        self.0
            .get(&action.game)
            .and_then(|verbs| verbs.get(&action.verb))
            .map_or(&[], Vec::as_slice)
    }

    fn get_mut(&mut self, action: ControlAction) -> &mut Vec<Control> {
        self.0
            .entry(action.game)
            .or_default()
            .entry(action.verb)
            .or_default()
    }

    /// The control `action` has in `column`, if any.
    pub fn in_column(&self, action: ControlAction, column: BindingColumn) -> Option<Control> {
        let (gamepad, index) = match column {
            BindingColumn::Primary => (false, 0),
            BindingColumn::Alt => (false, 1),
            BindingColumn::Gamepad => (true, 0),
        };
        self.get(action)
            .iter()
            .copied()
            .filter(|control| control.is_gamepad() == gamepad)
            .nth(index)
    }

    /// The column `control` goes in when it's pressed for `action`'s `column`: the one for its
    /// device, whichever column was waiting. So a player with only a gamepad in hand is never
    /// stuck with a column that waits for a key.
    ///
    /// A key goes in [`Primary`](BindingColumn::Primary) while that's empty. Pressed for the
    /// gamepad column, it otherwise goes in [`Alt`](BindingColumn::Alt), unless it's the primary
    /// one already.
    pub fn landing_column(
        &self,
        action: ControlAction,
        column: BindingColumn,
        control: Control,
    ) -> BindingColumn {
        if control.is_gamepad() {
            return BindingColumn::Gamepad;
        }
        match (self.in_column(action, BindingColumn::Primary), column) {
            (None, _) => BindingColumn::Primary,
            (Some(primary), BindingColumn::Gamepad) if primary == control => BindingColumn::Primary,
            (Some(_), BindingColumn::Gamepad) => BindingColumn::Alt,
            (Some(_), column) => column,
        }
    }

    /// Bind `control` to `action`, pressed for `column`, in place of what was in its
    /// [`landing_column`](Self::landing_column). One control does one thing per minigame, so if
    /// another of the minigame's actions had it, that one loses it, and is returned.
    pub fn bind(
        &mut self,
        action: ControlAction,
        column: BindingColumn,
        control: Control,
    ) -> Option<ControlAction> {
        let column = self.landing_column(action, column, control);
        self.set_column(action, column, Some(control));
        let mut taken_from = None;
        for other in ControlAction::of(action.game) {
            if other != action {
                let list = self.get_mut(other);
                let before = list.len();
                list.retain(|bound| *bound != control);
                if list.len() != before {
                    taken_from = Some(other);
                }
            }
        }
        taken_from
    }

    /// Unbind whatever `action` has in `column`, and return it. Without a primary key, the
    /// alternative one becomes it.
    pub fn clear(&mut self, action: ControlAction, column: BindingColumn) -> Option<Control> {
        let old = self.in_column(action, column);
        if old.is_some() {
            self.set_column(action, column, None);
        }
        old
    }

    /// Put `control` in `action`'s `column`, and take it out of any other it was in.
    fn set_column(
        &mut self,
        action: ControlAction,
        column: BindingColumn,
        control: Option<Control>,
    ) {
        *self.get_mut(action) = BindingColumn::ALL
            .into_iter()
            .filter_map(|other| {
                if other == column {
                    control
                } else {
                    self.in_column(action, other)
                        .filter(|bound| Some(*bound) != control)
                }
            })
            .collect();
    }

    /// These controls made safe to use, for ones read from a file someone may have edited, or that
    /// a version without [`BindingColumn`]s saved: at most one per column for each action (others
    /// couldn't be seen or changed), none doing two things in one minigame (the first keeps it),
    /// and never the [`RESERVED_KEY`].
    pub fn sanitized(mut self) -> Self {
        let mut seen: Vec<(Minigame, Control)> = Vec::new();
        for action in ControlAction::all() {
            let game = action.game;
            let list = self.get_mut(action);
            list.retain(|&control| {
                let keep =
                    control != Control::Key(RESERVED_KEY) && !seen.contains(&(game, control));
                if keep {
                    seen.push((game, control));
                }
                keep
            });
            let columns = BindingColumn::ALL.map(|column| self.in_column(action, column));
            for control in self.get(action) {
                if !columns.contains(&Some(*control)) {
                    warn!(
                        "Ignoring saved control {} for {}: {}, which has no column left for it",
                        control.name(),
                        game.info().name,
                        action.name()
                    );
                }
            }
            *self.get_mut(action) = columns.into_iter().flatten().collect();
        }
        self
    }
}

/// One [`bevy_enhanced_input`] action per [`Verb`]. [`ControlsPlugin`] spawns the ones the active
/// minigame lists in [`MinigameInfo::controls`](crate::minigames::MinigameInfo::controls) when it
/// starts, and rebuilds them if [`Controls`] change mid-game.
pub mod actions {
    use bevy_enhanced_input::prelude::InputAction;

    /// Action for [`Verb::Up`](super::Verb::Up).
    #[derive(InputAction)]
    #[action_output(f32)]
    pub struct Up;

    /// Action for [`Verb::Down`](super::Verb::Down).
    #[derive(InputAction)]
    #[action_output(f32)]
    pub struct Down;

    /// Action for [`Verb::Left`](super::Verb::Left).
    #[derive(InputAction)]
    #[action_output(f32)]
    pub struct Left;

    /// Action for [`Verb::Right`](super::Verb::Right).
    #[derive(InputAction)]
    #[action_output(f32)]
    pub struct Right;

    /// Action for [`Verb::Throttle`](super::Verb::Throttle).
    #[derive(InputAction)]
    #[action_output(bool)]
    pub struct Throttle;

    /// Action for [`Verb::Brake`](super::Verb::Brake).
    #[derive(InputAction)]
    #[action_output(bool)]
    pub struct Brake;

    /// Action for [`Verb::Fire`](super::Verb::Fire).
    #[derive(InputAction)]
    #[action_output(bool)]
    pub struct Fire;

    /// Action for [`Verb::Dash`](super::Verb::Dash).
    #[derive(InputAction)]
    #[action_output(bool)]
    pub struct Dash;

    /// Action for [`Verb::Jump`](super::Verb::Jump).
    #[derive(InputAction)]
    #[action_output(bool)]
    pub struct Jump;

    /// Action for [`Verb::Block`](super::Verb::Block).
    #[derive(InputAction)]
    #[action_output(bool)]
    pub struct Block;

    /// Action for [`Verb::Interact`](super::Verb::Interact).
    #[derive(InputAction)]
    #[action_output(bool)]
    pub struct Interact;
}

/// Local only: the active minigame's [`Controls`], read by that minigame's input buffer each tick.
/// Spawned on every peer while playing, and paused while a menu is open. A spectator's is only read in 3D Shooter, to switch between
/// players (see [`spectate`](crate::minigames::shooter3d::spectate)).
#[derive(Component)]
struct MinigameControls;

/// Reads input with [`bevy_enhanced_input`], keeps this player's [`Controls`], and spawns the
/// active minigame's [`actions`] when it starts (rebuilding them if [`Controls`] change mid-game).
pub struct ControlsPlugin;

impl Plugin for ControlsPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(EnhancedInputPlugin);
        app.init_resource::<Controls>();
        app.init_resource::<AimSettings>();
        app.add_input_context::<MinigameControls>();
        for game in Minigame::ALL {
            if !game.info().controls.is_empty() {
                app.add_systems(
                    OnEnter(SessionPhase::Playing(game)),
                    spawn_minigame_controls,
                );
            }
        }
        app.add_systems(
            Update,
            spawn_minigame_controls.run_if(
                in_playing_minigame
                    .and_then(resource_changed::<Controls>)
                    .and_then(not(resource_added::<Controls>)),
            ),
        );
        app.init_resource::<InputDevice>();
        // After the menus and rebuilt controls of this frame, before the next one reads any input.
        app.add_systems(PostUpdate, pause_controls_in_menus);
        app.add_systems(
            PreUpdate,
            log_gamepad_connections.run_if(on_message::<GamepadConnectionEvent>),
        );
        app.add_systems(Update, track_input_device);
    }
}

/// Switches [`InputDevice`] based on the most recent keyboard, mouse, or gamepad activity.
fn track_input_device(
    keys: Option<Res<ButtonInput<KeyCode>>>,
    mouse_buttons: Option<Res<ButtonInput<MouseButton>>>,
    mouse_motion: Option<MessageReader<MouseMotion>>,
    gamepads: Query<&Gamepad>,
    mut device: ResMut<InputDevice>,
) {
    let gamepad_active = gamepads.iter().any(|gamepad| {
        gamepad.get_just_pressed().next().is_some()
            || [
                GamepadAxis::LeftStickX,
                GamepadAxis::LeftStickY,
                GamepadAxis::RightStickX,
                GamepadAxis::RightStickY,
            ]
            .into_iter()
            .any(|axis| {
                gamepad
                    .get(axis)
                    .is_some_and(|value| value.abs() > DEVICE_STICK_THRESHOLD)
            })
    });
    // Always drain MouseMotion so stale movement doesn't trigger a flip on a later frame.
    let mouse_moved = mouse_motion.is_some_and(|mut reader| {
        reader
            .read()
            .any(|m| m.delta.length_squared() > DEVICE_MOUSE_MOTION_SQ)
    });
    let kbm_active = keys.is_some_and(|keys| keys.get_just_pressed().next().is_some())
        || mouse_buttons.is_some_and(|mouse| mouse.get_just_pressed().next().is_some())
        || mouse_moved;

    if gamepad_active {
        device.set_if_neq(InputDevice::Gamepad);
    } else if kbm_active {
        device.set_if_neq(InputDevice::KeyboardMouse);
    }
}

fn in_playing_minigame(phase: Option<Res<State<SessionPhase>>>) -> bool {
    matches!(
        phase.as_deref().map(State::get),
        Some(SessionPhase::Playing(game)) if !game.info().controls.is_empty()
    )
}

/// The active minigame's [`MinigameControls`], bound to this player's current [`Controls`].
/// Rebuilt if controls are changed mid-game.
fn spawn_minigame_controls(
    phase: Option<Res<State<SessionPhase>>>,
    controls: Res<Controls>,
    existing: Query<Entity, With<MinigameControls>>,
    mut commands: Commands,
) {
    for entity in &existing {
        commands.entity(entity).despawn();
    }
    let Some(&SessionPhase::Playing(game)) = phase.as_deref().map(State::get) else {
        return;
    };
    if game.info().controls.is_empty() {
        return;
    }
    let context = commands
        .spawn((
            Name::new("MinigameControls"),
            MinigameControls,
            DespawnOnExit(SessionPhase::Playing(game)),
        ))
        .id();
    for control in game.info().controls {
        spawn_verb_action(
            &mut commands,
            context,
            control.verb,
            controls.get(ControlAction::new(game, control.verb)),
        );
    }
}

/// Ignore the minigame's controls while a menu is open, so what's clicked and pressed there doesn't
/// also play the game.
fn pause_controls_in_menus(
    menus: Query<(), MenuOverlay>,
    contexts: Query<(Entity, &ContextActivity<MinigameControls>)>,
    mut commands: Commands,
) {
    let active = menus.is_empty();
    for (entity, activity) in &contexts {
        if **activity != active {
            commands
                .entity(entity)
                .insert(ContextActivity::<MinigameControls>::new(active));
        }
    }
}

fn spawn_verb_action(commands: &mut Commands, context: Entity, verb: Verb, controls: &[Control]) {
    match verb {
        Verb::Up => {
            spawn_analog_action::<MinigameControls, actions::Up>(commands, context, controls);
        }
        Verb::Down => {
            spawn_analog_action::<MinigameControls, actions::Down>(commands, context, controls);
        }
        Verb::Left => {
            spawn_analog_action::<MinigameControls, actions::Left>(commands, context, controls);
        }
        Verb::Right => {
            spawn_analog_action::<MinigameControls, actions::Right>(commands, context, controls);
        }
        Verb::Throttle => {
            spawn_action::<MinigameControls, actions::Throttle>(commands, context, controls);
        }
        Verb::Brake => {
            spawn_action::<MinigameControls, actions::Brake>(commands, context, controls);
        }
        Verb::Fire => spawn_action::<MinigameControls, actions::Fire>(commands, context, controls),
        Verb::Dash => spawn_action::<MinigameControls, actions::Dash>(commands, context, controls),
        Verb::Jump => spawn_action::<MinigameControls, actions::Jump>(commands, context, controls),
        Verb::Block => {
            spawn_action::<MinigameControls, actions::Block>(commands, context, controls);
        }
        Verb::Interact => {
            spawn_action::<MinigameControls, actions::Interact>(commands, context, controls);
        }
    }
}

/// Spawn an `A` action for the input context `context` (a `C`), bound to `controls`. Each binding
/// only counts from [`ACTUATION`], so a resting trigger or stick doesn't, and a stick binding only
/// counts in its own direction.
fn spawn_action<C: Component, A: InputAction>(
    commands: &mut Commands,
    context: Entity,
    controls: &[Control],
) {
    let action = commands
        .spawn((ActionOf::<C>::new(context), Action::<A>::new()))
        .id();
    for &control in controls {
        let mut binding = commands.spawn((BindingOf(action), Down::new(ACTUATION)));
        match control {
            Control::Key(key) => binding.insert(Binding::from(key)),
            Control::Mouse(button) => binding.insert(Binding::from(button)),
            Control::Button(button) => binding.insert(Binding::from(button)),
            // Clamped before the threshold: the threshold looks at how far the stick is pushed
            // either way.
            Control::Stick { axis, positive } => binding.insert((
                Binding::from(axis),
                if positive { Clamp::pos() } else { Clamp::neg() },
            )),
        };
    }
}

/// Spawn an analog `A` action for `context`: digital inputs yield `1.0` when held, and stick
/// bindings pass through [`STICK_DEADZONE`] smoothly into `[0.0, 1.0]`. Uses
/// [`Accumulation::MaxAbs`] so holding both a key and stick never sums past `1.0`.
fn spawn_analog_action<C: Component, A: InputAction<Output = f32>>(
    commands: &mut Commands,
    context: Entity,
    controls: &[Control],
) {
    let action = commands
        .spawn((
            ActionOf::<C>::new(context),
            Action::<A>::new(),
            ActionSettings {
                accumulation: Accumulation::MaxAbs,
                ..default()
            },
        ))
        .id();
    for &control in controls {
        match control {
            Control::Key(key) => {
                commands.spawn((BindingOf(action), Down::new(ACTUATION), Binding::from(key)));
            }
            Control::Mouse(button) => {
                commands.spawn((
                    BindingOf(action),
                    Down::new(ACTUATION),
                    Binding::from(button),
                ));
            }
            Control::Button(button) => {
                commands.spawn((
                    BindingOf(action),
                    Down::new(ACTUATION),
                    Binding::from(button),
                ));
            }
            Control::Stick { axis, positive } => {
                let dead_zone = DeadZone {
                    kind: DeadZoneKind::Axial,
                    lower_threshold: STICK_DEADZONE,
                    upper_threshold: 1.0,
                };
                if positive {
                    commands.spawn((
                        BindingOf(action),
                        Down::new(0.01),
                        Binding::from(axis),
                        Clamp::pos(),
                        dead_zone,
                    ));
                } else {
                    // Fixed modifier order is Clamp -> DeadZone -> Negate, so negative deflection
                    // is kept, remapped with sign preserved, then flipped into `[0.0, 1.0]`.
                    commands.spawn((
                        BindingOf(action),
                        Down::new(0.01),
                        Binding::from(axis),
                        Clamp::neg(),
                        dead_zone,
                        Negate::all(),
                    ));
                }
            }
        }
    }
}

/// Whether an action is being done this frame.
pub fn fired(state: &TriggerState) -> bool {
    *state == TriggerState::Fired
}

/// Current analog strength in `[0.0, 1.0]` for a directional action.
pub fn strength<A: InputAction<Output = f32>>(action: &Action<A>, state: &TriggerState) -> f32 {
    if fired(state) {
        (**action).clamp(0.0, 1.0)
    } else {
        0.0
    }
}

/// Combine opposing analog directional actions into a single signed [`AnalogAxis`].
pub fn axis_value<P: InputAction<Output = f32>, N: InputAction<Output = f32>>(
    pos: (&Action<P>, &TriggerState),
    neg: (&Action<N>, &TriggerState),
) -> AnalogAxis {
    AnalogAxis::from_strengths(strength(pos.0, pos.1), strength(neg.0, neg.1))
}

/// Gamepads come and go while the game runs, so say which and when.
fn log_gamepad_connections(mut connections: MessageReader<GamepadConnectionEvent>) {
    for event in connections.read() {
        match &event.connection {
            GamepadConnection::Connected { name, .. } => {
                info!("Gamepad connected: {name} ({})", event.gamepad);
            }
            GamepadConnection::Disconnected => {
                info!("Gamepad disconnected ({})", event.gamepad);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use bevy::prelude::*;

    use super::{
        BindingColumn, Control, ControlAction, Controls, ControlsPlugin, InputDevice,
        MinigameControls, RESERVED_KEY, Verb, actions, fired,
    };
    use crate::app_state::AppState;
    use crate::minigames::{Minigame, register_all};
    use crate::session::SessionPhase;

    const PRIMARY: BindingColumn = BindingColumn::Primary;
    const ALT: BindingColumn = BindingColumn::Alt;
    const PAD: BindingColumn = BindingColumn::Gamepad;

    const W: Control = Control::Key(KeyCode::KeyW);
    const UP: Control = Control::Key(KeyCode::ArrowUp);
    const K: Control = Control::Key(KeyCode::KeyK);
    const RT: Control = Control::Button(GamepadButton::RightTrigger2);
    const LB: Control = Control::Button(GamepadButton::LeftTrigger);

    const THROTTLE: ControlAction = ControlAction::new(Minigame::Racing, Verb::Throttle);
    const BRAKE: ControlAction = ControlAction::new(Minigame::Racing, Verb::Brake);
    const STEER_LEFT: ControlAction = ControlAction::new(Minigame::Racing, Verb::Left);
    const JUMP: ControlAction = ControlAction::new(Minigame::Shooter3d, Verb::Jump);
    const FIRE: ControlAction = ControlAction::new(Minigame::Shooter3d, Verb::Fire);
    const PADDLE_UP: ControlAction = ControlAction::new(Minigame::TwoPlayerPong, Verb::Up);
    const SUMO_LEFT: ControlAction = ControlAction::new(Minigame::Sumo, Verb::Left);

    #[test]
    fn every_minigame_lists_each_verb_once() {
        register_all();
        for game in Minigame::ALL {
            let verbs: Vec<Verb> = ControlAction::of(game).map(|action| action.verb).collect();
            // Mimic is played with a microphone, not controls.
            assert_eq!(verbs.is_empty(), game == Minigame::Mimic, "{game:?}");
            for (index, verb) in verbs.iter().enumerate() {
                assert!(
                    !verbs[..index].contains(verb),
                    "{game:?} lists {verb:?} twice"
                );
            }
        }
    }

    #[test]
    fn every_action_has_keys_and_a_gamepad_control_by_default() {
        register_all();
        let controls = Controls::default();
        for action in ControlAction::all() {
            let bound = |column| controls.in_column(action, column);
            assert!(bound(PRIMARY).is_some(), "{action:?}");
            assert!(bound(PAD).is_some(), "{action:?}");
        }
        assert_eq!(controls.clone().sanitized(), controls, "defaults clash");
    }

    /// What `action` shows in each column, from the left.
    fn columns(controls: &Controls, action: ControlAction) -> [Option<Control>; 3] {
        BindingColumn::ALL.map(|column| controls.in_column(action, column))
    }

    #[test]
    fn gamepad_controls_are_in_the_gamepad_column_even_without_a_second_key() {
        register_all();
        let controls = Controls::default();
        let space = Control::Key(KeyCode::Space);
        let click = Control::Mouse(MouseButton::Left);
        let south = Control::Button(GamepadButton::South);
        assert_eq!(columns(&controls, THROTTLE), [Some(W), Some(UP), Some(RT)]);
        assert_eq!(columns(&controls, JUMP), [Some(space), None, Some(south)]);
        assert_eq!(columns(&controls, FIRE), [Some(click), None, Some(RT)]);
    }

    #[test]
    fn binding_a_column_replaces_what_was_there() {
        register_all();
        let mut controls = Controls::default();
        assert_eq!(controls.bind(THROTTLE, ALT, K), None);
        assert_eq!(controls.get(THROTTLE), [W, K, RT]);
        controls.bind(THROTTLE, PRIMARY, UP);
        controls.bind(THROTTLE, PAD, LB);
        assert_eq!(controls.get(THROTTLE), [UP, K, LB]);
    }

    #[test]
    fn controls_land_in_a_column_for_their_device() {
        register_all();
        // A gamepad button pressed for a key's column.
        let mut controls = Controls::default();
        controls.bind(THROTTLE, PRIMARY, LB);
        assert_eq!(controls.get(THROTTLE), [W, UP, LB]);
        // A key pressed for the gamepad's: the second one, so the first keeps working.
        controls.bind(THROTTLE, PAD, K);
        assert_eq!(controls.get(THROTTLE), [W, K, LB]);
        // The key it already has first changes nothing.
        controls.bind(THROTTLE, PAD, W);
        assert_eq!(controls.get(THROTTLE), [W, K, LB]);
        // Without any keys, whichever column was picked, it's the first.
        for column in BindingColumn::ALL {
            let mut controls = Controls::default();
            controls.clear(THROTTLE, ALT);
            controls.clear(THROTTLE, PRIMARY);
            assert_eq!(columns(&controls, THROTTLE), [None, None, Some(RT)]);
            controls.bind(THROTTLE, column, K);
            assert_eq!(columns(&controls, THROTTLE), [Some(K), None, Some(RT)]);
        }
    }

    #[test]
    fn a_key_moved_within_an_action_leaves_its_old_column() {
        register_all();
        let mut controls = Controls::default();
        controls.bind(THROTTLE, ALT, W);
        assert_eq!(controls.get(THROTTLE), [W, RT]);
        let mut controls = Controls::default();
        controls.bind(THROTTLE, PRIMARY, UP);
        assert_eq!(controls.get(THROTTLE), [UP, RT]);
    }

    #[test]
    fn a_control_taken_by_another_action_of_the_minigame_leaves_the_first() {
        register_all();
        let mut controls = Controls::default();
        let taken_from = controls.bind(BRAKE, PRIMARY, W);
        assert_eq!(taken_from, Some(THROTTLE));
        assert_eq!(controls.get(THROTTLE), [UP, RT]);
        assert_eq!(controls.get(BRAKE)[0], W);
        // Pong keeps W: it's another minigame.
        assert_eq!(controls.get(PADDLE_UP)[0], W);
    }

    #[test]
    fn clearing_the_primary_key_moves_the_other_up_but_not_the_gamepads() {
        register_all();
        let mut controls = Controls::default();
        assert_eq!(controls.clear(THROTTLE, PRIMARY), Some(W));
        assert_eq!(columns(&controls, THROTTLE), [Some(UP), None, Some(RT)]);
        assert_eq!(controls.clear(THROTTLE, ALT), None);
        assert_eq!(controls.clear(THROTTLE, PAD), Some(RT));
        assert_eq!(columns(&controls, THROTTLE), [Some(UP), None, None]);
    }

    #[test]
    fn saved_controls_in_any_order_keep_the_ones_with_a_column() {
        register_all();
        let mut controls = Controls::default();
        // As versions without columns could save them: the gamepad's in between, and two of them.
        *controls.get_mut(THROTTLE) = vec![RT, W, LB, K];
        *controls.get_mut(BRAKE) =
            vec![Control::Key(KeyCode::KeyS), UP, Control::Key(KeyCode::KeyX)];
        assert_eq!(columns(&controls, THROTTLE), [Some(W), Some(K), Some(RT)]);
        let controls = controls.sanitized();
        assert_eq!(controls.get(THROTTLE), [W, K, RT]);
        assert_eq!(controls.get(BRAKE), [Control::Key(KeyCode::KeyS), UP]);
    }

    #[test]
    fn edited_controls_are_made_safe() {
        register_all();
        let mut controls = Controls::default();
        *controls.get_mut(THROTTLE) = vec![W, Control::Key(RESERVED_KEY), UP, RT, K];
        *controls.get_mut(BRAKE) = vec![W, Control::Key(KeyCode::KeyS)];
        let controls = controls.sanitized();
        assert_eq!(controls.get(THROTTLE), [W, UP, RT]);
        assert_eq!(controls.get(BRAKE), [Control::Key(KeyCode::KeyS)]);
        assert_eq!(controls.get(PADDLE_UP)[0], W);
    }

    #[test]
    fn controls_survive_a_trip_through_the_settings_file() {
        register_all();
        let mut controls = Controls::default();
        controls.bind(STEER_LEFT, PAD, RT);
        let text = toml::to_string_pretty(&controls).unwrap();
        assert_eq!(toml::from_str::<Controls>(&text).unwrap(), controls);
    }

    #[test]
    fn controls_are_saved_by_minigame_and_verb() {
        register_all();
        let text = toml::to_string_pretty(&Controls::default()).unwrap();
        let table: toml::Table = toml::from_str(&text).unwrap();
        assert_eq!(
            table["Racing"]["throttle"].as_array().map(Vec::len),
            Some(3)
        );
        assert_eq!(table["Sumo"]["left"].as_array().map(Vec::len), Some(3));
    }

    #[test]
    fn actions_missing_from_the_file_get_their_defaults() {
        register_all();
        let controls: Controls =
            toml::from_str("[Racing]\nthrottle = [{ Key = \"KeyK\" }]").unwrap();
        assert_eq!(controls.get(THROTTLE), [K]);
        assert_eq!(controls.get(BRAKE), Controls::default().get(BRAKE));
        assert_eq!(controls.get(PADDLE_UP), Controls::default().get(PADDLE_UP));
    }

    #[test]
    fn unknown_actions_in_the_file_are_skipped() {
        register_all();
        let text = "jump = [{ Key = \"KeyK\" }]\n\
                    [Racing]\nthrottle = [{ Key = \"KeyK\" }]\nfire = []\nfly = []\n\
                    [Chess]\nup = []\n";
        let controls: Controls = toml::from_str(text).unwrap();
        assert_eq!(controls.get(THROTTLE), [K]);
        assert!(ControlAction::of(Minigame::Racing).all(|action| action.verb != Verb::Fire));
        let mut expected = Controls::default();
        *expected.get_mut(THROTTLE) = vec![K];
        assert_eq!(controls, expected);
    }

    #[test]
    fn controls_saved_by_older_versions_are_kept() {
        register_all();
        // As 0.1.7 wrote them.
        let text = "paddle_up = []\n\
                    [[throttle]]\nKey = \"KeyK\"\n\
                    [[sumo_steer_left]]\nButton = \"RightTrigger2\"\n\
                    [[steer_right]]\n[steer_right.Stick]\naxis = \"RightStickX\"\npositive = true\n";
        let controls: Controls = toml::from_str(text).unwrap();
        assert_eq!(controls.get(THROTTLE), [K]);
        assert_eq!(controls.get(PADDLE_UP), []);
        assert_eq!(controls.get(SUMO_LEFT), [RT]);
        let right_stick = Control::Stick {
            axis: GamepadAxis::RightStickX,
            positive: true,
        };
        assert_eq!(
            controls.get(ControlAction::new(Minigame::Racing, Verb::Right)),
            [right_stick]
        );
        assert_eq!(controls.get(BRAKE), Controls::default().get(BRAKE));
    }

    #[test]
    fn every_old_action_name_still_has_an_action() {
        register_all();
        let old = [
            "paddle_up",
            "paddle_down",
            "throttle",
            "brake",
            "steer_left",
            "steer_right",
            "move_up",
            "move_down",
            "move_left",
            "move_right",
            "fire",
            "royale_left",
            "royale_right",
            "sumo_throttle",
            "sumo_brake",
            "sumo_steer_left",
            "sumo_steer_right",
        ];
        let all: Vec<ControlAction> = ControlAction::all().collect();
        for key in old {
            let action = super::legacy_action(key).unwrap_or_else(|| panic!("{key}"));
            assert!(
                all.contains(&action),
                "legacy action {key} -> {action:?} missing"
            );
        }
    }

    #[test]
    fn controls_have_short_readable_names() {
        let names: Vec<String> = [
            W,
            UP,
            Control::Key(KeyCode::Digit1),
            Control::Key(KeyCode::Numpad8),
            Control::Key(KeyCode::Space),
            Control::Key(KeyCode::ShiftLeft),
            Control::Mouse(MouseButton::Left),
            Control::Mouse(MouseButton::Right),
            Control::Mouse(MouseButton::Middle),
            RT,
            Control::Button(GamepadButton::DPadRight),
            Control::Stick {
                axis: GamepadAxis::LeftStickX,
                positive: false,
            },
            Control::Stick {
                axis: GamepadAxis::RightStickY,
                positive: true,
            },
        ]
        .into_iter()
        .map(Control::name)
        .collect();
        assert_eq!(
            names,
            [
                "W",
                "Up",
                "1",
                "Num 8",
                "Space",
                "LShift",
                "Mouse left",
                "Mouse right",
                "Mouse middle",
                "Pad RT",
                "Pad D-right",
                "LStick left",
                "RStick up"
            ]
        );
        for name in names {
            assert!(name.len() <= 12, "{name} won't fit on its button");
        }
    }

    #[test]
    fn minigame_controls_spawn_rebuild_and_despawn_with_the_phase() {
        use bevy_enhanced_input::prelude::{Action, TriggerState};

        register_all();
        let mut app = App::new();
        app.add_plugins((
            MinimalPlugins,
            bevy::input::InputPlugin,
            bevy::state::app::StatesPlugin,
            ControlsPlugin,
        ));
        app.init_state::<AppState>();
        app.add_sub_state::<SessionPhase>();
        app.finish();
        app.cleanup();
        app.update();

        // Outside a minigame, no context exists.
        let contexts = |app: &mut App| {
            app.world_mut()
                .query_filtered::<(), With<MinigameControls>>()
                .iter(app.world())
                .count()
        };
        assert_eq!(contexts(&mut app), 0);

        // Entering Pong spawns the context and its Up/Down actions.
        app.world_mut()
            .resource_mut::<NextState<AppState>>()
            .set(AppState::InSession);
        app.update();
        app.world_mut()
            .resource_mut::<NextState<SessionPhase>>()
            .set(SessionPhase::Playing(Minigame::TwoPlayerPong));
        app.update();
        assert_eq!(contexts(&mut app), 1);

        // Pressing the default Up key fires actions::Up.
        app.world_mut()
            .resource_mut::<ButtonInput<KeyCode>>()
            .press(KeyCode::KeyW);
        app.update();
        let up_fired = |app: &mut App| {
            let state = app
                .world_mut()
                .query_filtered::<&TriggerState, With<Action<actions::Up>>>()
                .single(app.world())
                .unwrap();
            fired(state)
        };
        assert!(up_fired(&mut app));

        // Rebinding Pong's Up to K mid-game rebuilds the context without duplicating it.
        app.world_mut()
            .resource_mut::<Controls>()
            .bind(PADDLE_UP, PRIMARY, K);
        app.update();
        assert_eq!(contexts(&mut app), 1);
        app.update();
        assert!(!up_fired(&mut app), "W is no longer bound to Up");
        app.world_mut()
            .resource_mut::<ButtonInput<KeyCode>>()
            .press(KeyCode::KeyK);
        app.update();
        assert!(up_fired(&mut app), "K now fires Up");

        // Leaving the minigame despawns the context and its actions.
        app.world_mut()
            .resource_mut::<NextState<SessionPhase>>()
            .set(SessionPhase::Results);
        app.update();
        assert_eq!(contexts(&mut app), 0);
        assert_eq!(
            app.world_mut()
                .query_filtered::<(), With<Action<actions::Up>>>()
                .iter(app.world())
                .count(),
            0
        );

        // Mimic uses no controls, so entering it spawns no context.
        app.world_mut()
            .resource_mut::<NextState<SessionPhase>>()
            .set(SessionPhase::Playing(Minigame::Mimic));
        app.update();
        assert_eq!(contexts(&mut app), 0);
    }

    #[test]
    fn jump_defaults_to_space_and_gamepad_south_without_clashing_with_fire() {
        assert_eq!(
            Verb::Jump.default_controls(),
            [
                Control::Key(KeyCode::Space),
                Control::Button(GamepadButton::South),
            ]
        );
        for control in Verb::Jump.default_controls() {
            assert!(
                !Verb::Fire.default_controls().contains(control),
                "Jump and Fire clash on {control:?}"
            );
        }
    }

    #[test]
    fn aim_settings_sanitize_step_clamp_and_toggle_invert_y() {
        use super::{
            AimControl, AimSettings, ChangeAimSensitivity, DEFAULT_SENSITIVITY_PERCENT,
            MAX_SENSITIVITY_PERCENT, MIN_SENSITIVITY_PERCENT, SENSITIVITY_STEP_PERCENT,
            ToggleInvertY, sensitivity_label,
        };

        let edited = AimSettings {
            mouse_sensitivity: 0,
            gamepad_sensitivity: 999,
            invert_y: true,
        };
        assert_eq!(
            edited.sanitized(),
            AimSettings {
                mouse_sensitivity: MIN_SENSITIVITY_PERCENT,
                gamepad_sensitivity: MAX_SENSITIVITY_PERCENT,
                invert_y: true,
            }
        );
        assert!((AimSettings::default().mouse_scale() - 1.0).abs() < 1e-6);
        assert_eq!(sensitivity_label(150), "150%");

        let loaded: AimSettings = toml::from_str("mouse_sensitivity = 140\n").unwrap();
        assert_eq!(
            loaded,
            AimSettings {
                mouse_sensitivity: 140,
                ..AimSettings::default()
            }
        );

        let mut world = World::new();
        world.init_resource::<AimSettings>();
        world.commands().queue(ChangeAimSensitivity {
            control: AimControl::MouseSensitivity,
            steps: 3,
        });
        world.commands().queue(ChangeAimSensitivity {
            control: AimControl::GamepadSensitivity,
            steps: -100,
        });
        world.commands().queue(ToggleInvertY);
        world.flush();
        let aim = *world.resource::<AimSettings>();
        assert_eq!(
            aim.mouse_sensitivity,
            DEFAULT_SENSITIVITY_PERCENT + (3 * SENSITIVITY_STEP_PERCENT) as u16
        );
        assert_eq!(aim.gamepad_sensitivity, MIN_SENSITIVITY_PERCENT);
        assert!(aim.invert_y);

        world.commands().queue(ChangeAimSensitivity {
            control: AimControl::MouseSensitivity,
            steps: 100,
        });
        world.flush();
        assert_eq!(
            world.resource::<AimSettings>().mouse_sensitivity,
            MAX_SENSITIVITY_PERCENT
        );
    }

    #[test]
    fn track_input_device_switches_between_keyboard_mouse_and_gamepad() {
        use bevy::ecs::system::RunSystemOnce;
        use bevy::input::mouse::MouseMotion;

        let mut app = App::new();
        app.init_resource::<InputDevice>();
        app.init_resource::<ButtonInput<KeyCode>>();
        app.init_resource::<ButtonInput<MouseButton>>();
        app.add_message::<MouseMotion>();

        let pad = app.world_mut().spawn(Gamepad::default()).id();
        assert_eq!(
            *app.world().resource::<InputDevice>(),
            InputDevice::KeyboardMouse
        );

        // Small stick drift does not switch to gamepad.
        app.world_mut()
            .get_mut::<Gamepad>(pad)
            .unwrap()
            .analog_mut()
            .set(GamepadAxis::LeftStickX, 0.2);
        app.world_mut()
            .run_system_once(super::track_input_device)
            .unwrap();
        assert_eq!(
            *app.world().resource::<InputDevice>(),
            InputDevice::KeyboardMouse
        );

        // Strong stick deflection switches to gamepad.
        app.world_mut()
            .get_mut::<Gamepad>(pad)
            .unwrap()
            .analog_mut()
            .set(GamepadAxis::LeftStickX, 0.8);
        app.world_mut()
            .run_system_once(super::track_input_device)
            .unwrap();
        assert_eq!(*app.world().resource::<InputDevice>(), InputDevice::Gamepad);

        // Center stick and press a key -> switches back to keyboard/mouse.
        app.world_mut()
            .get_mut::<Gamepad>(pad)
            .unwrap()
            .analog_mut()
            .set(GamepadAxis::LeftStickX, 0.0);
        app.world_mut()
            .resource_mut::<ButtonInput<KeyCode>>()
            .press(KeyCode::KeyW);
        app.world_mut()
            .run_system_once(super::track_input_device)
            .unwrap();
        assert_eq!(
            *app.world().resource::<InputDevice>(),
            InputDevice::KeyboardMouse
        );
        app.world_mut()
            .resource_mut::<ButtonInput<KeyCode>>()
            .reset_all();

        // Gamepad button press switches to gamepad.
        app.world_mut()
            .get_mut::<Gamepad>(pad)
            .unwrap()
            .digital_mut()
            .press(GamepadButton::South);
        app.world_mut()
            .run_system_once(super::track_input_device)
            .unwrap();
        assert_eq!(*app.world().resource::<InputDevice>(), InputDevice::Gamepad);
        app.world_mut()
            .get_mut::<Gamepad>(pad)
            .unwrap()
            .digital_mut()
            .reset_all();

        // Mouse motion switches back to keyboard/mouse.
        app.world_mut()
            .resource_mut::<Messages<MouseMotion>>()
            .write(MouseMotion {
                delta: Vec2::new(5.0, 0.0),
            });
        app.world_mut()
            .run_system_once(super::track_input_device)
            .unwrap();
        assert_eq!(
            *app.world().resource::<InputDevice>(),
            InputDevice::KeyboardMouse
        );
    }

    #[test]
    fn analog_axis_quantizes_clamps_and_preserves_partial_vectors() {
        use super::{AnalogAxis, analog_vec2};

        assert_eq!(AnalogAxis::from_f32(0.0), AnalogAxis::ZERO);
        assert_eq!(AnalogAxis::from_f32(1.0), AnalogAxis::FULL);
        assert_eq!(AnalogAxis::from_f32(-1.0), AnalogAxis::NEG_FULL);
        assert_eq!(AnalogAxis::from_f32(f32::NAN), AnalogAxis::ZERO);
        assert_eq!(AnalogAxis::from_f32(2.5), AnalogAxis::FULL);
        assert_eq!(AnalogAxis::from_f32(-2.5), AnalogAxis::NEG_FULL);
        assert_eq!(AnalogAxis::from_actions(true, true), AnalogAxis::ZERO);
        assert_eq!(AnalogAxis::from_actions(true, false), AnalogAxis::FULL);
        assert_eq!(AnalogAxis::from_actions(false, true), AnalogAxis::NEG_FULL);

        // Full diagonal is clamped to unit length; partial stick preserves magnitude.
        let diag = analog_vec2(AnalogAxis::FULL, AnalogAxis::FULL);
        assert!((diag.length() - 1.0).abs() < 1e-4);
        let half = analog_vec2(AnalogAxis::from_f32(0.5), AnalogAxis::ZERO);
        assert!((half.x - 0.5).abs() < 0.01);
        assert!(half.y.abs() < 1e-4);

        // Deserializing out-of-range -128 clamps cleanly to -1.0.
        let neg_min: AnalogAxis = serde_json::from_str("-128").unwrap();
        assert!((neg_min.as_f32() + 1.0).abs() < 1e-5);
    }

    #[test]
    fn stick_bindings_produce_proportional_strength_for_both_directions() {
        use bevy_enhanced_input::prelude::{Action, TriggerState};

        register_all();
        let mut app = App::new();
        app.add_plugins((
            MinimalPlugins,
            bevy::input::InputPlugin,
            bevy::state::app::StatesPlugin,
            ControlsPlugin,
        ));
        app.init_state::<AppState>();
        app.add_sub_state::<SessionPhase>();
        app.finish();
        app.cleanup();
        let pad = app.world_mut().spawn(Gamepad::default()).id();
        app.update();
        app.world_mut()
            .resource_mut::<NextState<AppState>>()
            .set(AppState::InSession);
        app.update();
        app.world_mut()
            .resource_mut::<NextState<SessionPhase>>()
            .set(SessionPhase::Playing(Minigame::Sumo));
        app.update();

        let read_up = |app: &mut App| {
            let (action, state) = app
                .world_mut()
                .query::<(&Action<actions::Up>, &TriggerState)>()
                .single(app.world())
                .unwrap();
            super::strength(action, state)
        };
        let read_down = |app: &mut App| {
            let (action, state) = app
                .world_mut()
                .query::<(&Action<actions::Down>, &TriggerState)>()
                .single(app.world())
                .unwrap();
            super::strength(action, state)
        };

        // Inside deadzone -> 0.0.
        app.world_mut()
            .get_mut::<Gamepad>(pad)
            .unwrap()
            .analog_mut()
            .set(GamepadAxis::LeftStickY, 0.10);
        app.update();
        assert!(read_up(&mut app).abs() < 1e-5);
        assert!(read_down(&mut app).abs() < 1e-5);

        // Positive half deflection -> proportional Up strength, zero Down.
        app.world_mut()
            .get_mut::<Gamepad>(pad)
            .unwrap()
            .analog_mut()
            .set(GamepadAxis::LeftStickY, 0.575);
        app.update();
        let up_half = read_up(&mut app);
        assert!((up_half - 0.5).abs() < 0.02, "expected ~0.5, got {up_half}");
        assert!(read_down(&mut app).abs() < 1e-5);

        // Negative half deflection -> proportional Down strength, zero Up.
        app.world_mut()
            .get_mut::<Gamepad>(pad)
            .unwrap()
            .analog_mut()
            .set(GamepadAxis::LeftStickY, -0.575);
        app.update();
        let down_half = read_down(&mut app);
        assert!(
            (down_half - 0.5).abs() < 0.02,
            "expected ~0.5, got {down_half}"
        );
        assert!(read_up(&mut app).abs() < 1e-5);

        // Full negative -> 1.0 Down.
        app.world_mut()
            .get_mut::<Gamepad>(pad)
            .unwrap()
            .analog_mut()
            .set(GamepadAxis::LeftStickY, -1.0);
        app.update();
        assert!((read_down(&mut app) - 1.0).abs() < 1e-4);

        // Keyboard W produces 1.0 Up.
        app.world_mut()
            .get_mut::<Gamepad>(pad)
            .unwrap()
            .analog_mut()
            .set(GamepadAxis::LeftStickY, 0.0);
        app.world_mut()
            .resource_mut::<ButtonInput<KeyCode>>()
            .press(KeyCode::KeyW);
        app.update();
        assert!((read_up(&mut app) - 1.0).abs() < 1e-4);
    }
}
