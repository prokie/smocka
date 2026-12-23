//! Weapon and shield racks placed around each arena. Fighters press Interact near a stocked rack
//! to swap weapons or equip a fresh shield; emptied racks restock after a delay.

use std::time::Duration;

use avian3d::prelude::Position;
use bevy::prelude::*;
use lightyear::prelude::input::native::ActionState;
use lightyear::prelude::{server::ClientOf, *};
use serde::{Deserialize, Serialize};

use super::arena::{ArenaId, PickupOffer};
use super::body::{Fighter, FighterState, Gear, Health, PrevInteract};
use super::combat::MeleeChannel;
use super::config::{PICKUP_CLOSE_RANGE, PICKUP_RANGE};
use super::loadout::WeaponKind;
use super::melee_input::MeleeInput;
use super::round::{MeleeRules, start_round};
use super::{MeleeSystems, PHASE};
use crate::network::is_host;
use crate::party::PartyStats;

/// Replicated weapon or shield rack entity in the arena.
#[derive(Component, Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
pub struct WeaponRack {
    pub spot_index: u8,
    pub position: Vec3,
    pub item: Option<PickupOffer>,
}

/// Host-only timer tracking when an emptied rack restocks.
#[derive(Component, Debug)]
struct RackRespawn {
    default_item: PickupOffer,
    remaining: Option<Duration>,
}

/// Host-to-client message when a fighter picks up an item from a rack.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
pub struct PickupTaken {
    pub fighter: PeerId,
    pub position: Vec3,
    pub item: PickupOffer,
}

/// Local event fired on host and joiners when a weapon or shield is picked up.
#[derive(Event, Debug, Clone, Copy, PartialEq)]
pub struct LocalPickupTaken(pub PickupTaken);

/// Registers [`WeaponRack`] replication, spawning, pickup handling and restock timers.
pub struct PickupsPlugin;

impl Plugin for PickupsPlugin {
    fn build(&self, app: &mut App) {
        app.component::<WeaponRack>().replicate();
        app.register_message::<PickupTaken>()
            .add_direction(NetworkDirection::ServerToClient);
        app.add_systems(
            OnEnter(PHASE),
            spawn_racks.after(start_round).run_if(is_host),
        );
        app.add_systems(
            FixedUpdate,
            (handle_pickups, restock_racks)
                .chain()
                .in_set(MeleeSystems::Pickups)
                .run_if(in_state(PHASE))
                .run_if(is_host),
        );
        app.add_systems(
            Update,
            receive_pickups.run_if(in_state(PHASE)).run_if(not(is_host)),
        );
    }
}

fn spawn_racks(arena: Single<&ArenaId>, mut commands: Commands) {
    for (index, &(position, offer)) in arena.layout().pickup_spots.iter().enumerate() {
        commands.spawn((
            WeaponRack {
                spot_index: index as u8,
                position,
                item: Some(offer),
            },
            RackRespawn {
                default_item: offer,
                remaining: None,
            },
            DespawnOnExit(PHASE),
            Replicate::to_clients(NetworkTarget::All),
        ));
    }
}

/// Apply `offer` to `gear`, enforcing two-handed weapon / shield compatibility.
pub fn equip_offer(gear: &mut Gear, offer: PickupOffer) {
    match offer {
        PickupOffer::Weapon(weapon) => {
            gear.weapon = weapon;
            if weapon.is_two_handed() {
                gear.shield = None;
                gear.shield_hp = 0;
                gear.shield_max_hp = 0;
            }
            gear.speed_mult = if weapon == WeaponKind::BattleAxe {
                1.06
            } else {
                1.0
            };
        }
        PickupOffer::Shield(shield) => {
            if gear.weapon.is_two_handed() {
                gear.weapon = WeaponKind::Longsword;
                gear.speed_mult = 1.0;
            }
            gear.shield = Some(shield);
            gear.shield_hp = shield.max_hp();
            gear.shield_max_hp = shield.max_hp();
        }
    }
}

/// Find the best stocked rack a fighter at `(pos, yaw)` can interact with.
pub fn find_nearby_rack<'a>(
    pos: Vec3,
    yaw: f32,
    racks: impl Iterator<Item = (Entity, &'a WeaponRack)>,
) -> Option<(Entity, Vec3, PickupOffer)> {
    let forward = Vec3::new(-yaw.sin(), 0.0, -yaw.cos());
    racks
        .filter_map(|(entity, rack)| {
            let item = rack.item?;
            let to_rack = (rack.position - pos).with_y(0.0);
            let y_diff = (rack.position.y + 0.9 - pos.y).abs();
            let dist = to_rack.length();
            if dist > PICKUP_RANGE || y_diff > 1.8 {
                return None;
            }
            let facing = if dist <= PICKUP_CLOSE_RANGE || dist < 1e-4 {
                true
            } else {
                forward.dot(to_rack / dist) >= 0.25
            };
            facing.then_some((dist, entity, rack.position, item))
        })
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .map(|(_, entity, rack_pos, item)| (entity, rack_pos, item))
}

type PickupFighterRow<'w> = (
    &'w Fighter,
    &'w Health,
    &'w Position,
    &'w FighterState,
    &'w mut Gear,
    &'w mut PrevInteract,
    &'w ActionState<MeleeInput>,
);

#[allow(clippy::too_many_arguments)]
fn handle_pickups(
    rules: Res<MeleeRules>,
    mut fighters: Query<PickupFighterRow>,
    mut racks: Query<(Entity, &mut WeaponRack, &mut RackRespawn)>,
    mut senders: Query<&mut MessageSender<PickupTaken>, With<ClientOf>>,
    mut party_stats: Option<ResMut<PartyStats>>,
    mut commands: Commands,
) {
    for (fighter, health, pos, state, mut gear, mut prev, action) in &mut fighters {
        let pressed = action.0.interact;
        let just_pressed = pressed && !prev.0;
        prev.0 = pressed;
        if !health.is_alive() || !just_pressed {
            continue;
        }
        let Some((rack_entity, rack_pos, offer)) =
            find_nearby_rack(pos.0, state.yaw, racks.iter().map(|(e, r, _)| (e, r)))
        else {
            continue;
        };
        if let Ok((_, mut rack, mut respawn)) = racks.get_mut(rack_entity) {
            rack.item = None;
            respawn.remaining = Some(rules.pickup_respawn);
            equip_offer(&mut gear, offer);
            if let Some(stats) = party_stats.as_mut() {
                stats.record_pickup(fighter.owner);
            }
            debug!(
                "{} ({:?}) picked up {} from rack {}",
                fighter.name,
                fighter.owner,
                offer.name(),
                rack.spot_index
            );
            let msg = PickupTaken {
                fighter: fighter.owner,
                position: rack_pos + Vec3::Y * 0.9,
                item: offer,
            };
            commands.trigger(LocalPickupTaken(msg));
            for mut sender in &mut senders {
                sender.send::<MeleeChannel>(msg);
            }
        }
    }
}

fn restock_racks(time: Res<Time<Fixed>>, mut racks: Query<(&mut WeaponRack, &mut RackRespawn)>) {
    let dt = time.delta();
    for (mut rack, mut respawn) in &mut racks {
        if let Some(rem) = &mut respawn.remaining {
            *rem = rem.saturating_sub(dt);
            if rem.is_zero() {
                rack.item = Some(respawn.default_item);
                respawn.remaining = None;
                debug!(
                    "Weapon rack {} restocked {}",
                    rack.spot_index,
                    respawn.default_item.name()
                );
            }
        }
    }
}

fn receive_pickups(
    mut receivers: Query<&mut MessageReceiver<PickupTaken>, (With<Client>, Without<LinkOf>)>,
    mut commands: Commands,
) {
    for mut receiver in &mut receivers {
        for msg in receiver.receive() {
            commands.trigger(LocalPickupTaken(msg));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::equip_offer;
    use crate::minigames::melee::arena::PickupOffer;
    use crate::minigames::melee::body::Gear;
    use crate::minigames::melee::loadout::{Loadout, ShieldKind, WeaponKind};

    #[test]
    fn picking_two_handed_weapon_drops_shield_and_picking_shield_gives_longsword() {
        let mut gear = Gear::from_loadout(Loadout::Knight);
        assert_eq!(gear.shield, Some(ShieldKind::Heater));

        equip_offer(&mut gear, PickupOffer::Weapon(WeaponKind::Greatsword));
        assert_eq!(gear.weapon, WeaponKind::Greatsword);
        assert_eq!(gear.shield, None);
        assert_eq!(gear.shield_hp, 0);

        equip_offer(&mut gear, PickupOffer::Shield(ShieldKind::Tower));
        assert_eq!(gear.weapon, WeaponKind::Longsword);
        assert_eq!(gear.shield, Some(ShieldKind::Tower));
        assert_eq!(gear.shield_hp, ShieldKind::Tower.max_hp());
    }
}
