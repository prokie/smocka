//! What every bot does whatever is being played: runs the brains, and answers the questions
//! between minigames so nobody has to wait for a bot.

use std::time::Duration;

use bevy::ecs::schedule::ScheduleConfigs;
use bevy::ecs::system::ScheduleSystem;
use bevy::prelude::*;
use lightyear::input::client::InputSystems;
use lightyear::prelude::*;
use rand::RngExt;

use super::{
    board, curvefever, dodge, melee, mimic, minigolf, obstacle_course, pong, pong_royale, racing,
    shooter3d, shootout, skiing, sumo,
};
use crate::minigames::Minigame;
use crate::network::is_host;
use crate::party::StartParty;
use crate::players::Player;
use crate::session::{SessionPhase, SkipVotes, VoteSkip, can_start};
use crate::tournament::{PlaceBet, Tournament};

/// How long a bot that hosts waits in the lobby after the last player came or went before it
/// starts a party, so everyone who's on their way gets in.
const LOBBY_WAIT: Duration = Duration::from_secs(3);

/// Makes this app play by itself: every minigame, the party board, bets, and voting to skip the
/// screens in between. If it hosts, it also starts a party whenever the lobby has enough players.
pub struct BrainPlugin;

impl Plugin for BrainPlugin {
    fn build(&self, app: &mut App) {
        app.configure_sets(
            FixedPreUpdate,
            Playing
                .after(InputSystems::WriteClientInputs)
                .before(InputSystems::BufferClientInputs)
                .run_if(not(is_in_rollback)),
        );
        app.add_systems(
            Update,
            (
                vote_to_skip,
                start_a_party.run_if(in_state(SessionPhase::Lobby).and_then(is_host)),
            )
                .run_if(resource_exists::<State<SessionPhase>>),
        );
        app.add_plugins((
            board::plugin,
            curvefever::plugin,
            dodge::plugin,
            melee::plugin,
            mimic::plugin,
            minigolf::plugin,
            obstacle_course::plugin,
            pong::plugin,
            pong_royale::plugin,
            racing::plugin,
            shooter3d::plugin,
            shootout::plugin,
            skiing::plugin,
            sumo::plugin,
        ));
    }
}

/// The systems that work a minigame's controls for a bot. After the minigame's own input systems,
/// so theirs don't overwrite it, and before Lightyear stores the input and sends it. Not while
/// replaying ticks: those reuse the inputs that were stored for them.
#[derive(SystemSet, Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct Playing;

/// Have `systems` work the controls of `game` on every tick it's played.
pub(super) fn play<M>(
    app: &mut App,
    game: Minigame,
    systems: impl IntoScheduleConfigs<ScheduleSystem, M>,
) {
    let systems: ScheduleConfigs<ScheduleSystem> = systems.into_configs();
    app.add_systems(
        FixedPreUpdate,
        systems
            .in_set(Playing)
            .run_if(in_state(SessionPhase::Playing(game))),
    );
}

/// Vote to skip each waiting screen as soon as it's up, so only people can hold it open. Before
/// a tournament match, first bet on someone to win it (which does nothing for its two players).
fn vote_to_skip(
    phase: Res<State<SessionPhase>>,
    votes: Option<Single<&SkipVotes>>,
    tournament: Option<Single<&Tournament>>,
    mut voted: Local<Option<u32>>,
    mut commands: Commands,
) {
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
