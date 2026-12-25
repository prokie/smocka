//! Gamepad navigation for menus: D-pad and left stick move keyboard focus between buttons with
//! hold-repeat, `A` (`South`) presses the focused button, and `B` (`East`) backs out of Setup.

use bevy::ecs::system::SystemParam;
use bevy::input_focus::tab_navigation::{NavAction, TabNavigation};
use bevy::input_focus::{FocusCause, InputFocus, InputFocusVisible};
use bevy::prelude::*;
use bevy::ui::InteractionDisabled;
use bevy::ui_widgets::{Activate, Button};

use super::MenuOverlay;
use super::controls::Rebinding;
use crate::app_state::AppState;
use crate::session::{ReturnToLobby, SessionPhase};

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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum NavDir {
    Next,
    Previous,
}

impl NavDir {
    fn action(self) -> NavAction {
        match self {
            NavDir::Next => NavAction::Next,
            NavDir::Previous => NavAction::Previous,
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

    fn step(&mut self, dir: Option<NavDir>, dt: f32) -> Option<NavAction> {
        let Some(dir) = dir else {
            self.reset();
            return None;
        };
        if self.held != Some(dir) {
            self.held = Some(dir);
            self.timer = REPEAT_INITIAL_DELAY;
            return Some(dir.action());
        }
        self.timer -= dt;
        if self.timer <= 0.0 {
            self.timer = REPEAT_INTERVAL;
            return Some(dir.action());
        }
        None
    }
}

fn held_nav_dir(gamepads: &Query<&Gamepad>) -> Option<NavDir> {
    for gamepad in gamepads {
        let down = gamepad.pressed(GamepadButton::DPadDown)
            || gamepad.pressed(GamepadButton::DPadRight)
            || gamepad
                .get(GamepadAxis::LeftStickY)
                .is_some_and(|v| v < -STICK_THRESHOLD)
            || gamepad
                .get(GamepadAxis::LeftStickX)
                .is_some_and(|v| v > STICK_THRESHOLD);
        let up = gamepad.pressed(GamepadButton::DPadUp)
            || gamepad.pressed(GamepadButton::DPadLeft)
            || gamepad
                .get(GamepadAxis::LeftStickY)
                .is_some_and(|v| v > STICK_THRESHOLD)
            || gamepad
                .get(GamepadAxis::LeftStickX)
                .is_some_and(|v| v < -STICK_THRESHOLD);
        match (down, up) {
            (true, false) => return Some(NavDir::Next),
            (false, true) => return Some(NavDir::Previous),
            _ => {}
        }
    }
    None
}

#[derive(SystemParam)]
struct NavContext<'w, 's> {
    time: Res<'w, Time<Real>>,
    app_state: Option<Res<'w, State<AppState>>>,
    phase: Option<Res<'w, State<SessionPhase>>>,
    overlays: Query<'w, 's, (), MenuOverlay>,
    buttons: Query<'w, 's, (), (With<Button>, Without<InteractionDisabled>)>,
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

    if let Some(action) = repeat.step(held_nav_dir(&gamepads), ctx.time.delta_secs())
        && let Ok(next) = nav.navigate(&focus, action)
    {
        focus.set(next, FocusCause::Navigated);
        focus_visible.0 = true;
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

    use bevy::input_focus::tab_navigation::{NavAction, TabGroup, TabIndex, TabNavigationPlugin};
    use bevy::input_focus::{InputFocus, InputFocusVisible};
    use bevy::prelude::*;
    use bevy::ui::InteractionDisabled;
    use bevy::ui_widgets::{Activate, Button};

    use super::{
        NavDir, NavRepeat, REPEAT_INITIAL_DELAY, REPEAT_INTERVAL, menu_nav_active,
        navigate_menus_with_gamepad,
    };
    use crate::app_state::AppState;
    use crate::minigames::Minigame;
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
        assert_eq!(
            repeat.step(Some(NavDir::Next), 0.016),
            Some(NavAction::Next)
        );
        assert_eq!(
            repeat.step(Some(NavDir::Next), REPEAT_INITIAL_DELAY * 0.5),
            None
        );
        assert_eq!(
            repeat.step(Some(NavDir::Next), REPEAT_INITIAL_DELAY * 0.6),
            Some(NavAction::Next)
        );
        assert_eq!(repeat.step(Some(NavDir::Next), REPEAT_INTERVAL * 0.5), None);
        assert_eq!(
            repeat.step(Some(NavDir::Next), REPEAT_INTERVAL * 0.6),
            Some(NavAction::Next)
        );
        // Flip direction -> fires immediately.
        assert_eq!(
            repeat.step(Some(NavDir::Previous), 0.016),
            Some(NavAction::Previous)
        );
        // Release -> resets.
        assert_eq!(repeat.step(None, 0.016), None);
        assert_eq!(
            repeat.step(Some(NavDir::Previous), 0.016),
            Some(NavAction::Previous)
        );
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
}
