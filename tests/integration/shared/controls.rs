//! The default controls of the real minigames, and saving and rebinding them.

use bevy::prelude::*;
use smocka::app_state::AppState;
use smocka::controls::{
    BindingColumn, Control, ControlAction, Controls, ControlsPlugin, MinigameControls,
    RESERVED_KEY, Verb, actions, fired, legacy_action, strength,
};
use smocka::minigames::{Minigame, register_all};
use smocka::session::SessionPhase;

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
    *controls.get_mut(BRAKE) = vec![Control::Key(KeyCode::KeyS), UP, Control::Key(KeyCode::KeyX)];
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
    let controls: Controls = toml::from_str("[Racing]\nthrottle = [{ Key = \"KeyK\" }]").unwrap();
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
        let action = legacy_action(key).unwrap_or_else(|| panic!("{key}"));
        assert!(
            all.contains(&action),
            "legacy action {key} -> {action:?} missing"
        );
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
        strength(action, state)
    };
    let read_down = |app: &mut App| {
        let (action, state) = app
            .world_mut()
            .query::<(&Action<actions::Down>, &TriggerState)>()
            .single(app.world())
            .unwrap();
        strength(action, state)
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
