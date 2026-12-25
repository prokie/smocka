//! Weapon pads: the spots worth fighting over in each arena
//! ([`weapon_pads`](super::arena::ArenaLayout::weapon_pads)), where a better gun turns up every
//! now and then.
//!
//! The guns are Shootout's timed buffs ([`BuffKind`]): a fan of three paint balls, or twice as many
//! shots. Whoever stands on a stocked pad first has its weapon for [`WEAPON_DURATION`], or until
//! they're knocked out. The host decides who gets it. A pad and a held weapon both say which tick
//! they change on, so nothing is sent while they wait, and a joiner predicting its own shots stops
//! firing the special ones on the same tick as the host does.

use avian3d::prelude::Position;
use bevy::prelude::*;
use lightyear::prelude::*;
use rand::seq::IndexedRandom;
use serde::{Deserialize, Serialize};

use super::arena::ArenaId;
use super::body::{Health, Shooter};
use super::config::{
    PLAYER_HEIGHT, PLAYER_RADIUS, WEAPON_DURATION, WEAPON_PAD_RADIUS, WEAPON_REACH_HEIGHT,
};
use super::round::{Shooter3dRules, start_round};
use super::{PHASE, Shooter3dSystems};
use crate::minigames::countdown::{StartTick, countdown_ticks};
use crate::minigames::shootout::pickups::{ActiveBuff, BuffKind};
use crate::network::is_host;
use crate::party::PartyStats;

/// A spot where weapons turn up. Spawned by the host, one for each of the arena's, and replicated
/// to everyone.
#[derive(Component, Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
pub struct WeaponPad {
    /// The middle of it, on the ground.
    pub position: Vec3,
    pub stock: Stock,
}

/// What's on a [`WeaponPad`].
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stock {
    /// A weapon, for whoever gets there first.
    Ready(BuffKind),
    /// Nothing since tick `since`. The next weapon comes on tick `until`.
    Empty { since: Tick, until: Tick },
}

impl Stock {
    /// How far along the next weapon is on `tick`, from 0 to 1. A weapon that's there is all the
    /// way.
    pub fn progress(self, tick: Tick) -> f32 {
        match self {
            Stock::Ready(_) => 1.0,
            Stock::Empty { since, until } => {
                let wait = (until - since).max(1) as f32;
                ((tick - since) as f32 / wait).clamp(0.0, 1.0)
            }
        }
    }
}

impl WeaponPad {
    /// Whether a player with the middle of their capsule at `body_center` stands on it, or jumps
    /// just over it. Not from underneath, as under the bridge.
    pub fn reached_from(&self, body_center: Vec3) -> bool {
        let feet = body_center - Vec3::Y * (PLAYER_HEIGHT * 0.5);
        let gap = feet - self.position;
        gap.xz().length() < WEAPON_PAD_RADIUS + PLAYER_RADIUS && gap.y.abs() < WEAPON_REACH_HEIGHT
    }
}

/// The weapon a shooter got from a [`WeaponPad`], if any. The host decides on it and replicates it
/// to everyone. It's never predicted: the shots are (see [`shots`](super::shots)).
#[derive(Component, Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct HeldWeapon(pub Option<ActiveBuff>);

impl HeldWeapon {
    /// The weapon in hand on `tick`, or `None` with just the ordinary gun.
    pub fn on(self, tick: Tick) -> Option<BuffKind> {
        self.0.and_then(|weapon| weapon.on(tick))
    }
}

/// Local only: triggered on every peer when it sees `owner` pick `weapon` up.
#[derive(Event, Debug, Clone, Copy, PartialEq, Eq)]
pub struct WeaponPickedUp {
    pub owner: PeerId,
    pub weapon: BuffKind,
}

/// Local only: the weapon this peer last saw a shooter hold, to notice a new one.
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
struct SeenWeapon(Option<ActiveBuff>);

/// Registers [`WeaponPad`] and [`HeldWeapon`], stocks the pads and hands the weapons out on the
/// host, and announces them on every peer.
pub struct PickupsPlugin;

impl Plugin for PickupsPlugin {
    fn build(&self, app: &mut App) {
        app.component::<WeaponPad>().replicate();
        app.component::<HeldWeapon>().replicate();

        app.add_systems(
            OnEnter(PHASE),
            // The round entity says which arena it is, and when it starts.
            spawn_pads.after(start_round).run_if(is_host),
        );
        app.add_systems(
            FixedUpdate,
            (
                (restock_pads, take_weapons)
                    .chain()
                    .in_set(Shooter3dSystems::Pickups),
                drop_weapons.in_set(Shooter3dSystems::Respawn),
            )
                .run_if(is_host),
        );
        app.add_systems(Update, announce_weapons.run_if(in_state(PHASE)));
    }
}

/// Host only: an empty pad on each of the arena's spots, with the first weapons on their way.
fn spawn_pads(
    round: Single<(&StartTick, &ArenaId)>,
    rules: Res<Shooter3dRules>,
    fixed: Res<Time<Fixed>>,
    mut commands: Commands,
) {
    let (start, arena) = *round;
    let first = countdown_ticks(rules.weapon_first_delay, fixed.timestep());
    for &position in arena.layout().weapon_pads {
        commands.spawn((
            WeaponPad {
                position,
                stock: Stock::Empty {
                    since: start.0,
                    until: start.0 + first as i32,
                },
            },
            DespawnOnExit(PHASE),
            Replicate::to_clients(NetworkTarget::All),
        ));
    }
}

/// Host only: put a new weapon on each pad that has been empty for long enough.
fn restock_pads(timeline: Res<LocalTimeline>, mut pads: Query<&mut WeaponPad>) {
    let tick = timeline.tick();
    for mut pad in &mut pads {
        if let Stock::Empty { until, .. } = pad.stock
            && tick >= until
            && let Some(&weapon) = BuffKind::ALL.choose(&mut rand::rng())
        {
            debug!("{} turned up at {}", weapon.name(), pad.position);
            pad.stock = Stock::Ready(weapon);
        }
    }
}

/// Host only: give each weapon to the nearest player on its pad, in place of any they have.
fn take_weapons(
    timeline: Res<LocalTimeline>,
    fixed: Res<Time<Fixed>>,
    rules: Res<Shooter3dRules>,
    mut stats: Option<ResMut<PartyStats>>,
    mut pads: Query<&mut WeaponPad>,
    mut shooters: Query<(&Shooter, &Position, &Health, &mut HeldWeapon)>,
) {
    let tick = timeline.tick();
    let ticks = |duration| countdown_ticks(duration, fixed.timestep()) as i32;
    for mut pad in &mut pads {
        let Stock::Ready(kind) = pad.stock else {
            continue;
        };
        let taker = shooters
            .iter_mut()
            .filter(|(_, at, health, _)| health.is_alive() && pad.reached_from(at.0))
            .min_by(|(a, a_at, ..), (b, b_at, ..)| {
                let gap = |at: &Position| at.0.distance_squared(pad.position);
                gap(a_at)
                    .total_cmp(&gap(b_at))
                    .then_with(|| a.owner.cmp(&b.owner))
            });
        let Some((shooter, _, _, mut held)) = taker else {
            continue;
        };
        held.0 = Some(ActiveBuff {
            kind,
            until: tick + ticks(WEAPON_DURATION),
        });
        pad.stock = Stock::Empty {
            since: tick,
            until: tick + ticks(rules.weapon_restock_delay),
        };
        if let Some(stats) = stats.as_deref_mut() {
            stats.record_pickup(shooter.owner);
        }
    }
}

/// Host only: a knocked-out player comes back with just the ordinary gun.
fn drop_weapons(mut shooters: Query<(&Health, &mut HeldWeapon)>) {
    for (health, mut held) in &mut shooters {
        if !health.is_alive() {
            held.set_if_neq(HeldWeapon::default());
        }
    }
}

type WeaponHolders<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static Shooter,
        &'static HeldWeapon,
        Option<&'static mut SeenWeapon>,
    ),
    Changed<HeldWeapon>,
>;

/// Trigger [`WeaponPickedUp`] on every peer as players get weapons. What a peer sees them hold as
/// it joins isn't new.
fn announce_weapons(mut holders: WeaponHolders, mut commands: Commands) {
    for (entity, shooter, held, seen) in &mut holders {
        let Some(mut seen) = seen else {
            commands.entity(entity).insert(SeenWeapon(held.0));
            continue;
        };
        if let Some(weapon) = held.0
            && seen.0 != held.0
        {
            debug!(
                "{} ({:?}) picked up {}, until tick {}",
                shooter.name,
                shooter.owner,
                weapon.kind.name(),
                weapon.until.0
            );
            commands.trigger(WeaponPickedUp {
                owner: shooter.owner,
                weapon: weapon.kind,
            });
        }
        seen.0 = held.0;
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use avian3d::prelude::Position;
    use bevy::prelude::*;
    use lightyear::prelude::{LocalTimeline, PeerId, Tick};

    use super::{
        HeldWeapon, Stock, WeaponPad, WeaponPickedUp, announce_weapons, drop_weapons, restock_pads,
        take_weapons,
    };
    use crate::minigames::shooter3d::body::{Health, Shooter, body_center_from_feet};
    use crate::minigames::shooter3d::config::{MAX_HEALTH, WEAPON_DURATION};
    use crate::minigames::shooter3d::round::Shooter3dRules;
    use crate::minigames::shootout::pickups::{ActiveBuff, BuffKind};

    /// On the deck of the bridge.
    const PAD: Vec3 = Vec3::new(0.0, 2.4, 0.0);
    const READY: Stock = Stock::Ready(BuffKind::Spread);

    #[derive(Resource, Default)]
    struct PickedUp(Vec<WeaponPickedUp>);

    /// A host on tick 0, with 100 ticks a second.
    fn host() -> World {
        let mut world = World::new();
        world.init_resource::<LocalTimeline>();
        world.init_resource::<Shooter3dRules>();
        world.insert_resource(Time::<Fixed>::from_duration(Duration::from_millis(10)));
        world.init_resource::<PickedUp>();
        world.add_observer(|on: On<WeaponPickedUp>, mut seen: ResMut<PickedUp>| {
            seen.0.push(*on.event());
        });
        world
    }

    fn pad(world: &mut World, stock: Stock) -> Entity {
        let position = PAD;
        world.spawn(WeaponPad { position, stock }).id()
    }

    fn shooter(world: &mut World, id: u64, feet: Vec3) -> Entity {
        world
            .spawn((
                Shooter {
                    owner: PeerId::Netcode(id),
                    name: format!("P{id}"),
                    color: 0,
                    team: None,
                },
                Position(body_center_from_feet(feet)),
                Health::full(MAX_HEALTH),
                HeldWeapon::default(),
            ))
            .id()
    }

    fn held(world: &World, shooter: Entity) -> Option<ActiveBuff> {
        world.get::<HeldWeapon>(shooter).unwrap().0
    }

    fn take(world: &mut World) {
        world.run_system_cached(take_weapons).unwrap();
        world.run_system_cached(announce_weapons).unwrap();
        world.flush();
    }

    #[test]
    fn a_pad_is_reached_by_standing_on_it_but_not_from_under_the_bridge() {
        let pad = WeaponPad {
            position: PAD,
            stock: READY,
        };
        let from = |feet: Vec3| pad.reached_from(body_center_from_feet(feet));
        assert!(from(PAD));
        assert!(from(PAD + Vec3::new(0.5, 0.0, 0.5)));
        assert!(from(PAD + Vec3::Y * 0.8), "hopping over it");
        assert!(!from(PAD + Vec3::X * 1.5));
        assert!(!from(PAD.with_y(0.0)), "under it");
    }

    #[test]
    fn the_nearest_player_up_takes_the_weapon_and_the_pad_is_empty_for_a_while() {
        let mut world = host();
        let pad = pad(&mut world, READY);
        let near = shooter(&mut world, 1, PAD + Vec3::X * 0.3);
        let nearer = shooter(&mut world, 2, PAD + Vec3::X * 0.2);
        let down = shooter(&mut world, 3, PAD);
        world.get_mut::<Health>(down).unwrap().remaining = 0;
        take(&mut world);

        assert_eq!(held(&world, near), None);
        assert_eq!(held(&world, down), None);
        let weapon = held(&world, nearer).expect("the nearest one up has it");
        assert_eq!(weapon.kind, BuffKind::Spread);
        assert_eq!(
            weapon.until,
            Tick(0) + (WEAPON_DURATION.as_millis() / 10) as i32
        );
        assert_eq!(weapon.on(weapon.until - 1), Some(BuffKind::Spread));
        assert_eq!(weapon.on(weapon.until), None);

        // There's nothing there until the next one comes.
        let Stock::Empty { until, .. } = world.get::<WeaponPad>(pad).unwrap().stock else {
            panic!("still there");
        };
        world.run_system_cached(restock_pads).unwrap();
        take(&mut world);
        assert_eq!(held(&world, near), None);
        let wait = until - Tick(0);
        world.resource_mut::<LocalTimeline>().apply_delta(wait);
        world.run_system_cached(restock_pads).unwrap();
        let stock = world.get::<WeaponPad>(pad).unwrap().stock;
        assert!(matches!(stock, Stock::Ready(_)), "{stock:?}");
    }

    #[test]
    fn picking_up_is_announced_once_and_again_for_the_next_one() {
        let mut world = host();
        let ada = shooter(&mut world, 1, PAD);
        // Seen without one first.
        take(&mut world);
        assert!(world.resource::<PickedUp>().0.is_empty());

        for count in 1..=2 {
            pad(&mut world, READY);
            world.resource_mut::<LocalTimeline>().apply_delta(5);
            for _ in 0..2 {
                take(&mut world);
                let seen = &world.resource::<PickedUp>().0;
                assert_eq!(seen.len(), count);
                assert_eq!(seen[count - 1].owner, PeerId::Netcode(1));
            }
        }

        // Knocked out, it's gone, which isn't picking one up.
        world.get_mut::<Health>(ada).unwrap().remaining = 0;
        world.run_system_cached(drop_weapons).unwrap();
        take(&mut world);
        assert_eq!(held(&world, ada), None);
        assert_eq!(world.resource::<PickedUp>().0.len(), 2);
    }

    #[test]
    fn a_pad_fills_up_until_its_next_weapon() {
        let empty = Stock::Empty {
            since: Tick(100),
            until: Tick(200),
        };
        // Before the round starts there's nothing coming yet.
        assert!(empty.progress(Tick(40)) <= 0.0);
        assert!((empty.progress(Tick(150)) - 0.5).abs() < 1e-5);
        assert!(empty.progress(Tick(230)) >= 1.0);
        assert!(READY.progress(Tick(0)) >= 1.0);
    }
}
