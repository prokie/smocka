//! Reading this player's Sumo controls into a [`SumoInput`] each tick, and rebroadcasting every
//! driver's input from the host so all drivers predict car-to-car bumps identically.

use bevy::ecs::entity::{EntityMapper, MapEntities};
use bevy::prelude::*;
use bevy_enhanced_input::prelude::{Action, InputAction, InputContextAppExt, TriggerState};
use lightyear::input::client::InputSystems;
use lightyear::prelude::input::InputConfig;
use lightyear::prelude::input::native::{ActionState, InputMarker};
use lightyear::prelude::*;
use serde::{Deserialize, Serialize};

use super::PHASE;
use super::car::SumoCar;
use crate::controls::{ControlAction, Controls, Verb, fired, spawn_action};
use crate::minigames::Minigame;

/// What a player is doing with their Sumo car this tick.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Default, Reflect)]
pub struct SumoInput {
    pub throttle: bool,
    /// Slows down, then reverses once stopped.
    pub brake: bool,
    /// `1` steers left (anticlockwise), `-1` right, `0` straight.
    pub steer: i8,
    /// Fires a forward Ram Dash burst when off cooldown.
    pub dash: bool,
}

impl MapEntities for SumoInput {
    fn map_entities<M: EntityMapper>(&mut self, _entity_mapper: &mut M) {}
}

impl SumoInput {
    /// The input for a player doing these actions. Steering both ways at once goes straight.
    pub fn from_actions(throttle: bool, brake: bool, left: bool, right: bool, dash: bool) -> Self {
        Self {
            throttle,
            brake,
            steer: i8::from(left) - i8::from(right),
            dash,
        }
    }
}

/// Local only: this player's Sumo [`Controls`], read into a [`SumoInput`] each tick.
#[derive(Component)]
struct SumoControls;

#[derive(InputAction)]
#[action_output(bool)]
struct SumoThrottle;

#[derive(InputAction)]
#[action_output(bool)]
struct SumoBrake;

#[derive(InputAction)]
#[action_output(bool)]
struct SumoSteerLeft;

#[derive(InputAction)]
#[action_output(bool)]
struct SumoSteerRight;

#[derive(InputAction)]
#[action_output(bool)]
struct SumoDash;

/// Buffers this player's driving, and has the host rebroadcast every driver's input so drivers
/// predict every car on the same timeline (see [`bumps`](super::bumps)).
pub struct SumoInputPlugin;

impl Plugin for SumoInputPlugin {
    fn build(&self, app: &mut App) {
        app.add_input_context::<SumoControls>();
        app.add_systems(OnEnter(PHASE), spawn_sumo_controls);
        app.add_systems(
            Update,
            spawn_sumo_controls.run_if(
                in_state(PHASE)
                    .and_then(resource_changed::<Controls>)
                    .and_then(not(resource_added::<Controls>)),
            ),
        );
        app.add_systems(
            FixedPreUpdate,
            buffer_sumo_input
                .in_set(InputSystems::WriteClientInputs)
                .run_if(in_state(PHASE)),
        );
        app.add_plugins(input::native::InputPlugin::<SumoInput> {
            config: InputConfig {
                rebroadcast_inputs: true,
                ..default()
            },
        });
        app.add_observer(mark_controlled_car);
    }
}

/// Sumo's [`SumoControls`], bound to this player's current [`Controls`]. Rebuilt if controls
/// change mid-round.
fn spawn_sumo_controls(
    controls: Res<Controls>,
    existing: Query<Entity, With<SumoControls>>,
    mut commands: Commands,
) {
    for entity in &existing {
        commands.entity(entity).despawn();
    }
    let context = commands
        .spawn((
            Name::new("SumoControls"),
            SumoControls,
            DespawnOnExit(PHASE),
        ))
        .id();
    let bound = |verb| controls.get(ControlAction::new(Minigame::Sumo, verb));
    spawn_action::<SumoControls, SumoThrottle>(&mut commands, context, bound(Verb::Throttle));
    spawn_action::<SumoControls, SumoBrake>(&mut commands, context, bound(Verb::Brake));
    spawn_action::<SumoControls, SumoSteerLeft>(&mut commands, context, bound(Verb::Left));
    spawn_action::<SumoControls, SumoSteerRight>(&mut commands, context, bound(Verb::Right));
    spawn_action::<SumoControls, SumoDash>(&mut commands, context, bound(Verb::Dash));
}

fn buffer_sumo_input(
    throttle: Single<&TriggerState, With<Action<SumoThrottle>>>,
    brake: Single<&TriggerState, With<Action<SumoBrake>>>,
    left: Single<&TriggerState, With<Action<SumoSteerLeft>>>,
    right: Single<&TriggerState, With<Action<SumoSteerRight>>>,
    dash: Single<&TriggerState, With<Action<SumoDash>>>,
    mut car: Single<&mut ActionState<SumoInput>, With<InputMarker<SumoInput>>>,
) {
    car.0 = SumoInput::from_actions(
        fired(&throttle),
        fired(&brake),
        fired(&left),
        fired(&right),
        fired(&dash),
    );
}

fn mark_controlled_car(
    trigger: On<Add<Controlled>>,
    cars: Query<(), With<SumoCar>>,
    mut commands: Commands,
) {
    if cars.contains(trigger.entity) {
        commands
            .entity(trigger.entity)
            .insert(InputMarker::<SumoInput>::default());
    }
}
