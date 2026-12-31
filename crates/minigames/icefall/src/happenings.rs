//! What happens in the keep that everyone should see and hear. The host tells; every peer,
//! the host too, gets it as a [`Happened`] event.

use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use lightyear::prelude::{server::ClientOf, *};
use serde::{Deserialize, Serialize};

use super::PHASE;
use super::embers::EmberKind;
use super::foes::FoeKind;
use super::hazards::Omen;
use super::heroes::HeroKind;
use super::missiles::MissileKind;
use super::round::Theme;
use smocka_shared::network::Hosting;
use smocka_shared::session::SessionPhase;

pub struct KeepChannel;

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
pub enum Happening {
    /// A foe lost health, to `by` or to the avalanche.
    FoeHurt {
        kind: FoeKind,
        at: Vec3,
        damage: f32,
        by: Option<PeerId>,
        killed: bool,
    },
    HeroHurt {
        hero: PeerId,
        at: Vec3,
        damage: f32,
    },
    HeroDown {
        hero: PeerId,
        at: Vec3,
    },
    /// `by` got them up, or they came back alone.
    HeroUp {
        hero: PeerId,
        at: Vec3,
        by: Option<PeerId>,
    },
    /// Something that flew hit something.
    Burst {
        kind: MissileKind,
        at: Vec3,
    },
    Special {
        hero: PeerId,
        kind: HeroKind,
        at: Vec3,
    },
    /// The Colossus brought its fists down.
    Slam {
        at: Vec3,
    },
    /// It threw its head back, and more is on the way.
    Roar {
        at: Vec3,
    },
    /// A Chanter sang.
    Song {
        at: Vec3,
    },
    /// A Rumbler burst.
    Rumbled {
        at: Vec3,
    },
    Omen(Omen),
    /// A block of ice came down.
    IceFell {
        at: Vec3,
    },
    /// The ground broke open for something to climb out.
    PitOpened {
        at: Vec3,
    },
    EmberTaken {
        hero: PeerId,
        kind: EmberKind,
        at: Vec3,
    },
    GateHit,
    GateBroke,
    GateStands,
    HeartHit,
    Wave {
        number: u32,
        theme: Theme,
    },
    BellReady,
    /// `by` rang the Great Bell: the avalanche is on its way.
    BellRang {
        by: PeerId,
    },
    /// It came down on the lake.
    Avalanche,
    Dawn,
    Fell,
}

/// Local, on every peer.
#[derive(Event, Debug, Clone, Copy, PartialEq)]
pub struct Happened(pub Happening);

/// Host only: tells everyone what happened.
#[derive(SystemParam)]
pub struct Herald<'w, 's> {
    senders: Query<'w, 's, &'static mut MessageSender<Happening>, With<ClientOf>>,
    commands: Commands<'w, 's>,
}

impl Herald<'_, '_> {
    pub fn tell(&mut self, happening: Happening) {
        self.commands.trigger(Happened(happening));
        for mut sender in &mut self.senders {
            sender.send::<KeepChannel>(happening);
        }
    }
}

pub struct HappeningsPlugin;

impl Plugin for HappeningsPlugin {
    fn build(&self, app: &mut App) {
        app.add_channel::<KeepChannel>(ChannelSettings {
            mode: ChannelMode::OrderedReliable(ReliableSettings::default()),
            ..default()
        })
        .add_direction(NetworkDirection::ServerToClient);
        app.register_message::<Happening>()
            .add_direction(NetworkDirection::ServerToClient);
        app.add_systems(Update, receive);
    }
}

fn receive(
    hosting: Hosting,
    phase: Option<Res<State<SessionPhase>>>,
    mut receivers: Query<&mut MessageReceiver<Happening>, With<Client>>,
    mut commands: Commands,
) {
    // The host has already heard it from the herald, and what's still on its way when the night is
    // over doesn't matter any more.
    let heard = hosting.is_hosting() || phase.is_none_or(|phase| *phase.get() != PHASE);
    for mut receiver in &mut receivers {
        for happening in receiver.receive() {
            if !heard {
                commands.trigger(Happened(happening));
            }
        }
    }
}
