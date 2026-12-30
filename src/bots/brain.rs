//! What every bot does whatever is being played: runs the brains, and answers the questions
//! between minigames so nobody has to wait for a bot.

use std::time::Duration;

use bevy::prelude::*;
use lightyear::input::client::InputSystems;
use lightyear::prelude::*;
use rand::RngExt;
use smocka_shared::bots::Playing;

use super::board;
use crate::minigames::{
    blend_in, curvefever, dodge, icefall, melee, mimic, minigolf, obstacle_course, pong_royale,
    racing, shooter3d, shootout, skiing, sumo, two_player_pong,
};
use crate::network::is_host;
use crate::party::{Party, StartParty, VoteMinigame};
use crate::players::Player;
use crate::session::{SessionPhase, SkipVotes, VoteSkip, can_start};
use crate::tournament::{PlaceBet, Tournament};

/// How long a bot that hosts waits in the lobby after the last player came or went before it
/// starts a party, so everyone who's on their way gets in.
const LOBBY_WAIT: Duration = Duration::from_secs(3);

/// Just the bots' brains for every minigame, without auto-starting parties or skipping screens.
/// Used by dev tools that want the host's own player to play alongside bots.
pub struct MinigameBrainsPlugin;

impl Plugin for MinigameBrainsPlugin {
    fn build(&self, app: &mut App) {
        app.configure_sets(
            FixedPreUpdate,
            Playing
                .after(InputSystems::WriteClientInputs)
                .before(InputSystems::BufferClientInputs)
                .run_if(not(is_in_rollback)),
        );
        app.add_plugins((
            blend_in::bot::plugin,
            curvefever::bot::plugin,
            dodge::bot::plugin,
            icefall::bot::plugin,
            melee::bot::plugin,
            mimic::bot::plugin,
            minigolf::bot::plugin,
            obstacle_course::bot::plugin,
            two_player_pong::bot::plugin,
            pong_royale::bot::plugin,
            racing::bot::plugin,
            shooter3d::bot::plugin,
            shootout::bot::plugin,
            skiing::bot::plugin,
            sumo::bot::plugin,
        ));
    }
}

/// Makes this app play by itself: every minigame, the party board, bets, and voting to skip the
/// screens in between. If it hosts, it also starts a party whenever the lobby has enough players.
pub struct BrainPlugin;

impl Plugin for BrainPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((MinigameBrainsPlugin, board::plugin));
        app.add_systems(
            Update,
            (
                vote_for_minigame.run_if(in_state(SessionPhase::NextRound)),
                vote_to_skip,
                start_a_party.run_if(in_state(SessionPhase::Lobby).and_then(is_host)),
            )
                .run_if(resource_exists::<State<SessionPhase>>),
        );
    }
}

/// Cast a random minigame vote as soon as a ballot opens on [`SessionPhase::NextRound`], so bots
/// never stall the vote timer.
fn vote_for_minigame(
    party: Option<Single<&Party>>,
    mut voted_gen: Local<Option<u32>>,
    mut commands: Commands,
) {
    let Some(vote) = party
        .as_deref()
        .filter(|party| party.next.is_none())
        .and_then(|party| party.vote.as_ref())
        .filter(|vote| !vote.candidates.is_empty())
    else {
        *voted_gen = None;
        return;
    };
    if voted_gen.replace(vote.generation) == Some(vote.generation) {
        return;
    }
    commands.queue(VoteMinigame(
        rand::rng().random_range(0..vote.candidates.len()),
    ));
}

/// Vote to skip each waiting screen as soon as it's up, so only people can hold it open. Before
/// a tournament match, first bet on someone to win it (which does nothing for its two players).
fn vote_to_skip(
    phase: Res<State<SessionPhase>>,
    votes: Option<Single<&SkipVotes>>,
    party: Option<Single<&Party>>,
    tournament: Option<Single<&Tournament>>,
    mut voted: Local<Option<u32>>,
    mut commands: Commands,
) {
    if *phase.get() == SessionPhase::NextRound
        && party.as_deref().is_some_and(|party| party.next.is_none())
    {
        return;
    }
    let Some(votes) = votes.filter(|_| phase.is_waiting()) else {
        *voted = None;
        return;
    };
    if voted.replace(votes.generation) == Some(votes.generation) {
        return;
    }
    if *phase.get() == SessionPhase::NextMatch && tournament.is_some() {
        commands.queue(PlaceBet(rand::rng().random_range(0..2)));
    }
    commands.queue(VoteSkip);
}

/// A bot that hosts has nobody to press "Start party", so it does that itself, once nobody has
/// come or gone for [`LOBBY_WAIT`].
fn start_a_party(
    time: Res<Time<Real>>,
    players: Query<(), With<Player>>,
    mut seen: Local<(usize, Duration)>,
    mut commands: Commands,
) {
    let count = players.iter().len();
    let (last_count, waited) = &mut *seen;
    if count != *last_count {
        (*last_count, *waited) = (count, Duration::ZERO);
        return;
    }
    *waited += time.delta();
    if can_start(count) && *waited >= LOBBY_WAIT {
        *waited = Duration::ZERO;
        commands.queue(StartParty);
    }
}
