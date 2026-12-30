//! The keep's four defenders, what they can do, and picking one on the setup screen.

use bevy::prelude::*;
use lightyear::prelude::{server::ClientOf, *};
use serde::{Deserialize, Serialize};
use smocka_shared::network::is_host;
use smocka_shared::players::{Player, ProfileChannel, give_new_players};

/// How a hero's ordinary attack reaches what it hits.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Attack {
    /// Something that flies: how fast, how much it drops, and how far around it hurts.
    Shot { speed: f32, drop: f32, splash: f32 },
    /// A swing at everything within `reach` and `half_angle` of straight ahead.
    Swing { reach: f32, half_angle: f32 },
}

/// A hero's numbers.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HeroStats {
    pub health: f32,
    pub speed: f32,
    pub attack: Attack,
    pub damage: f32,
    pub knockback: f32,
    /// From the button until the attack lands or leaves, and until the next one can start.
    pub windup_secs: f32,
    pub attack_secs: f32,
    pub special_cooldown_secs: f32,
}

/// Who a player defends the keep as.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum HeroKind {
    /// A ranger in a cloak of teal feathers, with a bow of pale horn.
    #[default]
    Kestrel,
    /// A storm mage with a copper lightning rod and a collar of clouds.
    Tempest,
    /// The watch's captain: a short sword and a round shield like a sun.
    Warden,
    /// The keeper of the tower's bell, who swings it on a pole.
    Bellringer,
}

impl HeroKind {
    /// Every hero, in the setup screen's order.
    pub const ALL: [Self; 4] = [Self::Kestrel, Self::Tempest, Self::Warden, Self::Bellringer];

    pub const fn name(self) -> &'static str {
        match self {
            Self::Kestrel => "Kestrel",
            Self::Tempest => "Tempest",
            Self::Warden => "Warden",
            Self::Bellringer => "Bellringer",
        }
    }

    /// One line for the setup screen's card.
    pub const fn summary(self) -> &'static str {
        match self {
            Self::Kestrel => "Bow and arrow volleys",
            Self::Tempest => "Sparks and lightning",
            Self::Warden => "Sword and healing rally",
            Self::Bellringer => "Heavy bell that stuns",
        }
    }

    /// What the second attack is called.
    pub const fn special_name(self) -> &'static str {
        match self {
            Self::Kestrel => "Volley",
            Self::Tempest => "Thunderclap",
            Self::Warden => "Rally",
            Self::Bellringer => "Toll",
        }
    }

    /// What the second attack does, for the setup screen.
    pub const fn special_summary(self) -> &'static str {
        match self {
            Self::Kestrel => "Seven arrows at once, in a fan",
            Self::Tempest => "Lightning strikes where you aim",
            Self::Warden => "Heals everyone near you",
            Self::Bellringer => "Stuns everything around you",
        }
    }

    pub const fn stats(self) -> HeroStats {
        match self {
            Self::Kestrel => HeroStats {
                health: 100.0,
                speed: 1.08,
                attack: Attack::Shot {
                    speed: 46.0,
                    drop: 5.0,
                    splash: 0.0,
                },
                damage: 23.0,
                knockback: 1.5,
                windup_secs: 0.10,
                attack_secs: 0.42,
                special_cooldown_secs: 7.0,
            },
            Self::Tempest => HeroStats {
                health: 90.0,
                speed: 1.0,
                attack: Attack::Shot {
                    speed: 27.0,
                    drop: 0.0,
                    splash: 2.6,
                },
                damage: 31.0,
                knockback: 2.5,
                windup_secs: 0.16,
                attack_secs: 0.70,
                special_cooldown_secs: 9.0,
            },
            Self::Warden => HeroStats {
                health: 160.0,
                speed: 1.0,
                attack: Attack::Swing {
                    reach: 2.7,
                    half_angle: 1.05,
                },
                damage: 34.0,
                knockback: 4.0,
                windup_secs: 0.16,
                attack_secs: 0.48,
                special_cooldown_secs: 12.0,
            },
            Self::Bellringer => HeroStats {
                health: 190.0,
                speed: 0.92,
                attack: Attack::Swing {
                    reach: 3.3,
                    half_angle: 1.35,
                },
                damage: 58.0,
                knockback: 9.0,
                windup_secs: 0.34,
                attack_secs: 0.95,
                special_cooldown_secs: 10.0,
            },
        }
    }
}

/// On every [`Player`], replicated: the hero they picked.
#[derive(Component, Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PlayerHero(pub HeroKind);

/// Client to host: play as another hero.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
pub struct HeroRequest(pub HeroKind);

/// Command: pick a hero for this player.
#[derive(Debug, Clone, Copy)]
pub struct PickHero(pub HeroKind);

fn pick(player: &Player, chosen: &mut Mut<PlayerHero>, hero: HeroKind) {
    if chosen.0 != hero {
        info!(
            "{} ({:?}) picked the hero {}",
            player.name,
            player.id,
            hero.name()
        );
        chosen.0 = hero;
    }
}

impl Command for PickHero {
    type Out = ();

    fn apply(self, world: &mut World) {
        let PickHero(hero) = self;
        if world.run_system_cached(is_host).unwrap_or(false) {
            let mut players = world.query::<(&Player, &mut PlayerHero)>();
            if let Some((player, mut chosen)) =
                players.iter_mut(world).find(|(player, _)| player.is_host())
            {
                pick(player, &mut chosen, hero);
            }
            return;
        }
        let mut senders = world
            .query_filtered::<&mut MessageSender<HeroRequest>, (With<Client>, With<Connected>)>();
        match senders.iter_mut(world).next() {
            Some(mut sender) => {
                debug!("Asking the host for the hero {}", hero.name());
                sender.send::<ProfileChannel>(HeroRequest(hero));
            }
            None => warn!("Can't pick a hero: not connected"),
        }
    }
}

pub struct HeroPickPlugin;

impl Plugin for HeroPickPlugin {
    fn build(&self, app: &mut App) {
        app.component::<PlayerHero>().replicate();
        app.register_message::<HeroRequest>()
            .add_direction(NetworkDirection::ClientToServer);
        app.add_observer(give_new_players::<PlayerHero>);
        app.add_systems(Update, apply_requests.run_if(is_host));
    }
}

fn apply_requests(
    mut links: Query<(Entity, &mut MessageReceiver<HeroRequest>), With<ClientOf>>,
    mut players: Query<(&Player, &mut PlayerHero, &ControlledBy)>,
) {
    for (link, mut receiver) in &mut links {
        for HeroRequest(hero) in receiver.receive() {
            if let Some((player, mut chosen, _)) =
                players.iter_mut().find(|(.., by)| by.owner == link)
            {
                pick(player, &mut chosen, hero);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::HeroKind;

    #[test]
    fn every_attack_lands_before_the_next_can_start() {
        for hero in HeroKind::ALL {
            let stats = hero.stats();
            assert!(stats.windup_secs < stats.attack_secs, "{hero:?}");
            assert!(stats.health > 0.0 && stats.damage > 0.0, "{hero:?}");
        }
    }
}
