//! Each player's figure in the arena: a dodger. The host spawns one per participant, spread round
//! the hub. A joiner predicts their own dodger and interpolates everyone else's. The host does
//! neither: it holds every dodger as it really is.

use std::f32::consts::{FRAC_PI_2, TAU};

use bevy::prelude::*;
use lightyear::prelude::*;
use serde::{Deserialize, Serialize};

use super::config::SPAWN_RADIUS;
use super::round::DodgeDirector;
use super::{HEARTS_SETTING, PHASE};
use smocka_shared::minigames::outcome::Participants;
use smocka_shared::minigames::settings::MinigameSettings;
use smocka_shared::minigames::util::lerp_angle;
use smocka_shared::network::is_host;
use smocka_shared::players::{Player, local_peer_id};
use smocka_shared::session::SessionPhase;

/// Who plays this dodger. Set once at spawn, copied from the [`Player`] so it keeps them even if
/// the player leaves.
#[derive(Component, Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct Dodger {
    pub owner: PeerId,
    pub name: String,
    /// Colour index for [`player_color`](smocka_shared::players::player_color).
    pub color: u8,
}

/// Where a dodger is and how it moves. Predicted by its own player, interpolated for everyone
/// else.
#[derive(Component, Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
pub struct DodgerState {
    /// The point between its feet, in metres.
    pub position: Vec3,
    pub velocity: Vec3,
    /// Which way it faces over the floor, in radians from `+x` towards `+z`. In `-π..π`.
    pub facing: f32,
    /// Whether Jump was let go since the last jump, so holding it doesn't keep jumping.
    pub jump_ready: bool,
}

impl DodgerState {
    /// A dodger standing at `ground` (x, z), facing the middle.
    pub fn standing_at(ground: Vec2) -> Self {
        Self {
            position: on_floor(ground),
            velocity: Vec3::ZERO,
            facing: (-ground).to_angle(),
            jump_ready: true,
        }
    }

    /// Where it is over the floor (x, z), whatever its height.
    pub fn ground(self) -> Vec2 {
        self.position.xz()
    }

    /// Whether it stands on the floor, so it can jump.
    pub fn on_ground(self) -> bool {
        self.position.y <= 0.0 && self.velocity.y <= 0.0
    }
}

impl Ease for DodgerState {
    fn interpolating_curve_unbounded(start: Self, end: Self) -> impl Curve<Self> {
        FunctionCurve::new(Interval::UNIT, move |t| DodgerState {
            // Avoid 1-ULP drift from `a * (1 - t) + a * t` when a dodger is standing still.
            position: if start.position == end.position {
                start.position
            } else {
                start.position.lerp(end.position, t)
            },
            facing: lerp_angle(start.facing, end.facing, t),
            ..end
        })
    }
}

/// The point on the floor at `ground` (x, z).
pub fn on_floor(ground: Vec2) -> Vec3 {
    Vec3::new(ground.x, 0.0, ground.y)
}

/// How many hits a dodger can still take. Each player predicts their own, so a hit shows when it
/// happens; only the host knocks anyone out.
#[derive(Component, Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
pub struct Hearts {
    pub left: u32,
    pub max: u32,
    /// The first tick it can be hit again on, after a hit.
    pub safe_until: Option<Tick>,
}

impl Hearts {
    /// All `max` hearts.
    pub fn full(max: u32) -> Self {
        Self {
            left: max,
            max,
            safe_until: None,
        }
    }

    /// Whether it has lost any, so it could get one back.
    pub fn is_missing_any(self) -> bool {
        (1..self.max).contains(&self.left)
    }

    /// Whether a hit on `tick` counts.
    pub fn can_be_hit(self, tick: Tick) -> bool {
        self.left > 0 && !self.is_safe(tick)
    }

    /// Whether it was just hit, so nothing can hit it on `tick`.
    pub fn is_safe(self, tick: Tick) -> bool {
        self.safe_until.is_some_and(|until| tick < until)
    }
}

/// Local only: triggered on every peer when a dodger is knocked out (rather than removed because
/// the round ended or its player left), for sounds and effects.
#[derive(Event, Debug, Clone, Copy, PartialEq)]
pub struct DodgerKnockedOut {
    pub owner: PeerId,
    pub position: Vec3,
    /// How it moved when this peer last heard of it. Only the host, and a joiner whose own dodger
    /// it was, surely know the velocity the hit threw it at.
    pub velocity: Vec3,
    /// See [`DodgerState::facing`].
    pub facing: f32,
    pub color: u8,
}

/// Local only: triggered on every peer when a dodger loses a heart and has some left.
#[derive(Event, Debug, Clone, Copy, PartialEq)]
pub struct DodgerHurt {
    pub dodger: Entity,
    pub position: Vec3,
}

/// Local only: the hearts this peer last saw a dodger have, to notice it losing one.
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
struct SeenHearts(u32);

/// Registers the replicated dodger components and spawns the dodgers.
pub struct DodgerPlugin;

impl Plugin for DodgerPlugin {
    fn build(&self, app: &mut App) {
        app.component::<Dodger>().replicate();
        app.component::<DodgerState>()
            .replicate()
            .predict()
            .add_linear_interpolation();
        app.component::<Hearts>().replicate().predict();

        app.add_observer(notice_knockout);
        app.add_systems(OnEnter(PHASE), spawn_dodgers.run_if(is_host));
        app.add_systems(Update, notice_lost_hearts.run_if(in_state(PHASE)));
    }
}

/// A dodger's hearts, and what this peer last saw them be.
type WatchedHearts = (
    Entity,
    &'static Dodger,
    &'static DodgerState,
    &'static Hearts,
    Option<&'static mut SeenHearts>,
);

/// Trigger [`DodgerHurt`] as dodgers lose hearts, whether this peer decided it, predicted it, or
/// was told. The host, which has a [`DodgeDirector`], has logged it with what hit them.
fn notice_lost_hearts(
    mut dodgers: Query<WatchedHearts, Changed<Hearts>>,
    director: Option<Res<DodgeDirector>>,
    mut commands: Commands,
) {
    for (entity, dodger, state, hearts, seen) in &mut dodgers {
        let Some(mut seen) = seen else {
            commands.entity(entity).insert(SeenHearts(hearts.left));
            continue;
        };
        if hearts.left < seen.0 && hearts.left > 0 {
            if director.is_none() {
                debug!(
                    "{} ({:?}) was hit: {} of {} hearts left",
                    dodger.name, dodger.owner, hearts.left, hearts.max
                );
            }
            commands.trigger(DodgerHurt {
                dodger: entity,
                position: state.position,
            });
        }
        seen.0 = hearts.left;
    }
}

/// Trigger [`DodgerKnockedOut`] when a dodger on its last heart goes away mid-round while its
/// player is still in the session.
fn notice_knockout(
    trigger: On<Remove<Dodger>>,
    phase: Option<Res<State<SessionPhase>>>,
    dodgers: Query<(&Dodger, &DodgerState, &Hearts)>,
    players: Query<&Player>,
    director: Option<Res<DodgeDirector>>,
    mut commands: Commands,
) {
    if !phase.is_some_and(|phase| *phase.get() == PHASE) {
        return;
    }
    let Ok((dodger, state, hearts)) = dodgers.get(trigger.entity) else {
        return;
    };
    let still_here = players.iter().any(|player| player.id == dodger.owner);
    if still_here && hearts.left <= 1 {
        if director.is_none() {
            info!("{} ({:?}) was knocked out", dodger.name, dodger.owner);
        }
        commands.trigger(DodgerKnockedOut {
            owner: dodger.owner,
            position: state.position,
            velocity: state.velocity,
            facing: state.facing,
            color: dodger.color,
        });
    }
}

/// Where dodger `index` of `count` starts (x, z): spread evenly round the hub, the first nearest
/// the camera.
pub fn spawn_point(index: usize, count: usize) -> Vec2 {
    let angle = FRAC_PI_2 + TAU * index as f32 / count.max(1) as f32;
    Vec2::from_angle(angle) * SPAWN_RADIUS
}

/// Host only: one dodger per participant still here.
///
/// The host's own player is left out of [`InterpolationTarget`]: otherwise the host marks other
/// players' dodgers [`Interpolated`] for itself, though it never interpolates them, and systems
/// that skip interpolated dodgers (moving, smoothing) would skip them on the host too.
fn spawn_dodgers(
    mut commands: Commands,
    participants: Single<&Participants>,
    settings: Res<MinigameSettings>,
    players: Query<(&Player, &ControlledBy)>,
    host: Query<&LocalId, (With<Client>, With<Connected>)>,
) {
    let host = local_peer_id(&host);
    let hearts = settings.get(HEARTS_SETTING);
    let here: Vec<_> = participants
        .0
        .iter()
        .filter_map(|id| players.iter().find(|(player, _)| player.id == *id))
        .collect();
    info!(
        "Dodge ({hearts} hearts) between {} players: {:?}",
        here.len(),
        here.iter()
            .map(|(player, _)| player.name())
            .collect::<Vec<_>>()
    );
    let count = here.len();
    for (index, (player, link)) in here.into_iter().enumerate() {
        let owner = player.id;
        commands.spawn((
            Dodger {
                owner,
                name: player.name.clone(),
                color: player.color,
            },
            DodgerState::standing_at(spawn_point(index, count)),
            Hearts::full(hearts),
            DespawnOnExit(PHASE),
            Replicate::to_clients(NetworkTarget::All),
            PredictionTarget::to_clients(NetworkTarget::Single(owner)),
            InterpolationTarget::to_clients(NetworkTarget::from_exclude(
                [Some(owner), host].into_iter().flatten(),
            )),
            // Despawned when its player's client disconnects.
            ControlledBy {
                owner: link.owner,
                lifetime: Lifetime::default(),
            },
        ));
    }
}

#[cfg(test)]
mod tests {
    use bevy::prelude::*;
    use lightyear::prelude::{PeerId, Tick};

    use super::{
        Dodger, DodgerHurt, DodgerKnockedOut, DodgerState, Hearts, PHASE, notice_knockout,
        notice_lost_hearts, spawn_point,
    };
    use crate::config::{MAX_PLAYERS, PLAYER_RADIUS, SPAWN_RADIUS};
    use smocka_shared::players::Player;
    use smocka_shared::session::SessionPhase;

    const ADA: PeerId = PeerId::Netcode(1);

    fn dodger() -> Dodger {
        Dodger {
            owner: ADA,
            name: "Ada".into(),
            color: 2,
        }
    }

    fn hearts(left: u32) -> Hearts {
        Hearts {
            left,
            ..Hearts::full(3)
        }
    }

    #[test]
    fn nobody_starts_inside_anyone_else() {
        for count in 2..=MAX_PLAYERS {
            let spots: Vec<Vec2> = (0..count).map(|index| spawn_point(index, count)).collect();
            for (index, spot) in spots.iter().enumerate() {
                assert!((spot.length() - SPAWN_RADIUS).abs() < 1e-4);
                for other in &spots[index + 1..] {
                    assert!(
                        spot.distance(*other) > 4.0 * PLAYER_RADIUS,
                        "{count} players"
                    );
                }
            }
        }
    }

    #[test]
    fn a_new_dodger_faces_the_middle() {
        let state = DodgerState::standing_at(Vec2::new(0.0, 5.0));
        assert!(state.on_ground());
        assert!(Vec2::from_angle(state.facing).distance(Vec2::NEG_Y) < 1e-4);
    }

    #[test]
    fn a_hit_leaves_a_moment_of_safety() {
        let mut hearts = Hearts::full(3);
        assert!(hearts.can_be_hit(Tick(10)));
        hearts.safe_until = Some(Tick(20));
        assert!(!hearts.can_be_hit(Tick(19)));
        assert!(hearts.can_be_hit(Tick(20)));
        hearts.left = 0;
        assert!(!hearts.can_be_hit(Tick(20)), "already out");
    }

    #[derive(Resource, Default)]
    struct Seen {
        hurt: u32,
        out: Vec<DodgerKnockedOut>,
    }

    fn watching_world() -> World {
        let mut world = World::new();
        world.insert_resource(State::new(PHASE));
        world.init_resource::<Seen>();
        world.add_observer(notice_knockout);
        world.add_observer(|_: On<DodgerHurt>, mut seen: ResMut<Seen>| seen.hurt += 1);
        world.add_observer(|out: On<DodgerKnockedOut>, mut seen: ResMut<Seen>| {
            seen.out.push(*out.event());
        });
        world
    }

    #[test]
    fn losing_a_heart_is_noticed_once() {
        let mut world = watching_world();
        let notice = world.register_system(notice_lost_hearts);
        let entity = world
            .spawn((dodger(), DodgerState::standing_at(Vec2::X), hearts(3)))
            .id();
        let run = |world: &mut World| {
            world.run_system(notice).unwrap();
            world.flush();
            world.resource::<Seen>().hurt
        };
        assert_eq!(run(&mut world), 0, "just arrived");
        world.entity_mut(entity).insert(hearts(2));
        assert_eq!(run(&mut world), 1);
        assert_eq!(run(&mut world), 1, "nothing new");
        // The last one is a knockout instead.
        world.entity_mut(entity).insert(hearts(0));
        assert_eq!(run(&mut world), 1);
    }

    #[test]
    fn going_out_is_noticed_only_mid_round_and_with_the_player_here() {
        let mut world = watching_world();
        let player = Player {
            id: ADA,
            name: "Ada".into(),
            number: 1,
            color: 2,
        };
        let here = world.spawn(player.clone()).id();
        let state = DodgerState {
            velocity: Vec3::new(6.5, 4.5, 0.0),
            facing: 0.5,
            ..DodgerState::standing_at(Vec2::new(1.0, 2.0))
        };
        let remove = |world: &mut World, left: u32| {
            let entity = world.spawn((dodger(), state, hearts(left))).id();
            world.despawn(entity);
            world.flush();
            world.resource::<Seen>().out.len()
        };
        assert_eq!(remove(&mut world, 1), 1);
        assert_eq!(
            world.resource::<Seen>().out[0],
            DodgerKnockedOut {
                owner: ADA,
                position: Vec3::new(1.0, 0.0, 2.0),
                velocity: Vec3::new(6.5, 4.5, 0.0),
                facing: 0.5,
                color: 2,
            }
        );
        assert_eq!(remove(&mut world, 2), 1, "had hearts left");

        world.despawn(here);
        assert_eq!(remove(&mut world, 1), 1, "left the session");

        world.spawn(player);
        world.insert_resource(State::new(SessionPhase::Results));
        assert_eq!(remove(&mut world, 1), 1, "the round is over");
    }
}
