//! Gamepad navigation for menus: D-pad and left stick move keyboard focus between buttons with
//! hold-repeat, `A` (`South`) presses the focused button, and `B` (`East`) backs out of Setup.
//!
//! Down and right go to the next button and up and left to the previous one, except on the
//! Controls screen, which has two columns to move between (see [`ControlsNav`]).

use bevy::ecs::system::SystemParam;
use bevy::input_focus::tab_navigation::{NavAction, TabNavigation};
use bevy::input_focus::{FocusCause, InputFocus, InputFocusVisible};
use bevy::prelude::*;
use bevy::ui::InteractionDisabled;
use bevy::ui_widgets::{Activate, Button};

use super::controls::{ControlsNav, ControlsStep, Rebinding};
use super::lobby::LobbyNav;
use super::minigame_settings::OpenMinigameSettings;
use crate::app_state::AppState;
use crate::session::{ReturnToLobby, SessionPhase};
use crate::ui::MenuOverlay;

/// Stick deflection required to step focus in a menu.
const STICK_THRESHOLD: f32 = 0.55;
/// Delay before a held direction begins repeating (seconds).
const REPEAT_INITIAL_DELAY: f32 = 0.38;
/// Interval between repeated focus steps while held (seconds).
const REPEAT_INTERVAL: f32 = 0.11;

/// Installs gamepad menu navigation and `B`-to-leave-Setup.
pub(super) struct GamepadNavPlugin;

impl Plugin for GamepadNavPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (navigate_menus_with_gamepad, setup_back_on_gamepad_b)
                .run_if(not(resource_exists::<Rebinding>)),
        );
    }
}

/// Whether gamepad D-pad/left stick and `A` should drive menu focus right now.
///
/// Active on the main menu, connecting screen, lobby, setup screen, and whenever a modal overlay
/// is open. Inactive during active minigames and waiting screens without overlays so `A`
/// (skip vote), `LB`/`RB` (betting), and D-pad (emotes) never conflict.
pub(super) fn menu_nav_active(
    app_state: Option<AppState>,
    phase: Option<SessionPhase>,
    has_overlay: bool,
) -> bool {
    if has_overlay {
        return true;
    }
    if app_state != Some(AppState::InSession) {
        return true;
    }
    matches!(phase, Some(SessionPhase::Lobby | SessionPhase::Setup(_)))
}

/// A direction held on a gamepad's D-pad or left stick.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum NavDir {
    Up,
    Down,
    Left,
    Right,
}

impl NavDir {
    /// Where it goes in a menu that's one list of buttons.
    fn action(self) -> NavAction {
        match self {
            NavDir::Down | NavDir::Right => NavAction::Next,
            NavDir::Up | NavDir::Left => NavAction::Previous,
        }
    }
}

#[derive(Default, Debug, Clone, Copy)]
struct NavRepeat {
    held: Option<NavDir>,
    timer: f32,
}

impl NavRepeat {
    fn reset(&mut self) {
        self.held = None;
        self.timer = 0.0;
    }

    fn step(&mut self, dir: Option<NavDir>, dt: f32) -> Option<NavDir> {
        let Some(dir) = dir else {
            self.reset();
            return None;
        };
        if self.held != Some(dir) {
            self.held = Some(dir);
            self.timer = REPEAT_INITIAL_DELAY;
            return Some(dir);
        }
        self.timer -= dt;
        if self.timer <= 0.0 {
            self.timer = REPEAT_INTERVAL;
            return Some(dir);
        }
        None
    }
}

/// The direction held on the first gamepad holding one. A stick pushed diagonally counts as
/// whichever way it's pushed furthest.
fn held_nav_dir(gamepads: &Query<&Gamepad>) -> Option<NavDir> {
    gamepads.iter().find_map(|gamepad| {
        let axis = |positive, negative| {
            f32::from(i8::from(gamepad.pressed(positive)) - i8::from(gamepad.pressed(negative)))
        };
        let dpad = Vec2::new(
            axis(GamepadButton::DPadRight, GamepadButton::DPadLeft),
            axis(GamepadButton::DPadUp, GamepadButton::DPadDown),
        );
        let push = if dpad == Vec2::ZERO {
            gamepad.left_stick()
        } else {
            dpad
        };
        let sideways = push.x.abs() > push.y.abs();
        let (amount, positive, negative) = if sideways {
            (push.x, NavDir::Right, NavDir::Left)
        } else {
            (push.y, NavDir::Up, NavDir::Down)
        };
        (amount.abs() > STICK_THRESHOLD).then_some(if amount > 0.0 { positive } else { negative })
    })
}

#[derive(SystemParam)]
struct NavContext<'w, 's> {
    time: Res<'w, Time<Real>>,
    app_state: Option<Res<'w, State<AppState>>>,
    phase: Option<Res<'w, State<SessionPhase>>>,
    overlays: Query<'w, 's, (), MenuOverlay>,
    buttons: Query<'w, 's, (), (With<Button>, Without<InteractionDisabled>)>,
    controls: ControlsNav<'w, 's>,
    lobby: LobbyNav<'w, 's>,
}

impl NavContext<'_, '_> {
    fn active(&self) -> bool {
        menu_nav_active(
            self.app_state.as_deref().map(|s| *s.get()),
            self.phase.as_deref().map(|s| *s.get()),
            !self.overlays.is_empty(),
        )
    }
}

fn navigate_menus_with_gamepad(
    gamepads: Query<&Gamepad>,
    ctx: NavContext,
    nav: TabNavigation,
    mut focus: ResMut<InputFocus>,
    mut focus_visible: ResMut<InputFocusVisible>,
    mut repeat: Local<NavRepeat>,
    mut commands: Commands,
) {
    if !ctx.active() {
        repeat.reset();
        return;
    }

    if let Some(dir) = repeat.step(held_nav_dir(&gamepads), ctx.time.delta_secs()) {
        let step = if ctx.controls.is_open() {
            ctx.controls.step(focus.get(), dir)
        } else if ctx.lobby.is_open() {
            ctx.lobby
                .step(focus.get(), dir)
                .or_else(|| nav.navigate(&focus, dir.action()).ok())
                .map(ControlsStep::Focus)
        } else {
            nav.navigate(&focus, dir.action())
                .ok()
                .map(ControlsStep::Focus)
        };
        match step {
            Some(ControlsStep::Focus(next)) => {
                focus.set(next, FocusCause::Navigated);
                focus_visible.0 = true;
            }
            Some(ControlsStep::Press(button)) => {
                commands.trigger(Activate { entity: button });
                focus_visible.0 = true;
            }
            None => {}
        }
    }

    if ctx.lobby.is_open()
        && gamepads
            .iter()
            .any(|gamepad| gamepad.just_pressed(GamepadButton::North))
        && let Some(game) = ctx.lobby.focused_tile_game(focus.get())
    {
        commands.queue(OpenMinigameSettings(game));
    }

    if gamepads
        .iter()
        .any(|gamepad| gamepad.just_pressed(GamepadButton::South))
    {
        if let Some(entity) = focus.get() {
            if ctx.buttons.contains(entity) {
                commands.trigger(Activate { entity });
            }
        } else if let Ok(first) = nav.navigate(&focus, NavAction::First) {
            focus.set(first, FocusCause::Navigated);
            focus_visible.0 = true;
        }
    }
}

pub(super) fn setup_back_on_gamepad_b(
    phase: Option<Res<State<SessionPhase>>>,
    overlays: Query<(), MenuOverlay>,
    gamepads: Query<&Gamepad>,
    mut commands: Commands,
) {
    let in_setup = phase.is_some_and(|phase| matches!(phase.get(), SessionPhase::Setup(_)));
    if !in_setup || !overlays.is_empty() {
        return;
    }
    if gamepads
        .iter()
        .any(|gamepad| gamepad.just_pressed(GamepadButton::East))
    {
        commands.queue(ReturnToLobby);
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use bevy::ecs::system::RunSystemOnce;
    use bevy::input_focus::tab_navigation::{TabGroup, TabIndex, TabNavigationPlugin};
    use bevy::input_focus::{InputFocus, InputFocusVisible};
    use bevy::prelude::*;
    use bevy::ui::InteractionDisabled;
    use bevy::ui_widgets::{Activate, Button};

    use super::{
        NavDir, NavRepeat, REPEAT_INITIAL_DELAY, REPEAT_INTERVAL, held_nav_dir, menu_nav_active,
        navigate_menus_with_gamepad,
    };
    use crate::app_state::AppState;
    use crate::minigames::{Minigame, register_all};
    use crate::session::SessionPhase;

    #[test]
    fn nav_active_matches_expected_screens() {
        assert!(menu_nav_active(Some(AppState::MainMenu), None, false));
        assert!(menu_nav_active(Some(AppState::Connecting), None, false));
        assert!(menu_nav_active(
            Some(AppState::InSession),
            Some(SessionPhase::Lobby),
            false
        ));
        assert!(menu_nav_active(
            Some(AppState::InSession),
            Some(SessionPhase::Setup(Minigame::PongRoyale)),
            false
        ));
        assert!(!menu_nav_active(
            Some(AppState::InSession),
            Some(SessionPhase::Playing(Minigame::Racing)),
            false
        ));
        assert!(!menu_nav_active(
            Some(AppState::InSession),
            Some(SessionPhase::Results),
            false
        ));
        assert!(menu_nav_active(
            Some(AppState::InSession),
            Some(SessionPhase::Playing(Minigame::Racing)),
            true
        ));
    }

    #[test]
    fn nav_repeat_fires_immediately_then_waits_and_repeats() {
        let mut repeat = NavRepeat::default();
        assert_eq!(repeat.step(Some(NavDir::Down), 0.016), Some(NavDir::Down));
        assert_eq!(
            repeat.step(Some(NavDir::Down), REPEAT_INITIAL_DELAY * 0.5),
            None
        );
        assert_eq!(
            repeat.step(Some(NavDir::Down), REPEAT_INITIAL_DELAY * 0.6),
            Some(NavDir::Down)
        );
        assert_eq!(repeat.step(Some(NavDir::Down), REPEAT_INTERVAL * 0.5), None);
        assert_eq!(
            repeat.step(Some(NavDir::Down), REPEAT_INTERVAL * 0.6),
            Some(NavDir::Down)
        );
        // Flip direction -> fires immediately.
        assert_eq!(repeat.step(Some(NavDir::Up), 0.016), Some(NavDir::Up));
        // Release -> resets.
        assert_eq!(repeat.step(None, 0.016), None);
        assert_eq!(repeat.step(Some(NavDir::Up), 0.016), Some(NavDir::Up));
    }

    #[test]
    fn the_dpad_or_the_way_a_stick_is_pushed_furthest_decides_the_direction() {
        fn held(gamepad: Gamepad) -> Option<NavDir> {
            let mut world = World::new();
            world.spawn(Gamepad::default());
            world.spawn(gamepad);
            world
                .run_system_once(|gamepads: Query<&Gamepad>| held_nav_dir(&gamepads))
                .unwrap()
        }
        let pushed = |x, y| {
            let mut gamepad = Gamepad::default();
            gamepad.analog_mut().set(GamepadAxis::LeftStickX, x);
            gamepad.analog_mut().set(GamepadAxis::LeftStickY, y);
            gamepad
        };
        assert_eq!(held(pushed(0.0, 0.0)), None);
        assert_eq!(held(pushed(0.3, -0.3)), None);
        assert_eq!(held(pushed(0.9, -0.6)), Some(NavDir::Right));
        assert_eq!(held(pushed(-0.9, 0.6)), Some(NavDir::Left));
        assert_eq!(held(pushed(0.6, -0.9)), Some(NavDir::Down));

        let mut gamepad = pushed(0.9, 0.0);
        gamepad.digital_mut().press(GamepadButton::DPadUp);
        assert_eq!(held(gamepad), Some(NavDir::Up));
        // Both ways at once is neither.
        let mut gamepad = Gamepad::default();
        gamepad.digital_mut().press(GamepadButton::DPadUp);
        gamepad.digital_mut().press(GamepadButton::DPadDown);
        assert_eq!(held(gamepad), None);
    }

    #[test]
    fn dpad_moves_focus_and_a_activates_enabled_button_only() {
        #[derive(Resource, Default)]
        struct Activated(Vec<Entity>);

        let mut app = App::new();
        app.add_plugins(TabNavigationPlugin);
        app.init_resource::<Time<Real>>();
        app.init_resource::<InputFocus>();
        app.init_resource::<InputFocusVisible>();
        app.init_resource::<Activated>();
        app.insert_resource(State::new(AppState::MainMenu));
        app.add_observer(|trigger: On<Activate>, mut hits: ResMut<Activated>| {
            hits.0.push(trigger.entity);
        });
        app.add_systems(Update, navigate_menus_with_gamepad);

        let group = app
            .world_mut()
            .spawn((TabGroup::new(0), InheritedVisibility::VISIBLE))
            .id();
        let btn_a = app
            .world_mut()
            .spawn((
                ChildOf(group),
                Button,
                TabIndex(0),
                InheritedVisibility::VISIBLE,
            ))
            .id();
        let btn_b = app
            .world_mut()
            .spawn((
                ChildOf(group),
                Button,
                TabIndex(1),
                InheritedVisibility::VISIBLE,
            ))
            .id();
        let btn_disabled = app
            .world_mut()
            .spawn((
                ChildOf(group),
                Button,
                TabIndex(2),
                InteractionDisabled,
                InheritedVisibility::VISIBLE,
            ))
            .id();
        let pad = app.world_mut().spawn(Gamepad::default()).id();
        app.update();

        // First press with no focus moves to btn_a.
        app.world_mut()
            .get_mut::<Gamepad>(pad)
            .unwrap()
            .digital_mut()
            .press(GamepadButton::DPadDown);
        app.world_mut()
            .resource_mut::<Time<Real>>()
            .advance_by(Duration::from_millis(16));
        app.update();
        assert_eq!(app.world().resource::<InputFocus>().get(), Some(btn_a));
        assert!(app.world().resource::<InputFocusVisible>().0);

        // Press A -> activates btn_a.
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
            .press(GamepadButton::South);
        app.update();
        assert_eq!(app.world().resource::<Activated>().0, vec![btn_a]);

        // Down again -> moves to btn_b; disabled button shouldn't fire even if focused.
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
            .press(GamepadButton::DPadDown);
        app.update();
        assert_eq!(app.world().resource::<InputFocus>().get(), Some(btn_b));

        app.world_mut()
            .resource_mut::<InputFocus>()
            .set(btn_disabled, bevy::input_focus::FocusCause::Navigated);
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
            .press(GamepadButton::South);
        app.update();
        assert_eq!(app.world().resource::<Activated>().0, vec![btn_a]);
    }

    #[test]
    fn a_gamepad_browses_the_controls_screen_minigame_by_minigame() {
        use crate::controls::{BindingColumn, ControlAction, Controls, Verb};
        use crate::menu::MenuButton;
        use crate::menu::controls::{OpenControls, ShowControlsFor};

        register_all();
        let mut app = App::new();
        app.add_plugins(TabNavigationPlugin);
        app.init_resource::<Time<Real>>();
        app.init_resource::<InputFocus>();
        app.init_resource::<InputFocusVisible>();
        app.init_resource::<Controls>();
        app.insert_resource(State::new(AppState::MainMenu));
        app.add_observer(
            |trigger: On<Activate>, buttons: Query<&MenuButton>, mut commands: Commands| {
                if let Ok(MenuButton::ShowControls(game)) = buttons.get(trigger.entity) {
                    commands.queue(ShowControlsFor(*game));
                }
            },
        );
        app.add_systems(Update, navigate_menus_with_gamepad);
        let pad = app.world_mut().spawn(Gamepad::default()).id();
        app.world_mut().commands().queue(OpenControls);
        app.update();

        // Press and let go of `button`, and return which button has focus then.
        let mut tap = |button: GamepadButton| -> MenuButton {
            let mut gamepad = app.world_mut().get_mut::<Gamepad>(pad).unwrap();
            gamepad.digital_mut().press(button);
            app.update();
            let mut gamepad = app.world_mut().get_mut::<Gamepad>(pad).unwrap();
            gamepad.digital_mut().reset_all();
            app.update();
            let focused = app.world().resource::<InputFocus>().get().unwrap();
            *app.world().get::<MenuButton>(focused).unwrap()
        };
        let binding =
            |game, verb, column| MenuButton::Rebind(ControlAction::new(game, verb), column);
        let (pong, racing) = (Minigame::TwoPlayerPong, Minigame::Racing);

        // From Pong's first binding to its gamepad one, down a row, and back out to the sidebar.
        assert_eq!(
            tap(GamepadButton::DPadRight),
            binding(pong, Verb::Up, BindingColumn::Alt)
        );
        tap(GamepadButton::DPadRight);
        assert_eq!(
            tap(GamepadButton::DPadDown),
            binding(pong, Verb::Down, BindingColumn::Gamepad)
        );
        tap(GamepadButton::DPadLeft);
        tap(GamepadButton::DPadLeft);
        assert_eq!(tap(GamepadButton::DPadLeft), MenuButton::ShowControls(pong));
        // Down the sidebar only moves; right opens that minigame's bindings.
        assert_eq!(
            tap(GamepadButton::DPadDown),
            MenuButton::ShowControls(racing)
        );
        assert_eq!(
            tap(GamepadButton::DPadRight),
            binding(racing, Verb::Throttle, BindingColumn::Primary)
        );
        // `A` does the same.
        tap(GamepadButton::DPadLeft);
        tap(GamepadButton::DPadUp);
        assert_eq!(
            tap(GamepadButton::South),
            binding(pong, Verb::Up, BindingColumn::Primary)
        );
    }
}
