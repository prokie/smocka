//! A game of Pong Royale, as the host runs it: setting up the polygon arena, moving the ball,
//! tracking lives, shrinking the arena whenever a player goes out or leaves, and ending the game.
//! Every peer sees it through the replicated [`ArenaState`], [`Paddle`]s, [`Lives`], and ball.

use bevy::prelude::*;
use lightyear::prelude::*;
use rand::RngExt;
use serde::{Deserialize, Serialize};

use super::arena::{ArenaLayout, ArenaPaddles, serve_velocity, step_ball};
use super::config::{MAX_PLAYERS, MIN_PLAYERS};
use super::paddles::{Lives, Paddle, PaddlePosition, PreviousPaddlePosition, spawn_paddle};
use super::{LIVES_SETTING, PHASE, RoyaleRules, RoyaleSystems};
use smocka_shared::minigames::countdown::{StartTick, countdown_ticks};
use smocka_shared::minigames::outcome::{MinigameEnded, MinigameResult, Participants, Placement};
use smocka_shared::minigames::pong_paddle::{PaddleShape, PlayerPaddleShape};
use smocka_shared::minigames::settings::MinigameSettings;
use smocka_shared::network::is_host;
use smocka_shared::party::{Party, PartyStats};
use smocka_shared::players::{Player, local_peer_id};

/// Marks the ball.
#[derive(Component, Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
pub struct Ball;

/// Where the ball is. Interpolated on joiners.
#[derive(Component, Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
pub struct BallPosition(pub Vec2);

impl Ease for BallPosition {
    fn interpolating_curve_unbounded(start: Self, end: Self) -> impl Curve<Self> {
        FunctionCurve::new(Interval::UNIT, move |t| {
            BallPosition(start.0.lerp(end.0, t))
        })
    }
}

/// The ball's velocity. Host only: joiners only need [`BallPosition`].
#[derive(Component, Clone, Copy, Debug, PartialEq)]
pub struct BallVelocity(pub Vec2);

/// Visual/audio cue for the most recent knockout, replicated inside [`ArenaState`] so every peer
/// plays the knockout sound and particle burst at the eliminated player's old goal.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
pub struct KnockoutCue {
    /// Index into [`player_color`](smocka_shared::players::player_color).
    pub color: u8,
    /// Midpoint of the knocked-out player's goal line before the arena shrank, in world units.
    pub position: Vec2,
    /// Unit vector pointing from that goal into the arena.
    pub inward: Vec2,
}

/// Replicated state of the shrinking polygon arena, owned by the host.
#[derive(Component, Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
pub struct ArenaState {
    /// Number of active players / open goals (`2..=8`).
    pub players: u8,
    /// Incremented on every knockout or disconnect shrink so clients react once per event.
    pub revision: u32,
    /// Tick on which paddles and the ball may move again after the initial countdown or a
    /// mid-match arena shrink.
    pub resume_tick: Tick,
    /// Set when the latest `revision` came from a knockout (cleared on a disconnect shrink).
    pub last_knockout: Option<KnockoutCue>,
}

impl ArenaState {
    /// The polygon geometry for the current active player count.
    pub fn layout(&self) -> ArenaLayout {
        ArenaLayout::for_players(self.players)
    }
}

/// Run condition: the arena is not paused for a reshape transition on this tick.
pub fn arena_active(timeline: Res<LocalTimeline>, arena: Option<Single<&ArenaState>>) -> bool {
    arena.is_some_and(|arena| timeline.tick() >= arena.resume_tick)
}

/// A player who went out, as they were when they did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Out {
    pub owner: PeerId,
    pub name: String,
    pub color: u8,
}

impl From<&Paddle> for Out {
    fn from(paddle: &Paddle) -> Self {
        Self {
            owner: paddle.owner,
            name: paddle.name.clone(),
            color: paddle.color,
        }
    }
}

/// Host only: who's out so far, first out first. Exists while playing.
#[derive(Resource, Debug, Default)]
pub struct RoyaleDirector {
    out: Vec<Out>,
    /// Set once the game has handed control back to the session, so it only does that once.
    over: bool,
}

/// Registers the ball and [`ArenaState`], and runs the game on the host.
pub struct PlayPlugin;

impl Plugin for PlayPlugin {
    fn build(&self, app: &mut App) {
        app.component::<Ball>().replicate();
        app.component::<BallPosition>()
            .replicate()
            .add_linear_interpolation();
        app.component::<ArenaState>().replicate();

        app.add_systems(
            OnEnter(PHASE),
            (start_game, count_down_to_the_start).run_if(is_host),
        );
        app.add_systems(OnExit(PHASE), |mut commands: Commands| {
            commands.remove_resource::<RoyaleDirector>();
        });
        app.add_systems(
            FixedUpdate,
            (
                move_ball.in_set(RoyaleSystems::MoveBall),
                (shrink_on_disconnect, end_game)
                    .chain()
                    .in_set(RoyaleSystems::Finish),
            )
                .run_if(is_host)
                .run_if(resource_exists::<RoyaleDirector>),
        );
    }
}

/// Host only: seat up to [`MAX_PLAYERS`] [`Participants`] around a regular polygon, spawn the
/// [`ArenaState`], and serve the ball to one of them. During a [`Party`], each paddle's shape is
/// randomized; otherwise each player gets the shape they picked on the setup screen.
#[allow(clippy::too_many_arguments)]
fn start_game(
    settings: Res<MinigameSettings>,
    rules: Res<RoyaleRules>,
    timeline: Res<LocalTimeline>,
    fixed: Res<Time<Fixed>>,
    participants: Single<&Participants>,
    party: Option<Single<&Party>>,
    players: Query<(&Player, Option<&PlayerPaddleShape>, &ControlledBy)>,
    host: Query<&LocalId, (With<Client>, With<Connected>)>,
    mut commands: Commands,
) {
    let host = local_peer_id(&host);
    let lives = settings.get(LIVES_SETTING);
    let mut here: Vec<_> = participants
        .0
        .iter()
        .filter_map(|id| players.iter().find(|(player, _, _)| player.id == *id))
        .collect();
    here.truncate(MAX_PLAYERS);

    let player_count = here.len().clamp(MIN_PLAYERS, MAX_PLAYERS) as u8;
    let layout = ArenaLayout::for_players(player_count);
    let start = StartTick::after(timeline.tick(), rules.countdown, fixed.timestep());
    let in_party = party.is_some();
    let mut rng = rand::rng();

    for (seat, (player, picked_shape, link)) in here.iter().enumerate() {
        let shape = if in_party {
            PaddleShape::random(&mut rng)
        } else {
            picked_shape.map_or(PaddleShape::Classic, |shape| shape.0)
        };
        spawn_paddle(
            &mut commands,
            player,
            link.owner,
            seat as u8,
            shape,
            lives,
            host,
        );
    }

    commands.spawn((
        ArenaState {
            players: player_count,
            revision: 0,
            resume_tick: start.0,
            last_knockout: None,
        },
        DespawnOnExit(PHASE),
        Replicate::to_clients(NetworkTarget::All),
    ));

    let first = rng.random_range(0..player_count);
    let velocity = serve_velocity(layout, first, &mut rng);
    commands.spawn((
        Ball,
        BallPosition(Vec2::ZERO),
        BallVelocity(velocity),
        DespawnOnExit(PHASE),
        Replicate::to_clients(NetworkTarget::All),
        InterpolationTarget::to_clients(NetworkTarget::from_exclude(host)),
    ));

    commands.insert_resource(RoyaleDirector::default());

    let seated: Vec<String> = here
        .iter()
        .enumerate()
        .map(|(seat, (player, _, _))| format!("{} (seat {seat})", player.name()))
        .collect();
    info!(
        "Pong Royale ({player_count} players, {lives} lives each): {}. First serve to seat {first}",
        seated.join(", "),
    );
}

/// Host only: count down to the start (see [`countdown`](smocka_shared::minigames::countdown)).
fn count_down_to_the_start(
    rules: Res<RoyaleRules>,
    timeline: Res<LocalTimeline>,
    fixed: Res<Time<Fixed>>,
    mut commands: Commands,
) {
    let start = StartTick::after(timeline.tick(), rules.countdown, fixed.timestep());
    info!(
        "Pong Royale starts in {} s, on tick {}",
        rules.countdown.as_secs_f32().ceil() as u32,
        start.0.0
    );
    commands.spawn((
        start,
        DespawnOnExit(PHASE),
        Replicate::to_clients(NetworkTarget::All),
    ));
}

type PaddleState = (
    Entity,
    &'static mut Paddle,
    &'static mut PaddlePosition,
    Option<&'static mut PreviousPaddlePosition>,
    &'static mut Lives,
);

/// The active paddles the ball can meet this tick.
fn active_paddles(paddles: &Query<PaddleState>) -> ArenaPaddles {
    paddles.iter().fold(
        ArenaPaddles::default(),
        |acc, (_, paddle, position, previous, _)| {
            let prev_along = previous.map_or(position.0, |prev| prev.0);
            acc.with_shaped_paddle_step(paddle.seat, prev_along, position.0, paddle.shape)
        },
    )
}

/// Re-seat every surviving paddle (excluding `skip`) into `0..remaining` while preserving circular
/// order, reset their positions to centre, and update [`ArenaState`] for the smaller polygon.
fn reseat_and_shrink(
    paddles: &mut Query<PaddleState>,
    skip: Option<Entity>,
    arena: &mut ArenaState,
    rules: &RoyaleRules,
    timeline: &LocalTimeline,
    fixed: &Time<Fixed>,
    cue: Option<KnockoutCue>,
) {
    let mut survivors: Vec<(Entity, u8)> = paddles
        .iter()
        .filter(|(entity, _, _, _, lives)| Some(*entity) != skip && lives.0 > 0)
        .map(|(entity, paddle, _, _, _)| (entity, paddle.seat))
        .collect();
    survivors.sort_by_key(|(_, seat)| *seat);

    for (new_seat, (entity, _)) in survivors.iter().enumerate() {
        if let Ok((_, mut paddle, mut position, previous, _)) = paddles.get_mut(*entity) {
            paddle.seat = new_seat as u8;
            position.0 = 0.0;
            if let Some(mut previous) = previous {
                previous.0 = 0.0;
            }
        }
    }

    let pause_ticks = countdown_ticks(rules.reshape_pause, fixed.timestep()) as i32;
    arena.players = survivors.len().clamp(MIN_PLAYERS, MAX_PLAYERS) as u8;
    arena.revision += 1;
    arena.resume_tick = timeline.tick() + pause_ticks;
    arena.last_knockout = cue;
}

/// Host only: move the ball. When it goes into a goal, that seat's player loses a life, or at
/// their last, goes out and their side is removed as the polygon shrinks. Then the ball is served
/// again from the centre.
#[allow(clippy::too_many_arguments)]
fn move_ball(
    time: Res<Time>,
    rules: Res<RoyaleRules>,
    timeline: Res<LocalTimeline>,
    fixed: Res<Time<Fixed>>,
    mut party_stats: Option<ResMut<PartyStats>>,
    mut arena: Single<&mut ArenaState>,
    mut balls: Query<(&mut BallPosition, &mut BallVelocity), With<Ball>>,
    mut paddles: Query<PaddleState>,
    mut director: ResMut<RoyaleDirector>,
    mut commands: Commands,
) {
    if director.over {
        return;
    }
    let layout = arena.layout();
    let paddle_snapshot = active_paddles(&paddles);
    for (mut position, mut velocity) in &mut balls {
        let step = step_ball(
            layout,
            position.0,
            velocity.0,
            &paddle_snapshot,
            time.delta_secs(),
        );
        position.0 = step.position;
        velocity.0 = step.velocity;
        if let Some(hit_seat) = step.hit_paddle
            && let Some(stats) = party_stats.as_deref_mut()
            && let Some((_, paddle, _, _, _)) = paddles
                .iter()
                .find(|(_, paddle, _, _, _)| paddle.seat == hit_seat)
        {
            stats.record_paddle_save(paddle.owner);
        }
        let Some(seat) = step.goal else {
            continue;
        };

        let mut still_in = None;
        let mut knocked_out: Option<(Entity, KnockoutCue)> = None;
        if let Some((entity, paddle, _, _, mut lives)) = paddles
            .iter_mut()
            .find(|(_, paddle, _, _, _)| paddle.seat == seat)
        {
            lives.0 = lives.0.saturating_sub(1);
            if lives.0 > 0 {
                debug!(
                    "{} ({:?}) let the ball in on seat {seat}: {} lives left",
                    paddle.name, paddle.owner, lives.0
                );
                still_in = Some(seat);
            } else {
                let normal = layout.seat_normal(seat);
                let cue = KnockoutCue {
                    color: paddle.color,
                    position: normal * layout.apothem(),
                    inward: -normal,
                };
                info!("{} ({:?}) is out on seat {seat}", paddle.name, paddle.owner);
                director.out.push(Out::from(&*paddle));
                commands.entity(entity).despawn();
                knocked_out = Some((entity, cue));
            }
        }

        let mut rng = rand::rng();
        position.0 = Vec2::ZERO;
        if let Some((eliminated, cue)) = knocked_out {
            let remaining = paddles
                .iter()
                .filter(|(entity, _, _, _, lives)| *entity != eliminated && lives.0 > 0)
                .count();
            if remaining >= MIN_PLAYERS {
                reseat_and_shrink(
                    &mut paddles,
                    Some(eliminated),
                    &mut arena,
                    &rules,
                    &timeline,
                    &fixed,
                    Some(cue),
                );
                let new_layout = arena.layout();
                let next_seat = rng.random_range(0..arena.players);
                velocity.0 = serve_velocity(new_layout, next_seat, &mut rng);
                info!(
                    "Pong Royale arena shrank to {} sides; next serve to seat {next_seat}",
                    arena.players
                );
            } else {
                arena.revision += 1;
                arena.last_knockout = Some(cue);
                velocity.0 = Vec2::ZERO;
            }
        } else {
            let remaining: Vec<u8> = paddles
                .iter()
                .filter(|(_, _, _, _, lives)| lives.0 > 0)
                .map(|(_, paddle, _, _, _)| paddle.seat)
                .collect();
            velocity.0 = match still_in.or_else(|| {
                (!remaining.is_empty()).then(|| remaining[rng.random_range(0..remaining.len())])
            }) {
                Some(to) => serve_velocity(layout, to, &mut rng),
                None => Vec2::ZERO,
            };
        }
    }
}

/// Host only: shrink the polygon and re-seat survivors whenever a player disconnects while at
/// least two players remain.
#[allow(clippy::too_many_arguments)]
fn shrink_on_disconnect(
    rules: Res<RoyaleRules>,
    timeline: Res<LocalTimeline>,
    fixed: Res<Time<Fixed>>,
    director: Res<RoyaleDirector>,
    mut arena: Single<&mut ArenaState>,
    mut paddles: Query<PaddleState>,
    mut balls: Query<(&mut BallPosition, &mut BallVelocity), With<Ball>>,
) {
    if director.over {
        return;
    }
    let live = paddles.iter().len();
    if live < MIN_PLAYERS || live >= arena.players as usize {
        return;
    }
    let before = arena.players;
    reseat_and_shrink(
        &mut paddles,
        None,
        &mut arena,
        &rules,
        &timeline,
        &fixed,
        None,
    );
    let new_layout = arena.layout();
    let mut rng = rand::rng();
    for (mut position, mut velocity) in &mut balls {
        position.0 = Vec2::ZERO;
        let next_seat = rng.random_range(0..arena.players);
        velocity.0 = serve_velocity(new_layout, next_seat, &mut rng);
    }
    info!(
        "A player left Pong Royale: shrinking arena from {before} to {} sides",
        arena.players
    );
}

/// Host only: once at most one paddle is left, the game is over. Its player wins, and the others
/// place in the order they went out, the last out second. If nobody went out (everyone else left),
/// it's abandoned.
fn end_game(paddles: Query<&Paddle>, mut director: ResMut<RoyaleDirector>, mut commands: Commands) {
    if director.over || paddles.iter().len() >= 2 {
        return;
    }
    director.over = true;
    let survivor = paddles.iter().next().map(Out::from);
    if director.out.is_empty() {
        match &survivor {
            Some(survivor) => info!(
                "Abandoning Pong Royale: every other player left, leaving {} ({:?}) alone",
                survivor.name, survivor.owner
            ),
            None => info!("Abandoning Pong Royale: every player has left"),
        }
        commands.trigger(MinigameEnded::Abandoned);
        return;
    }
    let placements = royale_placements(survivor.as_ref(), &director.out);
    info!(
        "Pong Royale over: {}",
        placements
            .iter()
            .map(Placement::describe)
            .collect::<Vec<_>>()
            .join(", ")
    );
    commands.trigger(MinigameEnded::Won(MinigameResult {
        placements,
        summary: "Last one standing".into(),
    }));
}

/// The result: the survivor (if they're still here) first, then everyone who went out, the last
/// out first.
pub fn royale_placements(survivor: Option<&Out>, out: &[Out]) -> Vec<Placement> {
    survivor
        .into_iter()
        .chain(out.iter().rev())
        .zip(1..)
        .map(|(player, place)| Placement {
            player: player.owner,
            name: player.name.clone(),
            color: player.color,
            place,
            note: String::new(),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use lightyear::prelude::PeerId;

    use super::{Out, royale_placements};

    fn out(number: u64) -> Out {
        Out {
            owner: PeerId::Netcode(number),
            name: format!("Player {number}"),
            color: number as u8,
        }
    }

    #[test]
    fn the_survivor_wins_and_the_rest_place_by_who_lasted_longest() {
        let gone = [out(3), out(1), out(4)];
        let placements = royale_placements(Some(&out(2)), &gone);
        let shown: Vec<String> = placements.iter().map(|p| p.describe()).collect();
        assert_eq!(
            shown,
            [
                "1st Player 2",
                "2nd Player 4",
                "3rd Player 1",
                "4th Player 3"
            ]
        );
    }

    #[test]
    fn without_a_survivor_the_last_out_wins() {
        let placements = royale_placements(None, &[out(1), out(2)]);
        assert_eq!(placements[0].player, PeerId::Netcode(2));
        assert_eq!(placements[0].place, 1);
    }
}
