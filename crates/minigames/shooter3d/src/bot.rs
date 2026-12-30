//! How bots fight in the 3D Shooter: fetch a better gun when nobody's in sight, hunt the nearest
//! rival otherwise, and strafe while they shoot.

use std::ops::Range;
use std::sync::OnceLock;

use avian3d::prelude::Position;
use bevy::math::FloatOrd;
use bevy::prelude::*;
use lightyear::prelude::input::native::{ActionState, InputMarker};
use lightyear::prelude::*;
use rand::RngExt;

use crate::arena::{ArenaId, ArenaLayout, RampDirection};
use crate::body::{Health, Shooter, ShooterState, SpawnShield, eye_position};
use crate::config::{
    ARENA_HALF_X, ARENA_HALF_Z, PAINT_BALL_GRAVITY, PAINT_BALL_SPEED, PLAYER_HEIGHT,
};
use crate::pickups::{HeldWeapon, Stock, WeaponPad};
use crate::shooter_input::ShooterInput;
use smocka_shared::bots::look::Look;
use smocka_shared::bots::senses::Speeds;
use smocka_shared::bots::terrain::{Solid, Terrain, Walker};
use smocka_shared::bots::{crowd_avoidance, play};
use smocka_shared::minigames::Minigame;

/// How fast a bot turns at most, in radians a second.
const TURN_SPEED: f32 = 6.0;
/// How long ago a joiner sees everyone else, about, in seconds. Its paint balls fly at where they
/// are by now.
const SEEN_LATE: f32 = 0.1;
/// How long a rival has to be in sight before a bot shoots at them, in seconds.
const REACTION: f32 = 0.3;
/// How far off a bot aims at most, sideways and up or down, in radians.
const SHAKE: Vec2 = Vec2::new(0.06, 0.035);
/// How long it aims off the same way, in seconds.
const SHAKE_TIME: Range<f32> = 0.25..0.8;
/// How long it strafes one way, in seconds, and how often it jumps as it turns round.
const STRAFE_TIME: Range<f32> = 0.4..1.3;
const JUMPINESS: f64 = 0.25;
/// How far away a bot likes a rival it shoots at, in metres.
const COMFORT: Range<f32> = 7.0..15.0;
/// How far it goes for a weapon, in metres.
const WORTH_FETCHING: f32 = 30.0;
/// Preferred horizontal spacing from nearby shooters so bots spread out across sightlines instead
/// of bunching up in the same doorway or corner (metres).
const CROWD_SPACING: f32 = 3.2;
/// Blend weight for [`crowd_avoidance`] steering.
const CROWD_AVOID_WEIGHT: f32 = 0.75;

pub fn plugin(app: &mut App) {
    play(app, Minigame::Shooter3d, fight);
}

/// What a bot has in mind.
#[derive(Default)]
struct Mind {
    speeds: Speeds,
    walker: Walker,
    look: Look,
    /// The [`ShooterState::life`] `look` is for: a respawn turns the head.
    life: Option<u16>,
    /// Who it's fighting, and for how long they've been in sight, in seconds.
    rival: Option<(Entity, f32)>,
    /// How far off it aims, and for how much longer, in seconds.
    shake: (Vec2, f32),
    /// Which way it strafes (1 is right), and for how much longer, in seconds.
    strafe: (f32, f32),
}

type Rivals<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static Shooter,
        &'static Position,
        &'static Health,
        &'static SpawnShield,
        Has<Interpolated>,
    ),
    Without<InputMarker<ShooterInput>>,
>;

type Me<'w> = (
    &'w Shooter,
    &'w Position,
    &'w ShooterState,
    &'w Health,
    &'w HeldWeapon,
    &'w mut ActionState<ShooterInput>,
);

fn fight(
    time: Res<Time>,
    timeline: Res<LocalTimeline>,
    arena: Option<Single<&ArenaId>>,
    me: Single<Me, With<InputMarker<ShooterInput>>>,
    rivals: Rivals,
    pads: Query<&WeaponPad>,
    mut mind: Local<Mind>,
) {
    let Some(arena) = arena else {
        return;
    };
    let (shooter, position, state, health, held, mut input) = me.into_inner();
    let (dt, tick) = (time.delta_secs(), timeline.tick());
    let Mind {
        speeds,
        walker,
        look,
        life,
        rival,
        shake,
        strafe,
    } = &mut *mind;
    let terrain = terrain(**arena);
    if life.replace(state.life) != Some(state.life) {
        *look = Look {
            yaw: state.yaw,
            pitch: state.pitch,
        };
        *walker = Walker::default();
    }

    let eye = eye_position(position.0);
    let feet = position.0 - Vec3::Y * PLAYER_HEIGHT / 2.0;
    let mut nearest: Option<(Entity, Vec3, Vec3, bool, bool)> = None;
    for (entity, other, at, health, shield, late) in &rivals {
        let velocity = speeds.see(entity, at.0, 3.0, dt);
        let at = Position(at.0 + velocity * if late { SEEN_LATE } else { 0.0 });
        let friend = shooter.team.is_some() && shooter.team == other.team;
        if friend || !health.is_alive() {
            continue;
        }
        let visible = terrain.is_visible(eye, at.0) || terrain.is_visible(eye, eye_position(at.0));
        // Someone in sight comes before anyone who isn't, then the one it's fighting already.
        let far = |entity: Entity, at: Vec3, visible: bool| {
            let known = rival.is_some_and(|(rival, _)| rival == entity);
            let effort = if known { 0.6 } else { 1.0 };
            (!visible, FloatOrd(at.distance(position.0) * effort))
        };
        if nearest.is_none_or(|(best, there, _, seen, _)| {
            far(entity, at.0, visible) < far(best, there, seen)
        }) {
            nearest = Some((entity, at.0, velocity, visible, shield.active(tick)));
        }
    }
    if !health.is_alive() {
        *rival = None;
        input.0 = ShooterInput {
            yaw: look.yaw,
            pitch: look.pitch,
            ..default()
        };
        return;
    }

    // With nobody in sight, there's time to fetch a better gun.
    let weapon = pads
        .iter()
        .filter(|pad| matches!(pad.stock, Stock::Ready(_)) && held.on(tick).is_none())
        .map(|pad| pad.position)
        .filter(|pad| pad.distance(feet) < WORTH_FETCHING)
        .min_by_key(|pad| FloatOrd(pad.distance(feet)));

    let (mut way, mut jump, goal, mut fire);
    match nearest {
        Some((entity, there, velocity, true, shielded)) => {
            let seen = match rival {
                Some((known, seen)) if *known == entity => *seen + dt,
                _ => 0.0,
            };
            *rival = Some((entity, seen));
            shake.1 -= dt;
            if shake.1 <= 0.0 {
                let mut rng = rand::rng();
                let off = Vec2::new(rng.random_range(-1.0..1.0), rng.random_range(-1.0..1.0));
                *shake = (off * SHAKE, rng.random_range(SHAKE_TIME));
            }
            let aim = aim_at(eye, there, velocity);
            goal = Look {
                yaw: aim.yaw + shake.0.x,
                pitch: aim.pitch + shake.0.y,
            };
            fire = seen > REACTION && !shielded;

            strafe.1 -= dt;
            jump = false;
            if strafe.1 <= 0.0 {
                let mut rng = rand::rng();
                let side = if rng.random_bool(0.5) { 1.0 } else { -1.0 };
                *strafe = (side, rng.random_range(STRAFE_TIME));
                jump = rng.random_bool(JUMPINESS);
            }
            let gap = (there - position.0).xz();
            let ahead = gap.normalize_or(Vec2::NEG_Y);
            let nearer = if gap.length() > COMFORT.end {
                0.8
            } else if gap.length() < COMFORT.start {
                -0.6
            } else {
                0.0
            };
            let mut sideways = (ahead.perp() * strafe.0 + ahead * nearer).normalize_or_zero();
            let next = feet + Vec3::new(sideways.x, 0.0, sideways.y);
            if state.grounded && !terrain.is_walkable(feet, next) {
                // A wall or a ledge: back the other way.
                strafe.0 = -strafe.0;
                sideways = -sideways;
            }
            way = sideways;
        }
        hidden => {
            *rival = None;
            let target = weapon
                .or(hidden.map(|(_, there, ..)| there - Vec3::Y * PLAYER_HEIGHT / 2.0))
                .unwrap_or(Vec3::ZERO);
            (way, jump) = walker.walk(terrain, feet, state.grounded, target, dt);
            goal = if way == Vec2::ZERO {
                *look
            } else {
                Look::along(way)
            };
            fire = false;
        }
    }
    let avoidance = crowd_avoidance(
        position.0.xz(),
        rivals
            .iter()
            .filter(|(_, _, _, health, ..)| health.is_alive())
            .map(|(_, _, at, ..)| at.0.xz()),
        CROWD_SPACING,
    );
    if avoidance != Vec2::ZERO {
        let spread = (way + avoidance * CROWD_AVOID_WEIGHT).normalize_or_zero();
        let spread_next = feet + Vec3::new(spread.x, 0.0, spread.y);
        if !state.grounded || terrain.is_walkable(feet, spread_next) {
            way = spread;
        }
    }
    look.turn_towards(goal, TURN_SPEED, dt);
    fire &= look.angle_to(goal) < 0.08;
    let (move_x, move_z) = look.steer(way);
    input.0 = ShooterInput {
        move_x,
        move_z,
        yaw: look.yaw,
        pitch: look.pitch,
        jump,
        fire,
    };
}

/// Where to look from `eye` for a paint ball to hit someone at `there` who keeps moving at
/// `velocity`: ahead of them, and above as the ball falls on the way.
fn aim_at(eye: Vec3, there: Vec3, velocity: Vec3) -> Look {
    let mut target = there;
    for _ in 0..2 {
        let flight = target.distance(eye) / PAINT_BALL_SPEED;
        let ahead = there + velocity.with_y(0.0) * flight;
        target = ahead + Vec3::Y * 0.5 * PAINT_BALL_GRAVITY * flight * flight;
    }
    Look::at(eye, target)
}

/// The map of `arena`. Worked out once, for every bot in this process: it takes several ticks.
fn terrain(arena: ArenaId) -> &'static Terrain {
    static MAPS: [OnceLock<Terrain>; ArenaId::ALL.len()] =
        [const { OnceLock::new() }; ArenaId::ALL.len()];
    MAPS[arena as usize].get_or_init(|| map(arena.layout()))
}

fn map(layout: &ArenaLayout) -> Terrain {
    let blocks = layout
        .blocks()
        .map(|block| Solid::block(block.min, block.max));
    let ramps = layout.ramps.iter().map(|ramp| {
        let climbs = match ramp.rise {
            RampDirection::PosX => Vec2::X,
            RampDirection::NegX => Vec2::NEG_X,
            RampDirection::PosZ => Vec2::Y,
            RampDirection::NegZ => Vec2::NEG_Y,
        };
        Solid::ramp(ramp.min, ramp.max, climbs)
    });
    Terrain::new(
        Vec2::new(ARENA_HALF_X, ARENA_HALF_Z),
        blocks.chain(ramps).collect(),
    )
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use avian3d::prelude::*;
    use bevy::ecs::system::SystemState;
    use bevy::prelude::*;

    use super::{aim_at, map};
    use crate::arena::{ArenaId, spawn_layout_colliders};
    use crate::body::{ShooterState, body_center_from_feet, look_direction, player_collider};
    use crate::config::{PAINT_BALL_GRAVITY, PAINT_BALL_SPEED, PLAYER_HEIGHT, WALK_SPEED};
    use crate::movement::{step_player, wish_velocity};
    use crate::shooter_input::ShooterInput;
    use smocka_shared::bots::look::Look;
    use smocka_shared::bots::terrain::Walker;
    use smocka_shared::network::NetworkPlugin;
    use smocka_shared::physics::PhysicsPlugin;

    const DT: Duration = Duration::from_nanos(7_812_500); // 128 Hz

    /// Walk from `start` to `goal`, both positions of one's feet, with the game's own physics.
    /// Returns how long it took in seconds, or where it got stuck.
    fn hike(
        arena: ArenaId,
        move_and_slide: &MoveAndSlide,
        start: Vec3,
        goal: Vec3,
    ) -> Result<f32, Vec3> {
        let terrain = map(arena.layout());
        let mut walker = Walker::default();
        let mut state = ShooterState::facing_center(start);
        let (mut position, mut velocity) = (body_center_from_feet(start), Vec3::ZERO);
        let dt = DT.as_secs_f32();
        for tick in 0..(20.0 / dt) as u32 {
            let feet = position - Vec3::Y * PLAYER_HEIGHT / 2.0;
            if feet.distance(goal) < 0.7 {
                return Ok(tick as f32 * dt);
            }
            let (way, jump) = walker.walk(&terrain, feet, state.grounded, goal, dt);
            let look = if way == Vec2::ZERO {
                Look::default()
            } else {
                Look::along(way)
            };
            let (move_x, move_z) = look.steer(way);
            let input = ShooterInput {
                move_x,
                move_z,
                yaw: look.yaw,
                jump,
                ..default()
            };
            (position, _, velocity, state) = step_player(
                move_and_slide,
                &player_collider(),
                position,
                velocity,
                state,
                input,
                DT,
            );
        }
        Err(position)
    }

    #[test]
    fn a_bot_gets_to_every_weapon_from_every_start_in_every_arena() {
        for arena in ArenaId::ALL {
            let mut app = App::new();
            app.add_plugins((
                MinimalPlugins,
                bevy::state::app::StatesPlugin,
                NetworkPlugin,
                PhysicsPlugin,
            ));
            app.finish();
            app.cleanup();
            app.world_mut().resource_mut::<Time<Physics>>().unpause();
            spawn_layout_colliders(&mut app.world_mut().commands(), arena.layout());
            app.update();
            app.world_mut().run_schedule(FixedPostUpdate);
            let mut system = SystemState::<MoveAndSlide>::new(app.world_mut());
            let move_and_slide = system.get(app.world()).unwrap();
            let layout = arena.layout();
            for &start in layout.spawns {
                for &goal in layout.weapon_pads.iter().chain(&layout.spawns[..2]) {
                    let took = hike(arena, &move_and_slide, start, goal);
                    let straight = start.distance(goal) / WALK_SPEED;
                    assert!(
                        took.is_ok_and(|secs| secs < 2.0 * straight + 2.5),
                        "{arena:?} from {start} to {goal}: {took:?}, {straight} s straight"
                    );
                }
            }
        }
    }

    #[test]
    fn a_shot_hits_someone_who_keeps_running() {
        let eye = Vec3::new(0.0, 1.55, 0.0);
        let there = Vec3::new(12.0, 2.9, -14.0);
        let velocity = Vec3::new(-WALK_SPEED, 0.0, 0.0);
        let look = aim_at(eye, there, velocity);
        let (mut ball, mut flies) = (eye, look_direction(look.yaw, look.pitch) * PAINT_BALL_SPEED);
        let dt = DT.as_secs_f32();
        let mut nearest = f32::INFINITY;
        for tick in 0..128 {
            nearest = nearest.min(ball.distance(there + velocity * tick as f32 * dt));
            flies.y -= PAINT_BALL_GRAVITY * dt;
            ball += flies * dt;
        }
        assert!(nearest < 0.35, "missed by {nearest} m");
    }

    #[test]
    fn a_look_at_something_points_at_it() {
        let from = Vec3::new(1.0, 2.0, 3.0);
        for to in [
            Vec3::new(5.0, 3.0, 3.0),
            Vec3::new(1.0, 0.0, -4.0),
            Vec3::new(-6.0, 2.0, 9.0),
        ] {
            let look = Look::at(from, to);
            let direction = look_direction(look.yaw, look.pitch);
            assert!(direction.dot((to - from).normalize()) > 0.999, "{to}");
        }
    }

    #[test]
    fn steering_walks_the_given_way_wherever_one_looks() {
        for (yaw, way) in [(0.0, Vec2::X), (2.0, Vec2::Y), (-1.0, Vec2::new(0.6, -0.8))] {
            let (move_x, move_z) = Look { yaw, pitch: 0.0 }.steer(way);
            let input = ShooterInput {
                move_x,
                move_z,
                ..default()
            };
            let walks = wish_velocity(input, yaw).xz() / WALK_SPEED;
            assert!(walks.distance(way) < 0.05, "{way} became {walks}");
        }
    }
}
