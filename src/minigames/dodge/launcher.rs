//! Host only: when cannons fire and bombs fall, and at whom. They come one at a time with a long
//! warning at first, then more at once and faster. The first of each lot is always aimed at a
//! player, so nobody is safe standing still. Cannons with a [`Cannoneer`] leave it to them.

use std::f32::consts::TAU;
use std::time::Duration;

use bevy::prelude::*;
use lightyear::prelude::*;
use rand::seq::{IndexedRandom, SliceRandom};
use rand::{Rng, RngExt};

use super::cannoneer::Cannoneer;
use super::config::{
    ARENA_RADIUS, BALL_SPEED, BLAST_TIME, BOMBS, Barrage, CANNON_COUNT, CANNON_MIN_RANGE, CANNONS,
    HUB_RADIUS, HazardChoice, PLAYER_RADIUS, SOLO_FIRST_AFTER, STAGGER,
};
use super::dodger::DodgerState;
use super::hazards::{Bomb, Cannonball, cannon_position, difficulty, seconds_since};
use super::movement::keep_in_arena;
use super::{DodgeSystems, PHASE};
use crate::minigames::countdown::{StartTick, countdown_ticks, has_started};
use crate::network::is_host;

/// How likely each cannonball and bomb after the first of a lot is to be aimed at a player rather
/// than anywhere.
const AIMED_CHANCE: f64 = 0.6;
/// How far ahead of a running player the hazards aim, in seconds of their running.
const AIM_AHEAD: f32 = 0.35;
/// How long a hazard stays after it's spent. A joiner may replay ticks it was still there on, and
/// one who only watches sees it later than the host.
const KEPT_FOR: f32 = 1.5;

/// Host only: when the next cannons fire and bombs fall. Exists while a round with either is on.
#[derive(Resource, Debug, Clone, Copy, PartialEq)]
pub struct Launcher {
    pace: f32,
    /// When to aim the next ones, in seconds since the start. `None` if the round has none.
    next_cannons: Option<f32>,
    next_bombs: Option<f32>,
}

impl Launcher {
    /// The launcher for a round with `hazards`.
    pub fn new(hazards: HazardChoice) -> Self {
        let first = |barrage: Barrage| {
            if hazards == HazardChoice::Everything {
                barrage.first_after
            } else {
                SOLO_FIRST_AFTER
            }
        };
        Self {
            pace: hazards.pace(),
            next_cannons: hazards.cannons().then(|| first(CANNONS)),
            next_bombs: hazards.bombs().then(|| first(BOMBS)),
        }
    }

    /// How fast the round gets harder (see [`HazardChoice::pace`]).
    pub(super) fn pace(&self) -> f32 {
        self.pace
    }
}

/// `range` blended from its start to its end as `difficulty` goes from 0 to 1.
pub(super) fn blend((easy, hard): (f32, f32), difficulty: f32) -> f32 {
    easy.lerp(hard, difficulty)
}

/// Whether the lot due at `next` is due `elapsed` seconds in. If so, `next` moves on.
fn due(next: &mut Option<f32>, elapsed: f32, barrage: Barrage, pace: f32) -> bool {
    let Some(at) = next else {
        return false;
    };
    if elapsed < *at {
        return false;
    }
    *at = elapsed + blend(barrage.interval, difficulty(elapsed * pace)) / pace.sqrt();
    true
}

/// Host only: launches the cannonballs and bombs.
pub struct LauncherPlugin;

impl Plugin for LauncherPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            FixedUpdate,
            (
                launch
                    .run_if(resource_exists::<Launcher>)
                    .run_if(has_started),
                clear_spent_hazards,
            )
                .chain()
                .in_set(DodgeSystems::Launch)
                .run_if(is_host)
                .run_if(in_state(PHASE)),
        );
        app.add_systems(OnExit(PHASE), |mut commands: Commands| {
            commands.remove_resource::<Launcher>();
        });
    }
}

pub(super) fn launch(
    timeline: Res<LocalTimeline>,
    fixed: Res<Time<Fixed>>,
    start: Single<&StartTick>,
    mut launcher: ResMut<Launcher>,
    dodgers: Query<&DodgerState>,
    crews: Query<&Cannoneer>,
    mut commands: Commands,
) {
    let now = timeline.tick();
    let elapsed = seconds_since(start.0, now, fixed.timestep());
    let hard = difficulty(elapsed * launcher.pace);
    let pace = launcher.pace;
    let in_ticks = |seconds: f32| {
        now + countdown_ticks(Duration::from_secs_f32(seconds), fixed.timestep()) as i32
    };
    let mut rng = rand::rng();
    let players: Vec<Vec2> = dodgers.iter().map(|state| aim_point(*state)).collect();

    if due(&mut launcher.next_cannons, elapsed, CANNONS, pace) {
        let mut cannons: Vec<u8> = (0..CANNON_COUNT)
            .filter(|cannon| crews.iter().all(|crew| crew.cannon != *cannon))
            .collect();
        for (index, target) in targets(&players, CANNONS, hard, &mut rng)
            .into_iter()
            .enumerate()
        {
            let Some(cannon) = pick_cannon(target, &cannons, &mut rng) else {
                continue;
            };
            cannons.retain(|other| *other != cannon);
            let ball = Cannonball {
                cannon,
                direction: (target - cannon_position(cannon)).to_angle(),
                speed: blend(BALL_SPEED, hard),
                fires_at: in_ticks(blend(CANNONS.warning, hard) + STAGGER * index as f32),
                fired_by: None,
            };
            debug!("Cannon {cannon} aims at {target}: {ball:?}");
            spawn_hazard(&mut commands, ball);
        }
    }
    if due(&mut launcher.next_bombs, elapsed, BOMBS, pace) {
        for (index, target) in targets(&players, BOMBS, hard, &mut rng)
            .into_iter()
            .enumerate()
        {
            let bomb = Bomb {
                target,
                lands_at: in_ticks(blend(BOMBS.warning, hard) + STAGGER * index as f32),
            };
            debug!("A bomb falls on {target}: {bomb:?}");
            spawn_hazard(&mut commands, bomb);
        }
    }
}

/// Host only: put `hazard`, or anything else in the arena that needs nothing more, in play on every
/// peer.
pub fn spawn_hazard(commands: &mut Commands, hazard: impl Component) {
    commands.spawn((
        hazard,
        DespawnOnExit(PHASE),
        Replicate::to_clients(NetworkTarget::All),
    ));
}

/// Where a running dodger is about to be (x, z).
fn aim_point(state: DodgerState) -> Vec2 {
    keep_in_arena(state.ground() + state.velocity.xz() * AIM_AHEAD)
}

/// Where the next lot of `barrage` goes (x, z). The first is aimed at one of `players`, and each
/// of the others at another one or anywhere.
fn targets(players: &[Vec2], barrage: Barrage, difficulty: f32, rng: &mut impl Rng) -> Vec<Vec2> {
    let mut players = players.to_vec();
    players.shuffle(rng);
    let count = blend(barrage.count, difficulty) as usize;
    (0..count)
        .map(|index| {
            players
                .get(index)
                .copied()
                .filter(|_| index == 0 || rng.random_bool(AIMED_CHANCE))
                .unwrap_or_else(|| random_spot(rng))
        })
        .collect()
}

/// Anywhere a dodger can stand (x, z), every bit of the floor as likely.
fn random_spot(rng: &mut impl Rng) -> Vec2 {
    let nearest = (HUB_RADIUS + PLAYER_RADIUS) / ARENA_RADIUS;
    let distance = rng.random_range(nearest * nearest..1.0_f32).sqrt() * ARENA_RADIUS;
    keep_in_arena(Vec2::from_angle(rng.random_range(0.0..TAU)) * distance)
}

/// One of `cannons` far enough from `target` to give time to react, and with nothing in the way.
fn pick_cannon(target: Vec2, cannons: &[u8], rng: &mut impl Rng) -> Option<u8> {
    let able: Vec<u8> = cannons
        .iter()
        .copied()
        .filter(|&cannon| {
            let lane = target - cannon_position(cannon);
            let ball = Cannonball {
                cannon,
                direction: lane.to_angle(),
                speed: 1.0,
                fires_at: Tick(0),
                fired_by: None,
            };
            lane.length() >= CANNON_MIN_RANGE && lane.length() <= ball.lane().ends
        })
        .collect();
    able.choose(rng).copied()
}

/// Host only: take away cannonballs and bombs a while after they're spent.
fn clear_spent_hazards(
    timeline: Res<LocalTimeline>,
    fixed: Res<Time<Fixed>>,
    balls: Query<(Entity, &Cannonball)>,
    bombs: Query<(Entity, &Bomb)>,
    mut commands: Commands,
) {
    let since = |tick: Tick| seconds_since(tick, timeline.tick(), fixed.timestep());
    let balls = balls
        .iter()
        .filter(|(_, ball)| since(ball.fires_at) > ball.lasts() + KEPT_FOR)
        .map(|(entity, _)| entity);
    let bombs = bombs
        .iter()
        .filter(|(_, bomb)| since(bomb.lands_at) > BLAST_TIME + KEPT_FOR)
        .map(|(entity, _)| entity);
    for entity in balls.chain(bombs) {
        commands.entity(entity).despawn();
    }
}

#[cfg(test)]
mod tests {
    use bevy::math::Vec2;

    use super::{Launcher, due, pick_cannon, random_spot, targets};
    use crate::minigames::dodge::config::{
        ARENA_RADIUS, BOMBS, CANNON_COUNT, CANNON_MIN_RANGE, CANNONS, HazardChoice, TIME_LIMIT,
    };
    use crate::minigames::dodge::hazards::cannon_position;
    use crate::minigames::dodge::movement::keep_in_arena;

    #[test]
    fn only_the_picked_hazards_launch() {
        let launches = |hazards| {
            let launcher = Launcher::new(hazards);
            (
                launcher.next_cannons.is_some(),
                launcher.next_bombs.is_some(),
            )
        };
        assert_eq!(launches(HazardChoice::Everything), (true, true));
        assert_eq!(launches(HazardChoice::Lasers), (false, false));
        assert_eq!(launches(HazardChoice::Cannons), (true, false));
        assert_eq!(launches(HazardChoice::Bombs), (false, true));
    }

    /// How many lots of `barrage` come in each half of a round.
    fn lots(hazards: HazardChoice) -> (u32, u32) {
        let mut launcher = Launcher::new(hazards);
        let half = TIME_LIMIT.as_secs_f32() / 2.0;
        let (mut early, mut late) = (0, 0);
        for step in 0..(2.0 * half * 100.0) as u32 {
            let elapsed = step as f32 / 100.0;
            if due(&mut launcher.next_cannons, elapsed, CANNONS, launcher.pace) {
                if elapsed < half {
                    early += 1;
                } else {
                    late += 1;
                }
            }
        }
        (early, late)
    }

    #[test]
    fn cannons_fire_more_often_as_the_round_goes_on() {
        let (early, late) = lots(HazardChoice::Everything);
        assert!(early > 15 && late > early + 10, "{early}, then {late}");
        let (early_alone, _) = lots(HazardChoice::Cannons);
        assert!(early_alone > early + 10, "{early_alone} alone");
        assert_eq!(lots(HazardChoice::Bombs), (0, 0));
    }

    #[test]
    fn the_first_target_is_always_a_player() {
        let players = [Vec2::new(3.0, 1.0), Vec2::new(-4.0, 2.0)];
        let mut rng = rand::rng();
        for _ in 0..100 {
            let easy = targets(&players, BOMBS, 0.0, &mut rng);
            assert_eq!(easy.len(), 1);
            assert!(players.contains(&easy[0]));
            let hard = targets(&players, BOMBS, 1.0, &mut rng);
            assert_eq!(hard.len(), 4);
            assert!(players.contains(&hard[0]));
            // Nobody gets two at once.
            assert!(hard[0] != hard[1]);
        }
        assert_eq!(targets(&[], BOMBS, 0.0, &mut rng).len(), 1);
    }

    #[test]
    fn random_spots_are_on_the_floor() {
        let mut rng = rand::rng();
        for _ in 0..1000 {
            let spot = random_spot(&mut rng);
            assert!(spot.length() < ARENA_RADIUS);
            assert!(spot.distance(keep_in_arena(spot)) < 1e-4);
        }
    }

    #[test]
    fn every_spot_has_a_cannon_that_can_reach_it() {
        let all: Vec<u8> = (0..CANNON_COUNT).collect();
        let mut rng = rand::rng();
        for _ in 0..1000 {
            let target = random_spot(&mut rng);
            let cannon = pick_cannon(target, &all, &mut rng)
                .unwrap_or_else(|| panic!("no cannon for {target}"));
            assert!(cannon_position(cannon).distance(target) >= CANNON_MIN_RANGE);
        }
        assert_eq!(pick_cannon(Vec2::X * 5.0, &[], &mut rng), None);
    }
}
