//! Waiting for everyone to load a round's minigame, so that nobody is still loading when play
//! starts.
//!
//! Each peer loads the minigame from when it's announced (see
//! [`asset_preload`](crate::minigames::asset_preload)), and tells the host once it's done with a
//! [`LoadedReport`]. When the announcement is over, or everyone has skipped it, the host starts the
//! minigame if everyone has, and otherwise waits for them, for [`PartyRules::loading`] at most, so
//! that one slow or lost player can't hold up the rest. Every minigame picks its
//! [`StartTick`](crate::minigames::countdown::StartTick) as it starts, so its countdown comes after
//! this.
//!
//! A peer without a window, such as a bot, has nothing to load, and tells the host at once.

use bevy::prelude::*;
use lightyear::prelude::{server::ClientOf, *};
use serde::{Deserialize, Serialize};

use super::{Party, PartyRules, name_list};
use crate::minigames::Minigame;
use crate::minigames::asset_preload::PreloadStatus;
use crate::network::is_host;
use crate::players::{Player, local_peer_id};
use crate::session::{BeginMinigame, CurrentPhase, SessionChannel, SessionPhase};

/// Who has loaded the minigame last announced. Part of the [`Party`], so that everyone can see who
/// the round waits for.
#[derive(Serialize, Deserialize, Debug, Clone, Default, PartialEq, Eq)]
pub struct RoundLoading {
    /// Goes up with every announcement, so that a late [`LoadedReport`] on an earlier one is
    /// ignored. The first is 1.
    pub generation: u32,
    /// Who has told the host that they're done.
    pub loaded: Vec<PeerId>,
    /// Whether the announcement is over, and the round only waits for whoever isn't done.
    pub waiting: bool,
}

impl RoundLoading {
    /// Start over, for the next announcement.
    pub(super) fn restart(&mut self) {
        *self = Self {
            generation: self.generation.wrapping_add(1),
            ..default()
        };
    }

    /// Whether `player` being done with announcement `generation` is news.
    fn is_news(&self, player: PeerId, generation: u32) -> bool {
        generation == self.generation && !self.loaded.contains(&player)
    }

    /// Those of `players` who aren't done, in the order they joined.
    pub fn missing<'a>(&self, players: impl IntoIterator<Item = &'a Player>) -> Vec<&'a Player> {
        let mut missing: Vec<&Player> = players
            .into_iter()
            .filter(|player| !self.loaded.contains(&player.id))
            .collect();
        missing.sort_by_key(|player| player.number);
        missing
    }
}

/// Client to host: "I've loaded the minigame of announcement `.0`" (its
/// [`RoundLoading::generation`]).
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
pub struct LoadedReport(pub u32);

/// Registers and runs all of this. Part of [`PartyPlugin`](super::PartyPlugin).
pub(super) fn plugin(app: &mut App) {
    app.register_message::<LoadedReport>()
        .add_direction(NetworkDirection::ClientToServer);
    app.add_systems(
        Update,
        (
            report_loaded,
            receive_loaded_reports
                .run_if(is_host)
                .run_if(in_state(SessionPhase::NextRound)),
            start_when_loaded
                .run_if(is_host)
                .run_if(resource_exists::<WaitingToStart>),
            log_who_is_loading,
        )
            .chain(),
    );
}

/// Every peer: tell the host once this app has loaded the minigame that's announced.
fn report_loaded(
    party: Option<Single<&Party>>,
    status: PreloadStatus,
    mut reported: Local<u32>,
    mut commands: Commands,
) {
    let Some(party) = party else {
        // The next party counts from the start.
        *reported = 0;
        return;
    };
    let generation = party.loading.generation;
    let Some(game) = party.next.filter(|_| *reported != generation) else {
        return;
    };
    if status.is_done(game) {
        *reported = generation;
        debug!("Ready to play {game:?}: telling the host");
        commands.queue(ReportLoaded(generation));
    }
}

/// Command: this player has loaded the minigame of announcement `.0`. The host records that
/// straight away; a joiner sends a [`LoadedReport`].
#[derive(Debug, Clone, Copy)]
struct ReportLoaded(u32);

impl Command for ReportLoaded {
    type Out = ();

    fn apply(self, world: &mut World) {
        if world.run_system_cached(is_host).unwrap_or(false) {
            let mut clients = world.query_filtered::<&LocalId, (With<Client>, With<Connected>)>();
            let you = local_peer_id(&clients.query(world));
            if let Some(you) = you
                && let Ok(mut party) = world.query::<&mut Party>().single_mut(world)
                && party.loading.is_news(you, self.0)
            {
                party.loading.loaded.push(you);
            }
            return;
        }
        let mut senders = world
            .query_filtered::<&mut MessageSender<LoadedReport>, (With<Client>, With<Connected>)>();
        match senders.iter_mut(world).next() {
            Some(mut sender) => sender.send::<SessionChannel>(LoadedReport(self.0)),
            None => warn!("Can't tell the host that the minigame is loaded: not connected"),
        }
    }
}

/// Host only: record which joiners are done.
fn receive_loaded_reports(
    mut party: Single<&mut Party>,
    mut links: Query<(&RemoteId, &mut MessageReceiver<LoadedReport>), With<ClientOf>>,
) {
    for (remote_id, mut receiver) in &mut links {
        for LoadedReport(generation) in receiver.receive() {
            if party.loading.is_news(remote_id.0, generation) {
                debug!("{:?} has loaded the next minigame", remote_id.0);
                party.loading.loaded.push(remote_id.0);
            }
        }
    }
}

/// Command, host only: a round's announcement is over, so start its minigame as soon as everyone
/// has loaded it, or [`PartyRules::loading`] has passed.
#[derive(Debug, Clone, Copy)]
pub(crate) struct StartWhenLoaded(pub Minigame);

impl Command for StartWhenLoaded {
    type Out = ();

    fn apply(self, world: &mut World) {
        let wait = world.resource::<PartyRules>().loading;
        world.insert_resource(WaitingToStart {
            game: self.0,
            timer: Timer::new(wait, TimerMode::Once),
        });
    }
}

/// Host only: the minigame that starts once everyone has loaded it, and how long that may take.
#[derive(Resource, Debug)]
pub(super) struct WaitingToStart {
    game: Minigame,
    timer: Timer,
}

fn start_when_loaded(
    time: Res<Time>,
    mut waiting: ResMut<WaitingToStart>,
    phase: Single<&CurrentPhase>,
    mut party: Single<&mut Party>,
    players: Query<&Player>,
    mut commands: Commands,
) {
    // The host went back to the lobby, say.
    if phase.0 != SessionPhase::NextRound {
        commands.remove_resource::<WaitingToStart>();
        return;
    }
    let game = waiting.game;
    let missing = party.loading.missing(players);
    let gave_up = waiting.timer.tick(time.delta()).is_finished();
    if !missing.is_empty() && !gave_up {
        if !party.loading.waiting {
            party.loading.waiting = true;
        }
        return;
    }
    if !missing.is_empty() {
        let names: Vec<&str> = missing.into_iter().map(Player::name).collect();
        info!(
            "Waited {:.1} s: starting {game:?} before it's loaded for {}",
            waiting.timer.duration().as_secs_f32(),
            name_list(&names)
        );
    }
    commands.queue(BeginMinigame(game));
    commands.remove_resource::<WaitingToStart>();
}

/// Every peer: say once per round who it waits for.
fn log_who_is_loading(
    party: Option<Single<&Party>>,
    players: Query<&Player>,
    mut logged: Local<bool>,
) {
    let waiting = party.filter(|party| party.is_waiting_for_players());
    let Some((party, game)) = waiting.and_then(|party| party.next.map(|game| (party, game))) else {
        *logged = false;
        return;
    };
    if !*logged {
        *logged = true;
        let missing = party.loading.missing(players);
        let names: Vec<&str> = missing.into_iter().map(Player::name).collect();
        info!("Waiting for {} to load {game:?}", name_list(&names));
    }
}

#[cfg(test)]
mod tests {
    use lightyear::prelude::PeerId;

    use super::RoundLoading;
    use crate::players::Player;

    fn player(number: u32) -> Player {
        Player {
            id: PeerId::Netcode(number.into()),
            number,
            name: format!("Player {number}"),
            color: 0,
        }
    }

    #[test]
    fn whoever_has_not_loaded_is_missing_in_joining_order() {
        let players = [player(3), player(1), player(2)];
        let loading = RoundLoading {
            loaded: vec![players[1].id],
            ..RoundLoading::default()
        };
        assert_eq!(loading.missing(&players), [&players[2], &players[0]]);
        assert!(loading.missing(&players[1..2]).is_empty());
    }

    #[test]
    fn only_the_first_report_on_the_last_announcement_is_news() {
        let (ada, bo) = (PeerId::Netcode(1), PeerId::Netcode(2));
        let mut loading = RoundLoading::default();
        loading.restart();
        assert!(loading.is_news(ada, 1));
        loading.loaded.push(ada);
        assert!(!loading.is_news(ada, 1), "already known");
        assert!(loading.is_news(bo, 1));

        loading.waiting = true;
        loading.restart();
        assert!(!loading.is_news(bo, 1), "too late");
        assert!(loading.is_news(ada, 2), "there's another to load");
        assert!(!loading.waiting);
    }
}
