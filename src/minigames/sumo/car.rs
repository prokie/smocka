//! Each player's car in the Sumo ring. Every driver predicts every car (with inputs rebroadcast by
//! the host) so bumps play out identically on all peers; spectators interpolate them.

use std::f32::consts::{PI, TAU};

use bevy::prelude::*;
use lightyear::prelude::input::native::ActionState;
use lightyear::prelude::*;
use serde::{Deserialize, Serialize};

use super::config::{
    ACCELERATION, BRAKE_DECELERATION, COAST_DECELERATION, DASH_ACCELERATION, DASH_COOLDOWN,
    DASH_DECAY_DECELERATION, DASH_DURATION, DASH_IMPULSE, DASH_SPEED, DASH_TURN_FACTOR,
    FULL_STEER_SPEED, MAX_REVERSE_SPEED, MAX_SPEED, REVERSE_ACCELERATION, SLIDE_DECELERATION,
    SPAWN_RADIUS, TURN_RATE,
};
use super::sumo_input::SumoInput;
use super::{PHASE, SumoSystems};
use crate::minigames::countdown::StartTick;
use crate::minigames::outcome::Participants;
use crate::network::is_host;
use crate::party::PartyStats;
use crate::players::Player;
use crate::session::SessionPhase;

/// Local only: triggered once on every driver/host when a Sumo car fires its Ram Dash (suppressed
/// during rollbacks), so audio and burst visuals can react cleanly.
#[derive(Event, Debug, Clone, Copy, PartialEq)]
pub struct SumoCarDashed {
    pub position: Vec2,
    pub heading: f32,
    pub color: u8,
}

/// Local only: triggered on every peer when a Sumo car is knocked off the platform mid-round
/// (rather than removed on phase exit or when its player disconnects), so visuals and sounds can
/// react cleanly.
#[derive(Event, Debug, Clone, Copy, PartialEq)]
pub struct SumoCarEliminated {
    pub position: Vec2,
    pub heading: f32,
    pub color: u8,
}

/// Who drives this Sumo car. Set once at spawn so it survives if its player leaves.
#[derive(Component, Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct SumoCar {
    pub owner: PeerId,
    pub name: String,
    /// Index into [`player_color`](crate::players::player_color).
    pub color: u8,
}

/// Replicated, predicted state of a Sumo car. Everything [`drive`] and
/// [`bump`](super::bumps::bump) read or write lives here so rollback replays deterministically.
#[derive(Component, Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
pub struct SumoCarState {
    /// Centre of the car, in world units.
    pub position: Vec2,
    /// Heading in radians anticlockwise from facing right (`+x`), in `-π..π`.
    pub heading: f32,
    /// Speed along [`heading`](Self::heading), in world units per second. Negative in reverse.
    pub speed: f32,
    /// Sideways or excess velocity imparted by bumps, wearing off at [`SLIDE_DECELERATION`].
    pub slide: Vec2,
    /// Remaining seconds of an active Ram Dash burst (`0.0` when not dashing).
    pub dash_remaining: f32,
    /// Remaining seconds until Ram Dash is ready to fire again (`0.0` when ready).
    pub dash_cooldown: f32,
}

impl SumoCarState {
    pub fn parked(position: Vec2, heading: f32) -> Self {
        Self {
            position,
            heading: wrap_angle(heading),
            speed: 0.0,
            slide: Vec2::ZERO,
            dash_remaining: 0.0,
            dash_cooldown: 0.0,
        }
    }

    /// Combined world-space velocity, in world units per second.
    pub fn velocity(self) -> Vec2 {
        Vec2::from_angle(self.heading) * self.speed + self.slide
    }

    /// Whether this rig is currently mid-Ram Dash.
    pub fn is_dashing(self) -> bool {
        self.dash_remaining > 0.0
    }

    /// Recharge progress of Ram Dash from `0.0` (just fired) to `1.0` (ready).
    pub fn dash_charge(self) -> f32 {
        if DASH_COOLDOWN <= 0.0 {
            return 1.0;
        }
        (1.0 - self.dash_cooldown / DASH_COOLDOWN).clamp(0.0, 1.0)
    }
}

impl Ease for SumoCarState {
    fn interpolating_curve_unbounded(start: Self, end: Self) -> impl Curve<Self> {
        FunctionCurve::new(Interval::UNIT, move |t| SumoCarState {
            // Avoid 1-ULP drift when a car is stationary.
            position: if start.position == end.position {
                start.position
            } else {
                start.position.lerp(end.position, t)
            },
            heading: lerp_angle(start.heading, end.heading, t),
            speed: start.speed.lerp(end.speed, t),
            slide: start.slide.lerp(end.slide, t),
            dash_remaining: start.dash_remaining.lerp(end.dash_remaining, t),
            dash_cooldown: start.dash_cooldown.lerp(end.dash_cooldown, t),
        })
    }
}

/// Registers Sumo car replication, spawns the cars around the ring, and drives them each tick.
pub struct SumoCarPlugin;

impl Plugin for SumoCarPlugin {
    fn build(&self, app: &mut App) {
        app.component::<SumoCar>().replicate();
        app.component::<SumoCarState>()
            .replicate()
            .predict()
            .add_linear_interpolation();

        app.add_systems(OnEnter(PHASE), spawn_cars.run_if(is_host));
        app.add_systems(
            FixedUpdate,
            drive_cars
                .in_set(SumoSystems::Drive)
                .run_if(in_state(PHASE)),
        );
        app.add_observer(emit_car_eliminated);
    }
}

/// Where player `slot` out of `total` starts on the ring: evenly spaced around [`SPAWN_RADIUS`],
/// facing directly toward the centre.
pub fn spawn_pose(slot: usize, total: usize) -> (Vec2, f32) {
    let count = total.max(1);
    let angle = PI + TAU * (slot as f32) / (count as f32);
    let position = Vec2::from_angle(angle) * SPAWN_RADIUS;
    let heading = wrap_angle(angle + PI);
    (position, heading)
}

/// Spawn a single replicated Sumo car for `player` at `(position, heading)`, predicted by every
/// driver in `drivers` and interpolated by spectators.
pub fn spawn_car_for(
    commands: &mut Commands,
    player: &Player,
    link: &ControlledBy,
    drivers: &[PeerId],
    position: Vec2,
    heading: f32,
) {
    commands.spawn((
        SumoCar {
            owner: player.id,
            name: player.name.clone(),
            color: player.color,
        },
        SumoCarState::parked(position, heading),
        DespawnOnExit(PHASE),
        Replicate::to_clients(NetworkTarget::All),
        PredictionTarget::to_clients(NetworkTarget::from(drivers.to_vec())),
        InterpolationTarget::to_clients(NetworkTarget::from_exclude(drivers.iter().copied())),
        ControlledBy {
            owner: link.owner,
            lifetime: Lifetime::default(),
        },
    ));
}

fn spawn_cars(
    mut commands: Commands,
    participants: Single<&Participants>,
    players: Query<(&Player, &ControlledBy)>,
) {
    let active: Vec<(&Player, &ControlledBy)> = participants
        .0
        .iter()
        .filter_map(|id| players.iter().find(|(player, _)| player.id == *id))
        .collect();
    let drivers: Vec<PeerId> = active.iter().map(|(player, _)| player.id).collect();
    let total = active.len();

    debug!(
        "Spawning {total} Sumo cars: {:?}",
        active
            .iter()
            .map(|(player, _)| player.name())
            .collect::<Vec<_>>()
    );

    for (slot, (player, link)) in active.into_iter().enumerate() {
        let (position, heading) = spawn_pose(slot, total);
        spawn_car_for(&mut commands, player, link, &drivers, position, heading);
    }
}

type SimulatedCar = (
    &'static SumoCar,
    &'static mut SumoCarState,
    Option<&'static ActionState<SumoInput>>,
);

fn drive_cars(
    time: Res<Time>,
    timeline: Res<LocalTimeline>,
    rollback: Option<Res<Rollback>>,
    mut party_stats: Option<ResMut<PartyStats>>,
    start: Option<Single<&StartTick>>,
    mut cars: Query<SimulatedCar, Without<Interpolated>>,
    mut commands: Commands,
) {
    let Some(start) = start else {
        return;
    };
    let may_drive = start.has_started(timeline.tick());
    let replaying = rollback.is_some();
    for (car, mut state, input) in &mut cars {
        let input = match input {
            Some(input) if may_drive => input.0,
            _ => SumoInput::default(),
        };
        let was_dashing = state.is_dashing();
        let next = drive(*state, input, time.delta_secs());
        if !replaying && !was_dashing && next.is_dashing() {
            debug!("{} triggered Ram Dash", car.name);
            commands.trigger(SumoCarDashed {
                position: next.position,
                heading: next.heading,
                color: car.color,
            });
            if let Some(stats) = party_stats.as_deref_mut() {
                stats.record_dash(car.owner);
            }
        }
        state.set_if_neq(next);
    }
}

/// Trigger [`SumoCarEliminated`] on every peer when a car leaves the world mid-round while its
/// player is still in the session.
fn emit_car_eliminated(
    trigger: On<Remove<SumoCar>>,
    phase: Option<Res<State<SessionPhase>>>,
    cars: Query<(&SumoCar, &SumoCarState)>,
    players: Query<&Player>,
    mut commands: Commands,
) {
    if !phase.is_some_and(|phase| *phase.get() == PHASE) {
        return;
    }
    let Ok((car, state)) = cars.get(trigger.entity) else {
        return;
    };
    if !players.iter().any(|player| player.id == car.owner) {
        return;
    }
    commands.trigger(SumoCarEliminated {
        position: state.position,
        heading: state.heading,
        color: car.color,
    });
}

/// The car's state after driving for `dt` seconds with `input`. Unlike Racing there are no outer
/// boundary walls: a car pushed past the platform's edge flies off into the abyss. Pressing `dash`
/// while off cooldown fires a short Ram Dash burst that boosts forward speed and cancels opposing
/// backward slide for clutch recoveries or heavy shoves.
pub fn drive(state: SumoCarState, input: SumoInput, dt: f32) -> SumoCarState {
    let mut dash_remaining = state.dash_remaining;
    let mut dash_cooldown = state.dash_cooldown;
    let mut speed = state.speed;
    let mut slide = state.slide;

    if input.dash && dash_cooldown <= 0.0 && dash_remaining <= 0.0 {
        dash_remaining = DASH_DURATION;
        dash_cooldown = DASH_COOLDOWN;
        speed = (speed.max(0.0) + DASH_IMPULSE).clamp(DASH_SPEED * 0.85, DASH_SPEED);
        // Cancel any slide pushing opposite the nose so Ram Dash can rescue you at the rim.
        let forward = Vec2::from_angle(state.heading);
        let opposing = slide.dot(forward).min(0.0);
        slide -= forward * opposing;
    }

    let dashing = dash_remaining > 0.0;
    let pedal: f32 = match (input.throttle, input.brake) {
        (true, false) => 1.0,
        (false, true) => -1.0,
        _ => 0.0,
    };

    speed = if dashing {
        (speed + DASH_ACCELERATION * dt).min(DASH_SPEED)
    } else if speed > MAX_SPEED {
        if pedal < 0.0 {
            approach_zero(speed, BRAKE_DECELERATION * dt)
        } else {
            (speed - DASH_DECAY_DECELERATION * dt).max(MAX_SPEED)
        }
    } else if pedal == 0.0 {
        approach_zero(speed, COAST_DECELERATION * dt)
    } else if speed * pedal < 0.0 {
        approach_zero(speed, BRAKE_DECELERATION * dt)
    } else if pedal > 0.0 {
        (speed + ACCELERATION * dt).min(MAX_SPEED)
    } else {
        (speed - REVERSE_ACCELERATION * dt).max(-MAX_REVERSE_SPEED)
    };

    let steer = f32::from(input.steer.clamp(-1, 1));
    let grip = (speed.abs() / FULL_STEER_SPEED).min(1.0);
    let turn_factor = if dashing { DASH_TURN_FACTOR } else { 1.0 };
    let turn = steer * TURN_RATE * grip * turn_factor * dt;
    let heading = wrap_angle(if speed < 0.0 {
        state.heading - turn
    } else {
        state.heading + turn
    });

    slide = approach_zero_vec(slide, SLIDE_DECELERATION * dt);
    let position = state.position + (Vec2::from_angle(heading) * speed + slide) * dt;
    dash_remaining = (dash_remaining - dt).max(0.0);
    dash_cooldown = (dash_cooldown - dt).max(0.0);

    SumoCarState {
        position,
        heading,
        speed,
        slide,
        dash_remaining,
        dash_cooldown,
    }
}

fn approach_zero(speed: f32, amount: f32) -> f32 {
    if speed > 0.0 {
        (speed - amount).max(0.0)
    } else {
        (speed + amount).min(0.0)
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
    use std::f32::consts::FRAC_PI_2;

    use bevy::math::Vec2;

    use super::{SumoCarState, drive, spawn_pose};
    use crate::minigames::sumo::config::SPAWN_RADIUS;
    use crate::minigames::sumo::sumo_input::SumoInput;

    #[test]
    fn spawns_stand_on_the_ring_facing_the_centre() {
        for total in [2, 4, 8] {
            for slot in 0..total {
                let (pos, heading) = spawn_pose(slot, total);
                assert!((pos.length() - SPAWN_RADIUS).abs() < 1e-3);
                let inward = (-pos).normalize();
                let forward = Vec2::from_angle(heading);
                assert!(inward.dot(forward) > 0.999);
            }
        }
    }

    #[test]
    fn throttle_accelerates_forward_and_steering_turns() {
        let mut state = SumoCarState::parked(Vec2::ZERO, 0.0);
        let input = SumoInput::from_actions(true, false, true, false, false);
        for _ in 0..20 {
            state = drive(state, input, 1.0 / 64.0);
        }
        assert!(state.speed > 0.0);
        assert!(state.position.x > 0.0);
        assert!(state.heading > 0.0 && state.heading < FRAC_PI_2);
    }

    #[test]
    fn a_shoved_car_keeps_sliding_past_the_ring() {
        let state = SumoCarState {
            position: Vec2::new(140.0, 0.0),
            heading: 0.0,
            speed: 0.0,
            slide: Vec2::new(180.0, 0.0),
            dash_remaining: 0.0,
            dash_cooldown: 0.0,
        };
        let next = drive(state, SumoInput::default(), 0.2);
        assert!(next.position.x > 160.0);
        assert!(next.slide.x < state.slide.x);
    }

    #[test]
    fn ram_dash_bursts_forward_cancels_backward_slide_and_respects_cooldown() {
        use crate::minigames::sumo::config::{DASH_COOLDOWN, DASH_DURATION, MAX_SPEED};

        let shoved = SumoCarState {
            position: Vec2::new(-120.0, 0.0),
            heading: 0.0,
            speed: 0.0,
            slide: Vec2::new(-160.0, 20.0),
            dash_remaining: 0.0,
            dash_cooldown: 0.0,
        };
        let dash = SumoInput::from_actions(false, false, false, false, true);
        let after = drive(shoved, dash, 1.0 / 64.0);
        assert!(after.is_dashing());
        assert!(after.speed > MAX_SPEED);
        assert!(after.slide.x >= 0.0, "backward slide should be cancelled");
        assert!(after.dash_cooldown > DASH_COOLDOWN - 0.1);

        // Let the dash finish; pressing dash again before cooldown ends does nothing.
        let mut state = after;
        for _ in 0..((DASH_DURATION * 64.0) as usize + 4) {
            state = drive(state, dash, 1.0 / 64.0);
        }
        assert!(!state.is_dashing());
        assert!(state.dash_cooldown > 0.0);

        // Once cooldown elapses, dash can fire again.
        for _ in 0..((DASH_COOLDOWN * 64.0) as usize + 4) {
            state = drive(state, SumoInput::default(), 1.0 / 64.0);
        }
        assert_eq!(state.dash_cooldown, 0.0);
        let second = drive(state, dash, 1.0 / 64.0);
        assert!(second.is_dashing());
    }
}
