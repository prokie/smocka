//! Each player's sumo wrestler (*rikishi*) on the *dohyō*. Every player predicts every wrestler
//! (with inputs rebroadcast by the host) so belly clashes play out identically on all peers;
//! spectators interpolate them.

use std::f32::consts::{PI, TAU};

use bevy::prelude::*;
use lightyear::prelude::input::native::ActionState;
use lightyear::prelude::*;
use serde::{Deserialize, Serialize};

use super::config::{
    ACCELERATION, CHARGE_COOLDOWN, CHARGE_DECAY, CHARGE_DURATION, CHARGE_SPEED, CHARGE_TURN_FACTOR,
    FRICTION, KNOCKBACK_DECELERATION, MAX_SPEED, SPAWN_RADIUS, TURN_RATE,
};
use super::sumo_input::SumoInput;
use super::{PHASE, SumoSystems};
use smocka_shared::minigames::countdown::StartTick;
use smocka_shared::minigames::outcome::Participants;
use smocka_shared::network::{Simulated, is_host};
use smocka_shared::party::PartyStats;
use smocka_shared::players::Player;
use smocka_shared::session::SessionPhase;

/// Local only: triggered once when a wrestler launches a Sumo Charge (suppressed during
/// rollbacks), so audio and dust effects can react cleanly.
#[derive(Event, Debug, Clone, Copy, PartialEq)]
pub struct SumoWrestlerCharged {
    pub position: Vec2,
    pub facing: f32,
    pub color: u8,
}

/// Local only: triggered on every peer when a wrestler is forced out of the ring mid-round (rather
/// than despawned on phase exit or disconnect).
#[derive(Event, Debug, Clone, Copy, PartialEq)]
pub struct SumoWrestlerEliminated {
    pub position: Vec2,
    pub facing: f32,
    pub color: u8,
    /// True when the wrestler walked or charged off the edge without active shove knockback.
    pub self_ko: bool,
}

/// Who controls this sumo wrestler. Set once at spawn so it survives if its player leaves.
#[derive(Component, Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct SumoWrestler {
    pub owner: PeerId,
    pub name: String,
    /// Index into [`player_color`](smocka_shared::players::player_color).
    pub color: u8,
}

/// Replicated, predicted state of a sumo wrestler. Everything [`step_wrestler`] and
/// [`bump`](super::bumps::bump) read or write lives here so rollback replays deterministically.
#[derive(Component, Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
pub struct SumoWrestlerState {
    /// Centre of the wrestler on the 2D ring plane, in world units.
    pub position: Vec2,
    /// Facing angle in radians anticlockwise from `+x`, in `-π..π`.
    pub facing: f32,
    /// Self-propelled walking/charging velocity, in world units per second.
    pub velocity: Vec2,
    /// External shove velocity from clashes, wearing off at [`KNOCKBACK_DECELERATION`].
    pub knockback: Vec2,
    /// Remaining seconds of an active Sumo Charge (`0.0` when not charging).
    pub charge_remaining: f32,
    /// Remaining seconds until Sumo Charge is ready again (`0.0` when ready).
    pub charge_cooldown: f32,
}

impl SumoWrestlerState {
    pub fn standing(position: Vec2, facing: f32) -> Self {
        Self {
            position,
            facing: wrap_angle(facing),
            velocity: Vec2::ZERO,
            knockback: Vec2::ZERO,
            charge_remaining: 0.0,
            charge_cooldown: 0.0,
        }
    }

    /// Combined world-space velocity, in world units per second.
    pub fn total_velocity(self) -> Vec2 {
        self.velocity + self.knockback
    }

    /// Whether this wrestler is currently mid-Sumo Charge.
    pub fn is_charging(self) -> bool {
        self.charge_remaining > 0.0
    }

    /// Recharge progress of Sumo Charge from `0.0` (just fired) to `1.0` (ready).
    pub fn charge_ready_fraction(self) -> f32 {
        if CHARGE_COOLDOWN <= 0.0 {
            return 1.0;
        }
        (1.0 - self.charge_cooldown / CHARGE_COOLDOWN).clamp(0.0, 1.0)
    }
}

impl Ease for SumoWrestlerState {
    fn interpolating_curve_unbounded(start: Self, end: Self) -> impl Curve<Self> {
        FunctionCurve::new(Interval::UNIT, move |t| SumoWrestlerState {
            // Avoid 1-ULP drift when stationary.
            position: if start.position == end.position {
                start.position
            } else {
                start.position.lerp(end.position, t)
            },
            facing: lerp_angle(start.facing, end.facing, t),
            velocity: start.velocity.lerp(end.velocity, t),
            knockback: start.knockback.lerp(end.knockback, t),
            charge_remaining: start.charge_remaining.lerp(end.charge_remaining, t),
            charge_cooldown: start.charge_cooldown.lerp(end.charge_cooldown, t),
        })
    }
}

/// Registers Sumo wrestler replication, spawns the wrestlers around the *dohyō*, and steps them
/// each tick.
pub struct SumoWrestlerPlugin;

impl Plugin for SumoWrestlerPlugin {
    fn build(&self, app: &mut App) {
        app.component::<SumoWrestler>().replicate();
        app.component::<SumoWrestlerState>()
            .replicate()
            .predict()
            .add_linear_interpolation();

        app.add_systems(OnEnter(PHASE), spawn_wrestlers.run_if(is_host));
        app.add_systems(
            FixedUpdate,
            move_wrestlers
                .in_set(SumoSystems::Move)
                .run_if(in_state(PHASE)),
        );
        app.add_systems(Update, announce_charges.run_if(in_state(PHASE)));
        app.add_observer(emit_wrestler_eliminated);
    }
}

/// Where player `slot` out of `total` starts on the *dohyō*: evenly spaced around
/// [`SPAWN_RADIUS`], facing directly toward the centre.
pub fn spawn_pose(slot: usize, total: usize) -> (Vec2, f32) {
    let count = total.max(1);
    let angle = PI + TAU * (slot as f32) / (count as f32);
    let position = Vec2::from_angle(angle) * SPAWN_RADIUS;
    let facing = wrap_angle(angle + PI);
    (position, facing)
}

/// Spawn a single replicated wrestler for `player` at `(position, facing)`, predicted by every
/// active player in `predictors` and interpolated by spectators.
pub fn spawn_wrestler_for(
    commands: &mut Commands,
    player: &Player,
    link: &ControlledBy,
    predictors: &[PeerId],
    position: Vec2,
    facing: f32,
) {
    commands.spawn((
        SumoWrestler {
            owner: player.id,
            name: player.name.clone(),
            color: player.color,
        },
        SumoWrestlerState::standing(position, facing),
        DespawnOnExit(PHASE),
        Replicate::to_clients(NetworkTarget::All),
        PredictionTarget::to_clients(NetworkTarget::from(predictors.to_vec())),
        InterpolationTarget::to_clients(NetworkTarget::from_exclude(predictors.iter().copied())),
        ControlledBy {
            owner: link.owner,
            lifetime: Lifetime::default(),
        },
    ));
}

fn spawn_wrestlers(
    mut commands: Commands,
    participants: Single<&Participants>,
    players: Query<(&Player, &ControlledBy)>,
) {
    let active: Vec<(&Player, &ControlledBy)> = participants
        .0
        .iter()
        .filter_map(|id| players.iter().find(|(player, _)| player.id == *id))
        .collect();
    let predictors: Vec<PeerId> = active.iter().map(|(player, _)| player.id).collect();
    let total = active.len();

    debug!(
        "Spawning {total} Sumo wrestlers: {:?}",
        active
            .iter()
            .map(|(player, _)| player.name())
            .collect::<Vec<_>>()
    );

    for (slot, (player, link)) in active.into_iter().enumerate() {
        let (position, facing) = spawn_pose(slot, total);
        spawn_wrestler_for(&mut commands, player, link, &predictors, position, facing);
    }
}

type SimulatedWrestler = (
    &'static SumoWrestler,
    &'static mut SumoWrestlerState,
    Option<&'static ActionState<SumoInput>>,
);

/// Local only: tracks whether each wrestler was charging on the previous frame so charges that
/// begin during a Lightyear rollback still trigger [`SumoWrestlerCharged`] sound and dust.
#[derive(Component, Clone, Copy, Debug)]
struct SeenCharging(bool);

fn move_wrestlers(
    time: Res<Time>,
    timeline: Res<LocalTimeline>,
    rollback: Option<Res<Rollback>>,
    mut party_stats: Option<ResMut<PartyStats>>,
    start: Option<Single<&StartTick>>,
    mut wrestlers: Query<SimulatedWrestler, Simulated>,
) {
    let Some(start) = start else {
        return;
    };
    let may_move = start.has_started(timeline.tick());
    let replaying = rollback.is_some();
    for (wrestler, mut state, input) in &mut wrestlers {
        let input = match input {
            Some(input) if may_move => input.0,
            _ => SumoInput::default(),
        };
        let was_charging = state.is_charging();
        let next = step_wrestler(*state, input, time.delta_secs());
        if !replaying && !was_charging && next.is_charging() {
            debug!("{} launched a Sumo Charge", wrestler.name);
            if let Some(stats) = party_stats.as_deref_mut() {
                stats.record_dash(wrestler.owner);
            }
        }
        state.set_if_neq(next);
    }
}

/// Trigger [`SumoWrestlerCharged`] whenever any wrestler transitions into charging, including
/// charges that arrived on a joiner via a rollback replay.
fn announce_charges(
    mut wrestlers: Query<(
        Entity,
        &SumoWrestler,
        &SumoWrestlerState,
        Option<&mut SeenCharging>,
    )>,
    mut commands: Commands,
) {
    for (entity, wrestler, state, seen) in &mut wrestlers {
        let charging = state.is_charging();
        let Some(mut seen) = seen else {
            commands.entity(entity).insert(SeenCharging(charging));
            continue;
        };
        if !seen.0 && charging {
            commands.trigger(SumoWrestlerCharged {
                position: state.position,
                facing: state.facing,
                color: wrestler.color,
            });
        }
        seen.0 = charging;
    }
}

/// Trigger [`SumoWrestlerEliminated`] on every peer when a wrestler leaves the world mid-round
/// while its player is still in the session.
fn emit_wrestler_eliminated(
    trigger: On<Remove<SumoWrestler>>,
    phase: Option<Res<State<SessionPhase>>>,
    wrestlers: Query<(&SumoWrestler, &SumoWrestlerState)>,
    players: Query<&Player>,
    mut commands: Commands,
) {
    if !phase.is_some_and(|phase| *phase.get() == PHASE) {
        return;
    }
    let Ok((wrestler, state)) = wrestlers.get(trigger.entity) else {
        return;
    };
    if !players.iter().any(|player| player.id == wrestler.owner) {
        return;
    }
    commands.trigger(SumoWrestlerEliminated {
        position: state.position,
        facing: state.facing,
        color: wrestler.color,
        self_ko: state.knockback.length_squared() < 0.25,
    });
}

/// Advance a sumo wrestler by `dt` seconds with omnidirectional `input`. Pressing `dash` while
/// off cooldown launches a committed forward Sumo Charge (*tachiai*) that cancels opposing
/// backward knockback for clutch edge saves.
pub fn step_wrestler(state: SumoWrestlerState, input: SumoInput, dt: f32) -> SumoWrestlerState {
    let dir = input.direction();
    let mut facing = state.facing;
    let mut velocity = state.velocity;
    let mut knockback = state.knockback;
    let mut charge_remaining = state.charge_remaining;
    let mut charge_cooldown = state.charge_cooldown;

    if input.dash && charge_cooldown <= 0.0 && charge_remaining <= 0.0 {
        if dir != Vec2::ZERO {
            facing = dir.to_angle();
        }
        charge_remaining = CHARGE_DURATION;
        charge_cooldown = CHARGE_COOLDOWN;
        let forward = Vec2::from_angle(facing);
        velocity = forward * CHARGE_SPEED;
        // Cancel knockback pushing backward against the charge so wrestlers can recover at the rim.
        let opposing = knockback.dot(forward).min(0.0);
        knockback -= forward * opposing;
    }

    let charging = charge_remaining > 0.0;
    let turn_rate = TURN_RATE * if charging { CHARGE_TURN_FACTOR } else { 1.0 };
    if dir != Vec2::ZERO {
        let delta = wrap_angle(dir.to_angle() - facing);
        let max_turn = turn_rate * dt;
        facing = wrap_angle(facing + delta.clamp(-max_turn, max_turn));
    }

    if charging {
        velocity = Vec2::from_angle(facing) * CHARGE_SPEED;
    } else if velocity.length() > MAX_SPEED {
        velocity = approach_zero_vec(velocity, CHARGE_DECAY * dt);
        if dir != Vec2::ZERO {
            velocity = velocity.move_towards(dir * MAX_SPEED, ACCELERATION * 0.5 * dt);
        }
    } else if dir != Vec2::ZERO {
        velocity = velocity.move_towards(dir * MAX_SPEED, ACCELERATION * dt);
    } else {
        velocity = approach_zero_vec(velocity, FRICTION * dt);
    }

    knockback = approach_zero_vec(knockback, KNOCKBACK_DECELERATION * dt);
    let position = state.position + (velocity + knockback) * dt;
    charge_remaining = (charge_remaining - dt).max(0.0);
    charge_cooldown = (charge_cooldown - dt).max(0.0);

    SumoWrestlerState {
        position,
        facing,
        velocity,
        knockback,
        charge_remaining,
        charge_cooldown,
    }
}

fn approach_zero_vec(velocity: Vec2, amount: f32) -> Vec2 {
    velocity.clamp_length_max((velocity.length() - amount).max(0.0))
}

/// Wrap `angle` into `-π..π`.
pub fn wrap_angle(angle: f32) -> f32 {
    (angle + PI).rem_euclid(TAU) - PI
}

/// Interpolate from `start` to `end` the short way round.
pub fn lerp_angle(start: f32, end: f32, t: f32) -> f32 {
    let delta = wrap_angle(end - start);
    wrap_angle(start + delta * t)
}

#[cfg(test)]
mod tests {
    use bevy::math::Vec2;

    use super::{
        SumoWrestler, SumoWrestlerCharged, SumoWrestlerState, announce_charges, spawn_pose,
        step_wrestler,
    };
    use crate::config::{CHARGE_COOLDOWN, CHARGE_DURATION, MAX_SPEED, SPAWN_RADIUS};
    use crate::sumo_input::SumoInput;

    #[test]
    fn spawns_stand_on_the_ring_facing_the_centre() {
        for total in [2, 4, 8] {
            for slot in 0..total {
                let (pos, facing) = spawn_pose(slot, total);
                assert!((pos.length() - SPAWN_RADIUS).abs() < 1e-3);
                let inward = (-pos).normalize();
                let forward = Vec2::from_angle(facing);
                assert!(inward.dot(forward) > 0.999);
            }
        }
    }

    #[test]
    fn movement_walks_in_any_direction_and_turns_toward_input() {
        let mut state = SumoWrestlerState::standing(Vec2::ZERO, 0.0);
        let input = SumoInput::from_actions(true, false, false, true, false);
        for _ in 0..20 {
            state = step_wrestler(state, input, 1.0 / 64.0);
        }
        assert!(state.position.x > 0.0 && state.position.y > 0.0);
        assert!(state.facing > 0.0);
        assert!(state.velocity.length() <= MAX_SPEED + 1e-3);
    }

    #[test]
    fn a_shoved_wrestler_slides_with_knockback_decay() {
        let state = SumoWrestlerState {
            position: Vec2::new(130.0, 0.0),
            facing: 0.0,
            velocity: Vec2::ZERO,
            knockback: Vec2::new(180.0, 0.0),
            charge_remaining: 0.0,
            charge_cooldown: 0.0,
        };
        let next = step_wrestler(state, SumoInput::default(), 0.2);
        assert!(next.position.x > 150.0);
        assert!(next.knockback.x < state.knockback.x);
    }

    #[test]
    fn sumo_charge_bursts_forward_cancels_backward_knockback_and_respects_cooldown() {
        let shoved = SumoWrestlerState {
            position: Vec2::new(-120.0, 0.0),
            facing: 0.0,
            velocity: Vec2::ZERO,
            knockback: Vec2::new(-160.0, 20.0),
            charge_remaining: 0.0,
            charge_cooldown: 0.0,
        };
        let charge = SumoInput::from_actions(false, false, false, false, true);
        let after = step_wrestler(shoved, charge, 1.0 / 64.0);
        assert!(after.is_charging());
        assert!(after.velocity.length() > MAX_SPEED);
        assert!(after.knockback.x >= 0.0, "backward knockback should cancel");
        assert!(after.charge_cooldown > CHARGE_COOLDOWN - 0.1);

        let mut state = after;
        for _ in 0..((CHARGE_DURATION * 64.0) as usize + 4) {
            state = step_wrestler(state, charge, 1.0 / 64.0);
        }
        assert!(!state.is_charging());
        assert!(state.charge_cooldown > 0.0);

        for _ in 0..((CHARGE_COOLDOWN * 64.0) as usize + 4) {
            state = step_wrestler(state, SumoInput::default(), 1.0 / 64.0);
        }
        assert_eq!(state.charge_cooldown, 0.0);
        let second = step_wrestler(state, charge, 1.0 / 64.0);
        assert!(second.is_charging());
    }

    #[test]
    fn announce_charges_fires_even_after_a_rollback_transition() {
        use bevy::ecs::system::RunSystemOnce;
        use bevy::prelude::*;
        use lightyear::prelude::{PeerId, Rollback};

        #[derive(Resource, Default)]
        struct Fired(usize);

        let mut world = World::new();
        world.init_resource::<Fired>();
        world.insert_resource(Rollback::FromState);
        world.add_observer(|_: On<SumoWrestlerCharged>, mut fired: ResMut<Fired>| {
            fired.0 += 1;
        });
        let entity = world
            .spawn((
                SumoWrestler {
                    owner: PeerId::Netcode(1),
                    name: "Ada".into(),
                    color: 0,
                },
                SumoWrestlerState::standing(Vec2::ZERO, 0.0),
            ))
            .id();
        world.run_system_once(announce_charges).unwrap();
        assert_eq!(world.resource::<Fired>().0, 0);

        world
            .get_mut::<SumoWrestlerState>(entity)
            .unwrap()
            .charge_remaining = 0.2;
        world.run_system_once(announce_charges).unwrap();
        assert_eq!(world.resource::<Fired>().0, 1);
    }
}
