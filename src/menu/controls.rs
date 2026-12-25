//! The Controls screen, shown over the main menu or the in-session Escape menu: what each action
//! in each minigame is bound to. Opened during a minigame (or its setup screen), it shows only
//! that minigame's. Clicking a binding waits for the next key, gamepad button or stick push, and
//! binds it there.

use bevy::input_focus::tab_navigation::TabGroup;
use bevy::input_focus::{AutoFocus, FocusCause, InputFocus};
use bevy::prelude::*;
use bevy::ui::InteractionDisabled;

use super::MenuButton;
use super::widgets::{HINT_COLOR, control_button, label, menu_button, scroll_column, small_button};
use crate::app_state::AppState;
use crate::controls::{
    ACTUATION, AimControl, AimSettings, Control, ControlAction, Controls, MAX_SENSITIVITY_PERCENT,
    MIN_SENSITIVITY_PERCENT, RESERVED_KEY, SLOTS, sensitivity_label,
};
use crate::display::toggle_label;
use crate::minigames::Minigame;
use crate::session::SessionPhase;

/// The line under the bindings, saying how to change them.
const HINT: &str = "Click a binding, then press a key, mouse or gamepad button, or push a stick.\n\
                    Backspace clears it. Esc cancels.";
/// How wide the column of action names is, in pixels.
const ACTION_COLUMN_WIDTH: f32 = 216.0;
/// Total width of the `SLOTS` binding buttons and the gaps between them, in pixels.
const CONTROLS_COLUMNS_WIDTH: f32 = SLOTS as f32 * 140.0 + (SLOTS - 1) as f32 * 8.0;
/// Shown on a binding while it waits for input.
const WAITING_LABEL: &str = "Press...";
/// Shown on an empty binding.
const EMPTY_LABEL: &str = "-";
/// Space kept clear above and below everything, in pixels.
const SCREEN_PADDING: f32 = 24.0;

/// For what's above and below the bindings: keeps its size when the window is short, leaving the
/// bindings to scroll.
fn keep_height() -> Node {
    Node {
        flex_shrink: 0.0,
        ..default()
    }
}

/// Sticks a binding can capture. A trigger reported as an axis (`LeftZ`, `RightZ`) is left out: on
/// some gamepads it rests at -1, which would bind it straight away.
const STICK_AXES: [GamepadAxis; 4] = [
    GamepadAxis::LeftStickX,
    GamepadAxis::LeftStickY,
    GamepadAxis::RightStickX,
    GamepadAxis::RightStickY,
];

/// Controls overlay screen, live rebinding, and disk persistence of changed bindings.
pub(super) struct ControlsMenuPlugin;

impl Plugin for ControlsMenuPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (
                (
                    close_controls_on_escape.run_if(not(resource_exists::<Rebinding>)),
                    capture_control.run_if(resource_exists::<Rebinding>),
                    update_control_labels,
                    update_aim_controls,
                )
                    .chain()
                    .run_if(any_with_component::<ControlsScreen>),
                save_controls
                    .run_if(resource_changed::<Controls>.and_then(not(resource_added::<Controls>))),
                save_aim_settings.run_if(
                    resource_exists::<AimSettings>
                        .and_then(resource_changed::<AimSettings>)
                        .and_then(not(resource_added::<AimSettings>)),
                ),
            ),
        );
    }
}

/// Remember changed controls for the next launch. Separate from changing them, so tests of the
/// Controls screen never write to the developer's settings.
fn save_controls(controls: Res<Controls>) {
    controls.save();
}

/// Remember changed aiming preferences for the next launch.
fn save_aim_settings(aim: Res<AimSettings>) {
    aim.save();
}

/// Shows one aiming sensitivity percentage on the Controls screen.
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
pub struct AimValueText(pub AimControl);

/// The Invert Y toggle button on the Controls screen.
#[derive(Component, Debug, Clone, Copy)]
pub struct InvertYButton;

/// The Controls screen.
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
pub struct ControlsScreen {
    /// The only minigame it shows, when opened while that minigame is being set up or played;
    /// `None` shows every minigame.
    pub only: Option<Minigame>,
}

impl ControlsScreen {
    /// The minigames this screen lists, in order. Minigames without controls (such as Mimic)
    /// aren't listed.
    pub fn games(self) -> Vec<Minigame> {
        let games = self
            .only
            .map_or_else(|| Minigame::ALL.to_vec(), |game| vec![game]);
        games
            .into_iter()
            .filter(|game| ControlAction::of(*game).next().is_some())
            .collect()
    }
}

/// The minigame the session is setting up or playing in `phase`, whose controls are the only
/// ones worth showing then. `None` outside a minigame, or in one without controls, which then
/// shows every minigame's instead.
pub fn current_minigame(phase: Option<SessionPhase>) -> Option<Minigame> {
    match phase? {
        SessionPhase::Setup(game) | SessionPhase::Playing(game)
            if ControlAction::of(game).next().is_some() =>
        {
            Some(game)
        }
        _ => None,
    }
}

/// Set while one of the screen's bindings waits for the player to press something.
#[derive(Resource, Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rebinding {
    pub action: ControlAction,
    pub slot: usize,
    /// The binding's button, which gets keyboard focus back when it's done.
    button: Entity,
    /// Whether the frame it started on is over. That frame's press (`Enter` on a focused binding,
    /// say) started it, so it mustn't be bound.
    armed: bool,
}

/// What the player did while a binding waited.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Captured {
    /// Pressed the [`RESERVED_KEY`]: leave the binding as it was.
    Cancel,
    /// Pressed `Backspace` or `Delete`: empty the binding.
    Clear,
    /// Pressed or pushed this: bind it.
    Bind(Control),
}

/// Command: show the Controls screen over the current menu, unless it's already there. During a
/// minigame or its setup screen, it lists only that minigame (see [`current_minigame`]).
#[derive(Debug, Clone, Copy)]
pub struct OpenControls;

impl Command for OpenControls {
    type Out = ();

    fn apply(self, world: &mut World) {
        let open = world
            .query_filtered::<(), With<ControlsScreen>>()
            .iter(world)
            .next()
            .is_some();
        if open {
            return;
        }
        let phase = world
            .get_resource::<State<SessionPhase>>()
            .map(|phase| *phase.get());
        let screen = ControlsScreen {
            only: current_minigame(phase),
        };
        match screen.only {
            Some(game) => debug!("Opening the controls screen for {}", game.info().name),
            None => debug!("Opening the controls screen"),
        }
        let games = screen.games();
        let first_action = games.iter().copied().flat_map(ControlAction::of).next();
        // Despawn when leaving whichever top-level state opened this screen (MainMenu or InSession).
        let state = world
            .get_resource::<State<AppState>>()
            .map_or(AppState::MainMenu, |state| *state.get());
        world
            .spawn((
                screen,
                DespawnOnExit(state),
                // `Tab` stays on this screen.
                TabGroup::modal(),
                // Above the in-session Escape menu (`GlobalZIndex(10)`).
                GlobalZIndex(20),
                Node {
                    position_type: PositionType::Absolute,
                    width: percent(100),
                    height: percent(100),
                    flex_direction: FlexDirection::Column,
                    align_items: AlignItems::Center,
                    justify_content: JustifyContent::Center,
                    row_gap: px(8),
                    padding: UiRect::vertical(px(SCREEN_PADDING)),
                    ..default()
                },
                BackgroundColor(Color::srgba(0.05, 0.07, 0.12, 0.96)),
            ))
            .with_children(|screen| {
                screen.spawn((label("Controls", 48.0, Color::WHITE), keep_height()));
                // The bindings: they scroll when the window is too short for them all, leaving
                // the title above and the hint and buttons below in view.
                screen.spawn(scroll_column(8.0, move |list| {
                    for game in games {
                        list.spawn(label(game.info().name, 24.0, HINT_COLOR));
                        for action in ControlAction::of(game) {
                            list.spawn(Node {
                                column_gap: px(8),
                                align_items: AlignItems::Center,
                                ..default()
                            })
                            .with_children(move |row| {
                                row.spawn((
                                    label(action.name(), 20.0, Color::WHITE),
                                    Node {
                                        width: px(ACTION_COLUMN_WIDTH),
                                        ..default()
                                    },
                                ));
                                for slot in 0..SLOTS {
                                    let mut button =
                                        row.spawn(control_button(MenuButton::Rebind(action, slot)));
                                    if first_action == Some(action) && slot == 0 {
                                        button.insert(AutoFocus);
                                    }
                                }
                            });
                        }
                        if matches!(game, Minigame::Shooter3d | Minigame::Melee) {
                            spawn_aim_rows(list);
                        }
                    }
                }));
                screen.spawn((
                    label(HINT, 16.0, HINT_COLOR),
                    TextLayout::justify(Justify::Center),
                    keep_height(),
                ));
                screen
                    .spawn(Node {
                        column_gap: px(12),
                        ..keep_height()
                    })
                    .with_children(|buttons| {
                        buttons.spawn(menu_button(MenuButton::ResetControls, "Defaults"));
                        buttons.spawn(menu_button(MenuButton::CloseControls, "Back"));
                    });
            });
    }
}

/// Command: close the Controls screen, and give keyboard focus back to the main menu's Controls
/// button.
#[derive(Debug, Clone, Copy)]
pub struct CloseControls;

impl Command for CloseControls {
    type Out = ();

    fn apply(self, world: &mut World) {
        world.remove_resource::<Rebinding>();
        let screens: Vec<Entity> = world
            .query_filtered::<Entity, With<ControlsScreen>>()
            .iter(world)
            .collect();
        if screens.is_empty() {
            return;
        }
        for screen in screens {
            world.despawn(screen);
        }
        debug!("Closed the controls screen");
        let button = world
            .query::<(Entity, &MenuButton)>()
            .iter(world)
            .find(|(_, button)| **button == MenuButton::Controls)
            .map(|(entity, _)| entity);
        if let (Some(button), Some(mut focus)) = (button, world.get_resource_mut::<InputFocus>()) {
            focus.set(button, FocusCause::Navigated);
        }
    }
}

/// Command: put the controls the Controls screen shows back to their defaults: every minigame's,
/// or only the one it was opened for (see [`ControlsScreen::only`]).
#[derive(Debug, Clone, Copy)]
pub struct ResetControls;

impl Command for ResetControls {
    type Out = ();

    fn apply(self, world: &mut World) {
        world.remove_resource::<Rebinding>();
        let only = world
            .query::<&ControlsScreen>()
            .iter(world)
            .next()
            .and_then(|screen| screen.only);
        let which = only.map_or("every minigame", |game| game.info().name);
        let mut reset = world.resource::<Controls>().clone();
        match only {
            Some(game) => reset.reset(game),
            None => reset = Controls::default(),
        }
        let controls_changed = *world.resource::<Controls>() != reset;
        if controls_changed {
            *world.resource_mut::<Controls>() = reset;
        }
        let reset_aim =
            only.is_none() || matches!(only, Some(Minigame::Shooter3d | Minigame::Melee));
        let aim_changed = if reset_aim
            && let Some(mut aim) = world.get_resource_mut::<AimSettings>()
            && *aim != AimSettings::default()
        {
            *aim = AimSettings::default();
            true
        } else {
            false
        };
        if !controls_changed && !aim_changed {
            debug!("Not resetting the controls for {which}: they're already the defaults");
            return;
        }
        info!("Controls for {which} reset to the defaults");
    }
}

/// Command: make `action`'s `slot` wait for the next key, gamepad button or stick push. Takes
/// keyboard focus off its `button`, or `Enter` and `Space` would press it again instead.
#[derive(Debug, Clone, Copy)]
pub struct StartRebinding {
    pub action: ControlAction,
    pub slot: usize,
    pub button: Entity,
}

impl Command for StartRebinding {
    type Out = ();

    fn apply(self, world: &mut World) {
        debug!("{} waits for a control", describe(self.action, self.slot));
        world.insert_resource(Rebinding {
            action: self.action,
            slot: self.slot,
            button: self.button,
            armed: false,
        });
        if let Some(mut focus) = world.get_resource_mut::<InputFocus>() {
            focus.clear();
        }
    }
}

/// "Racing: Accelerate, binding 2", for the log.
fn describe(action: ControlAction, slot: usize) -> String {
    format!(
        "{}: {}, binding {}",
        action.game.info().name,
        action.name(),
        slot + 1
    )
}

/// What the player pressed this frame, if anything a binding takes: a key (`Esc` cancels,
/// `Backspace` or `Delete` clears), a released mouse button, a gamepad button, or a stick pushed
/// at least [`ACTUATION`].
///
/// Mouse buttons are captured on release (while [`on_menu_button`](super::on_menu_button) ignores
/// clicks during [`Rebinding`]), so binding `Mouse left` while the cursor is over a button never
/// triggers that button on release.
pub fn captured_input<'a>(
    keys: &ButtonInput<KeyCode>,
    mouse: &ButtonInput<MouseButton>,
    gamepads: impl IntoIterator<Item = &'a Gamepad>,
) -> Option<Captured> {
    if keys.just_pressed(RESERVED_KEY) {
        return Some(Captured::Cancel);
    }
    if keys.any_just_pressed([KeyCode::Backspace, KeyCode::Delete]) {
        return Some(Captured::Clear);
    }
    if let Some(&key) = keys.get_just_pressed().next() {
        return Some(Captured::Bind(Control::Key(key)));
    }
    if let Some(&button) = mouse.get_just_released().next() {
        return Some(Captured::Bind(Control::Mouse(button)));
    }
    for gamepad in gamepads {
        if let Some(&button) = gamepad.get_just_pressed().next() {
            return Some(Captured::Bind(Control::Button(button)));
        }
        for axis in STICK_AXES {
            let value = gamepad.get(axis).unwrap_or_default();
            if value.abs() >= ACTUATION {
                return Some(Captured::Bind(Control::Stick {
                    axis,
                    positive: value > 0.0,
                }));
            }
        }
    }
    None
}

/// While a binding waits: bind whatever the player presses there (see [`captured_input`]), then
/// give its button keyboard focus back. Saving is left to the menu (see
/// [`save_controls`](super::save_controls)).
pub(super) fn capture_control(
    mut rebinding: ResMut<Rebinding>,
    keys: Res<ButtonInput<KeyCode>>,
    mouse: Res<ButtonInput<MouseButton>>,
    gamepads: Query<&Gamepad>,
    mut controls: ResMut<Controls>,
    mut focus: ResMut<InputFocus>,
    mut commands: Commands,
) {
    if !rebinding.armed {
        rebinding.armed = true;
        return;
    }
    let Some(captured) = captured_input(&keys, &mouse, gamepads) else {
        return;
    };
    let Rebinding {
        action,
        slot,
        button,
        ..
    } = *rebinding;
    let what = describe(action, slot);
    let old = controls.get(action).get(slot).copied();
    match captured {
        Captured::Cancel => debug!("{what} stays {}", slot_label(&controls, action, slot)),
        Captured::Clear => match controls.clear(action, slot) {
            Some(old) => info!("{what}: {} -> nothing", old.name()),
            None => debug!("{what} stays empty"),
        },
        Captured::Bind(control) if old == Some(control) => {
            debug!("{what} stays {}", control.name());
        }
        Captured::Bind(control) => {
            let taken_from = controls.bind(action, slot, control);
            info!(
                "{what}: {} -> {}{}",
                old.map_or_else(|| "nothing".into(), Control::name),
                control.name(),
                taken_from.map_or_else(String::new, |other| format!(
                    " (taken from {})",
                    other.name()
                ))
            );
        }
    }
    commands.remove_resource::<Rebinding>();
    focus.set(button, FocusCause::Navigated);
}

/// What `action`'s `slot` shows when it isn't waiting.
pub fn slot_label(controls: &Controls, action: ControlAction, slot: usize) -> String {
    controls
        .get(action)
        .get(slot)
        .map_or_else(|| EMPTY_LABEL.into(), |control| control.name())
}

/// Show each binding's control, or that it waits for one.
pub(super) fn update_control_labels(
    controls: Res<Controls>,
    rebinding: Option<Res<Rebinding>>,
    buttons: Query<(&MenuButton, &Children)>,
    mut texts: Query<&mut Text>,
) {
    for (button, children) in &buttons {
        let MenuButton::Rebind(action, slot) = *button else {
            continue;
        };
        let waiting = rebinding
            .as_ref()
            .is_some_and(|rebinding| rebinding.action == action && rebinding.slot == slot);
        let shown = if waiting {
            WAITING_LABEL.into()
        } else {
            slot_label(&controls, action, slot)
        };
        for child in children.iter() {
            if let Ok(mut text) = texts.get_mut(child)
                && text.0 != shown
            {
                text.0.clone_from(&shown);
            }
        }
    }
}

/// Spawn the 3D Shooter aiming controls (mouse sensitivity, gamepad look speed, and Invert Y)
/// aligned with the binding rows above them.
fn spawn_aim_rows(list: &mut ChildSpawner) {
    for control in AimControl::ALL {
        list.spawn(Node {
            column_gap: px(8),
            align_items: AlignItems::Center,
            ..default()
        })
        .with_children(move |row| {
            row.spawn((
                label(control.name(), 20.0, Color::WHITE),
                Node {
                    width: px(ACTION_COLUMN_WIDTH),
                    ..default()
                },
            ));
            row.spawn(Node {
                width: px(CONTROLS_COLUMNS_WIDTH),
                column_gap: px(8),
                align_items: AlignItems::Center,
                ..default()
            })
            .with_children(move |controls| {
                controls.spawn(small_button(
                    MenuButton::ChangeAimSensitivity(control, -1),
                    "-",
                ));
                controls.spawn((
                    Node {
                        min_width: px(80),
                        justify_content: JustifyContent::Center,
                        align_items: AlignItems::Center,
                        ..default()
                    },
                    children![(
                        AimValueText(control),
                        label("", 20.0, Color::WHITE),
                        TextLayout::no_wrap(),
                    )],
                ));
                controls.spawn(small_button(
                    MenuButton::ChangeAimSensitivity(control, 1),
                    "+",
                ));
            });
        });
    }
    list.spawn(Node {
        column_gap: px(8),
        align_items: AlignItems::Center,
        ..default()
    })
    .with_children(|row| {
        row.spawn((
            label("Invert Y", 20.0, Color::WHITE),
            Node {
                width: px(ACTION_COLUMN_WIDTH),
                ..default()
            },
        ));
        row.spawn(Node {
            width: px(CONTROLS_COLUMNS_WIDTH),
            align_items: AlignItems::Center,
            ..default()
        })
        .with_children(|controls| {
            controls.spawn((InvertYButton, control_button(MenuButton::ToggleInvertY)));
        });
    });
}

/// Keep the 3D Shooter sensitivity percentages, limit states, and Invert Y toggle label in sync
/// with [`AimSettings`].
pub(super) fn update_aim_controls(
    aim: Option<Res<AimSettings>>,
    mut values: Query<(&AimValueText, &mut Text)>,
    buttons: Query<(Entity, &MenuButton, Has<InteractionDisabled>)>,
    invert_buttons: Query<&Children, With<InvertYButton>>,
    mut texts: Query<&mut Text, Without<AimValueText>>,
    mut commands: Commands,
) {
    let aim = aim.map(|aim| *aim).unwrap_or_default();
    for (AimValueText(control), mut text) in &mut values {
        let shown = sensitivity_label(aim.get(*control));
        if text.0 != shown {
            text.0 = shown;
        }
    }
    for (entity, button, disabled) in &buttons {
        let MenuButton::ChangeAimSensitivity(control, steps) = *button else {
            continue;
        };
        let value = aim.get(control);
        let at_limit = (steps < 0 && value <= MIN_SENSITIVITY_PERCENT)
            || (steps > 0 && value >= MAX_SENSITIVITY_PERCENT);
        match (at_limit, disabled) {
            (true, false) => {
                commands.entity(entity).insert(InteractionDisabled);
            }
            (false, true) => {
                commands.entity(entity).remove::<InteractionDisabled>();
            }
            _ => {}
        }
    }
    let invert_shown = toggle_label(aim.invert_y);
    for children in &invert_buttons {
        for child in children.iter() {
            if let Ok(mut text) = texts.get_mut(child)
                && text.0 != invert_shown
            {
                text.0 = invert_shown.to_string();
            }
        }
    }
}

/// `Esc` or gamepad `B` closes the screen, unless a binding is waiting: then it only cancels or
/// binds that.
pub(super) fn close_controls_on_escape(
    keys: Res<ButtonInput<KeyCode>>,
    gamepads: Query<&Gamepad>,
    mut commands: Commands,
) {
    let close = keys.just_pressed(RESERVED_KEY)
        || gamepads
            .iter()
            .any(|gamepad| gamepad.just_pressed(GamepadButton::East));
    if close {
        commands.queue(CloseControls);
    }
}

#[cfg(test)]
mod tests {
    use bevy::ecs::system::RunSystemOnce;
    use bevy::input_focus::InputFocus;
    use bevy::prelude::*;
    use bevy::ui_widgets::ScrollArea;
    use bevy_enhanced_input::prelude::{Action, TriggerState};

    use super::{
        Captured, CloseControls, ControlsScreen, OpenControls, Rebinding, ResetControls,
        StartRebinding, capture_control, captured_input, slot_label, update_control_labels,
    };
    use crate::app_state::AppState;
    use crate::controls::{
        Control, ControlAction, Controls, ControlsPlugin, SLOTS, Verb, actions, fired,
    };
    use crate::minigames::Minigame;
    use crate::session::SessionPhase;

    const THROTTLE: ControlAction = ControlAction::new(Minigame::Racing, Verb::Throttle);
    const BRAKE: ControlAction = ControlAction::new(Minigame::Racing, Verb::Brake);
    const STEER_LEFT: ControlAction = ControlAction::new(Minigame::Racing, Verb::Left);
    use crate::menu::MenuButton;

    fn captured(
        keys: &[KeyCode],
        mouse_released: &[MouseButton],
        gamepad: Option<Gamepad>,
    ) -> Option<Captured> {
        let mut input = ButtonInput::default();
        for &key in keys {
            input.press(key);
        }
        let mut mouse = ButtonInput::default();
        for &button in mouse_released {
            mouse.press(button);
            mouse.release(button);
        }
        captured_input(&input, &mouse, gamepad.as_ref())
    }

    #[test]
    fn a_key_press_is_captured() {
        assert_eq!(
            captured(&[KeyCode::KeyK], &[], None),
            Some(Captured::Bind(Control::Key(KeyCode::KeyK)))
        );
        assert_eq!(captured(&[], &[], None), None);
    }

    #[test]
    fn a_mouse_button_is_captured_on_release() {
        assert_eq!(
            captured(&[], &[MouseButton::Left], None),
            Some(Captured::Bind(Control::Mouse(MouseButton::Left)))
        );
        // Pressing without releasing yet waits for release.
        let keys = ButtonInput::default();
        let mut mouse = ButtonInput::default();
        mouse.press(MouseButton::Left);
        assert_eq!(captured_input(&keys, &mouse, None), None);
    }

    #[test]
    fn escape_cancels_and_backspace_or_delete_clears() {
        assert_eq!(
            captured(&[KeyCode::Escape], &[], None),
            Some(Captured::Cancel)
        );
        assert_eq!(
            captured(&[KeyCode::Backspace], &[], None),
            Some(Captured::Clear)
        );
        assert_eq!(
            captured(&[KeyCode::Delete], &[], None),
            Some(Captured::Clear)
        );
    }

    #[test]
    fn a_gamepad_button_is_captured() {
        let mut gamepad = Gamepad::default();
        gamepad.digital_mut().press(GamepadButton::South);
        assert_eq!(
            captured(&[], &[], Some(gamepad)),
            Some(Captured::Bind(Control::Button(GamepadButton::South)))
        );
    }

    #[test]
    fn a_stick_pushed_far_enough_is_captured_with_its_direction() {
        let pushed = |axis, value| {
            let mut gamepad = Gamepad::default();
            gamepad.analog_mut().set(axis, value);
            captured(&[], &[], Some(gamepad))
        };
        assert_eq!(
            pushed(GamepadAxis::LeftStickX, -0.9),
            Some(Captured::Bind(Control::Stick {
                axis: GamepadAxis::LeftStickX,
                positive: false
            }))
        );
        assert_eq!(pushed(GamepadAxis::RightStickY, 0.2), None);
        // A trigger resting as an axis is ignored.
        assert_eq!(pushed(GamepadAxis::LeftZ, -1.0), None);
    }

    /// A world waiting for a control for racing's Accelerate, first binding.
    fn waiting_for_throttle() -> (World, Entity) {
        let mut world = World::new();
        world.init_resource::<ButtonInput<KeyCode>>();
        world.init_resource::<ButtonInput<MouseButton>>();
        world.init_resource::<Controls>();
        world.init_resource::<InputFocus>();
        let button = world.spawn_empty().id();
        world.commands().queue(StartRebinding {
            action: THROTTLE,
            slot: 0,
            button,
        });
        world.flush();
        (world, button)
    }

    fn press(world: &mut World, key: KeyCode) {
        let mut keys = world.resource_mut::<ButtonInput<KeyCode>>();
        keys.clear();
        keys.press(key);
    }

    #[test]
    fn a_waiting_binding_takes_the_next_press_but_not_the_one_that_started_it() {
        let (mut world, button) = waiting_for_throttle();
        // Enter pressed the binding's button this frame.
        press(&mut world, KeyCode::Enter);
        world.run_system_once(capture_control).unwrap();
        assert!(world.contains_resource::<Rebinding>());
        assert_eq!(
            world.resource::<Controls>().get(THROTTLE)[0],
            Control::Key(KeyCode::KeyW)
        );

        press(&mut world, KeyCode::KeyK);
        world.run_system_once(capture_control).unwrap();
        assert!(!world.contains_resource::<Rebinding>());
        let controls = world.resource::<Controls>();
        assert_eq!(slot_label(controls, THROTTLE, 0), "K");
        assert_eq!(world.resource::<InputFocus>().get(), Some(button));
    }

    #[test]
    fn escape_leaves_the_binding_as_it_was() {
        let (mut world, _) = waiting_for_throttle();
        world.run_system_once(capture_control).unwrap();
        press(&mut world, KeyCode::Escape);
        world.run_system_once(capture_control).unwrap();
        assert!(!world.contains_resource::<Rebinding>());
        assert_eq!(*world.resource::<Controls>(), Controls::default());
    }

    #[test]
    fn backspace_empties_the_binding() {
        let (mut world, _) = waiting_for_throttle();
        world.run_system_once(capture_control).unwrap();
        press(&mut world, KeyCode::Backspace);
        world.run_system_once(capture_control).unwrap();
        let controls = world.resource::<Controls>();
        assert_eq!(slot_label(controls, THROTTLE, 0), "Up");
        assert_eq!(slot_label(controls, THROTTLE, 2), "-");
    }

    #[test]
    fn defaults_undo_every_change() {
        let mut world = World::new();
        let mut controls = Controls::default();
        controls.bind(BRAKE, 1, Control::Key(KeyCode::Space));
        world.insert_resource(controls);
        world.commands().queue(ResetControls);
        world.flush();
        assert_eq!(*world.resource::<Controls>(), Controls::default());
    }

    /// The text on `action`'s `slot` binding.
    fn shown(world: &mut World, action: ControlAction, slot: usize) -> String {
        let mut buttons = world.query::<(&MenuButton, &Children)>();
        let child = buttons
            .iter(world)
            .find(|(button, _)| **button == MenuButton::Rebind(action, slot))
            .map(|(_, children)| children[0])
            .unwrap();
        world.get::<Text>(child).unwrap().0.clone()
    }

    /// Whether the minigame sees its Fire control held.
    fn firing(app: &mut App) -> bool {
        app.world_mut()
            .query_filtered::<&TriggerState, With<Action<actions::Fire>>>()
            .single(app.world())
            .is_ok_and(fired)
    }

    #[test]
    fn clicks_in_an_open_menu_do_not_fire_in_the_minigame() {
        for game in [Minigame::Shootout, Minigame::Shooter3d] {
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
            app.world_mut()
                .resource_mut::<NextState<AppState>>()
                .set(AppState::InSession);
            app.update();
            app.world_mut()
                .resource_mut::<NextState<SessionPhase>>()
                .set(SessionPhase::Playing(game));
            app.update();

            let click = |app: &mut App, down: bool| {
                let mut mouse = app.world_mut().resource_mut::<ButtonInput<MouseButton>>();
                if down {
                    mouse.press(MouseButton::Left);
                } else {
                    mouse.release(MouseButton::Left);
                }
                app.update();
            };
            click(&mut app, true);
            assert!(firing(&mut app), "{game:?}: fires while playing");

            // Opening a menu lets go of what's held, and clicks in it are only for the menu.
            app.world_mut().commands().queue(OpenControls);
            app.update();
            app.update();
            assert!(!firing(&mut app), "{game:?}: stops when a menu opens");
            click(&mut app, false);
            click(&mut app, true);
            assert!(!firing(&mut app), "{game:?}: a click in the menu fired");

            // Changing a control there rebuilds them all, which mustn't wake them up.
            app.world_mut().resource_mut::<Controls>().bind(
                ControlAction::new(game, Verb::Fire),
                1,
                Control::Key(KeyCode::KeyK),
            );
            app.update();
            app.update();
            assert!(!firing(&mut app), "{game:?}: rebinding in the menu fired");

            // The click that closes it acts on release, so it doesn't fire either.
            click(&mut app, false);
            app.world_mut().commands().queue(CloseControls);
            app.update();
            app.update();
            assert!(!firing(&mut app), "{game:?}: closing the menu fired");
            click(&mut app, true);
            assert!(firing(&mut app), "{game:?}: fires again once it's closed");
        }
    }

    #[test]
    fn the_screen_shows_every_binding_of_every_action() {
        let mut world = World::new();
        world.init_resource::<Controls>();
        world.commands().queue(OpenControls);
        // Opening it again doesn't stack another.
        world.commands().queue(OpenControls);
        world.flush();
        let screens = world
            .query_filtered::<(), With<ControlsScreen>>()
            .iter(&world)
            .count();
        assert_eq!(screens, 1);
        let bindings = world
            .query::<&MenuButton>()
            .iter(&world)
            .filter(|button| matches!(button, MenuButton::Rebind(..)))
            .count();
        assert_eq!(bindings, ControlAction::all().count() * SLOTS);

        world.run_system_once(update_control_labels).unwrap();
        assert_eq!(shown(&mut world, THROTTLE, 2), "Pad RT");
        assert_eq!(shown(&mut world, STEER_LEFT, 0), "A");

        world.insert_resource(Rebinding {
            action: THROTTLE,
            slot: 2,
            button: Entity::PLACEHOLDER,
            armed: true,
        });
        world.run_system_once(update_control_labels).unwrap();
        assert_eq!(shown(&mut world, THROTTLE, 2), "Press...");
    }

    #[test]
    fn only_the_minigame_being_set_up_or_played_has_its_controls_shown_alone() {
        use super::current_minigame;
        use crate::session::SessionPhase;

        for game in Minigame::ALL {
            let expected = (game != Minigame::Mimic).then_some(game);
            assert_eq!(
                current_minigame(Some(SessionPhase::Playing(game))),
                expected
            );
            assert_eq!(current_minigame(Some(SessionPhase::Setup(game))), expected);
        }
        for phase in [
            SessionPhase::Lobby,
            SessionPhase::NextRound,
            SessionPhase::NextMatch,
            SessionPhase::Results,
            SessionPhase::Standings,
            SessionPhase::PartyOver,
        ] {
            assert_eq!(current_minigame(Some(phase)), None, "{phase:?}");
        }
        // Outside a session (the main menu).
        assert_eq!(current_minigame(None), None);
    }

    /// A world with the Controls screen opened while racing.
    fn controls_opened_while_racing() -> World {
        use crate::session::SessionPhase;

        let mut world = World::new();
        world.init_resource::<Controls>();
        world.insert_resource(State::new(SessionPhase::Playing(Minigame::Racing)));
        world.commands().queue(OpenControls);
        world.flush();
        world
    }

    #[test]
    fn opened_during_a_minigame_the_screen_shows_only_its_bindings() {
        let mut world = controls_opened_while_racing();
        let shown: Vec<ControlAction> = world
            .query::<&MenuButton>()
            .iter(&world)
            .filter_map(|button| match *button {
                MenuButton::Rebind(action, _) => Some(action),
                _ => None,
            })
            .collect();
        assert_eq!(
            shown.len(),
            ControlAction::of(Minigame::Racing).count() * SLOTS
        );
        assert!(shown.iter().all(|action| action.game == Minigame::Racing));
    }

    #[test]
    fn defaults_on_a_minigames_screen_reset_only_that_minigame() {
        let mut world = controls_opened_while_racing();
        let pong_up = ControlAction::new(Minigame::TwoPlayerPong, Verb::Up);
        let mut controls = Controls::default();
        controls.bind(BRAKE, 1, Control::Key(KeyCode::Space));
        controls.bind(pong_up, 0, Control::Key(KeyCode::KeyI));
        world.insert_resource(controls);

        world.commands().queue(ResetControls);
        world.flush();
        let controls = world.resource::<Controls>();
        assert_eq!(controls.get(BRAKE), Controls::default().get(BRAKE));
        assert_eq!(controls.get(pong_up)[0], Control::Key(KeyCode::KeyI));
    }

    #[test]
    fn the_bindings_scroll_but_the_buttons_under_them_dont() {
        let mut world = World::new();
        world.init_resource::<Controls>();
        world.commands().queue(OpenControls);
        world.flush();
        let mut buttons = world.query::<(Entity, &MenuButton)>();
        let buttons: Vec<(Entity, MenuButton)> = buttons
            .iter(&world)
            .map(|(entity, button)| (entity, *button))
            .collect();
        // Whether `entity` is somewhere inside a scroll area.
        let scrolls = |mut entity: Entity| {
            while let Some(parent) = world.get::<ChildOf>(entity) {
                entity = parent.parent();
                if world.get::<ScrollArea>(entity).is_some() {
                    return true;
                }
            }
            false
        };
        for (entity, button) in buttons {
            let should_scroll = matches!(
                button,
                MenuButton::Rebind(..)
                    | MenuButton::ChangeAimSensitivity(..)
                    | MenuButton::ToggleInvertY
            );
            assert_eq!(scrolls(entity), should_scroll, "{button:?}");
        }
    }

    #[test]
    fn shooter3d_controls_show_and_reset_aim_settings() {
        use super::{AimValueText, InvertYButton, update_aim_controls};
        use crate::controls::{AimControl, AimSettings};
        use crate::session::SessionPhase;

        let mut world = World::new();
        world.init_resource::<Controls>();
        world.insert_resource(AimSettings {
            mouse_sensitivity: 180,
            gamepad_sensitivity: 60,
            invert_y: true,
        });
        world.insert_resource(State::new(SessionPhase::Playing(Minigame::Shooter3d)));
        world.commands().queue(OpenControls);
        world.flush();
        world.run_system_once(update_aim_controls).unwrap();

        let mut shown: Vec<(AimControl, String)> = world
            .query::<(&AimValueText, &Text)>()
            .iter(&world)
            .map(|(AimValueText(control), text)| (*control, text.0.clone()))
            .collect();
        shown.sort_by_key(|(c, _)| AimControl::ALL.iter().position(|a| a == c));
        assert_eq!(
            shown,
            [
                (AimControl::MouseSensitivity, "180%".to_string()),
                (AimControl::GamepadSensitivity, "60%".to_string()),
            ]
        );
        let invert_child = world
            .query_filtered::<&Children, With<InvertYButton>>()
            .single(&world)
            .unwrap()[0];
        assert_eq!(world.get::<Text>(invert_child).unwrap().0, "On");

        // Resetting while viewing 3D Shooter resets aim settings too.
        world.commands().queue(ResetControls);
        world.flush();
        assert_eq!(*world.resource::<AimSettings>(), AimSettings::default());
    }

    #[test]
    fn closing_the_screen_gives_focus_back_to_the_controls_button() {
        let mut world = World::new();
        world.init_resource::<Controls>();
        world.init_resource::<InputFocus>();
        let controls_button = world.spawn(MenuButton::Controls).id();
        world.commands().queue(OpenControls);
        world.flush();

        world.commands().queue(CloseControls);
        world.flush();
        let screens = world
            .query_filtered::<(), With<ControlsScreen>>()
            .iter(&world)
            .count();
        assert_eq!(screens, 0);
        assert_eq!(world.resource::<InputFocus>().get(), Some(controls_button));
    }

    #[test]
    fn gamepad_b_binds_when_rebinding_and_closes_controls_otherwise() {
        use super::close_controls_on_escape;
        use crate::controls::{Control, ControlAction, Verb};
        use crate::minigames::Minigame;

        let mut app = App::new();
        app.init_resource::<Controls>();
        app.init_resource::<InputFocus>();
        app.init_resource::<ButtonInput<KeyCode>>();
        app.init_resource::<ButtonInput<MouseButton>>();
        app.add_systems(
            Update,
            (
                close_controls_on_escape.run_if(not(resource_exists::<Rebinding>)),
                capture_control.run_if(resource_exists::<Rebinding>),
            )
                .chain(),
        );
        app.world_mut().commands().queue(OpenControls);
        app.world_mut().flush();
        let btn = app.world_mut().spawn_empty().id();
        let action = ControlAction::new(Minigame::TwoPlayerPong, Verb::Up);
        app.world_mut().commands().queue(StartRebinding {
            action,
            slot: 0,
            button: btn,
        });
        app.world_mut().flush();
        // Arm rebinding (first frame after StartRebinding ignores held input).
        app.update();

        let pad = app.world_mut().spawn(Gamepad::default()).id();
        app.world_mut()
            .get_mut::<Gamepad>(pad)
            .unwrap()
            .digital_mut()
            .press(GamepadButton::East);
        app.update();

        assert_eq!(
            app.world().resource::<Controls>().get(action)[0],
            Control::Button(GamepadButton::East)
        );
        assert!(app.world().get_resource::<Rebinding>().is_none());
        assert_eq!(
            app.world_mut()
                .query_filtered::<(), With<ControlsScreen>>()
                .iter(app.world())
                .count(),
            1,
            "B must bind instead of closing ControlsScreen"
        );

        // Next B press (now not rebinding) closes ControlsScreen.
        app.world_mut()
            .get_mut::<Gamepad>(pad)
            .unwrap()
            .digital_mut()
            .reset_all();
        app.update();
        app.world_mut()
            .get_mut::<Gamepad>(pad)
            .unwrap()
            .digital_mut()
            .press(GamepadButton::East);
        app.update();
        assert_eq!(
            app.world_mut()
                .query_filtered::<(), With<ControlsScreen>>()
                .iter(app.world())
                .count(),
            0
        );
    }
}
