//! Verbs, physical control bindings, human-readable control names, and the serializable
//! [`Controls`] resource.

use std::collections::BTreeMap;

use bevy::prelude::*;
use serde::de::IntoDeserializer;
use serde::{Deserialize, Deserializer, Serialize};

use super::analog::InputDevice;
use crate::minigames::Minigame;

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
    /// A gamepad button. Triggers count from [`ACTUATION`](super::ACTUATION).
    Button(GamepadButton),
    /// Pushing a gamepad stick at least [`ACTUATION`](super::ACTUATION) along `axis`: towards
    /// positive values (right or up) if `positive`, otherwise the other way.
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

    /// Compact player-facing name for in-game HUD hints: `E`, `Left Click`, `RT`, `LStick left`.
    pub fn hud_name(self) -> String {
        match self {
            Control::Key(key) => key_name(key),
            Control::Mouse(MouseButton::Left) => "Left Click".into(),
            Control::Mouse(MouseButton::Right) => "Right Click".into(),
            Control::Mouse(MouseButton::Middle) => "Middle Click".into(),
            Control::Mouse(button) => mouse_name(button),
            Control::Button(button) => button_name(button),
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
/// the main menu loads the saved ones (see `Controls::load`), so headless tests always play with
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
        Self::defaults_for(Minigame::ALL)
    }
}

impl Controls {
    /// Every action's [`Verb::default_controls`] in just these minigames, for the tests of a crate
    /// that doesn't know the others.
    #[doc(hidden)]
    pub fn defaults_for(games: impl IntoIterator<Item = Minigame>) -> Self {
        let mut controls = Self(BTreeMap::new());
        for game in games {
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
#[doc(hidden)]
pub fn legacy_action(key: &str) -> Option<ControlAction> {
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

    /// Compact HUD label for `verb` in `game` on `device` (e.g. `"E"`, `"Left Click"`, `"X"`,
    /// `"RT"`), or `None` if unbound for that device.
    pub fn hud_label(&self, game: Minigame, verb: Verb, device: InputDevice) -> Option<String> {
        let column = match device {
            InputDevice::KeyboardMouse => BindingColumn::Primary,
            InputDevice::Gamepad => BindingColumn::Gamepad,
        };
        self.in_column(ControlAction::new(game, verb), column)
            .map(Control::hud_name)
    }

    /// Consistent spectator camera-switch prompt for `game` on `device`:
    /// `"A / D: switch player"` (from the player's actual Left/Right bindings) or
    /// `"LB / RB: switch player"` on gamepad, or empty if both are unbound.
    pub fn switch_player_hint(&self, game: Minigame, device: InputDevice) -> String {
        match device {
            InputDevice::Gamepad => "LB / RB: switch player".into(),
            InputDevice::KeyboardMouse => {
                let bound: Vec<String> = [Verb::Left, Verb::Right]
                    .into_iter()
                    .filter_map(|verb| self.hud_label(game, verb, InputDevice::KeyboardMouse))
                    .collect();
                if bound.is_empty() {
                    String::new()
                } else {
                    format!("{}: switch player", bound.join(" / "))
                }
            }
        }
    }

    /// How to play `game` for someone whose part in it has changed: `intro`, and under it the
    /// first control bound to each of a few actions, with what they do now.
    pub fn hint(&self, game: Minigame, intro: &str, actions: &[(&[Verb], &str)]) -> String {
        let bound = |verbs: &[Verb]| {
            let names: Vec<String> = verbs
                .iter()
                .filter_map(|&verb| self.get(ControlAction::new(game, verb)).first())
                .map(|control| control.name())
                .collect();
            names.join(" / ")
        };
        let hints: Vec<String> = actions
            .iter()
            .map(|&(verbs, what)| (bound(verbs), what))
            .filter(|(names, _)| !names.is_empty())
            .map(|(names, what)| format!("{names}: {what}"))
            .collect();
        format!("{intro}\n{}", hints.join("    "))
    }

    #[doc(hidden)]
    pub fn get_mut(&mut self, action: ControlAction) -> &mut Vec<Control> {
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

#[cfg(test)]
mod tests {
    use bevy::prelude::*;

    use super::{Control, Verb};

    const W: Control = Control::Key(KeyCode::KeyW);
    const UP: Control = Control::Key(KeyCode::ArrowUp);
    const RT: Control = Control::Button(GamepadButton::RightTrigger2);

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
}
