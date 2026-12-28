//! The dodge roll: a short burst of speed with a cooldown, for getting out of a paint ball's way.
//!
//! A gunner rolls the way it's walking, or the way it aims while standing still, and can't change
//! direction until the roll is over. It aims and fires as usual meanwhile, and paint balls still
//! hit it: a roll only helps by moving out of the way.
//!
//! [`Roll`] says when the latest roll started and which way, so it only changes once per roll. The
//! gunner's owner predicts it along with walking (see [`movement`](super::movement)).

use bevy::prelude::*;
use lightyear::prelude::*;
use serde::{Deserialize, Serialize};

use super::PHASE;
use super::config::{ROLL_COOLDOWN_TICKS, ROLL_SPEED, ROLL_TICKS};
use super::gunner::Gunner;
use super::shootout_input::ShootoutInput;

/// A gunner's latest dodge roll, or `None` before its first.
#[derive(Component, Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq)]
pub struct Roll(pub Option<StartedRoll>);

/// When and which way a dodge roll started.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
pub struct StartedRoll {
    /// The first tick of the roll.
    pub tick: Tick,
    /// Which way it goes, in radians anticlockwise from facing right (+x).
    pub direction: f32,
}

impl Roll {
    /// Whether a new roll may start on `tick`.
    pub fn ready(self, tick: Tick) -> bool {
        self.0
            .is_none_or(|roll| tick >= roll.tick + ROLL_COOLDOWN_TICKS as i32)
    }

    /// This, or the roll that a gunner aiming along `aim` starts on `tick` if `input` asks for one
    /// and the cooldown is over.
    pub fn after(self, input: ShootoutInput, aim: f32, tick: Tick) -> Self {
        if !input.roll || !self.ready(tick) {
            return self;
        }
        let walk = input.walk();
        let direction = if walk == Vec2::ZERO {
            aim
        } else {
            walk.to_angle()
        };
        Self(Some(StartedRoll { tick, direction }))
    }

    /// How fast and which way the roll moves the gunner on `tick`, or `None` if it isn't rolling.
    pub fn velocity(self, tick: Tick) -> Option<Vec2> {
        self.0
            .filter(|roll| (0..ROLL_TICKS as i32).contains(&(tick - roll.tick)))
            .map(|roll| Vec2::from_angle(roll.direction) * ROLL_SPEED)
    }

    /// How much of the cooldown has passed on `tick`: from 0 just after rolling to 1 when ready.
    pub fn recovered(self, tick: Tick) -> f32 {
        self.0.map_or(1.0, |roll| {
            ((tick - roll.tick) as f32 / ROLL_COOLDOWN_TICKS as f32).clamp(0.0, 1.0)
        })
    }

    /// For everyone else's gunners: `start` until the moment `end` was seen, so a roll starts on
    /// screen when the gunner, drawn slightly in the past, does.
    fn hold(start: Self, end: Self, t: f32) -> Self {
        if t < 1.0 { start } else { end }
    }
}

/// Local only: triggered on every peer when a gunner starts a dodge roll, so sounds and visuals
/// can react.
#[derive(Event, Debug, Clone, Copy, PartialEq, Eq)]
pub struct GunnerRolled {
    pub gunner: Entity,
}

/// The first tick of the latest roll that [`notice_rolls`] has seen this gunner make.
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
struct NoticedRoll(Option<Tick>);

/// Registers [`Roll`] and triggers [`GunnerRolled`].
pub struct RollPlugin;

impl Plugin for RollPlugin {
    fn build(&self, app: &mut App) {
        app.component::<Roll>()
            .replicate()
            .predict()
            .add_interpolation_with(Roll::hold);
        app.add_systems(Update, notice_rolls.run_if(in_state(PHASE)));
    }
}

/// Trigger [`GunnerRolled`] once per roll. The host correcting which tick a joiner's roll started
/// on doesn't make it a new one: two rolls are always at least a cooldown apart.
fn notice_rolls(
    mut gunners: Query<(Entity, &Gunner, &Roll, Option<&mut NoticedRoll>)>,
    mut commands: Commands,
) {
    for (entity, gunner, roll, noticed) in &mut gunners {
        let started = roll.0.map(|roll| roll.tick);
        let Some(mut noticed) = noticed else {
            commands.entity(entity).insert(NoticedRoll(started));
            continue;
        };
        let Some(tick) = started else {
            continue;
        };
        if noticed
            .0
            .is_none_or(|last| tick - last >= ROLL_COOLDOWN_TICKS as i32)
        {
            noticed.0 = started;
            debug!("{} dodge rolled", gunner.name);
            commands.trigger(GunnerRolled { gunner: entity });
        }
    }
}

#[cfg(test)]
mod tests {
    use std::f32::consts::FRAC_PI_2;

    use bevy::ecs::system::RunSystemOnce;
    use bevy::prelude::*;
    use lightyear::prelude::{PeerId, Tick};

    use super::{GunnerRolled, Roll, StartedRoll, notice_rolls};
    use crate::minigames::shootout::config::{ROLL_COOLDOWN_TICKS, ROLL_SPEED, ROLL_TICKS};
    use crate::minigames::shootout::gunner::Gunner;
    use crate::minigames::shootout::shootout_input::ShootoutInput;

    const START: Tick = Tick(1000);

    fn rolling(walk_x: i8, walk_y: i8) -> ShootoutInput {
        ShootoutInput {
            walk_x: crate::controls::AnalogAxis::from_f32(f32::from(walk_x)),
            walk_y: crate::controls::AnalogAxis::from_f32(f32::from(walk_y)),
            roll: true,
            ..ShootoutInput::default()
        }
    }

    fn started(tick: Tick) -> Roll {
        Roll(Some(StartedRoll {
            tick,
            direction: 0.0,
        }))
    }

    #[test]
    fn rolls_the_way_it_walks_or_aims_while_standing_still() {
        let up = Roll::default().after(rolling(0, 1), 0.0, START);
        let velocity = up.velocity(START).unwrap();
        assert!(velocity.distance(Vec2::Y * ROLL_SPEED) < 1e-3, "{velocity}");

        let standing = Roll::default().after(rolling(0, 0), -FRAC_PI_2, START);
        let velocity = standing.velocity(START).unwrap();
        assert!(
            velocity.distance(Vec2::NEG_Y * ROLL_SPEED) < 1e-3,
            "{velocity}"
        );

        let walking = ShootoutInput {
            roll: false,
            ..rolling(1, 0)
        };
        assert_eq!(Roll::default().after(walking, 0.0, START), Roll::default());
    }

    #[test]
    fn a_roll_is_short_and_keeps_its_direction() {
        let roll = started(START);
        let last = START + (ROLL_TICKS as i32 - 1);
        assert!(roll.velocity(last).is_some());
        assert_eq!(roll.velocity(last + 1), None);
        assert_eq!(roll.velocity(START - 1), None);
        // Walking another way, still holding roll, doesn't turn it.
        assert_eq!(roll.after(rolling(0, -1), 0.0, last), roll);
    }

    #[test]
    fn the_next_roll_waits_for_the_cooldown() {
        let roll = started(START);
        let ready = START + ROLL_COOLDOWN_TICKS as i32;
        assert!(!roll.ready(ready - 1));
        assert_eq!(roll.after(rolling(1, 0), 0.0, ready - 1), roll);
        assert_eq!(roll.after(rolling(1, 0), 0.0, ready), started(ready));

        assert!(roll.recovered(START) < 1e-6);
        assert!((roll.recovered(START + ROLL_COOLDOWN_TICKS as i32 / 2) - 0.5).abs() < 0.01);
        assert!((roll.recovered(ready + 500) - 1.0).abs() < 1e-6);
        assert!((Roll::default().recovered(START) - 1.0).abs() < 1e-6);
    }

    #[test]
    fn each_roll_is_noticed_once_even_if_its_tick_is_corrected() {
        #[derive(Resource, Default)]
        struct Rolls(usize);

        let mut world = World::new();
        world.init_resource::<Rolls>();
        world.add_observer(|_: On<GunnerRolled>, mut rolls: ResMut<Rolls>| rolls.0 += 1);
        let gunner = world
            .spawn((
                Gunner {
                    owner: PeerId::Netcode(1),
                    name: "Ada".into(),
                    color: 0,
                    team: None,
                },
                Roll::default(),
            ))
            .id();
        let mut rolls_after = |roll: Roll| {
            *world.get_mut::<Roll>(gunner).unwrap() = roll;
            world.run_system_once(notice_rolls).unwrap();
            world.resource::<Rolls>().0
        };
        assert_eq!(rolls_after(Roll::default()), 0);
        assert_eq!(rolls_after(started(START)), 1);
        assert_eq!(rolls_after(started(START)), 1);
        assert_eq!(rolls_after(started(START + 3)), 1);
        assert_eq!(rolls_after(started(START + ROLL_TICKS as i32 + 5)), 1);
        assert_eq!(rolls_after(started(START + ROLL_COOLDOWN_TICKS as i32)), 2);
    }
}
