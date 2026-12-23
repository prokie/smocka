//! Mimic's rounds. The host runs them through [`MimicStage`]s in a replicated [`MimicRound`]:
//! everyone listens to a clip, gets ready, and records an attempt at the same time. Each peer
//! sends its attempt to the host ([`AttemptUpload`]), which passes it on to everyone else
//! ([`AttemptAudio`]) and, once all are in, scores them against the clip. Then everyone hears the
//! clip again and every attempt, worst first, each followed by its score. Points add up over the
//! rounds, and the most points wins.

use std::time::Duration;

#[cfg(feature = "dev")]
use bevy::asset::io::file::FileAssetReader;
use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use lightyear::prelude::{server::ClientOf, *};
use rand::seq::SliceRandom;
use serde::{Deserialize, Serialize};

use super::analysis::{Features, Similarity, compare};
use super::audio::{EncodedVoice, VoiceClip};
use super::config::{
    CLIPS, COLLECT_TIMEOUT, Clip, LEAD_IN, LISTEN_GAP, LISTEN_PLAYS, READY, REVEAL, ROUND_PAUSE,
    record_secs,
};
use super::voice::VoiceInput;
use super::{PHASE, ROUNDS_SETTING};
use crate::minigames::outcome::{MinigameEnded, MinigameResult, Participants, Placement};
use crate::minigames::settings::MinigameSettings;
use crate::network::is_host;
use crate::party::PartyStats;
use crate::players::{Player, local_peer_id};

/// Host only: timings for the next game of Mimic. The defaults are the real game's; tests
/// shorten them.
#[derive(Resource, Debug, Clone, Copy, PartialEq, Eq)]
pub struct MimicRules {
    /// How many times the clip plays before recording. 0 skips listening.
    pub listen_plays: u32,
    /// Silence after each play of the clip.
    pub listen_gap: Duration,
    /// Quiet before the clip plays, each time.
    pub lead_in: Duration,
    /// The "Get ready" countdown before recording.
    pub ready: Duration,
    /// When set, how long everyone records, in place of the clip's length plus some slack.
    pub record_override: Option<Duration>,
    /// How long the host waits for attempts once recording time is up.
    pub collect_timeout: Duration,
    /// How long a score stays up after its attempt plays.
    pub reveal: Duration,
    /// When set, how long the clip and each attempt take in the playback, in place of their
    /// own lengths.
    pub playback_override: Option<Duration>,
    /// How long the round's scores show before the next round.
    pub round_pause: Duration,
    /// When set, overrides the host's `Rounds` setting.
    pub rounds_override: Option<u32>,
    /// When set, every round uses this clip (an index into [`CLIPS`]) in place of a random one.
    pub clip_override: Option<usize>,
}

impl Default for MimicRules {
    fn default() -> Self {
        Self {
            listen_plays: LISTEN_PLAYS,
            listen_gap: LISTEN_GAP,
            lead_in: LEAD_IN,
            ready: READY,
            record_override: None,
            collect_timeout: COLLECT_TIMEOUT,
            reveal: REVEAL,
            playback_override: None,
            round_pause: ROUND_PAUSE,
            rounds_override: None,
            clip_override: None,
        }
    }
}

/// Where a round of Mimic is up to.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
pub enum MimicStage {
    /// Everyone hears the clip: this is play number `.0`, counting from 0.
    Listen(u32),
    /// A countdown to recording.
    Ready,
    /// Everyone records an attempt.
    Record,
    /// The host waits for every attempt to arrive.
    Collect,
    /// Everyone hears the clip again, before the attempts.
    Original,
    /// Everyone hears attempt `.0` of [`MimicRound::scores`], then its score.
    Attempt(usize),
    /// The round's scores and everyone's points so far.
    Summary,
}

/// How one player's attempt scored.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct AttemptScore {
    pub player: PeerId,
    /// The player's name and colour, kept in case they leave.
    pub name: String,
    pub color: u8,
    pub similarity: Similarity,
    /// Why it scored nothing, if it did: "no attempt", "no microphone" or "silent". Usually
    /// empty.
    pub note: String,
    /// How long the attempt plays, in seconds.
    pub secs: f32,
}

/// One player's points over the rounds so far.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct MimicTotal {
    pub player: PeerId,
    pub name: String,
    pub color: u8,
    pub points: u32,
}

/// The game of Mimic being played, replicated from the host to every peer.
#[derive(Component, Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct MimicRound {
    /// This round, counting from 1.
    pub round: u32,
    pub total_rounds: u32,
    /// Which of [`CLIPS`] everyone mimics this round.
    pub clip: usize,
    /// How long the clip plays, in seconds.
    pub clip_secs: f32,
    /// How many times the clip plays before recording.
    pub plays: u32,
    /// Seconds of quiet at the start of every stage that plays the clip, before it starts. The
    /// same lead-in comes before the clip's bars while recording, for timing an attempt.
    pub lead_in: f32,
    pub stage: MimicStage,
    /// Goes up by one at every change of stage (including from one attempt to the next), so
    /// peers can tell when a stage starts.
    pub step: u32,
    /// How long this stage lasts, in seconds. During [`MimicStage::Collect`], at most this long.
    pub step_secs: f32,
    /// How long everyone records for this round, in seconds.
    pub record_secs: f32,
    /// Who the host has an attempt from this round.
    pub submitted: Vec<PeerId>,
    /// This round's attempts and their scores, in the order they play back (worst first). Filled
    /// in once every attempt is in.
    pub scores: Vec<AttemptScore>,
    /// Everyone's points so far, in seat order.
    pub totals: Vec<MimicTotal>,
}

impl MimicRound {
    /// The clip everyone mimics this round.
    pub fn clip(&self) -> Option<&'static Clip> {
        CLIPS.get(self.clip)
    }
}

/// Client to host: this player's attempt for round `round`. `voice` is `None` when they have no
/// microphone.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct AttemptUpload {
    pub round: u32,
    pub voice: Option<EncodedVoice>,
}

/// Host to client: `player`'s attempt for round `round`, to play back.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct AttemptAudio {
    pub round: u32,
    pub player: PeerId,
    pub voice: EncodedVoice,
}

/// The channel attempts travel on, both ways. Reliable: an attempt is too big for one packet,
/// and every piece of it has to arrive.
pub struct MimicChannel;

/// Every peer: the attempts this peer can play back this round, its own included.
#[derive(Resource, Debug, Default)]
pub struct HeardAttempts {
    round: u32,
    voices: Vec<(PeerId, EncodedVoice)>,
}

impl HeardAttempts {
    /// Keep `player`'s attempt for `round`, forgetting any from earlier rounds.
    pub fn insert(&mut self, round: u32, player: PeerId, voice: EncodedVoice) {
        if round != self.round {
            self.round = round;
            self.voices.clear();
        }
        match self.voices.iter_mut().find(|(id, _)| *id == player) {
            Some(entry) => entry.1 = voice,
            None => self.voices.push((player, voice)),
        }
    }

    /// `player`'s attempt for `round`, if this peer has it.
    pub fn get(&self, round: u32, player: PeerId) -> Option<&EncodedVoice> {
        if round != self.round {
            return None;
        }
        self.voices
            .iter()
            .find(|(id, _)| *id == player)
            .map(|(_, voice)| voice)
    }
}

/// Every peer: this peer's own recording.
#[derive(Resource, Debug, Default)]
struct LocalRecording {
    /// The last round this peer recorded (or is recording) an attempt for.
    round: Option<u32>,
    /// Seconds of lead-in left before opening the microphone (so speakers don't record `go.wav`).
    delay: f32,
    /// Seconds still to record, while recording.
    left: Option<f32>,
    /// Whether the recording started, rather than failing for want of a microphone.
    started: bool,
    /// Whether this game has already warned that there's no microphone.
    warned: bool,
}

/// Host only: what the host keeps to itself while running a game of Mimic.
#[derive(Resource, Debug, Default)]
pub struct MimicDirector {
    /// Clips not yet played, the next one last.
    clips: Vec<usize>,
    /// The clip everyone mimics this round, described for scoring.
    target: Features,
    /// Attempts in this round: `None` for a player with no microphone.
    attempts: Vec<(PeerId, Option<EncodedVoice>)>,
    /// Seconds until the stage ends.
    step_left: f32,
    rounds_finished: u32,
    over: bool,
}

/// Command: this player's attempt for `round` is ready. The host takes its own straight away; a
/// joiner sends an [`AttemptUpload`]. Either way, it's kept to play back.
#[derive(Debug, Clone)]
pub struct SubmitAttempt {
    pub round: u32,
    pub voice: Option<EncodedVoice>,
}

impl Command for SubmitAttempt {
    type Out = ();

    fn apply(self, world: &mut World) {
        let me = world
            .query_filtered::<&LocalId, (With<Client>, With<Connected>)>()
            .iter(world)
            .next()
            .map(|id| id.0);
        let Some(me) = me else {
            warn!("Can't send a Mimic attempt: not connected");
            return;
        };
        if let Some(voice) = &self.voice {
            world
                .resource_mut::<HeardAttempts>()
                .insert(self.round, me, voice.clone());
        }
        if world.run_system_cached(is_host).unwrap_or(false) {
            if let Err(err) =
                world.run_system_cached_with(accept_attempt, (me, self.round, self.voice))
            {
                error!("Couldn't take the host's own Mimic attempt: {err}");
            }
            return;
        }
        let mut senders = world
            .query_filtered::<&mut MessageSender<AttemptUpload>, (With<Client>, With<Connected>)>();
        match senders.iter_mut(world).next() {
            Some(mut sender) => {
                match &self.voice {
                    Some(voice) => debug!(
                        "Sending the Mimic attempt for round {} ({:.1} s, {} bytes)",
                        self.round,
                        voice.secs(),
                        voice.data.len()
                    ),
                    None => debug!(
                        "Telling the host there's no Mimic attempt for round {}: no microphone",
                        self.round
                    ),
                }
                sender.send::<MimicChannel>(AttemptUpload {
                    round: self.round,
                    voice: self.voice,
                });
            }
            None => warn!("Can't send a Mimic attempt: not connected"),
        }
    }
}

/// Registers Mimic's replicated round, its messages, and the host's round logic.
pub struct MimicRoundPlugin;

impl Plugin for MimicRoundPlugin {
    fn build(&self, app: &mut App) {
        app.component::<MimicRound>().replicate();
        app.add_channel::<MimicChannel>(ChannelSettings {
            mode: ChannelMode::UnorderedReliable(ReliableSettings::default()),
            ..default()
        })
        .add_direction(NetworkDirection::Bidirectional);
        app.register_message::<AttemptUpload>()
            .add_direction(NetworkDirection::ClientToServer);
        app.register_message::<AttemptAudio>()
            .add_direction(NetworkDirection::ServerToClient);

        app.init_resource::<MimicRules>();
        app.init_resource::<HeardAttempts>();
        app.init_resource::<LocalRecording>();
        app.add_systems(
            OnEnter(PHASE),
            (forget_attempts, start_match.run_if(is_host)),
        );
        app.add_systems(OnExit(PHASE), (forget_attempts, stop_recording, end_match));
        app.add_systems(
            Update,
            (
                (receive_attempts, advance_round)
                    .chain()
                    .run_if(is_host)
                    .run_if(resource_exists::<MimicDirector>),
                receive_attempt_audio,
                record_attempt,
            )
                .run_if(in_state(PHASE)),
        );
    }
}

/// Every peer, starting and ending a game: forget the last game's attempts and recording.
fn forget_attempts(mut commands: Commands) {
    commands.insert_resource(HeardAttempts::default());
    commands.insert_resource(LocalRecording::default());
}

/// Host only, leaving the game: drop what the host kept to run it.
fn end_match(mut commands: Commands) {
    commands.remove_resource::<MimicDirector>();
}

/// Every peer, leaving the game: stop a recording still going.
fn stop_recording(voice: Option<ResMut<VoiceInput>>) {
    if let Some(mut voice) = voice {
        voice.0.stop();
    }
}

/// Read clip `clip`'s WAV file (from `assets/` on disk in `dev` builds, or from the embedded
/// assets table in single-file release builds), for the host to score attempts against.
#[cfg(feature = "dev")]
pub fn load_clip(clip: &Clip) -> Result<VoiceClip, String> {
    let path = FileAssetReader::get_base_path()
        .join("assets")
        .join(clip.file);
    let bytes = std::fs::read(&path).map_err(|err| format!("{}: {err}", path.display()))?;
    VoiceClip::from_wav(&bytes).map_err(|err| format!("{}: {err}", path.display()))
}

/// Read clip `clip`'s WAV file from the compile-time embedded assets, for the host to score
/// attempts against.
#[cfg(not(feature = "dev"))]
pub fn load_clip(clip: &Clip) -> Result<VoiceClip, String> {
    let bytes = crate::embedded_assets::get(clip.file)
        .ok_or_else(|| format!("embedded asset missing: {}", clip.file))?;
    VoiceClip::from_wav(bytes).map_err(|err| format!("{}: {err}", clip.file))
}

/// Every clip, in a random order.
fn shuffled_clips() -> Vec<usize> {
    let mut clips: Vec<usize> = (0..CLIPS.len()).collect();
    clips.shuffle(&mut rand::rng());
    clips
}

fn start_match(
    rules: Res<MimicRules>,
    settings: Res<MinigameSettings>,
    participants: Single<&Participants>,
    players: Query<&Player>,
    mut commands: Commands,
) {
    let total_rounds = rules
        .rounds_override
        .unwrap_or_else(|| settings.get(ROUNDS_SETTING))
        .max(1);
    let totals: Vec<MimicTotal> = participants
        .0
        .iter()
        .filter_map(|id| players.iter().find(|player| player.id == *id))
        .map(|player| MimicTotal {
            player: player.id,
            name: player.name.clone(),
            color: player.color,
            points: 0,
        })
        .collect();
    let mut director = MimicDirector {
        clips: shuffled_clips(),
        ..MimicDirector::default()
    };
    let mut round = MimicRound {
        round: 0,
        total_rounds,
        clip: 0,
        clip_secs: 0.0,
        plays: 0,
        lead_in: rules.lead_in.as_secs_f32(),
        stage: MimicStage::Ready,
        step: 0,
        step_secs: 0.0,
        record_secs: 0.0,
        submitted: Vec::new(),
        scores: Vec::new(),
        totals,
    };
    info!(
        "Mimic starts: {total_rounds} round{} for {} players",
        if total_rounds == 1 { "" } else { "s" },
        round.totals.len()
    );
    if !begin_round(&mut round, &mut director, &rules) {
        error!("Abandoning Mimic: none of its sound clips could be read");
        commands.trigger(MinigameEnded::Abandoned);
        return;
    }
    commands.spawn((
        round,
        DespawnOnExit(PHASE),
        Replicate::to_clients(NetworkTarget::All),
    ));
    commands.insert_resource(director);
}

/// Pick the next clip and start the next round on it. `false` if no clip could be read.
fn begin_round(round: &mut MimicRound, director: &mut MimicDirector, rules: &MimicRules) -> bool {
    let Some((index, clip)) = next_clip(director, rules.clip_override) else {
        return false;
    };
    round.round += 1;
    round.clip = index;
    round.clip_secs = clip.secs();
    round.plays = rules.listen_plays;
    round.record_secs = rules
        .record_override
        .map_or_else(|| record_secs(round.clip_secs), |time| time.as_secs_f32());
    round.submitted.clear();
    round.scores.clear();
    director.target = Features::of(&clip);
    director.attempts.clear();
    info!(
        "Mimic round {} of {}: {} ({:.1} s)",
        round.round, round.total_rounds, CLIPS[index].name, round.clip_secs
    );
    if round.plays > 0 {
        let secs = listen_secs(round, rules);
        enter(round, director, MimicStage::Listen(0), secs);
    } else {
        enter(
            round,
            director,
            MimicStage::Ready,
            rules.ready.as_secs_f32(),
        );
    }
    true
}

/// The next clip that can be read (`only`, if set), and its samples.
fn next_clip(director: &mut MimicDirector, only: Option<usize>) -> Option<(usize, VoiceClip)> {
    if let Some(index) = only {
        let clip = CLIPS.get(index)?;
        return load_clip(clip)
            .inspect_err(|err| error!("Can't use Mimic clip {}: {err}", clip.name))
            .ok()
            .map(|samples| (index, samples));
    }
    for _ in 0..CLIPS.len() {
        if director.clips.is_empty() {
            director.clips = shuffled_clips();
        }
        let index = director.clips.pop()?;
        match load_clip(&CLIPS[index]) {
            Ok(clip) if !clip.samples.is_empty() => return Some((index, clip)),
            Ok(_) => error!("Skipping Mimic clip {}: it's empty", CLIPS[index].name),
            Err(err) => error!("Skipping Mimic clip {}: {err}", CLIPS[index].name),
        }
    }
    None
}

/// Move the round on to `stage`, lasting `secs`.
fn enter(round: &mut MimicRound, director: &mut MimicDirector, stage: MimicStage, secs: f32) {
    debug!(
        "Mimic round {}: {:?} -> {stage:?} ({secs:.1} s)",
        round.round, round.stage
    );
    round.stage = stage;
    round.step += 1;
    round.step_secs = secs;
    director.step_left = secs;
}

/// How long `secs` of sound takes in the playback.
fn playback_secs(secs: f32, rules: &MimicRules) -> f32 {
    rules
        .playback_override
        .map_or(secs, |time| time.as_secs_f32())
}

fn listen_secs(round: &MimicRound, rules: &MimicRules) -> f32 {
    round.lead_in + playback_secs(round.clip_secs, rules) + rules.listen_gap.as_secs_f32()
}

/// Host only: take attempts joiners send.
fn receive_attempts(
    mut links: Query<(&RemoteId, &mut MessageReceiver<AttemptUpload>), With<ClientOf>>,
    mut commands: Commands,
) {
    for (remote, mut receiver) in &mut links {
        for upload in receiver.receive() {
            commands.run_system_cached_with(accept_attempt, (remote.0, upload.round, upload.voice));
        }
    }
}

/// Host only: the links to every joiner, to pass attempts on (leaving out the host's own client).
type ForwardLinks<'w, 's> = Query<
    'w,
    's,
    (&'static RemoteId, &'static mut MessageSender<AttemptAudio>),
    (With<ClientOf>, Without<Client>),
>;

/// Host only: keep `player`'s attempt for round `round` if it's on time and in order, and pass
/// it on to every other joiner to play back.
fn accept_attempt(
    In((player, round_number, voice)): In<(PeerId, u32, Option<EncodedVoice>)>,
    participants: Single<&Participants>,
    players: Query<&Player>,
    round: Option<Single<&mut MimicRound>>,
    director: Option<ResMut<MimicDirector>>,
    mut forward: ForwardLinks,
    mut heard: ResMut<HeardAttempts>,
) {
    let name = players
        .iter()
        .find(|p| p.id == player)
        .map_or_else(|| "?".to_string(), |p| p.name.clone());
    let (Some(mut round), Some(mut director)) = (round, director) else {
        warn!("Ignoring a Mimic attempt from {name} ({player:?}): no game of Mimic is on");
        return;
    };
    if !participants.contains(player) {
        warn!("Ignoring a Mimic attempt from {name} ({player:?}): not playing");
        return;
    }
    if round_number != round.round {
        warn!(
            "Ignoring {name}'s ({player:?}) Mimic attempt for round {round_number}: it's round {}",
            round.round
        );
        return;
    }
    if !matches!(round.stage, MimicStage::Record | MimicStage::Collect) {
        warn!(
            "Ignoring {name}'s ({player:?}) Mimic attempt for round {round_number}: it came during {:?}",
            round.stage
        );
        return;
    }
    if round.submitted.contains(&player) {
        warn!("Ignoring {name}'s ({player:?}) second Mimic attempt for round {round_number}");
        return;
    }
    if let Some(Err(err)) = voice.as_ref().map(EncodedVoice::check) {
        warn!("Refusing {name}'s ({player:?}) Mimic attempt for round {round_number}: {err}");
        return;
    }
    match &voice {
        Some(voice) => {
            debug!(
                "Got {name}'s ({player:?}) Mimic attempt for round {round_number} ({:.1} s, {} bytes)",
                voice.secs(),
                voice.data.len()
            );
            heard.insert(round_number, player, voice.clone());
            for (remote, mut sender) in &mut forward {
                if remote.0 != player {
                    sender.send::<MimicChannel>(AttemptAudio {
                        round: round_number,
                        player,
                        voice: voice.clone(),
                    });
                }
            }
        }
        None => debug!(
            "{name} ({player:?}) has no microphone: no Mimic attempt for round {round_number}"
        ),
    }
    round.submitted.push(player);
    director.attempts.push((player, voice));
}

/// Bundled host state for advancing Mimic's round stages.
#[derive(SystemParam)]
struct RoundAdvanceState<'w, 's> {
    rules: Res<'w, MimicRules>,
    party_stats: Option<ResMut<'w, PartyStats>>,
    participants: Single<'w, 's, &'static Participants>,
    players: Query<'w, 's, &'static Player>,
    round: Single<'w, 's, &'static mut MimicRound>,
    director: ResMut<'w, MimicDirector>,
}

/// Host only: move the round through its stages, score the attempts once they're in, and end the
/// game after the last round (or if fewer than two players are left).
fn advance_round(time: Res<Time>, mut state: RoundAdvanceState, mut commands: Commands) {
    if state.director.over {
        return;
    }
    let present: Vec<PeerId> = state
        .participants
        .0
        .iter()
        .copied()
        .filter(|id| state.players.iter().any(|player| player.id == *id))
        .collect();
    if present.len() < 2 {
        if state.director.rounds_finished == 0 {
            state.director.over = true;
            info!(
                "Abandoning Mimic in round {}: {} of its players left",
                state.round.round,
                state.participants.0.len() - present.len()
            );
            commands.trigger(MinigameEnded::Abandoned);
        } else {
            info!("Ending Mimic early: only {} player left", present.len());
            finish(&mut state.director, &state.round.totals, &mut commands);
        }
        return;
    }

    state.director.step_left -= time.delta_secs();
    let everyone_in = present.iter().all(|id| state.round.submitted.contains(id));
    let collected = state.round.stage == MimicStage::Collect && everyone_in;
    if state.director.step_left > 0.0 && !collected {
        return;
    }

    match state.round.stage {
        MimicStage::Listen(play) if play + 1 < state.round.plays => {
            let secs = listen_secs(&state.round, &state.rules);
            enter(
                &mut state.round,
                &mut state.director,
                MimicStage::Listen(play + 1),
                secs,
            );
        }
        MimicStage::Listen(_) => {
            enter(
                &mut state.round,
                &mut state.director,
                MimicStage::Ready,
                state.rules.ready.as_secs_f32(),
            );
        }
        MimicStage::Ready => {
            let secs = state.round.lead_in + state.round.record_secs;
            enter(
                &mut state.round,
                &mut state.director,
                MimicStage::Record,
                secs,
            );
        }
        MimicStage::Record => {
            enter(
                &mut state.round,
                &mut state.director,
                MimicStage::Collect,
                state.rules.collect_timeout.as_secs_f32(),
            );
        }
        MimicStage::Collect => {
            if !everyone_in {
                let missing: Vec<&str> = present
                    .iter()
                    .filter(|id| !state.round.submitted.contains(id))
                    .filter_map(|id| state.players.iter().find(|p| p.id == *id))
                    .map(Player::name)
                    .collect();
                info!(
                    "Stopped waiting for Mimic attempts in round {}: none from {}",
                    state.round.round,
                    missing.join(", ")
                );
            }
            state.round.scores =
                score_attempts(&state.round, &state.director, &present, &state.players);
            if let Some(stats) = state.party_stats.as_deref_mut() {
                for score in &state.round.scores {
                    stats.record_mimic_score(score.player, score.similarity.score);
                }
            }
            let secs = state.round.lead_in
                + playback_secs(state.round.clip_secs, &state.rules)
                + state.rules.reveal.as_secs_f32();
            enter(
                &mut state.round,
                &mut state.director,
                MimicStage::Original,
                secs,
            );
        }
        MimicStage::Original | MimicStage::Attempt(_) => {
            let next = match state.round.stage {
                MimicStage::Attempt(index) => index + 1,
                _ => 0,
            };
            if let Some(attempt) = state.round.scores.get(next) {
                let secs =
                    playback_secs(attempt.secs, &state.rules) + state.rules.reveal.as_secs_f32();
                enter(
                    &mut state.round,
                    &mut state.director,
                    MimicStage::Attempt(next),
                    secs,
                );
            } else {
                let round: &mut MimicRound = &mut state.round;
                for score in &round.scores {
                    let total = round.totals.iter_mut().find(|t| t.player == score.player);
                    if let Some(total) = total {
                        total.points += score.similarity.score;
                    }
                }
                state.director.rounds_finished += 1;
                enter(
                    round,
                    &mut state.director,
                    MimicStage::Summary,
                    state.rules.round_pause.as_secs_f32(),
                );
            }
        }
        MimicStage::Summary => {
            if state.round.round >= state.round.total_rounds {
                finish(&mut state.director, &state.round.totals, &mut commands);
            } else if !begin_round(&mut state.round, &mut state.director, &state.rules) {
                error!("Ending Mimic early: none of its sound clips could be read");
                finish(&mut state.director, &state.round.totals, &mut commands);
            }
        }
    }
}

/// Score every attempt in `round` against the clip, worst first. Players who left without an
/// attempt are left out.
fn score_attempts(
    round: &MimicRound,
    director: &MimicDirector,
    present: &[PeerId],
    players: &Query<&Player>,
) -> Vec<AttemptScore> {
    let clip = round.clip().map_or("?", |clip| clip.name);
    let mut scores: Vec<AttemptScore> = round
        .totals
        .iter()
        .filter_map(|total| {
            let attempt = director
                .attempts
                .iter()
                .find(|(id, _)| *id == total.player)
                .map(|(_, voice)| voice);
            if attempt.is_none() && !present.contains(&total.player) {
                return None;
            }
            let (name, color) = players
                .iter()
                .find(|player| player.id == total.player)
                .map_or((total.name.clone(), total.color), |player| {
                    (player.name.clone(), player.color)
                });
            let (similarity, note, secs) = match attempt {
                None => (Similarity::default(), "no attempt", 0.0),
                Some(None) => (Similarity::default(), "no microphone", 0.0),
                Some(Some(voice)) => {
                    let features = Features::of(&voice.decode());
                    if features.is_silent() {
                        (Similarity::default(), "silent", voice.secs())
                    } else {
                        (compare(&director.target, &features), "", voice.secs())
                    }
                }
            };
            debug!(
                "{name} ({:?}) scored {} mimicking {clip} (pitch {}, rhythm {}, tone {}, length {}){}",
                total.player,
                similarity.score,
                similarity.pitch,
                similarity.rhythm,
                similarity.tone,
                similarity.length,
                if note.is_empty() {
                    String::new()
                } else {
                    format!(": {note}")
                }
            );
            Some(AttemptScore {
                player: total.player,
                name,
                color,
                similarity,
                note: note.into(),
                secs,
            })
        })
        .collect();
    scores.sort_by(|a, b| {
        a.similarity
            .score
            .cmp(&b.similarity.score)
            .then_with(|| a.name.cmp(&b.name))
    });
    scores
}

fn finish(director: &mut MimicDirector, totals: &[MimicTotal], commands: &mut Commands) {
    director.over = true;
    let placements = mimic_placements(totals);
    let summary = format!(
        "{} round{}",
        director.rounds_finished,
        if director.rounds_finished == 1 {
            ""
        } else {
            "s"
        }
    );
    let winners: Vec<&str> = placements
        .iter()
        .filter(|placement| placement.place == 1)
        .map(|placement| placement.name.as_str())
        .collect();
    info!("Mimic over ({summary}): won by {}", winners.join(" and "));
    commands.trigger(MinigameEnded::Won(MinigameResult {
        placements,
        summary,
    }));
}

/// Everyone ranked by points, most first. Equal points share a place.
pub fn mimic_placements(totals: &[MimicTotal]) -> Vec<Placement> {
    let mut ordered: Vec<&MimicTotal> = totals.iter().collect();
    ordered.sort_by_key(|total| std::cmp::Reverse(total.points));
    let mut placements = Vec::with_capacity(ordered.len());
    let mut place = 1;
    let mut last = None;
    for (index, total) in ordered.into_iter().enumerate() {
        if last != Some(total.points) {
            place = index as u32 + 1;
            last = Some(total.points);
        }
        placements.push(Placement {
            player: total.player,
            name: total.name.clone(),
            color: total.color,
            place,
            note: format!("{} points", total.points),
        });
    }
    placements
}

/// Every peer: keep the attempts the host passes on, to play back.
fn receive_attempt_audio(
    mut links: Query<&mut MessageReceiver<AttemptAudio>, With<Client>>,
    mut heard: ResMut<HeardAttempts>,
) {
    for mut receiver in &mut links {
        for audio in receiver.receive() {
            if let Err(err) = audio.voice.check() {
                warn!(
                    "Ignoring {:?}'s Mimic attempt for round {} from the host: {err}",
                    audio.player, audio.round
                );
                continue;
            }
            debug!(
                "Heard {:?}'s Mimic attempt for round {} ({:.1} s)",
                audio.player,
                audio.round,
                audio.voice.secs()
            );
            heard.insert(audio.round, audio.player, audio.voice);
        }
    }
}

/// Every peer playing: record an attempt while the round is recording, for its recording time,
/// then send it with [`SubmitAttempt`].
fn record_attempt(
    time: Res<Time>,
    round: Option<Single<&MimicRound>>,
    participants: Single<&Participants>,
    local: Query<&LocalId, (With<Client>, With<Connected>)>,
    mut voice: Option<ResMut<VoiceInput>>,
    mut recording: ResMut<LocalRecording>,
    mut commands: Commands,
) {
    let Some(round) = round else {
        return;
    };
    let Some(me) = local_peer_id(&local) else {
        return;
    };
    if !participants.contains(me) {
        return;
    }
    let recording_now = matches!(round.stage, MimicStage::Record | MimicStage::Collect);
    if recording.left.is_some() && (!recording_now || recording.round != Some(round.round)) {
        // The round moved past collecting (or on to a new round) before this recording finished:
        // stop and discard it instead of sending a late attempt or tagging it for the next round.
        recording.left = None;
        recording.delay = 0.0;
        if recording.started
            && let Some(voice) = voice.as_mut()
        {
            voice.0.stop();
        }
        recording.started = false;
    }
    if recording.left.is_none() && recording_now && recording.round != Some(round.round) {
        recording.round = Some(round.round);
        recording.delay = round.lead_in;
        recording.left = Some(round.record_secs);
        recording.started = false;
    }
    if recording.left.is_none() {
        return;
    }
    if recording.delay > 0.0 {
        recording.delay -= time.delta_secs();
        if recording.delay > 0.0 {
            return;
        }
    }
    if !recording.started {
        let started = match voice.as_mut() {
            Some(voice) => voice.0.start(),
            None => Err("no microphone".into()),
        };
        recording.started = started.is_ok();
        match started {
            Ok(()) => debug!(
                "Recording a Mimic attempt for round {} ({:.1} s)",
                round.round, round.record_secs
            ),
            Err(err) if !recording.warned => {
                recording.warned = true;
                warn!("Can't record Mimic attempts: {err}");
            }
            Err(err) => debug!("Can't record a Mimic attempt: {err}"),
        }
    }
    let Some(left) = recording.left.as_mut() else {
        return;
    };
    *left -= time.delta_secs();
    if *left > 0.0 && recording.started {
        return;
    }
    recording.left = None;
    let clip = if recording.started {
        voice.as_mut().and_then(|voice| voice.0.stop())
    } else {
        None
    };
    let attempt_round = recording.round.unwrap_or(round.round);
    let encoded = clip.map(|clip| {
        if clip.peak() <= f32::EPSILON {
            warn!(
                "The Mimic attempt for round {attempt_round} is silent: is the microphone muted or blocked?"
            );
        } else {
            debug!(
                "Recorded a Mimic attempt for round {attempt_round} ({:.1} s)",
                clip.secs()
            );
        }
        EncodedVoice::encode(&clip)
    });
    commands.queue(SubmitAttempt {
        round: attempt_round,
        voice: encoded,
    });
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use bevy::ecs::system::RunSystemOnce;
    use bevy::prelude::*;
    use lightyear::prelude::{Client, Connected, LocalId, PeerId, RemoteId};

    use super::{
        HeardAttempts, LocalRecording, MimicRound, MimicStage, MimicTotal, load_clip,
        mimic_placements, record_attempt,
    };
    use crate::minigames::mimic::audio::{EncodedVoice, VoiceClip};
    use crate::minigames::mimic::config::{CLIPS, MAX_RECORD_SECS, VOICE_RATE};
    use crate::minigames::mimic::voice::{CannedVoice, VoiceInput};
    use crate::minigames::outcome::Participants;

    fn total(id: u64, points: u32) -> MimicTotal {
        MimicTotal {
            player: PeerId::Netcode(id),
            name: format!("P{id}"),
            color: 0,
            points,
        }
    }

    #[test]
    fn most_points_wins_and_equal_points_share_a_place() {
        let placements = mimic_placements(&[total(1, 120), total(2, 200), total(3, 120)]);
        let places: Vec<(String, u32)> = placements
            .iter()
            .map(|p| (p.name.clone(), p.place))
            .collect();
        assert_eq!(
            places,
            [("P2".into(), 1), ("P1".into(), 2), ("P3".into(), 2)]
        );
        assert_eq!(placements[0].note, "200 points");
    }

    #[test]
    fn heard_attempts_are_forgotten_in_the_next_round() {
        let voice = EncodedVoice {
            rate: VOICE_RATE,
            len: 2,
            data: vec![0],
        };
        let mut heard = HeardAttempts::default();
        heard.insert(1, PeerId::Netcode(1), voice.clone());
        assert!(heard.get(1, PeerId::Netcode(1)).is_some());
        assert!(heard.get(1, PeerId::Netcode(2)).is_none());
        heard.insert(2, PeerId::Netcode(2), voice);
        assert!(heard.get(1, PeerId::Netcode(1)).is_none());
        assert!(heard.get(2, PeerId::Netcode(2)).is_some());
    }

    #[test]
    fn every_clip_can_be_read_and_fits_the_recording_time() {
        for clip in CLIPS {
            let samples = load_clip(clip).unwrap_or_else(|err| panic!("{err}"));
            let secs = samples.secs();
            assert!(
                (0.5..=MAX_RECORD_SECS - 1.0).contains(&secs),
                "{} is {secs:.1} s",
                clip.name
            );
        }
    }

    fn recording_world(me: PeerId, stage: MimicStage) -> World {
        let mut world = World::new();
        let mut time = Time::<()>::default();
        time.advance_by(Duration::from_millis(100));
        world.insert_resource(time);
        world.insert_resource(HeardAttempts::default());
        world.insert_resource(LocalRecording::default());
        world.insert_resource(VoiceInput(Box::new(CannedVoice::new(VoiceClip {
            rate: 12_000,
            samples: vec![0.5; 1200],
        }))));
        world.spawn((Client, Connected, LocalId(me), RemoteId(PeerId::Server)));
        world.spawn(Participants(vec![me]));
        world.spawn(MimicRound {
            round: 1,
            total_rounds: 3,
            clip: 0,
            clip_secs: 1.0,
            plays: 0,
            lead_in: 0.0,
            stage,
            step: 1,
            step_secs: 2.0,
            record_secs: 2.0,
            submitted: Vec::new(),
            scores: Vec::new(),
            totals: Vec::new(),
        });
        world
    }

    #[test]
    fn a_recording_still_running_after_collect_is_discarded() {
        let me = PeerId::Netcode(1);
        let mut world = recording_world(me, MimicStage::Record);
        world.run_system_once(record_attempt).unwrap();
        assert!(world.resource::<LocalRecording>().left.is_some());

        // Host timed out Collect and moved to Original while this peer was still recording.
        world
            .query::<&mut MimicRound>()
            .single_mut(&mut world)
            .unwrap()
            .stage = MimicStage::Original;
        world.run_system_once(record_attempt).unwrap();

        assert!(world.resource::<LocalRecording>().left.is_none());
        assert!(world.resource::<VoiceInput>().0.peek(0).is_none());
        assert!(world.resource::<HeardAttempts>().get(1, me).is_none());
    }

    #[test]
    fn a_recording_from_an_earlier_round_is_replaced_when_the_next_round_starts() {
        let me = PeerId::Netcode(1);
        let mut world = recording_world(me, MimicStage::Record);
        world.run_system_once(record_attempt).unwrap();
        assert_eq!(world.resource::<LocalRecording>().round, Some(1));

        // Round 2 starts recording before round 1's local timer ran out.
        {
            let mut round = world
                .query::<&mut MimicRound>()
                .single_mut(&mut world)
                .unwrap();
            round.round = 2;
            round.stage = MimicStage::Record;
        }
        world.run_system_once(record_attempt).unwrap();

        let state = world.resource::<LocalRecording>();
        assert_eq!(state.round, Some(2));
        assert!(state.left.is_some());
        assert!(world.resource::<HeardAttempts>().get(1, me).is_none());
        assert!(world.resource::<HeardAttempts>().get(2, me).is_none());
    }

    #[test]
    fn recording_waits_for_lead_in_so_the_go_sound_is_not_captured() {
        let me = PeerId::Netcode(1);
        let mut world = recording_world(me, MimicStage::Record);
        world
            .query::<&mut MimicRound>()
            .single_mut(&mut world)
            .unwrap()
            .lead_in = 0.25;

        // First 100 ms tick: still waiting for lead_in, mic must not be recording.
        world.run_system_once(record_attempt).unwrap();
        assert!(!world.resource::<LocalRecording>().started);
        assert!(world.resource::<VoiceInput>().0.peek(0).is_none());

        // Advance past 250 ms lead_in.
        for _ in 0..2 {
            world
                .resource_mut::<Time<()>>()
                .advance_by(Duration::from_millis(100));
            world.run_system_once(record_attempt).unwrap();
        }
        assert!(world.resource::<LocalRecording>().started);
        assert!(world.resource::<VoiceInput>().0.peek(0).is_some());
    }
}
