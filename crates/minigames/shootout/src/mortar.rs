//! Paint mortars: whoever is knocked out takes over a mortar on the wall around the arena, and lobs
//! paint bombs over the cover at those still standing. A bomb hits everyone near where it lands, so
//! going out first isn't the end of the fun.
//!
//! They play with the controls they had: the mouse or moving places a mark on the floor, and
//! shooting fires at it. Everyone sees where a bomb is about to land, in time to walk away from
//! there. In team mode, bombs don't hit their own team. A joiner predicts their own mark; the host
//! alone fires, and decides who is hit.

use bevy::prelude::*;
use lightyear::prelude::input::native::ActionState;
use lightyear::prelude::*;
use serde::{Deserialize, Serialize};

use super::config::{
    BOMB_FLIGHT, BOMB_KEPT_FOR, BOMB_REACH, FIRST_BOMB_AFTER, MARK_LIMIT, MARK_SPEED, MORTAR_POSTS,
    MORTAR_RELOAD,
};
use super::gunner::{Gunner, GunnerState, Health};
use super::round::{ShootoutDirector, Target, apply_damage, end_shootout};
use super::shootout_input::ShootoutInput;
use super::team::Team;
use super::{PHASE, ShootoutSystems};
use smocka_shared::minigames::countdown::countdown_ticks;
use smocka_shared::network::{Simulated, is_host};
use smocka_shared::party::PartyStats;
use smocka_shared::players::{Player, local_peer_id};
use smocka_shared::session::{WinningMoment, undecided};

/// A knocked-out player at a mortar, until the round ends. Set once at spawn, like [`Gunner`].
#[derive(Component, Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct Mortar {
    pub owner: PeerId,
    pub name: String,
    /// The colour index they had as a [`Gunner`].
    pub color: u8,
    /// The team they had as a [`Gunner`].
    pub team: Option<Team>,
    /// Where it is: an index in [`MORTAR_POSTS`]. See [`post_position`].
    pub post: u8,
}

/// Where a [`Mortar`] aims, and when it can fire. Predicted by its own player, interpolated for
/// everyone else.
#[derive(Component, Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
pub struct MortarAim {
    /// Where on the floor its next bomb lands.
    pub mark: Vec2,
    /// The first tick it can fire again on.
    pub loaded_at: Tick,
}

impl MortarAim {
    pub fn is_loaded(self, tick: Tick) -> bool {
        tick >= self.loaded_at
    }

    /// The aim after `dt` seconds with `input`, and whether it fires on `tick`, if it `may_fire`
    /// at all. It takes `reload` ticks to load again. A pure function, so Lightyear can re-run it
    /// during rollback.
    fn step(
        self,
        input: ShootoutInput,
        tick: Tick,
        may_fire: bool,
        reload: u32,
        dt: f32,
    ) -> (Self, bool) {
        let fires = may_fire && input.fire && self.is_loaded(tick);
        let moved = self.mark + input.walk() * MARK_SPEED * dt;
        let aim = Self {
            mark: moved.clamp(-MARK_LIMIT, MARK_LIMIT),
            loaded_at: if fires {
                tick + reload as i32
            } else {
                self.loaded_at
            },
        };
        (aim, fires)
    }
}

impl Ease for MortarAim {
    fn interpolating_curve_unbounded(start: Self, end: Self) -> impl Curve<Self> {
        FunctionCurve::new(Interval::UNIT, move |t| MortarAim {
            mark: start.mark.lerp(end.mark, t),
            ..end
        })
    }
}

/// A paint bomb in the air, or just landed. Replicated as it's fired, so everyone sees where it
/// lands well before it does.
#[derive(Component, Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
pub struct PaintBomb {
    pub fired_by: PeerId,
    /// Its mortar's colour, team and post.
    pub color: u8,
    pub team: Option<Team>,
    pub post: u8,
    /// Where on the floor it lands.
    pub target: Vec2,
    pub lands_at: Tick,
}

impl PaintBomb {
    /// Whether it can hit `gunner` at all: not if they're on its team.
    pub fn threatens(&self, gunner: &Gunner) -> bool {
        self.team.is_none_or(|team| gunner.team != Some(team))
    }

    /// Whether it hits `gunner` if they're at `position` as it lands.
    pub fn hits(&self, gunner: &Gunner, position: Vec2) -> bool {
        self.threatens(gunner) && position.distance(self.target) < BOMB_REACH
    }
}

/// Where the mortar at `post` is.
pub fn post_position(post: u8) -> Vec2 {
    MORTAR_POSTS[usize::from(post) % MORTAR_POSTS.len()]
}

/// Gives knocked-out players a mortar, and lets them fire it.
pub struct MortarPlugin;

impl Plugin for MortarPlugin {
    fn build(&self, app: &mut App) {
        app.component::<Mortar>().replicate();
        app.component::<MortarAim>()
            .replicate()
            .predict()
            .add_linear_interpolation();
        app.component::<PaintBomb>().replicate();
        app.add_observer(log_new_mortar);
        app.add_systems(
            FixedUpdate,
            (
                (
                    aim_and_fire,
                    land_bombs.run_if(is_host).run_if(undecided),
                    clear_bombs.run_if(is_host),
                )
                    .chain()
                    .in_set(ShootoutSystems::Mortars),
                man_mortars
                    .in_set(ShootoutSystems::Finish)
                    // Nobody gets one in a round that their knockout ended.
                    .after(end_shootout)
                    .run_if(is_host)
                    .run_if(resource_exists::<ShootoutDirector>),
            )
                .run_if(in_state(PHASE)),
        );
    }
}

/// Host only: give everyone who has gone out a mortar, unless that ended the round or they've left.
fn man_mortars(
    timeline: Res<LocalTimeline>,
    fixed: Res<Time<Fixed>>,
    mut director: ResMut<ShootoutDirector>,
    mortars: Query<&Mortar>,
    players: Query<(&Player, &ControlledBy)>,
    host: Query<&LocalId, (With<Client>, With<Connected>)>,
    mut commands: Commands,
) {
    if director.is_over() || !director.has_waiting() {
        return;
    }
    let mut taken: Vec<u8> = mortars.iter().map(|mortar| mortar.post).collect();
    let loaded_at = timeline.tick() + countdown_ticks(FIRST_BOMB_AFTER, fixed.timestep()) as i32;
    for (gunner, spot) in director.take_waiting() {
        let owner = gunner.owner;
        let Some((_, link)) = players.iter().find(|(player, _)| player.id == owner) else {
            continue;
        };
        let Some(post) = nearest_free_post(spot, &taken) else {
            continue;
        };
        taken.push(post);
        commands.spawn((
            Mortar {
                owner,
                name: gunner.name,
                color: gunner.color,
                team: gunner.team,
                post,
            },
            MortarAim {
                mark: spot,
                loaded_at,
            },
            DespawnOnExit(PHASE),
            Replicate::to_clients(NetworkTarget::All),
            PredictionTarget::to_clients(NetworkTarget::Single(owner)),
            // Not for the host either: see how gunners are spawned.
            InterpolationTarget::to_clients(NetworkTarget::from_exclude(
                [Some(owner), local_peer_id(&host)].into_iter().flatten(),
            )),
            // Despawned when its player's client disconnects, which frees the post.
            ControlledBy {
                owner: link.owner,
                lifetime: Lifetime::default(),
            },
        ));
    }
}

/// The post nearest to `spot` that isn't `taken`.
fn nearest_free_post(spot: Vec2, taken: &[u8]) -> Option<u8> {
    let gap = |post: &u8| post_position(*post).distance_squared(spot);
    (0..MORTAR_POSTS.len() as u8)
        .filter(|post| !taken.contains(post))
        .min_by(|a, b| gap(a).total_cmp(&gap(b)))
}

/// Logged on every peer, as with going out.
fn log_new_mortar(new: On<Add<Mortar>>, mortars: Query<&Mortar>) {
    if let Ok(mortar) = mortars.get(new.entity) {
        info!(
            "{} ({:?}) takes over paint mortar {}",
            mortar.name, mortar.owner, mortar.post
        );
    }
}

/// The mortars this peer simulates, and what each one's player is doing.
type SimulatedMortars<'w, 's> = Query<
    'w,
    's,
    (
        &'static Mortar,
        &'static mut MortarAim,
        Option<&'static ActionState<ShootoutInput>>,
    ),
    Simulated,
>;

/// Runs on the host for every mortar, and on a joiner's machine for their own. Lightyear re-runs
/// it there during rollback, so only the host, which has a [`ShootoutDirector`], fires a bomb.
fn aim_and_fire(
    timeline: Res<LocalTimeline>,
    fixed: Res<Time<Fixed>>,
    director: Option<Res<ShootoutDirector>>,
    winning_moment: Option<Single<&WinningMoment>>,
    mut mortars: SimulatedMortars,
    mut commands: Commands,
) {
    let tick = timeline.tick();
    let may_fire = undecided(winning_moment);
    let reload = countdown_ticks(MORTAR_RELOAD, fixed.timestep());
    let dt = fixed.timestep().as_secs_f32();
    for (mortar, mut aim, input) in &mut mortars {
        let input = input.map(|input| input.0).unwrap_or_default();
        let (next, fires) = aim.step(input, tick, may_fire, reload, dt);
        aim.set_if_neq(next);
        if !fires || director.is_none() {
            continue;
        }
        let bomb = PaintBomb {
            fired_by: mortar.owner,
            color: mortar.color,
            team: mortar.team,
            post: mortar.post,
            target: next.mark,
            lands_at: tick + countdown_ticks(BOMB_FLIGHT, fixed.timestep()) as i32,
        };
        debug!("{} fires {bomb:?}", mortar.name);
        commands.spawn((
            bomb,
            DespawnOnExit(PHASE),
            Replicate::to_clients(NetworkTarget::All),
        ));
    }
}

/// Host only: hit the gunners near each bomb that lands on this tick, until the shootout is won.
fn land_bombs(
    timeline: Res<LocalTimeline>,
    bombs: Query<&PaintBomb>,
    mut gunners: Query<(Entity, &Gunner, &GunnerState, &mut Health)>,
    mut director: Option<ResMut<ShootoutDirector>>,
    mut party_stats: Option<ResMut<PartyStats>>,
    mut commands: Commands,
) {
    let tick = timeline.tick();
    for bomb in bombs.iter().filter(|bomb| bomb.lands_at == tick) {
        for (entity, gunner, state, mut health) in &mut gunners {
            if health.remaining == 0 || !bomb.hits(gunner, state.position) {
                continue;
            }
            let source = format!("{:?}'s paint mortar", bomb.fired_by);
            let knocked_out = apply_damage(
                director.as_deref_mut(),
                &mut commands,
                Target {
                    entity,
                    gunner,
                    position: state.position,
                },
                &mut health,
                tick,
                &source,
            );
            // It isn't aimed at anyone in particular, so it doesn't count towards how well its
            // player shoots.
            if knocked_out && let Some(stats) = party_stats.as_deref_mut() {
                stats.record_takedown(bomb.fired_by, gunner.owner);
            }
        }
    }
}

/// Host only: take bombs away a while after they land.
fn clear_bombs(
    timeline: Res<LocalTimeline>,
    fixed: Res<Time<Fixed>>,
    bombs: Query<(Entity, &PaintBomb)>,
    mut commands: Commands,
) {
    let kept_for = countdown_ticks(BOMB_KEPT_FOR, fixed.timestep()) as i32;
    for (entity, bomb) in &bombs {
        if timeline.tick() - bomb.lands_at > kept_for {
            commands.entity(entity).despawn();
        }
    }
}

#[cfg(test)]
mod tests {
    use bevy::ecs::system::RunSystemOnce;
    use bevy::prelude::*;
    use lightyear::prelude::input::native::ActionState;
    use lightyear::prelude::{Interpolated, LocalTimeline, PeerId, Tick};

    use super::{
        Mortar, MortarAim, PaintBomb, aim_and_fire, clear_bombs, land_bombs, nearest_free_post,
        post_position,
    };
    use crate::ShootoutInput;
    use crate::config::{BOMB_REACH, MARK_LIMIT, MARK_SPEED, MORTAR_POSTS};
    use crate::gunner::{Gunner, GunnerState, Health};
    use crate::round::ShootoutDirector;
    use crate::team::Team;
    use smocka_shared::network::Simulated;
    use smocka_shared::session::WinningMoment;

    const DT: f32 = 1.0 / 128.0;
    const FIRE: ShootoutInput = ShootoutInput {
        walk_x: smocka_shared::controls::AnalogAxis::ZERO,
        walk_y: smocka_shared::controls::AnalogAxis::ZERO,
        aim: None,
        fire: true,
        roll: false,
    };

    fn aim(mark: Vec2, loaded_at: i32) -> MortarAim {
        MortarAim {
            mark,
            loaded_at: Tick(0) + loaded_at,
        }
    }

    fn mortar(id: u64, team: Option<Team>) -> Mortar {
        Mortar {
            owner: PeerId::Netcode(id),
            name: String::new(),
            color: 0,
            team,
            post: 2,
        }
    }

    fn gunner(id: u64, team: Option<Team>) -> Gunner {
        Gunner {
            owner: PeerId::Netcode(id),
            name: String::new(),
            color: 0,
            team,
        }
    }

    fn bomb(target: Vec2, lands_at: i32, team: Option<Team>) -> PaintBomb {
        PaintBomb {
            fired_by: PeerId::Netcode(9),
            color: 0,
            team,
            post: 0,
            target,
            lands_at: Tick(0) + lands_at,
        }
    }

    fn world(tick: i32) -> World {
        let mut world = World::new();
        let mut timeline = LocalTimeline::default();
        timeline.apply_delta(tick);
        world.insert_resource(timeline);
        world.insert_resource(Time::<Fixed>::from_hz(128.0));
        world
    }

    #[test]
    fn everyone_gets_the_nearest_post_nobody_has() {
        let top_left = Vec2::new(-420.0, 215.0);
        let nearest = nearest_free_post(top_left, &[]).unwrap();
        assert_eq!(post_position(nearest), Vec2::new(-340.0, MORTAR_POSTS[0].y));
        let next = nearest_free_post(top_left, &[nearest]).unwrap();
        assert_ne!(next, nearest);
        let all: Vec<u8> = (0..MORTAR_POSTS.len() as u8).collect();
        assert_eq!(nearest_free_post(top_left, &all), None);
    }

    #[test]
    fn the_mark_moves_with_the_move_controls_and_stays_in_the_arena() {
        let start = aim(Vec2::new(-20.0, 10.0), 0);
        let right = ShootoutInput::walking(false, false, false, true);
        let (moved, fired) = start.step(right, Tick(0), true, 10, 0.1);
        assert!(!fired);
        let expected = start.mark + Vec2::X * MARK_SPEED * 0.1;
        assert!(moved.mark.distance(expected) < 1e-3, "{moved:?}");
        let up_right = ShootoutInput::walking(true, false, false, true);
        let far = (0..1000).fold(start, |aim, _| aim.step(up_right, Tick(0), true, 10, DT).0);
        assert_eq!(far.mark, MARK_LIMIT);
    }

    #[test]
    fn firing_takes_a_loaded_mortar_and_empties_it() {
        let ready = aim(Vec2::ZERO, 100);
        assert_eq!(
            ready.step(FIRE, Tick(99), true, 50, DT),
            (ready, false),
            "too soon"
        );
        assert_eq!(
            ready.step(FIRE, Tick(100), false, 50, DT),
            (ready, false),
            "the shootout is won"
        );
        let (fired, fires) = ready.step(FIRE, Tick(100), true, 50, DT);
        assert!(fires);
        // Held down, it fires again as soon as it's loaded.
        assert!(!fired.step(FIRE, Tick(149), true, 50, DT).1);
        assert!(fired.step(FIRE, Tick(150), true, 50, DT).1);
    }

    /// How many bombs fly after someone holds fire for two ticks.
    fn fired(world: &mut World) -> usize {
        world.spawn((mortar(3, None), aim(Vec2::ZERO, 0), ActionState(FIRE)));
        world.spawn((
            mortar(4, None),
            aim(Vec2::ZERO, 0),
            ActionState(FIRE),
            Interpolated,
        ));
        for _ in 0..2 {
            world.run_system_once(aim_and_fire).unwrap();
        }
        world.query::<&PaintBomb>().iter(world).count()
    }

    #[test]
    fn only_the_host_fires_and_only_until_the_shootout_is_won() {
        let mut host = world(10);
        host.init_resource::<ShootoutDirector>();
        assert_eq!(fired(&mut host), 1, "one, not another until it's loaded");

        let mut won = world(10);
        won.init_resource::<ShootoutDirector>();
        won.spawn(WinningMoment(true));
        assert_eq!(fired(&mut won), 0);

        let mut joiner = world(10);
        assert_eq!(fired(&mut joiner), 0);
        let mut aims = joiner.query_filtered::<&MortarAim, Simulated>();
        let own = aims.single(&joiner).unwrap();
        assert!(!own.is_loaded(Tick(11)), "but sees their own reload");
    }

    #[test]
    fn a_bomb_hits_everyone_near_where_it_lands_once() {
        let mut world = world(10);
        world.init_resource::<ShootoutDirector>();
        let mut stand = |id: u64, x: f32| {
            let state = GunnerState::at(Vec2::new(x, 0.0));
            world.spawn((gunner(id, None), state, Health::full(3))).id()
        };
        let on_it = stand(1, 0.0);
        let near = stand(2, BOMB_REACH - 1.0);
        let clear = stand(3, -BOMB_REACH - 1.0);
        world.spawn(bomb(Vec2::ZERO, 11, None));
        for left in [3, 2, 2] {
            world.run_system_once(land_bombs).unwrap();
            for (gunner, expected) in [(on_it, left), (near, left), (clear, 3)] {
                assert_eq!(world.get::<Health>(gunner).unwrap().remaining, expected);
            }
            world.resource_mut::<LocalTimeline>().apply_delta(1);
        }
    }

    #[test]
    fn a_bomb_spares_its_own_team() {
        let ours = bomb(Vec2::ZERO, 0, Some(Team::Blue));
        assert!(!ours.hits(&gunner(1, Some(Team::Blue)), Vec2::ZERO));
        assert!(ours.hits(&gunner(2, Some(Team::Red)), Vec2::ZERO));
        assert!(bomb(Vec2::ZERO, 0, None).hits(&gunner(1, None), Vec2::ZERO));
    }

    #[test]
    fn a_knockout_by_mortar_is_recorded_once_with_where_it_happened() {
        let mut world = world(10);
        world.init_resource::<ShootoutDirector>();
        let spot = Vec2::new(40.0, -20.0);
        let ada = world
            .spawn((gunner(1, None), GunnerState::at(spot), Health::full(1)))
            .id();
        // Two at once, but they only go out once.
        world.spawn(bomb(spot, 10, None));
        world.spawn(bomb(spot + Vec2::X, 10, None));
        world.run_system_once(land_bombs).unwrap();
        assert!(world.get_entity(ada).is_err());
        let waiting = world.resource_mut::<ShootoutDirector>().take_waiting();
        assert_eq!(waiting, [(gunner(1, None), spot)]);
        assert!(!world.resource::<ShootoutDirector>().has_waiting());
    }

    #[test]
    fn a_landed_bomb_is_taken_away_a_while_later() {
        let mut world = world(0);
        world.spawn(bomb(Vec2::ZERO, 0, None));
        let left = |world: &mut World| world.query::<&PaintBomb>().iter(world).count();
        world.run_system_once(clear_bombs).unwrap();
        assert_eq!(left(&mut world), 1);
        world.resource_mut::<LocalTimeline>().apply_delta(200);
        world.run_system_once(clear_bombs).unwrap();
        assert_eq!(left(&mut world), 0);
    }
}
