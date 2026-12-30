//! What the minigames' bots have in common: working the controls, moving about, and seeing what
//! goes on.
//!
//! Each minigame's bot is in its own crate. The game adds them all, and runs the bots.

pub mod look;
pub mod map;
pub mod senses;
pub mod terrain;

use bevy::ecs::schedule::ScheduleConfigs;
use bevy::ecs::system::ScheduleSystem;
use bevy::prelude::*;

use crate::minigames::Minigame;
use crate::session::SessionPhase;

/// The systems that work a minigame's controls for a bot. After the minigame's own input systems,
/// so theirs don't overwrite it, and before Lightyear stores the input and sends it. Not while
/// replaying ticks: those reuse the inputs that were stored for them.
#[derive(SystemSet, Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Playing;

/// Have `systems` work the controls of `game` on every tick it's played.
pub fn play<M>(
    app: &mut App,
    game: Minigame,
    systems: impl IntoScheduleConfigs<ScheduleSystem, M>,
) {
    let systems: ScheduleConfigs<ScheduleSystem> = systems.into_configs();
    app.add_systems(
        FixedPreUpdate,
        systems
            .in_set(Playing)
            .run_if(in_state(SessionPhase::Playing(game))),
    );
}

/// Steering repulsion vector (length in `0.0..=1.0`) pushing a bot at `me` away from nearby
/// fighters in `others` closer than `min_spacing`, so multiple bots fan out instead of crowding
/// onto the same spot.
pub fn crowd_avoidance(me: Vec2, others: impl IntoIterator<Item = Vec2>, min_spacing: f32) -> Vec2 {
    if min_spacing <= 0.0 {
        return Vec2::ZERO;
    }
    let mut push = Vec2::ZERO;
    for other in others {
        let away = me - other;
        let dist = away.length();
        if dist < min_spacing {
            let strength = 1.0 - dist / min_spacing;
            let dir = away.try_normalize().unwrap_or(Vec2::X);
            push += dir * strength;
        }
    }
    push.clamp_length_max(1.0)
}

#[cfg(test)]
mod tests {
    use bevy::math::Vec2;

    use super::crowd_avoidance;

    #[test]
    fn crowd_avoidance_pushes_away_from_close_neighbors_and_ignores_distant_ones() {
        assert_eq!(
            crowd_avoidance(Vec2::ZERO, [Vec2::new(5.0, 0.0)], 2.4),
            Vec2::ZERO
        );

        let away = crowd_avoidance(Vec2::ZERO, [Vec2::new(1.2, 0.0)], 2.4);
        assert!(away.x < -0.4 && away.y.abs() < 1e-5, "{away}");

        // Multiple overlapping neighbors are clamped to unit length.
        let crowded = crowd_avoidance(
            Vec2::ZERO,
            [
                Vec2::new(0.2, 0.0),
                Vec2::new(0.3, 0.1),
                Vec2::new(0.1, -0.1),
            ],
            2.4,
        );
        assert!(crowded.length() <= 1.0 + 1e-5, "{crowded}");
        assert!(crowded.x < -0.8, "{crowded}");
    }
}
