//! Heart pickups: now and then a heart turns up in one of the spots hardest to reach, and gives a
//! dodger who has lost one a heart back.
//!
//! Those spots are beside the hub, where a laser arm takes longest to pass, and by the rim in front
//! of a cannon, where cannonballs come in. It's always the one furthest from everyone standing. The
//! host decides who gets it: a joiner's own hearts are corrected as it's told.

use bevy::prelude::*;
use lightyear::prelude::*;
use rand::RngExt;
use serde::{Deserialize, Serialize};

use super::config::{
    ARENA_RADIUS, CANNON_COUNT, HEART_LASTS, HEART_RADIUS, HEART_REACH_HEIGHT, HUB_RADIUS,
    PLAYER_RADIUS,
};
use super::dodger::{Dodger, DodgerState, Hearts};
use super::hazards::cannon_position;
use super::launcher::spawn_hazard;
use super::round::{DodgeRules, start_round};
use super::{DodgeSystems, PHASE};
use crate::minigames::countdown::{StartTick, countdown_ticks};
use crate::network::is_host;
use crate::party::PartyStats;

/// How many ticks a heart stays after it's taken, for every peer to hear about it.
const KEPT_AFTER_TAKEN: i32 = 64;

/// A heart to pick up. Spawned by the host and replicated to everyone.
#[derive(Component, Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
pub struct HeartPickup {
    /// Where on the floor it is (x, z).
    pub spot: Vec2,
    /// The tick it's gone on.
    pub gone_at: Tick,
    pub taken_by: Option<PeerId>,
}

impl HeartPickup {
    /// Whether it's there to take on `tick`.
    pub fn is_there(self, tick: Tick) -> bool {
        self.taken_by.is_none() && tick < self.gone_at
    }

    /// Whether a dodger with its feet at `feet` touches it.
    fn touches(self, feet: Vec3) -> bool {
        feet.xz().distance(self.spot) < HEART_RADIUS + PLAYER_RADIUS && feet.y < HEART_REACH_HEIGHT
    }
}

/// Local only: triggered on every peer as a dodger takes a [`HeartPickup`].
#[derive(Event, Debug, Clone, Copy, PartialEq)]
pub struct HeartTaken {
    pub owner: PeerId,
    /// Where it was (x, z).
    pub spot: Vec2,
}

/// Local only: on a [`HeartPickup`] that [`HeartTaken`] was triggered for.
#[derive(Component)]
struct Noticed;

/// Host only: the tick the next heart may turn up on. Exists while playing.
#[derive(Resource, Debug, Clone, Copy, PartialEq, Eq)]
struct NextHeart(Tick);

/// Puts hearts in the arena and gives them to dodgers.
pub struct HeartPickupsPlugin;

impl Plugin for HeartPickupsPlugin {
    fn build(&self, app: &mut App) {
        app.component::<HeartPickup>().replicate();
        app.add_systems(
            OnEnter(PHASE),
            // The round's entity says when it starts.
            plan_first_heart.after(start_round).run_if(is_host),
        );
        app.add_systems(OnExit(PHASE), |mut commands: Commands| {
            commands.remove_resource::<NextHeart>();
        });
        app.add_systems(
            FixedUpdate,
            (place_hearts, take_hearts)
                .chain()
                .in_set(DodgeSystems::Pickups)
                .run_if(is_host)
                .run_if(resource_exists::<NextHeart>)
                .run_if(in_state(PHASE)),
        );
        app.add_systems(Update, notice_taken_hearts.run_if(in_state(PHASE)));
    }
}

fn plan_first_heart(
    start: Single<&StartTick>,
    rules: Res<DodgeRules>,
    fixed: Res<Time<Fixed>>,
    mut commands: Commands,
) {
    let wait = countdown_ticks(rules.heart_first_delay, fixed.timestep());
    commands.insert_resource(NextHeart(start.0 + wait as i32));
}

/// Host only: take away hearts nobody took in time, and put a new one in the arena when it's due.
/// While nobody has lost any there's no use for one, so it's skipped.
fn place_hearts(
    timeline: Res<LocalTimeline>,
    fixed: Res<Time<Fixed>>,
    rules: Res<DodgeRules>,
    mut next: ResMut<NextHeart>,
    hearts: Query<(Entity, &HeartPickup)>,
    dodgers: Query<(&DodgerState, &Hearts)>,
    mut commands: Commands,
) {
    let tick = timeline.tick();
    for (entity, heart) in &hearts {
        if tick >= heart.gone_at {
            commands.entity(entity).despawn();
        }
    }
    if tick < next.0 {
        return;
    }
    let lasts = countdown_ticks(HEART_LASTS, fixed.timestep()) as i32;
    let wait = countdown_ticks(rules.heart_interval, fixed.timestep()) as i32;
    next.0 = tick + wait;
    if !dodgers.iter().any(|(_, hearts)| hearts.is_missing_any()) {
        return;
    }
    let standing: Vec<Vec2> = dodgers.iter().map(|(state, _)| state.ground()).collect();
    let spots = if rand::rng().random_bool(0.5) {
        beside_hub()
    } else {
        by_the_rim()
    };
    let Some(spot) = furthest_from(&standing, &spots) else {
        return;
    };
    debug!("A heart turns up at {spot}");
    next.0 = tick + lasts + wait;
    let heart = HeartPickup {
        spot,
        gone_at: tick + lasts,
        taken_by: None,
    };
    spawn_hazard(&mut commands, heart);
}

/// Spots right beside the hub, all the way round it.
fn beside_hub() -> [Vec2; CANNON_COUNT as usize] {
    by_the_rim().map(|spot| spot.normalize() * (HUB_RADIUS + PLAYER_RADIUS + 0.2))
}

/// The spots by the rim in front of each cannon.
fn by_the_rim() -> [Vec2; CANNON_COUNT as usize] {
    std::array::from_fn(|cannon| {
        cannon_position(cannon as u8).normalize() * (ARENA_RADIUS - PLAYER_RADIUS)
    })
}

/// Whichever of `spots` is furthest from the nearest of `players`.
fn furthest_from(players: &[Vec2], spots: &[Vec2]) -> Option<Vec2> {
    let room = |spot: &Vec2| {
        players
            .iter()
            .map(|player| player.distance_squared(*spot))
            .fold(f32::MAX, f32::min)
    };
    spots
        .iter()
        .copied()
        .max_by(|a, b| room(a).total_cmp(&room(b)))
}

/// Host only: give each heart to the nearest dodger touching it who has lost one.
fn take_hearts(
    timeline: Res<LocalTimeline>,
    mut hearts: Query<&mut HeartPickup>,
    mut dodgers: Query<(&Dodger, &DodgerState, &mut Hearts)>,
    mut stats: Option<ResMut<PartyStats>>,
) {
    let tick = timeline.tick();
    for mut heart in &mut hearts {
        if !heart.is_there(tick) {
            continue;
        }
        let gap = |state: &DodgerState| state.ground().distance_squared(heart.spot);
        let taker = dodgers
            .iter_mut()
            .filter(|(_, state, hearts)| hearts.is_missing_any() && heart.touches(state.position))
            .min_by(|(a, a_state, _), (b, b_state, _)| {
                gap(a_state)
                    .total_cmp(&gap(b_state))
                    .then_with(|| a.owner.cmp(&b.owner))
            });
        let Some((dodger, _, mut left)) = taker else {
            continue;
        };
        left.left += 1;
        heart.taken_by = Some(dodger.owner);
        heart.gone_at = tick + KEPT_AFTER_TAKEN;
        if let Some(stats) = stats.as_deref_mut() {
            stats.record_pickup(dodger.owner);
        }
    }
}

/// Hearts someone took that [`HeartTaken`] wasn't triggered for yet.
type NewlyChangedHearts<'w, 's> =
    Query<'w, 's, (Entity, &'static HeartPickup), (Changed<HeartPickup>, Without<Noticed>)>;

/// Trigger [`HeartTaken`] once for every heart taken. The host learns of it here too, so every peer
/// logs it the same way.
fn notice_taken_hearts(
    hearts: NewlyChangedHearts,
    dodgers: Query<&Dodger>,
    mut commands: Commands,
) {
    for (entity, heart) in &hearts {
        let Some(owner) = heart.taken_by else {
            continue;
        };
        let name = dodgers
            .iter()
            .find(|dodger| dodger.owner == owner)
            .map_or("Someone", |dodger| dodger.name.as_str());
        debug!("{name} ({owner:?}) got a heart back at {}", heart.spot);
        commands.entity(entity).insert(Noticed);
        commands.trigger(HeartTaken {
            owner,
            spot: heart.spot,
        });
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use bevy::prelude::*;
    use lightyear::prelude::{LocalTimeline, PeerId, Tick};

    use super::{
        HeartPickup, HeartTaken, NextHeart, beside_hub, by_the_rim, furthest_from,
        notice_taken_hearts, place_hearts, take_hearts,
    };
    use crate::minigames::dodge::config::HEART_LASTS;
    use crate::minigames::dodge::dodger::{Dodger, DodgerState, Hearts};
    use crate::minigames::dodge::movement::keep_in_arena;
    use crate::minigames::dodge::round::DodgeRules;

    #[derive(Resource, Default)]
    struct Taken(Vec<HeartTaken>);

    /// A host on tick 0, with 100 ticks a second and a heart due right away.
    fn host() -> World {
        let mut world = World::new();
        world.init_resource::<LocalTimeline>();
        world.insert_resource(Time::<Fixed>::from_duration(Duration::from_millis(10)));
        world.init_resource::<DodgeRules>();
        world.insert_resource(NextHeart(Tick(0)));
        world.init_resource::<Taken>();
        world.add_observer(|on: On<HeartTaken>, mut taken: ResMut<Taken>| {
            taken.0.push(*on.event());
        });
        world
    }

    fn dodger(world: &mut World, id: u64, at: Vec2, left: u32) -> Entity {
        let hearts = Hearts {
            left,
            ..Hearts::full(3)
        };
        world
            .spawn((
                Dodger {
                    owner: PeerId::Netcode(id),
                    name: format!("P{id}"),
                    color: 0,
                },
                DodgerState::standing_at(at),
                hearts,
            ))
            .id()
    }

    fn step(world: &mut World) {
        world.run_system_cached(place_hearts).unwrap();
        world.run_system_cached(take_hearts).unwrap();
        world.run_system_cached(notice_taken_hearts).unwrap();
        world.flush();
        world.resource_mut::<LocalTimeline>().apply_delta(1);
    }

    fn hearts(world: &mut World) -> Vec<HeartPickup> {
        world.query::<&HeartPickup>().iter(world).copied().collect()
    }

    #[test]
    fn hearts_turn_up_where_a_dodger_can_stand_far_from_everyone() {
        for spots in [beside_hub(), by_the_rim()] {
            for spot in spots {
                assert!(keep_in_arena(spot).distance(spot) < 1e-4, "{spot}");
            }
            let player = spots[2] * 1.1;
            assert_eq!(furthest_from(&[player], &spots), Some(spots[6]));
            // Not beside another player instead.
            let spot = furthest_from(&[player, spots[6]], &spots).unwrap();
            assert!(spot == spots[0] || spot == spots[4], "{spot}");
        }
    }

    #[test]
    fn a_heart_comes_only_once_someone_has_lost_one_and_goes_if_nobody_takes_it() {
        let mut world = host();
        let ada = dodger(&mut world, 1, Vec2::new(0.0, 5.0), 3);
        step(&mut world);
        assert!(hearts(&mut world).is_empty(), "nobody needs one");

        world.get_mut::<Hearts>(ada).unwrap().left = 2;
        step(&mut world);
        assert!(hearts(&mut world).is_empty(), "not just as they lose it");
        let next = world.resource::<NextHeart>().0 - Tick(0);
        world.resource_mut::<LocalTimeline>().apply_delta(next);
        step(&mut world);
        assert_eq!(hearts(&mut world).len(), 1);
        for _ in 0..HEART_LASTS.as_millis() / 10 {
            step(&mut world);
        }
        assert!(hearts(&mut world).is_empty(), "gone");
        assert!(world.resource::<Taken>().0.is_empty());
    }

    #[test]
    fn the_nearest_dodger_who_has_lost_a_heart_gets_one_back() {
        let mut world = host();
        world.resource_mut::<NextHeart>().0 = Tick(100_000);
        let spot = Vec2::new(5.0, 0.0);
        let full = dodger(&mut world, 1, spot, 3);
        let near = dodger(&mut world, 2, spot + Vec2::X * 0.4, 1);
        let nearer = dodger(&mut world, 3, spot + Vec2::X * 0.3, 1);
        let jumping = dodger(&mut world, 4, spot, 1);
        world.get_mut::<DodgerState>(jumping).unwrap().position.y = 1.4;
        world.spawn(HeartPickup {
            spot,
            gone_at: Tick(1000),
            taken_by: None,
        });
        for _ in 0..3 {
            step(&mut world);
        }
        let left = |dodger| world.get::<Hearts>(dodger).unwrap().left;
        assert_eq!([full, near, nearer, jumping].map(left), [3, 1, 2, 1]);
        let owner = PeerId::Netcode(3);
        assert_eq!(
            world.resource::<Taken>().0,
            [HeartTaken { owner, spot }],
            "just once"
        );
    }
}
