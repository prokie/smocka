//! The host's bots: adding them to the session, taking them away, and running each on a thread of
//! its own.

use std::net::{Ipv4Addr, SocketAddr};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use bevy::ecs::error::warn;
use bevy::ecs::schedule::SingleThreadedExecutor;
use bevy::prelude::*;
use lightyear::prelude::server::ServerUdpIo;
use lightyear::prelude::*;
use rand::seq::IteratorRandom;

use super::BrainPlugin;
use crate::SmockaPlugin;
use crate::app_state::AppState;
use crate::network::{JoinSession, LeaveSession, SoloServer, is_host};
use crate::players::{PLAYER_COLORS, Player};
use crate::profile::LocalProfile;
use crate::session::SessionPhase;

/// Bots are only added up to this many players, people included: as many as the largest minigames
/// seat, and as there are colours.
pub const MAX_SEATS: usize = PLAYER_COLORS.len();

/// How many bots join a solo session (see [`HostSoloSession`](crate::network::HostSoloSession)) as
/// it starts, unless [`BotsAtStart`] says otherwise.
pub const SOLO_BOTS: usize = 3;

/// What bots are called. More than [`MAX_SEATS`], so there's always one left.
const NAMES: [&str; 12] = [
    "Bot Alma",
    "Bot Bosse",
    "Bot Cleo",
    "Bot Dag",
    "Bot Ebba",
    "Bot Frej",
    "Bot Greta",
    "Bot Hugo",
    "Bot Iris",
    "Bot Jorn",
    "Bot Kaj",
    "Bot Lova",
];

/// How often a bot's app updates: as often as a player's screen.
const FRAME: Duration = Duration::from_nanos(1_000_000_000 / 60);
/// How many more frames a bot runs once it leaves, so its goodbye reaches the host.
const GOODBYE_FRAMES: usize = 10;
/// Bevy's systems need more stack than a new thread gets by default in unoptimised builds.
const STACK_SIZE: usize = 8 * 1024 * 1024;

/// Lets the host add bots to its session. Any other peer can have it too, and never does anything
/// with it.
pub struct CrewPlugin;

impl Plugin for CrewPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Bots>();
        app.add_systems(OnEnter(AppState::InSession), add_first_bots.run_if(is_host));
        app.add_systems(OnExit(AppState::InSession), send_bots_away);
        app.add_systems(
            Update,
            (
                forget_gone_bots,
                make_room_for_people.run_if(in_state(SessionPhase::Lobby)),
            )
                .chain(),
        );
    }
}

/// Host only: how many bots join each session this app hosts, right as it starts (`--bots=N`).
#[derive(Resource, Debug, Clone, Copy, PartialEq, Eq)]
pub struct BotsAtStart(pub usize);

/// Host only: have new bots take the first name that's free, rather than any of them, so that a
/// session has the same bots every time (see `shots`).
#[derive(Resource, Debug, Clone, Copy)]
pub struct BotNamesInOrder;

/// Host only: the bots it has added to the session. Bots leave when they're dropped from it.
#[derive(Resource, Debug, Default)]
pub struct Bots {
    /// Those in the session or on their way in, in the order they were added.
    playing: Vec<Bot>,
    /// Those told to leave, until they're gone.
    leaving: Vec<Bot>,
}

impl Bots {
    /// How many there are, counting those still on their way in but not those on their way out.
    pub fn count(&self) -> usize {
        self.playing.len()
    }

    /// Whether `player` is one of them, or was until it was told to leave. Goes by the name, which
    /// the host gave the bot itself and nobody else gets, so it's known from the moment the bot
    /// joins.
    pub fn contains(&self, player: &Player) -> bool {
        self.has_named(&player.name)
    }

    fn has_named(&self, name: &str) -> bool {
        let mut bots = self.playing.iter().chain(&self.leaving);
        bots.any(|bot| bot.name == name)
    }

    /// How many bots there's room for, with these `players` in the session.
    pub fn room<'a>(&self, players: impl IntoIterator<Item = &'a Player>) -> usize {
        let people = players
            .into_iter()
            .filter(|player| !self.contains(player))
            .count();
        MAX_SEATS.saturating_sub(people)
    }
}

/// One bot, and the thread running its app.
#[derive(Debug)]
struct Bot {
    name: &'static str,
    /// Set to have it leave the session.
    leave: Arc<AtomicBool>,
    thread: JoinHandle<()>,
}

impl Bot {
    /// A bot called `name`, on its way to the host at `addr`.
    fn send(name: &'static str, addr: SocketAddr) -> std::io::Result<Self> {
        let leave = Arc::new(AtomicBool::new(false));
        let thread = thread::Builder::new()
            .name(name.into())
            .stack_size(STACK_SIZE)
            .spawn({
                let leave = Arc::clone(&leave);
                move || run_bot(name, addr, &leave)
            })?;
        Ok(Self {
            name,
            leave,
            thread,
        })
    }
}

impl Drop for Bot {
    fn drop(&mut self) {
        self.leave.store(true, Ordering::Relaxed);
    }
}

/// Command: the host adds this many bots to its session, or takes that many away if negative, the
/// last one added first. Stops at none, and at [`MAX_SEATS`] players.
#[derive(Debug, Clone, Copy)]
pub struct ChangeBots(pub i32);

impl Command for ChangeBots {
    type Out = ();

    fn apply(self, world: &mut World) {
        if !world.run_system_cached(is_host).unwrap_or(false) {
            warn!("Only the host can add or remove bots");
            return;
        }
        let Some(port) = world
            .query_filtered::<&LocalAddr, With<ServerUdpIo>>()
            .iter(world)
            .next()
            .map(|addr| addr.0.port())
        else {
            return;
        };
        let addr = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
        let players: Vec<Player> = world.query::<&Player>().iter(world).cloned().collect();
        let in_order = world.contains_resource::<BotNamesInOrder>();
        let mut bots = world.resource_mut::<Bots>();
        let wanted = bots
            .count()
            .saturating_add_signed(self.0 as isize)
            .min(bots.room(&players));
        while bots.count() > wanted {
            if let Some(bot) = bots.playing.pop() {
                info!("Taking {} out of the session", bot.name);
                bot.leave.store(true, Ordering::Relaxed);
                bots.leaving.push(bot);
            }
        }
        while bots.count() < wanted {
            let taken = |name: &str| {
                bots.has_named(name)
                    || players
                        .iter()
                        .any(|player| player.name.eq_ignore_ascii_case(name))
            };
            let mut free = NAMES.into_iter().filter(|name| !taken(name));
            let name = if in_order {
                free.next()
            } else {
                free.choose(&mut rand::rng())
            };
            let Some(name) = name else {
                return;
            };
            match Bot::send(name, addr) {
                Ok(bot) => {
                    info!("Adding {name} to the session");
                    bots.playing.push(bot);
                }
                Err(error) => {
                    error!("Couldn't start a thread for {name}: {error}");
                    return;
                }
            }
        }
    }
}

fn add_first_bots(
    at_start: Option<Res<BotsAtStart>>,
    solo: Query<(), With<SoloServer>>,
    mut commands: Commands,
) {
    let count = match at_start {
        Some(at_start) => at_start.0.min(MAX_SEATS),
        None if !solo.is_empty() => SOLO_BOTS,
        None => return,
    };
    commands.queue(ChangeBots(count as i32));
}

fn send_bots_away(mut bots: ResMut<Bots>) {
    *bots = Bots::default();
}

/// Forget bots that are gone: those told to leave, and those whose thread has ended by itself as
/// they couldn't join or lost the connection.
fn forget_gone_bots(mut bots: ResMut<Bots>, players: Query<&Player>) {
    // Not before nobody sees them any more, or they'd be taken for people.
    let is_here = |bot: &Bot| {
        !bot.thread.is_finished() || players.iter().any(|player| player.name == bot.name)
    };
    if !bots.leaving.iter().all(is_here) {
        bots.leaving.retain(is_here);
    }
    if bots.playing.iter().any(|bot| bot.thread.is_finished()) {
        let bots = &mut *bots;
        for bot in bots.playing.extract_if(.., |bot| bot.thread.is_finished()) {
            warn!("{} is gone from the session", bot.name);
            bots.leaving.push(bot);
        }
    }
}

/// People come first: take bots away in the lobby when someone joins a full session.
fn make_room_for_people(bots: Res<Bots>, players: Query<&Player>, mut commands: Commands) {
    let too_many = bots.count().saturating_sub(bots.room(players));
    if too_many > 0 {
        info!("Making room for people: {too_many} bots too many");
        commands.queue(ChangeBots(-(too_many as i32)));
    }
}

/// A bot's whole life, on its own thread: join the host at `addr`, play until told to leave or the
/// session ends.
fn run_bot(name: &'static str, addr: SocketAddr, leave: &AtomicBool) {
    // Everything the bot's app logs is marked with this, to tell it from the host's own.
    let _span = info_span!("bot", name).entered();
    let mut app = bot_app(name);
    if let Err(error) = (JoinSession { addr }).apply(app.world_mut()) {
        error!("Couldn't join {addr}: {error}");
        return;
    }
    let mut on_its_way = false;
    loop {
        let started = Instant::now();
        app.update();
        match app.world().resource::<State<AppState>>().get() {
            // Before the first frame has moved it on from the menu, or after the session.
            AppState::MainMenu if on_its_way => return,
            AppState::MainMenu => {}
            AppState::Connecting | AppState::InSession => on_its_way = true,
        }
        if leave.load(Ordering::Relaxed) {
            break;
        }
        thread::sleep(FRAME.saturating_sub(started.elapsed()));
    }
    LeaveSession.apply(app.world_mut());
    for _ in 0..GOODBYE_FRAMES {
        app.update();
        thread::sleep(FRAME);
    }
}

/// The app a bot called `name` runs: the game without a window, played by [`BrainPlugin`].
fn bot_app(name: &str) -> App {
    let mut app = App::new();
    app.add_plugins((
        MinimalPlugins,
        bevy::input::InputPlugin,
        bevy::state::app::StatesPlugin,
        SmockaPlugin,
        BrainPlugin,
    ));
    // A bot in trouble mustn't take the host's game down with it.
    app.set_error_handler(warn);
    app.insert_resource(LocalProfile { name: name.into() });
    // Each bot keeps to its own thread, rather than compete with the host's game for the ones
    // they'd share.
    for (_, schedule) in app.world_mut().resource_mut::<Schedules>().iter_mut() {
        schedule.set_executor(SingleThreadedExecutor::new());
    }
    // `App::run` normally calls these.
    app.finish();
    app.cleanup();
    app
}

#[cfg(test)]
mod tests {
    use lightyear::prelude::PeerId;

    use super::{Bots, MAX_SEATS, NAMES};
    use crate::players::Player;
    use crate::profile::clean_name;

    #[test]
    fn every_bot_has_its_own_name_that_fits() {
        for (index, name) in NAMES.into_iter().enumerate() {
            assert_eq!(clean_name(name), name);
            assert!(!NAMES[..index].contains(&name), "{name} is there twice");
        }
    }

    #[test]
    fn there_is_only_room_for_as_many_bots_as_people_leave_seats() {
        let people = |count: u32| -> Vec<Player> {
            (1..=count)
                .map(|number| Player {
                    id: PeerId::Netcode(u64::from(number)),
                    number,
                    name: format!("P{number}"),
                    color: 0,
                })
                .collect()
        };
        let bots = Bots::default();
        assert_eq!(bots.room(&people(1)), MAX_SEATS - 1);
        assert_eq!(bots.room(&people(MAX_SEATS as u32)), 0);
        assert_eq!(bots.room(&people(MAX_SEATS as u32 + 2)), 0);
    }
}
