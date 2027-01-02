//! Fair hits for joiners, who see the others a little in the past.
//!
//! A joiner's own player is predicted, ahead of the host, while everyone else is
//! [`Interpolated`](lightyear::prelude::Interpolated) between updates that took time to arrive. So
//! what a joiner aims at has moved on by the time the host decides what they hit. Nobody else has
//! that disadvantage: the host's own player sees everyone where they are.
//!
//! To make up for it, the host keeps [`PastPositions`] of whoever can be hit, and decides each hit
//! against where its attacker [saw](Hindsight) them. What a joiner sees hit is then what's hit,
//! within reason: someone can be hit just after getting behind cover, as they hadn't yet on the
//! attacker's screen, so [`MAX_REWIND`] limits how late that can be.
//!
//! A joiner says how far behind it sees the others along with its input, if the minigame's
//! `InputConfig` has `lag_compensation` on. Without that, nothing is made up for.
//!
//! Lightyear has its own `LagCompensationSpatialQuery`, but that only casts rays, and gives
//! everyone an extra collider for others to bump into.

use std::time::Duration;

use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use lightyear::core::history_buffer::HistoryBuffer;
use lightyear::core::time::{PositiveTickDelta, TickDelta};
use lightyear::prelude::server::ClientOf;
use lightyear::prelude::{InterpolationDelay, LocalTimeline, PeerId, RemoteId, Tick};

use crate::config::network::TICK_RATE;

/// How far back the host looks at most. Attackers who see the others later than this have to aim
/// ahead of them for the rest.
///
/// A joiner with a round trip of 100 ms sees the others about 140 ms late, and one with 200 ms
/// about 210 ms, both later for moments when packets are lost. In 3D Shooter, a higher limit than
/// this made no more of their hits count.
pub const MAX_REWIND: Duration = Duration::from_millis(250);

/// [`MAX_REWIND`] in whole ticks.
const MAX_REWIND_TICKS: u32 = (MAX_REWIND.as_millis() as f64 * TICK_RATE / 1000.0) as u32;

/// Host only: where something that can be hit was over the last [`MAX_REWIND`]. Call
/// [`Self::record`] every tick, once it has moved.
#[derive(Component, Debug, Default)]
pub struct PastPositions {
    positions: HistoryBuffer<Vec3>,
    life: u16,
}

impl PastPositions {
    /// Remember that it's at `position` on `tick`. `life` counts its respawns: a new one forgets
    /// where it was before, as it never was anywhere in between.
    pub fn record(&mut self, tick: Tick, position: Vec3, life: u16) {
        if life != self.life {
            self.positions.clear();
            self.life = life;
        }
        self.positions.add_update(tick, position);
        // One more than that, to have both ends of the oldest tick to look between.
        self.positions
            .clear_until_tick(tick - (MAX_REWIND_TICKS + 1));
    }

    /// Where it was `delay` before `tick`, or the furthest back it's remembered. `None` if it has
    /// never been recorded.
    pub fn before(&self, tick: Tick, delay: InterpolationDelay) -> Option<Vec3> {
        let (from, overstep) = delay.tick_and_overstep(tick);
        let Some(start) = self.positions.get(from) else {
            return self.positions.oldest()?.1.value().copied();
        };
        let end = self.positions.get(from + 1).unwrap_or(start);
        Some(start.lerp(*end, overstep))
    }
}

/// Host only: how far in the past each player sees the others.
#[derive(SystemParam)]
pub struct Hindsight<'w, 's> {
    timeline: Res<'w, LocalTimeline>,
    delays: Query<'w, 's, (&'static RemoteId, &'static InterpolationDelay), With<ClientOf>>,
}

impl Hindsight<'_, '_> {
    /// How far in the past `player` sees the others, up to [`MAX_REWIND`]. Nothing for the host's
    /// own player, or one who left.
    pub fn of(&self, player: PeerId) -> InterpolationDelay {
        self.delays
            .iter()
            .find(|(id, _)| id.0 == player)
            .map(|(_, delay)| limited(*delay))
            .unwrap_or_default()
    }

    /// Where `player` sees something now at `position` with these `past` positions.
    pub fn seen_by(&self, player: PeerId, position: Vec3, past: &PastPositions) -> Vec3 {
        past.before(self.timeline.tick(), self.of(player))
            .unwrap_or(position)
    }
}

/// `delay`, but no more than [`MAX_REWIND`]: joiners send their own, and some are very late.
fn limited(delay: InterpolationDelay) -> InterpolationDelay {
    if delay.delay.tick_diff() < MAX_REWIND_TICKS {
        return delay;
    }
    InterpolationDelay {
        delay: PositiveTickDelta::from(TickDelta::from_i32(MAX_REWIND_TICKS as i32)),
    }
}

#[cfg(test)]
mod tests {
    use bevy::ecs::system::RunSystemOnce;
    use bevy::prelude::*;
    use lightyear::core::time::PositiveTickDelta;
    use lightyear::prelude::server::ClientOf;
    use lightyear::prelude::{InterpolationDelay, PeerId, RemoteId, Tick};

    use super::{Hindsight, MAX_REWIND_TICKS, PastPositions, limited};

    fn delay(ticks: &str) -> InterpolationDelay {
        InterpolationDelay {
            delay: PositiveTickDelta::lit(ticks),
        }
    }

    /// Something that has been walking 1 m a tick along X, from tick 0 to tick 99.
    fn walked() -> PastPositions {
        let mut past = PastPositions::default();
        for tick in 0..100 {
            past.record(Tick(tick), Vec3::X * tick as f32, 0);
        }
        past
    }

    #[test]
    fn looks_back_to_between_two_ticks() {
        let past = walked();
        let at = |ticks| past.before(Tick(99), delay(ticks)).unwrap().x;
        assert_eq!(at("0"), 99.0);
        assert_eq!(at("10"), 89.0);
        assert!((at("10.25") - 88.75).abs() < 1e-3, "{}", at("10.25"));
    }

    #[test]
    fn remembers_just_as_far_back_as_it_looks() {
        let past = walked();
        let furthest = limited(delay("5000"));
        assert_eq!(furthest.delay.tick_diff(), MAX_REWIND_TICKS);
        let seen = past.before(Tick(99), furthest).unwrap();
        assert_eq!(seen.x, 99.0 - MAX_REWIND_TICKS as f32);
        assert!(past.positions.len() <= MAX_REWIND_TICKS as usize + 2);
        assert_eq!(limited(delay("3.5")), delay("3.5"));
    }

    #[test]
    fn a_respawn_forgets_where_it_was() {
        let mut past = walked();
        past.record(Tick(100), Vec3::Z, 1);
        past.record(Tick(101), Vec3::Z * 2.0, 1);
        assert_eq!(past.before(Tick(101), delay("20")), Some(Vec3::Z));
        assert_eq!(past.before(Tick(101), delay("0.5")), Some(Vec3::Z * 1.5));
        assert_eq!(
            PastPositions::default().before(Tick(5), delay("1")),
            None,
            "never recorded"
        );
    }

    #[test]
    fn only_joiners_see_the_past() {
        let mut world = World::new();
        let joiner = PeerId::Netcode(1);
        world.spawn((ClientOf, RemoteId(joiner), delay("12")));
        world.insert_resource(lightyear::prelude::LocalTimeline::default());
        let delays = world
            .run_system_once(move |hindsight: Hindsight| {
                [joiner, PeerId::Local(0), PeerId::Netcode(2)].map(|player| hindsight.of(player))
            })
            .unwrap();
        assert_eq!(delays, [delay("12"), delay("0"), delay("0")]);
    }
}
