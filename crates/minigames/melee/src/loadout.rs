//! Medieval Melee modes, weapons, shields, starting loadouts and replicated setup-screen picks.

use bevy::prelude::*;
use lightyear::prelude::{server::ClientOf, *};
use serde::{Deserialize, Serialize};

pub use smocka_shared::minigames::teams::{Team, TeamPick, assign_teams};
use smocka_shared::network::is_host;
use smocka_shared::players::{Player, ProfileChannel, give_new_players};

/// Whether a Medieval Melee round is free-for-all or Blue team versus Red team.
pub type MeleeMode = smocka_shared::minigames::teams::TeamMode;

/// Combat parameters for one [`WeaponKind`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WeaponStats {
    pub damage: u32,
    pub reach: f32,
    pub windup_secs: f32,
    pub active_secs: f32,
    pub recovery_secs: f32,
    pub cone_half_angle_deg: f32,
    pub knockback: f32,
    pub shield_damage: u32,
    pub two_handed: bool,
    pub stamina_cost: u16,
    pub lunge_speed: f32,
}

impl WeaponStats {
    /// Total duration of one swing cycle in seconds.
    pub fn total_secs(self) -> f32 {
        self.windup_secs + self.active_secs + self.recovery_secs
    }
}

/// Every medieval weapon a fighter can wield.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum WeaponKind {
    #[default]
    Longsword,
    BattleAxe,
    Spear,
    Mace,
    Greatsword,
    Halberd,
}

impl WeaponKind {
    /// Display name for the HUD and pickup prompts.
    pub const fn name(self) -> &'static str {
        match self {
            Self::Longsword => "Longsword",
            Self::BattleAxe => "Battle Axe",
            Self::Spear => "Spear",
            Self::Mace => "Mace",
            Self::Greatsword => "Greatsword",
            Self::Halberd => "Halberd",
        }
    }

    /// Whether this weapon requires both hands (unequips any shield).
    pub const fn is_two_handed(self) -> bool {
        self.stats().two_handed
    }

    /// Balance statistics for this weapon.
    pub const fn stats(self) -> WeaponStats {
        match self {
            Self::Longsword => WeaponStats {
                damage: 28,
                reach: 2.35,
                windup_secs: 0.22,
                active_secs: 0.14,
                recovery_secs: 0.26,
                cone_half_angle_deg: 32.0,
                knockback: 4.0,
                shield_damage: 24,
                two_handed: false,
                stamina_cost: 220,
                lunge_speed: 3.4,
            },
            Self::BattleAxe => WeaponStats {
                damage: 40,
                reach: 2.25,
                windup_secs: 0.32,
                active_secs: 0.16,
                recovery_secs: 0.36,
                cone_half_angle_deg: 34.0,
                knockback: 5.5,
                shield_damage: 48,
                two_handed: true,
                stamina_cost: 320,
                lunge_speed: 3.6,
            },
            Self::Spear => WeaponStats {
                damage: 24,
                reach: 3.15,
                windup_secs: 0.24,
                active_secs: 0.14,
                recovery_secs: 0.28,
                cone_half_angle_deg: 18.0,
                knockback: 4.6,
                shield_damage: 22,
                two_handed: false,
                stamina_cost: 200,
                lunge_speed: 4.6,
            },
            Self::Mace => WeaponStats {
                damage: 32,
                reach: 2.05,
                windup_secs: 0.28,
                active_secs: 0.15,
                recovery_secs: 0.30,
                cone_half_angle_deg: 30.0,
                knockback: 6.2,
                shield_damage: 38,
                two_handed: false,
                stamina_cost: 260,
                lunge_speed: 3.2,
            },
            Self::Greatsword => WeaponStats {
                damage: 48,
                reach: 2.90,
                windup_secs: 0.36,
                active_secs: 0.18,
                recovery_secs: 0.38,
                cone_half_angle_deg: 38.0,
                knockback: 6.4,
                shield_damage: 44,
                two_handed: true,
                stamina_cost: 350,
                lunge_speed: 3.8,
            },
            Self::Halberd => WeaponStats {
                damage: 44,
                reach: 3.45,
                windup_secs: 0.34,
                active_secs: 0.16,
                recovery_secs: 0.40,
                cone_half_angle_deg: 24.0,
                knockback: 6.8,
                shield_damage: 42,
                two_handed: true,
                stamina_cost: 330,
                lunge_speed: 3.8,
            },
        }
    }
}

/// Every shield a fighter can carry in the off-hand.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ShieldKind {
    Buckler,
    Heater,
    Tower,
}

impl ShieldKind {
    /// Display name for the HUD and pickup prompts.
    pub const fn name(self) -> &'static str {
        match self {
            Self::Buckler => "Buckler",
            Self::Heater => "Heater Shield",
            Self::Tower => "Tower Shield",
        }
    }

    /// Maximum durability of this shield before it breaks.
    pub const fn max_hp(self) -> u32 {
        match self {
            Self::Buckler => 50,
            Self::Heater => 90,
            Self::Tower => 140,
        }
    }

    /// Timed parry window (seconds) after raising this shield.
    pub const fn parry_window_secs(self) -> f32 {
        match self {
            Self::Buckler => 0.22,
            Self::Heater => 0.16,
            Self::Tower => 0.14,
        }
    }

    /// Movement speed multiplier while holding block with this shield.
    pub const fn block_move_share(self) -> f32 {
        match self {
            Self::Buckler => 0.90,
            Self::Heater => 0.72,
            Self::Tower => 0.62,
        }
    }
}

/// Starting gear loadout players pick on Medieval Melee's setup screen.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Loadout {
    #[default]
    Knight,
    Berserker,
    Lancer,
    Crusader,
}

impl Loadout {
    /// Every starting loadout, in setup-screen display order.
    pub const ALL: [Self; 4] = [Self::Knight, Self::Berserker, Self::Lancer, Self::Crusader];

    /// Short display name.
    pub const fn name(self) -> &'static str {
        match self {
            Self::Knight => "Knight",
            Self::Berserker => "Berserker",
            Self::Lancer => "Lancer",
            Self::Crusader => "Crusader",
        }
    }

    /// One-line setup card description.
    pub const fn summary(self) -> &'static str {
        match self {
            Self::Knight => "Sword & heater shield",
            Self::Berserker => "Heavy axe, breaks shields",
            Self::Lancer => "Long spear & quick parry",
            Self::Crusader => "Mace & shield, heavy blows",
        }
    }

    /// Starting weapon.
    pub const fn weapon(self) -> WeaponKind {
        match self {
            Self::Knight => WeaponKind::Longsword,
            Self::Berserker => WeaponKind::BattleAxe,
            Self::Lancer => WeaponKind::Spear,
            Self::Crusader => WeaponKind::Mace,
        }
    }

    /// Starting shield, if any.
    pub const fn shield(self) -> Option<ShieldKind> {
        match self {
            Self::Knight | Self::Crusader => Some(ShieldKind::Heater),
            Self::Lancer => Some(ShieldKind::Buckler),
            Self::Berserker => None,
        }
    }

    /// Movement speed multiplier granted by this loadout.
    pub const fn speed_multiplier(self) -> f32 {
        match self {
            Self::Berserker => 1.06,
            Self::Knight | Self::Lancer | Self::Crusader => 1.0,
        }
    }
}

/// Replicated on every [`Player`]: starting [`Loadout`] chosen on Medieval Melee's setup screen.
#[derive(Component, Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PlayerMeleeLoadout(pub Loadout);

/// Replicated on every [`Player`]: [`TeamPick`] chosen on Medieval Melee's setup screen.
#[derive(Component, Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PlayerMeleeTeam(pub TeamPick);

/// Client to host: change this player's Medieval Melee starting loadout.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
pub struct MeleeLoadoutRequest(pub Loadout);

/// Client to host: change this player's Medieval Melee team preference.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
pub struct MeleeTeamRequest(pub TeamPick);

/// Command: pick `loadout` for Medieval Melee.
#[derive(Debug, Clone, Copy)]
pub struct PickMeleeLoadout(pub Loadout);

impl Command for PickMeleeLoadout {
    type Out = ();

    fn apply(self, world: &mut World) {
        let PickMeleeLoadout(loadout) = self;
        if world.run_system_cached(is_host).unwrap_or(false) {
            let mut players = world.query::<(&Player, &mut PlayerMeleeLoadout)>();
            if let Some((player, mut chosen)) =
                players.iter_mut(world).find(|(player, _)| player.is_host())
                && chosen.0 != loadout
            {
                info!(
                    "{} ({:?}) picked melee loadout {:?}",
                    player.name, player.id, loadout
                );
                chosen.0 = loadout;
            }
            return;
        }
        let mut senders = world.query_filtered::<&mut MessageSender<MeleeLoadoutRequest>, (
            With<Client>,
            With<Connected>,
        )>();
        match senders.iter_mut(world).next() {
            Some(mut sender) => {
                debug!("Asking the host for melee loadout {loadout:?}");
                sender.send::<ProfileChannel>(MeleeLoadoutRequest(loadout));
            }
            None => warn!("Can't pick a melee loadout: not connected"),
        }
    }
}

/// Command: pick `pick` as this player's Medieval Melee team preference.
#[derive(Debug, Clone, Copy)]
pub struct PickMeleeTeam(pub TeamPick);

impl Command for PickMeleeTeam {
    type Out = ();

    fn apply(self, world: &mut World) {
        let PickMeleeTeam(pick) = self;
        if world.run_system_cached(is_host).unwrap_or(false) {
            let mut players = world.query::<(&Player, &mut PlayerMeleeTeam)>();
            if let Some((player, mut chosen)) =
                players.iter_mut(world).find(|(player, _)| player.is_host())
                && chosen.0 != pick
            {
                info!(
                    "{} ({:?}) picked melee team {:?}",
                    player.name, player.id, pick
                );
                chosen.0 = pick;
            }
            return;
        }
        let mut senders = world.query_filtered::<&mut MessageSender<MeleeTeamRequest>, (
            With<Client>,
            With<Connected>,
        )>();
        match senders.iter_mut(world).next() {
            Some(mut sender) => {
                debug!("Asking the host for melee team {pick:?}");
                sender.send::<ProfileChannel>(MeleeTeamRequest(pick));
            }
            None => warn!("Can't pick a melee team: not connected"),
        }
    }
}

/// Registers replicated loadout/team picks and applies client requests on the host.
pub struct MeleeLoadoutPlugin;

impl Plugin for MeleeLoadoutPlugin {
    fn build(&self, app: &mut App) {
        app.component::<PlayerMeleeLoadout>().replicate();
        app.component::<PlayerMeleeTeam>().replicate();
        app.register_message::<MeleeLoadoutRequest>()
            .add_direction(NetworkDirection::ClientToServer);
        app.register_message::<MeleeTeamRequest>()
            .add_direction(NetworkDirection::ClientToServer);
        app.add_observer(give_new_players::<PlayerMeleeLoadout>);
        app.add_observer(give_new_players::<PlayerMeleeTeam>);
        app.add_systems(
            Update,
            (apply_loadout_requests, apply_team_requests).run_if(is_host),
        );
    }
}

fn apply_loadout_requests(
    mut links: Query<(Entity, &mut MessageReceiver<MeleeLoadoutRequest>), With<ClientOf>>,
    mut players: Query<(&Player, &mut PlayerMeleeLoadout, &ControlledBy)>,
) {
    for (link, mut receiver) in &mut links {
        for MeleeLoadoutRequest(loadout) in receiver.receive() {
            let Some((player, mut chosen, _)) = players
                .iter_mut()
                .find(|(_, _, controlled_by)| controlled_by.owner == link)
            else {
                continue;
            };
            if chosen.0 != loadout {
                info!(
                    "{} ({:?}) picked melee loadout {:?}",
                    player.name, player.id, loadout
                );
                chosen.0 = loadout;
            }
        }
    }
}

fn apply_team_requests(
    mut links: Query<(Entity, &mut MessageReceiver<MeleeTeamRequest>), With<ClientOf>>,
    mut players: Query<(&Player, &mut PlayerMeleeTeam, &ControlledBy)>,
) {
    for (link, mut receiver) in &mut links {
        for MeleeTeamRequest(pick) in receiver.receive() {
            let Some((player, mut chosen, _)) = players
                .iter_mut()
                .find(|(_, _, controlled_by)| controlled_by.owner == link)
            else {
                continue;
            };
            if chosen.0 != pick {
                info!(
                    "{} ({:?}) picked melee team {:?}",
                    player.name, player.id, pick
                );
                chosen.0 = pick;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Loadout, MeleeMode, ShieldKind, WeaponKind};

    #[test]
    fn melee_mode_falls_back_to_free_for_all() {
        assert_eq!(MeleeMode::from_setting(0), MeleeMode::FreeForAll);
        assert_eq!(MeleeMode::from_setting(1), MeleeMode::Teams);
        assert_eq!(MeleeMode::from_setting(99), MeleeMode::FreeForAll);
    }

    #[test]
    fn loadouts_match_shield_two_handed_rules() {
        for loadout in Loadout::ALL {
            if loadout.weapon().is_two_handed() {
                assert_eq!(loadout.shield(), None, "{loadout:?}");
            }
        }
        assert!(WeaponKind::BattleAxe.is_two_handed());
        assert!(WeaponKind::Greatsword.is_two_handed());
        assert!(WeaponKind::Halberd.is_two_handed());
        assert!(!WeaponKind::Longsword.is_two_handed());
        assert!(ShieldKind::Buckler.parry_window_secs() > ShieldKind::Tower.parry_window_secs());
        assert!(ShieldKind::Tower.max_hp() > ShieldKind::Heater.max_hp());
        assert!(
            WeaponKind::Greatsword.stats().stamina_cost
                > WeaponKind::Longsword.stats().stamina_cost
        );
        assert!(WeaponKind::Spear.stats().lunge_speed > WeaponKind::Longsword.stats().lunge_speed);
    }
}
