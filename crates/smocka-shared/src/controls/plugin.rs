//! [`bevy_enhanced_input`] actions, [`ControlsPlugin`], and runtime input-context lifecycle.

use bevy::input::gamepad::{GamepadConnection, GamepadConnectionEvent};
use bevy::prelude::*;
use bevy_enhanced_input::prelude::{
    Accumulation, Action, ActionOf, ActionSettings, Binding, BindingOf, Clamp, ContextActivity,
    DeadZone, DeadZoneKind, Down, EnhancedInputPlugin, InputAction, InputContextAppExt, Negate,
    TriggerState,
};

use super::aim::AimSettings;
use super::analog::{ACTUATION, AnalogAxis, InputDevice, STICK_DEADZONE, track_input_device};
use super::bindings::{Control, ControlAction, Controls, Verb};
use crate::minigames::Minigame;
use crate::session::SessionPhase;
use crate::ui::MenuOverlay;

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
/// Spawned on every peer while playing, and paused while a menu is open. A spectator's is only read
/// in 3D Shooter, to switch between players (see `spectate`).
#[derive(Component)]
#[doc(hidden)]
pub struct MinigameControls;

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

/// Convert a digital [`Control`] (key, mouse button, or gamepad button) into a [`Binding`], or
/// `None` for analog sticks.
fn digital_binding(control: Control) -> Option<Binding> {
    match control {
        Control::Key(key) => Some(Binding::from(key)),
        Control::Mouse(button) => Some(Binding::from(button)),
        Control::Button(button) => Some(Binding::from(button)),
        Control::Stick { .. } => None,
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
        if let Some(binding) = digital_binding(control) {
            commands.spawn((BindingOf(action), Down::new(ACTUATION), binding));
        } else if let Control::Stick { axis, positive } = control {
            // Clamped before the threshold: the threshold looks at how far the stick is pushed
            // either way.
            commands.spawn((
                BindingOf(action),
                Down::new(ACTUATION),
                Binding::from(axis),
                if positive { Clamp::pos() } else { Clamp::neg() },
            ));
        }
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
        if let Some(binding) = digital_binding(control) {
            commands.spawn((BindingOf(action), Down::new(ACTUATION), binding));
        } else if let Control::Stick { axis, positive } = control {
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
