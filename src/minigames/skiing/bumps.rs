//! Skiers who touch are pushed apart and shoved off their line, like two equal weights: steer into
//! someone, and they may well meet a tree.
//!
//! Everyone in the run predicts every skier, so each player's machine works out the same bumps the
//! host does, from the same states. Spectators interpolate the host's results.

use bevy::prelude::*;
use lightyear::prelude::{Interpolated, PeerId, Rollback};

use super::config::{BOOST_SPEED, BUMP_DISTANCE, BUMP_RESTITUTION, SKIER_HEIGHT};
use super::skier::{Skier, SkierState};
use super::slope::Course;
use super::{PHASE, SkiingSystems};
use crate::party::PartyStats;

/// Two skiers just bumped into each other. Triggered locally (never sent) on every machine that
/// works bumps out, once when they first touch. Rollbacks that replay a bump don't trigger it
/// again.
#[derive(Event, Debug, Clone, Copy, PartialEq)]
pub struct SkiersBumped {
    /// How fast they were closing on each other, in metres per second.
    pub impact: f32,
    pub position: Vec3,
    pub skiers: [PeerId; 2],
}

/// Bumps skiers into each other on every machine that predicts them.
pub struct BumpPlugin;

impl Plugin for BumpPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            FixedUpdate,
            bump_skiers
                .in_set(SkiingSystems::Bump)
                .run_if(in_state(PHASE)),
        );
    }
}

/// Skiers `a` and `b` after bumping into each other, and how fast they were closing, if they
/// touch. They're pushed apart until they only just do. Someone who's tumbling, or only just up
/// again, is left alone, and so is someone being jumped over.
pub fn bump(a: SkierState, b: SkierState) -> Option<(SkierState, SkierState, f32)> {
    if !a.is_solid() || !b.is_solid() {
        return None;
    }
    if (a.position.y - b.position.y).abs() >= SKIER_HEIGHT {
        return None;
    }
    let gap = Vec2::new(a.position.x - b.position.x, a.down() - b.down());
    let depth = BUMP_DISTANCE - gap.length();
    if depth <= 0.0 {
        return None;
    }
    // In the very same place, the first goes right.
    let normal = gap.try_normalize().unwrap_or(Vec2::X);
    let impact = (b.velocity() - a.velocity()).dot(normal).max(0.0);
    // Equal weights share the change in their closing speed equally.
    let kick = normal * ((1.0 + BUMP_RESTITUTION) * impact / 2.0);
    let push = normal * (depth / 2.0);
    Some((shoved(a, push, kick), shoved(b, -push, -kick), impact))
}

/// `skier` moved by `push`, and going `kick` faster (both to the right and down the slope).
fn shoved(skier: SkierState, push: Vec2, kick: Vec2) -> SkierState {
    SkierState {
        position: skier.position + Vec3::new(push.x, 0.0, -push.y),
        shove: skier.shove + kick.x,
        speed: (skier.speed + kick.y).clamp(0.0, BOOST_SPEED.max(skier.speed)),
        ..skier
    }
}

/// Bump every pair of touching skiers. Pairs go in the order of their owners' [`PeerId`]s, so
/// everyone works through them the same way.
///
/// `touching` remembers which pairs touched on the last tick, so each bump is logged, and
/// [`SkiersBumped`] triggered, once, when it starts.
fn bump_skiers(
    rollback: Option<Res<Rollback>>,
    course: Option<Single<&Course>>,
    mut party_stats: Option<ResMut<PartyStats>>,
    mut skiers: Query<(Entity, &Skier, &mut SkierState), Without<Interpolated>>,
    mut touching: Local<Vec<(Entity, Entity)>>,
    mut commands: Commands,
) {
    let Some(course) = course else {
        return;
    };
    let mut order: Vec<(PeerId, Entity)> = skiers
        .iter()
        .map(|(entity, skier, _)| (skier.owner, entity))
        .collect();
    order.sort_unstable();
    let replaying = rollback.is_some();
    let mut now_touching = Vec::new();
    for (index, &(_, first)) in order.iter().enumerate() {
        for &(_, second) in &order[index + 1..] {
            let Ok([(_, skier_a, mut a), (_, skier_b, mut b)]) =
                skiers.get_many_mut([first, second])
            else {
                continue;
            };
            let Some((next_a, next_b, impact)) = bump(*a, *b) else {
                continue;
            };
            let position = a.position.midpoint(b.position);
            a.set_if_neq(back_on_snow(next_a, &course));
            b.set_if_neq(back_on_snow(next_b, &course));
            if replaying {
                continue;
            }
            if !touching.contains(&(first, second)) {
                debug!(
                    "{} ({:?}) and {} ({:?}) bumped into each other at {impact:.1} m/s",
                    skier_a.name, skier_a.owner, skier_b.name, skier_b.owner
                );
                commands.trigger(SkiersBumped {
                    impact,
                    position,
                    skiers: [skier_a.owner, skier_b.owner],
                });
                if let Some(stats) = party_stats.as_deref_mut() {
                    stats.record_bump(skier_a.owner, skier_b.owner);
                }
            }
            now_touching.push((first, second));
        }
    }
    if !replaying {
        *touching = now_touching;
    }
}

/// `skier` after being pushed: still out of the thick of the forest, and still on the snow if they
/// were on it.
fn back_on_snow(mut skier: SkierState, course: &Course) -> SkierState {
    let down = skier.down();
    skier.position.x = course.keep_out_of_forest(skier.position.x, down);
    let surface = course.surface(skier.position.x, down);
    if skier.grounded || skier.position.y < surface {
        skier.position.y = surface;
    }
    skier
}

#[cfg(test)]
mod tests {
    use bevy::math::Vec3;

    use super::bump;
    use crate::minigames::skiing::config::{BUMP_DISTANCE, SKIER_HEIGHT};
    use crate::minigames::skiing::skier::SkierState;

    fn at(x: f32, down: f32) -> SkierState {
        SkierState {
            speed: 20.0,
            ..SkierState::standing_at(Vec3::new(x, 0.0, -down))
        }
    }

    #[test]
    fn steering_into_someone_shoves_them_off_their_line() {
        let shover = SkierState {
            heading: 0.6,
            ..at(0.0, 10.0)
        };
        let (left, right, impact) = bump(shover, at(0.9, 10.0)).unwrap();
        assert!(impact > 10.0);
        assert!(right.shove > 8.0, "{right:?}");
        assert!(left.shove < 0.0 && left.velocity().x < shover.velocity().x);
        let apart = right.position.x - left.position.x;
        assert!((apart - BUMP_DISTANCE).abs() < 1e-4, "{apart}");
    }

    #[test]
    fn running_into_someone_from_behind_passes_speed_on() {
        let fast = SkierState {
            speed: 25.0,
            ..at(0.0, 10.0)
        };
        let (behind, ahead, _) = bump(fast, at(0.0, 11.0)).unwrap();
        assert!(behind.speed < 25.0 && ahead.speed > 20.0);
        assert!(ahead.shove.abs() < 1e-5);
    }

    #[test]
    fn only_skiers_who_touch_and_are_up_bump() {
        assert_eq!(bump(at(0.0, 0.0), at(BUMP_DISTANCE + 0.01, 0.0)), None);
        let mut jumper = at(0.0, 0.0);
        jumper.position.y = SKIER_HEIGHT;
        assert_eq!(bump(jumper, at(0.0, 0.0)), None);
        let tumbling = SkierState {
            tumble: 0.5,
            ..at(0.0, 0.0)
        };
        assert_eq!(bump(tumbling, at(0.5, 0.0)), None);
        let safe = SkierState {
            safe: 0.5,
            ..at(0.0, 0.0)
        };
        assert_eq!(bump(at(0.5, 0.0), safe), None);
    }

    #[test]
    fn two_skiers_in_the_same_place_end_up_apart() {
        let (a, b, impact) = bump(at(1.0, 1.0), at(1.0, 1.0)).unwrap();
        assert!((a.position.x - b.position.x - BUMP_DISTANCE).abs() < 1e-4);
        assert!(impact.abs() < 1e-5);
    }
}
