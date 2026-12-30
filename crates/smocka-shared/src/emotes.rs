//! Quick emotes: short visual reactions players can pop over their character or on the HUD at any
//! time during a session (lobby, setup, waiting screens, or mid-minigame).
//!
//! Joiners send an [`EmoteRequest`] to the host; the host checks the per-player cooldown, attaches
//! the sender's authoritative [`Player`] name and colour, triggers [`EmoteReceived`] locally and
//! broadcasts [`EmoteBroadcast`] to every remote client. Visuals and sound live in `MenuPlugin` so
//! headless tests can exercise emotes without a renderer.

use std::collections::HashMap;
use std::time::Duration;

use bevy::prelude::*;
use lightyear::prelude::{server::ClientOf, *};
use serde::{Deserialize, Serialize};

use crate::app_state::AppState;
use crate::network::is_host;
use crate::players::Player;

/// Local cooldown between two emotes from this peer.
pub const LOCAL_EMOTE_COOLDOWN: Duration = Duration::from_millis(750);
/// Host-side per-player cooldown, slightly shorter than [`LOCAL_EMOTE_COOLDOWN`] so network jitter
/// never drops a legitimate tap while still preventing spam.
pub const HOST_EMOTE_COOLDOWN: Duration = Duration::from_millis(600);

/// Speech-bubble sprite backing world-space emotes, under `assets/`.
pub const BUBBLE_IMAGE: &str = "emotes/bubble.png";
/// Soft pop sound played when an emote appears, under `assets/`.
pub const EMOTE_SOUND: &str = "menu/emote.wav";

/// The four quick reactions every player can trigger with keys `1`–`4` or the gamepad D-pad.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Emote {
    /// `1` / D-up: joyful laughing face.
    Haha,
    /// `2` / D-right: golden thumbs up ("Nice!").
    Nice,
    /// `3` / D-down: wide-eyed shocked reaction.
    Whoa,
    /// `4` / D-left: spicy / grumpy face.
    Salt,
}

impl Emote {
    /// Every emote, in key order (`1` through `4`).
    pub const ALL: [Emote; 4] = [Emote::Haha, Emote::Nice, Emote::Whoa, Emote::Salt];

    /// Icon path under `assets/`.
    pub const fn image(self) -> &'static str {
        match self {
            Emote::Haha => "emotes/haha.png",
            Emote::Nice => "emotes/nice.png",
            Emote::Whoa => "emotes/whoa.png",
            Emote::Salt => "emotes/salt.png",
        }
    }

    /// Short display name for logs and accessible labels.
    pub const fn name(self) -> &'static str {
        match self {
            Emote::Haha => "Haha",
            Emote::Nice => "Nice",
            Emote::Whoa => "Whoa",
            Emote::Salt => "Spicy",
        }
    }

    /// Key cap label shown on the in-session emote bar.
    pub const fn key_label(self) -> &'static str {
        match self {
            Emote::Haha => "1",
            Emote::Nice => "2",
            Emote::Whoa => "3",
            Emote::Salt => "4",
        }
    }

    /// Gamepad D-pad label shown on the in-session emote bar when playing with a controller.
    pub const fn gamepad_label(self) -> &'static str {
        match self {
            Emote::Haha => "↑",
            Emote::Nice => "→",
            Emote::Whoa => "↓",
            Emote::Salt => "←",
        }
    }
}

/// The channel quick emotes travel on: reliable and unordered, since each emote is independent.
pub struct EmoteChannel;

/// Client to host: "I'd like to pop this [`Emote`]".
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
pub struct EmoteRequest(pub Emote);

/// Host to remote clients: a player popped an [`Emote`].
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct EmoteBroadcast {
    pub player: PeerId,
    pub name: String,
    pub color: u8,
    pub emote: Emote,
}

/// Local event triggered on every peer whenever any player sends an [`Emote`].
#[derive(Event, Clone, Debug, PartialEq, Eq)]
pub struct EmoteReceived {
    pub player: PeerId,
    pub name: String,
    pub color: u8,
    pub emote: Emote,
}

/// How an [`EmoteAnchor`] displays an emote bubble above its entity.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EmoteBubbleMode {
    /// 2D world sprite (for 2D action minigames like Shootout).
    World2d,
    /// 3D camera-facing billboard (for 3D minigames).
    Head3d,
}

/// Local-only anchor attached to a player's visible entity during a minigame so quick emotes pop
/// in a speech bubble over them, falling back to the top-right HUD feed when absent or inactive.
#[derive(Component, Debug, Clone, Copy, PartialEq)]
pub struct EmoteAnchor {
    /// Player whose emotes anchor to this entity.
    pub owner: PeerId,
    /// Offset from the entity's `Transform::translation` to the bubble's anchor point.
    pub offset: Vec3,
    /// Whether to spawn a 2D sprite bubble or a 3D head billboard.
    pub mode: EmoteBubbleMode,
    /// Whether new emotes may pop here and an active bubble should keep following this entity
    /// (set `false` when knocked out, finished, or viewed through in first person).
    pub active: bool,
}

impl EmoteAnchor {
    /// A 3D head-bubble anchor `height` metres above the entity's origin.
    pub const fn head_3d(owner: PeerId, height: f32) -> Self {
        Self {
            owner,
            offset: Vec3::new(0.0, height, 0.0),
            mode: EmoteBubbleMode::Head3d,
            active: true,
        }
    }

    /// A 3D head-bubble anchor with an arbitrary `offset` (e.g. leaning inward from table edges).
    pub const fn head_3d_offset(owner: PeerId, offset: Vec3) -> Self {
        Self {
            owner,
            offset,
            mode: EmoteBubbleMode::Head3d,
            active: true,
        }
    }

    /// A 2D world-sprite bubble anchor.
    pub const fn world_2d(owner: PeerId) -> Self {
        Self {
            owner,
            offset: Vec3::ZERO,
            mode: EmoteBubbleMode::World2d,
            active: true,
        }
    }
}

/// Tracks the last elapsed time this peer sent an emote, enforcing [`LOCAL_EMOTE_COOLDOWN`].
#[derive(Resource, Default, Debug)]
struct LocalEmoteCooldown(Option<Duration>);

/// Host only: tracks each player's last accepted emote time for [`HOST_EMOTE_COOLDOWN`].
#[derive(Resource, Default, Debug)]
struct HostEmoteCooldowns(HashMap<PeerId, Duration>);

/// Command: send `emote` from this player to everyone in the session, subject to cooldown.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SendEmote(pub Emote);

impl Command for SendEmote {
    type Out = ();

    fn apply(self, world: &mut World) {
        let in_session = world
            .get_resource::<State<AppState>>()
            .is_some_and(|state| *state.get() == AppState::InSession);
        if !in_session {
            return;
        }
        let now = world
            .get_resource::<Time>()
            .map_or(Duration::ZERO, Time::elapsed);
        if let Some(cooldown) = world.get_resource::<LocalEmoteCooldown>()
            && cooldown
                .0
                .is_some_and(|last| now.saturating_sub(last) < LOCAL_EMOTE_COOLDOWN)
        {
            return;
        }
        if let Some(mut cooldown) = world.get_resource_mut::<LocalEmoteCooldown>() {
            cooldown.0 = Some(now);
        }

        if world.run_system_cached(is_host).unwrap_or(false) {
            let sender = world
                .query::<&Player>()
                .iter(world)
                .find(|player| player.is_host())
                .cloned();
            let Some(player) = sender else {
                return;
            };
            broadcast_emote_in_world(world, &player, self.0, now);
            return;
        }

        let mut senders = world
            .query_filtered::<&mut MessageSender<EmoteRequest>, (With<Client>, With<Connected>)>();
        match senders.iter_mut(world).next() {
            Some(mut sender) => {
                debug!("Sending emote {:?}", self.0);
                sender.send::<EmoteChannel>(EmoteRequest(self.0));
            }
            None => warn!("Can't send emote {:?}: not connected", self.0),
        }
    }
}

/// Host only: record cooldown, broadcast [`EmoteBroadcast`] to every remote client, and trigger
/// [`EmoteReceived`] locally on the host.
fn broadcast_emote_in_world(world: &mut World, player: &Player, emote: Emote, now: Duration) {
    if let Some(mut cooldowns) = world.get_resource_mut::<HostEmoteCooldowns>() {
        cooldowns.0.insert(player.id, now);
    }
    let broadcast = EmoteBroadcast {
        player: player.id,
        name: player.name.clone(),
        color: player.color,
        emote,
    };
    let mut links = world
        .query_filtered::<&mut MessageSender<EmoteBroadcast>, (With<ClientOf>, Without<Client>)>();
    for mut sender in links.iter_mut(world) {
        sender.send::<EmoteChannel>(broadcast.clone());
    }
    debug!("{} ({:?}) emoted {:?}", player.name(), player.id, emote);
    world.trigger(EmoteReceived {
        player: broadcast.player,
        name: broadcast.name,
        color: broadcast.color,
        emote: broadcast.emote,
    });
}

/// Registers [`EmoteChannel`], [`EmoteRequest`], and [`EmoteBroadcast`], and relays emotes across
/// the session.
pub struct EmotesPlugin;

impl Plugin for EmotesPlugin {
    fn build(&self, app: &mut App) {
        app.add_channel::<EmoteChannel>(ChannelSettings {
            mode: ChannelMode::UnorderedReliable(ReliableSettings::default()),
            ..default()
        })
        .add_direction(NetworkDirection::Bidirectional);
        app.register_message::<EmoteRequest>()
            .add_direction(NetworkDirection::ClientToServer);
        app.register_message::<EmoteBroadcast>()
            .add_direction(NetworkDirection::ServerToClient);

        app.init_resource::<LocalEmoteCooldown>();
        app.init_resource::<HostEmoteCooldowns>();
        app.add_systems(OnEnter(AppState::MainMenu), reset_cooldowns);
        app.add_systems(
            Update,
            (
                receive_emote_requests.run_if(is_host),
                receive_emote_broadcasts.run_if(not(is_host)),
            )
                .run_if(in_state(AppState::InSession)),
        );
    }
}

fn reset_cooldowns(mut local: ResMut<LocalEmoteCooldown>, mut host: ResMut<HostEmoteCooldowns>) {
    local.0 = None;
    host.0.clear();
}

/// Remote client links that receive [`EmoteBroadcast`] (excludes the host's own local client).
type RemoteEmoteSenders<'w, 's> =
    Query<'w, 's, &'static mut MessageSender<EmoteBroadcast>, (With<ClientOf>, Without<Client>)>;

/// Host only: accept emote requests from joiners, enforce per-player cooldown, and broadcast to
/// everyone.
fn receive_emote_requests(
    time: Res<Time>,
    mut cooldowns: ResMut<HostEmoteCooldowns>,
    mut links: Query<(Entity, &mut MessageReceiver<EmoteRequest>), With<ClientOf>>,
    mut senders: RemoteEmoteSenders,
    players: Query<(&Player, &ControlledBy)>,
    mut commands: Commands,
) {
    let now = time.elapsed();
    for (link, mut receiver) in &mut links {
        for EmoteRequest(emote) in receiver.receive() {
            let Some((player, _)) = players
                .iter()
                .find(|(_, controlled_by)| controlled_by.owner == link)
            else {
                continue;
            };
            if cooldowns
                .0
                .get(&player.id)
                .is_some_and(|last| now.saturating_sub(*last) < HOST_EMOTE_COOLDOWN)
            {
                debug!(
                    "Ignoring rapid emote from {} ({:?})",
                    player.name(),
                    player.id
                );
                continue;
            }
            cooldowns.0.insert(player.id, now);
            let broadcast = EmoteBroadcast {
                player: player.id,
                name: player.name.clone(),
                color: player.color,
                emote,
            };
            for mut sender in &mut senders {
                sender.send::<EmoteChannel>(broadcast.clone());
            }
            debug!("{} ({:?}) emoted {:?}", player.name(), player.id, emote);
            commands.trigger(EmoteReceived {
                player: broadcast.player,
                name: broadcast.name,
                color: broadcast.color,
                emote: broadcast.emote,
            });
        }
    }
}

/// Joiners only: trigger [`EmoteReceived`] for every [`EmoteBroadcast`] arriving from the host.
fn receive_emote_broadcasts(
    mut receivers: Query<&mut MessageReceiver<EmoteBroadcast>, (With<Client>, Without<LinkOf>)>,
    mut commands: Commands,
) {
    for mut receiver in &mut receivers {
        for broadcast in receiver.receive() {
            debug!(
                "{} ({:?}) emoted {:?}",
                broadcast.name, broadcast.player, broadcast.emote
            );
            commands.trigger(EmoteReceived {
                player: broadcast.player,
                name: broadcast.name,
                color: broadcast.color,
                emote: broadcast.emote,
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::{BUBBLE_IMAGE, EMOTE_SOUND, Emote};

    #[test]
    fn every_emote_asset_and_sound_exists() {
        let assets = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets");
        assert!(
            assets.join(BUBBLE_IMAGE).is_file(),
            "{BUBBLE_IMAGE} missing"
        );
        assert!(assets.join(EMOTE_SOUND).is_file(), "{EMOTE_SOUND} missing");
        for emote in Emote::ALL {
            assert!(
                assets.join(emote.image()).is_file(),
                "{} missing",
                emote.image()
            );
            assert!(!emote.name().is_empty());
            assert!(!emote.key_label().is_empty());
        }
    }
}
