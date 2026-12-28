//! Snow in the air: what skis throw up in turns, when braking and landing, bursts when someone
//! falls or is bumped, and the snowfall, which streaks past the faster you go. Also how much of it
//! you feel: your own falls and bumps shake the camera.

use std::f32::consts::TAU;

use bevy::light::NotShadowCaster;
use bevy::prelude::*;
use lightyear::prelude::input::native::InputMarker;
use rand::RngExt;

use super::{Drawn, FollowSkiers, Own};
use crate::camera::GameplayCamera;
use crate::menu::callouts::{TextEffect, WorldPopupSpec, spawn_world_popup};
use crate::minigames::bursts::{Bursts, PuffBurst, SparkSpray, spawn_flash_light};
use crate::minigames::effect_materials::EffectMaterials;
use crate::minigames::impact::{Impact, unfrozen};
use crate::minigames::lighting::brighter;
use crate::minigames::skiing::bumps::SkiersBumped;
use crate::minigames::skiing::config::{BOOST_SPEED, CRUISE_SPEED};
use crate::minigames::skiing::moments::{Moment, SkierMoment};
use crate::minigames::skiing::run::RunStatus;
use crate::minigames::skiing::skier::{Skier, SkierState};
use crate::minigames::skiing::{PHASE, SkiInput};

/// How long a puff of snow lasts, in seconds.
const PUFF_SECONDS: f32 = 0.55;
const PUFF_GRAVITY: f32 = 7.0;
/// How many puffs a second skis throw up in the hardest turn, or braking.
const SPRAY_RATE: f32 = 90.0;
/// Slower skiers don't throw up any.
const SPRAY_FROM: f32 = 7.0;
/// Bumps closing slower than this, in metres per second, are just nudges.
const BUMP_FROM: f32 = 2.0;
/// The hardest bump there's any point in telling from a harder one.
const HARDEST_BUMP: f32 = 16.0;

/// How many snowflakes there are, and the box around the camera they're in: half its size, and how
/// far ahead of the camera its middle is.
const FLAKES: usize = 260;
const FLAKES_BOX: Vec3 = Vec3::new(17.0, 9.0, 17.0);
const FLAKES_AHEAD: f32 = 11.0;
const FALLING: Vec3 = Vec3::new(-0.7, -1.7, 0.3);
/// How long a flake's streak is, in seconds of how it moves past the camera.
const STREAK: f32 = 0.012;

const SNOW: Color = Color::srgb(0.95, 0.97, 1.0);
/// What share of its colour a puff keeps in the shade.
const PUFF_SHINE: f32 = 0.25;
/// How much brighter than its colour a flake is, to be seen against the sky.
const FLAKE_BRIGHTNESS: f32 = 1.6;

/// A puff of snow flying off, shrinking.
#[derive(Component)]
struct Puff {
    age: f32,
    velocity: Vec3,
    size: f32,
}

/// A snowflake. They fall past the camera and come back on the other side of their box.
#[derive(Component)]
struct Flake {
    /// How much it drifts, so they don't all fall the same way.
    drift: Vec3,
    size: f32,
}

/// Puffs of snow a skier's skis still have to throw up: the part of one left over from last frame.
#[derive(Component)]
struct Spray {
    due: f32,
    last: SkierState,
}

#[derive(Resource)]
pub(super) struct SnowAssets {
    pub(super) puff: Handle<Mesh>,
    pub(super) flake: Handle<Mesh>,
    pub(super) puff_material: Handle<StandardMaterial>,
    pub(super) flake_material: Handle<StandardMaterial>,
}

impl SnowAssets {
    pub(super) fn new(
        meshes: &mut Assets<Mesh>,
        materials: &mut Assets<StandardMaterial>,
        effects: &mut EffectMaterials,
    ) -> Self {
        Self {
            puff: meshes.add(Sphere::new(1.0).mesh().uv(8, 5)),
            flake: meshes.add(Sphere::new(1.0).mesh().uv(5, 4)),
            puff_material: effects.lit(materials, SNOW, PUFF_SHINE),
            flake_material: effects.glowing(materials, brighter(SNOW, FLAKE_BRIGHTNESS)),
        }
    }
}

/// Draws snow in the air.
pub(super) struct EffectsPlugin;

impl Plugin for EffectsPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(OnEnter(PHASE), start_snowfall);
        app.add_systems(OnExit(PHASE), |mut commands: Commands| {
            commands.remove_resource::<SnowAssets>();
        });
        app.add_observer(show_moment);
        app.add_observer(show_moment_bursts);
        app.add_observer(show_bump);
        app.add_systems(
            Update,
            (spray_snow, move_puffs, feel_burial)
                .run_if(unfrozen)
                .run_if(in_state(PHASE)),
        );
        app.add_systems(
            PostUpdate,
            let_it_snow
                .after(FollowSkiers)
                .before(TransformSystems::Propagate)
                .run_if(in_state(PHASE))
                .run_if(unfrozen),
        );
    }
}

fn start_snowfall(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut effects: ResMut<EffectMaterials>,
) {
    let assets = SnowAssets::new(&mut meshes, &mut materials, &mut effects);
    let mut rng = rand::rng();
    for _ in 0..FLAKES {
        let place = Vec3::from_array([(); 3].map(|()| rng.random_range(-1.0..1.0))) * FLAKES_BOX;
        commands.spawn((
            Flake {
                drift: Vec3::new(
                    rng.random_range(-0.5..0.5),
                    rng.random_range(-0.6..0.4),
                    0.0,
                ),
                size: rng.random_range(0.012..0.026),
            },
            Mesh3d(assets.flake.clone()),
            MeshMaterial3d(assets.flake_material.clone()),
            Transform::from_translation(place),
            NotShadowCaster,
            DespawnOnExit(PHASE),
        ));
    }
    commands.insert_resource(assets);
}

/// Move the snowflakes, kept in a box around the camera, each stretched the way it goes past.
fn let_it_snow(
    time: Res<Time>,
    camera: Single<&Transform, (With<GameplayCamera>, Without<Flake>)>,
    mut flakes: Query<(&Flake, &mut Transform)>,
    mut last: Local<Option<Vec3>>,
) {
    let dt = time.delta_secs();
    let eye = camera.translation;
    let moved = eye - last.replace(eye).unwrap_or(eye);
    // Not when it cuts to someone else.
    let camera_velocity = if dt > 0.0 && moved.length() < 5.0 {
        moved / dt
    } else {
        Vec3::ZERO
    };
    let middle = eye + camera.forward() * FLAKES_AHEAD;
    let wrap = |place: f32, middle: f32, half: f32| {
        middle + (place - middle + half).rem_euclid(2.0 * half) - half
    };
    for (flake, mut transform) in &mut flakes {
        let velocity = FALLING + flake.drift;
        let place = transform.translation + velocity * dt;
        transform.translation = Vec3::new(
            wrap(place.x, middle.x, FLAKES_BOX.x),
            wrap(place.y, middle.y, FLAKES_BOX.y),
            wrap(place.z, middle.z, FLAKES_BOX.z),
        );
        let past = velocity - camera_velocity;
        transform.rotation = Quat::from_rotation_arc(Vec3::Y, past.normalize_or(Vec3::Y));
        let long = flake.size + past.length() * STREAK;
        transform.scale = Vec3::new(flake.size, long, flake.size);
    }
}

/// Throw up `count` puffs of up to `size` from `at`, each at `velocity` give or take `spread`.
fn throw_snow(
    commands: &mut Commands,
    assets: &SnowAssets,
    count: usize,
    at: Vec3,
    velocity: Vec3,
    spread: f32,
    size: f32,
) {
    let mut rng = rand::rng();
    for _ in 0..count {
        let (sin, cos) = rng.random_range(0.0..TAU).sin_cos();
        let out = Vec3::new(cos, rng.random_range(-0.2..0.9), sin) * rng.random_range(0.0..spread);
        let size = size * rng.random_range(0.45..1.0);
        commands.spawn((
            Puff {
                age: rng.random_range(0.0..0.15),
                velocity: velocity + out,
                size,
            },
            Mesh3d(assets.puff.clone()),
            MeshMaterial3d(assets.puff_material.clone()),
            NotShadowCaster,
            Transform::from_translation(at + out * 0.04).with_scale(Vec3::splat(size)),
            DespawnOnExit(PHASE),
        ));
    }
}

fn move_puffs(
    time: Res<Time>,
    mut puffs: Query<(Entity, &mut Puff, &mut Transform)>,
    mut commands: Commands,
) {
    let dt = time.delta_secs();
    for (entity, mut puff, mut transform) in &mut puffs {
        puff.age += dt;
        if puff.age >= PUFF_SECONDS {
            commands.entity(entity).despawn();
            continue;
        }
        puff.velocity.y -= PUFF_GRAVITY * dt;
        transform.translation += puff.velocity * dt;
        let left = 1.0 - (puff.age / PUFF_SECONDS).powi(2);
        transform.scale = Vec3::splat(puff.size * left);
    }
}

type SprayingSkier = (
    Entity,
    &'static Drawn,
    &'static RunStatus,
    Option<&'static mut Spray>,
);

/// How much snow a skier's skis throw up, from 0 to 1, having turned `turn` radians a second and
/// slowed down (`braking`) or not.
fn spray_strength(state: SkierState, turn: f32, braking: bool) -> f32 {
    if !state.grounded || state.speed < SPRAY_FROM || state.tumble > 0.0 {
        return 0.0;
    }
    let fast = (state.speed / CRUISE_SPEED).min(1.0);
    let turning = (turn.abs() / 2.2).min(1.0) * 0.8 + state.heading.abs() * 0.25;
    let always = if state.speed > CRUISE_SPEED + 1.0 {
        0.12
    } else {
        0.05
    };
    (if braking { 1.0 } else { turning.max(always) }) * fast.min(1.0)
}

fn spray_snow(
    time: Res<Time>,
    assets: Option<Res<SnowAssets>>,
    mut skiers: Query<SprayingSkier, With<Skier>>,
    mut commands: Commands,
) {
    let dt = time.delta_secs();
    let Some(assets) = assets.filter(|_| dt > 0.0) else {
        return;
    };
    for (entity, Drawn(state), status, spray) in &mut skiers {
        let Some(mut spray) = spray else {
            commands.entity(entity).insert(Spray {
                due: 0.0,
                last: *state,
            });
            continue;
        };
        let last = std::mem::replace(&mut spray.last, *state);
        let turn = (state.heading - last.heading) / dt;
        if *status == RunStatus::Buried {
            continue;
        }
        let braking = (last.speed - state.speed) / dt > 9.0;
        let strength = spray_strength(*state, turn, braking);
        spray.due += strength * SPRAY_RATE * dt;
        let count = spray.due.floor();
        spray.due -= count;
        // Off the outside of the turn, a little behind.
        let velocity = state.velocity();
        let along = Vec3::new(velocity.x, state.rising, -velocity.y);
        let (across, down) = state.heading.sin_cos();
        let right = Vec3::new(down, 0.0, across);
        let side = if braking { 0.0 } else { -turn.signum() };
        throw_snow(
            &mut commands,
            &assets,
            count as usize,
            state.position + Vec3::Y * 0.08 + right * side * 0.25,
            along * 0.45 + right * side * 3.5 * strength + Vec3::Y * 2.6 * strength,
            1.6,
            0.07 + 0.11 * strength,
        );
    }
}

/// How hard a bump closing at `impact` is, from 0 to 1. `None` for a nudge.
fn bump_hardness(impact: f32) -> Option<f32> {
    (impact >= BUMP_FROM).then(|| ((impact - BUMP_FROM) / (HARDEST_BUMP - BUMP_FROM)).min(1.0))
}

fn show_moment(
    moment: On<SkierMoment>,
    assets: Option<Res<SnowAssets>>,
    mut impact: ResMut<Impact>,
    mut commands: Commands,
) {
    let Some(assets) = assets else {
        return;
    };
    let state = moment.state;
    let velocity = state.velocity();
    let along = Vec3::new(velocity.x, 0.0, -velocity.y);
    let (count, carried, spread, size) = match moment.moment {
        Moment::Jumped => (8, 0.4, 2.0, 0.12),
        Moment::Landed(air) => ((12.0 + 18.0 * air.min(1.5)) as usize, 0.5, 3.6, 0.17),
        Moment::Crashed => (46, 0.0, 6.5, 0.24),
        Moment::Boosted => (10, 0.8, 2.5, 0.10),
        Moment::CleanLanding => (16, 0.85, 3.2, 0.14),
        Moment::CrookedLanding => (26, 0.35, 5.0, 0.20),
    };
    throw_snow(
        &mut commands,
        &assets,
        count,
        state.position + Vec3::Y * 0.2,
        along * carried + Vec3::Y * 1.6,
        spread,
        size,
    );
    match moment.moment {
        Moment::Crashed => {
            spawn_flash_light(
                &mut commands,
                PHASE,
                state.position + Vec3::Y * 0.8,
                Color::srgb(0.86, 0.95, 1.0),
                85_000.0,
                7.5,
                0.30,
            );
        }
        Moment::Boosted | Moment::CleanLanding => {
            spawn_flash_light(
                &mut commands,
                PHASE,
                state.position + Vec3::Y * 0.6,
                Color::srgb(0.55, 0.92, 1.0),
                45_000.0,
                5.0,
                0.20,
            );
        }
        _ => {}
    }
    if moment.own {
        match moment.moment {
            Moment::Crashed => impact.knockout(0.75),
            Moment::Landed(air) if air > 0.5 => impact.shake(0.25 + 0.15 * air.min(1.5)),
            Moment::CleanLanding => {
                spawn_world_popup(
                    &mut commands,
                    PHASE,
                    WorldPopupSpec::new(
                        "STOMPED!",
                        state.position + Vec3::Y * 1.9,
                        Color::srgb(0.45, 0.96, 1.0),
                    )
                    .with_font_size(22.0)
                    .with_duration(1.15)
                    .with_rise_speed(1.5)
                    .with_effect(TextEffect::pop_wave()),
                );
            }
            Moment::CrookedLanding => {
                impact.shake(0.32);
                spawn_world_popup(
                    &mut commands,
                    PHASE,
                    WorldPopupSpec::new(
                        "SLOPPY!",
                        state.position + Vec3::Y * 1.8,
                        Color::srgb(1.0, 0.48, 0.36),
                    )
                    .with_font_size(19.0)
                    .with_duration(1.0)
                    .with_rise_speed(1.3)
                    .with_effect(TextEffect::impact_shake()),
                );
            }
            _ => {}
        }
    }
}

fn show_moment_bursts(moment: On<SkierMoment>, mut bursts: Bursts) {
    let at = moment.state.position + Vec3::Y * 0.25;
    match moment.moment {
        Moment::Jumped => {}
        Moment::Landed(air) => {
            let heavy = air.min(1.5);
            bursts.puffs(
                at,
                Color::srgba(0.95, 0.97, 1.0, 0.62),
                PuffBurst {
                    count: 5 + (heavy * 4.0) as usize,
                    speed: 2.2 + heavy * 1.4,
                    spread_y: 1.5,
                    drag: 2.6,
                    lift: -0.6,
                    scale: (0.35, 1.05 + heavy * 0.3),
                    lasts: 0.55,
                },
            );
        }
        Moment::Crashed => {
            bursts.puffs(
                at + Vec3::Y * 0.35,
                Color::srgba(0.95, 0.97, 1.0, 0.72),
                PuffBurst {
                    count: 12,
                    speed: 4.5,
                    spread_y: 2.8,
                    drag: 2.2,
                    lift: -0.4,
                    scale: (0.45, 1.65),
                    lasts: 0.72,
                },
            );
        }
        Moment::Boosted => {
            bursts.sparks(
                at + Vec3::Y * 0.35,
                brighter(Color::srgb(0.45, 0.92, 1.0), 6.5),
                SparkSpray {
                    count: 14,
                    speed: 7.0,
                    gravity: 10.0,
                    lasts: 0.38,
                },
            );
        }
        Moment::CleanLanding => {
            bursts.sparks(
                at + Vec3::Y * 0.35,
                brighter(Color::srgb(1.0, 0.88, 0.32), 6.5),
                SparkSpray {
                    count: 18,
                    speed: 7.5,
                    gravity: 10.0,
                    lasts: 0.42,
                },
            );
        }
        Moment::CrookedLanding => {
            bursts.puffs(
                at + Vec3::Y * 0.25,
                Color::srgba(0.95, 0.97, 1.0, 0.72),
                PuffBurst {
                    count: 9,
                    speed: 3.6,
                    spread_y: 2.0,
                    drag: 2.4,
                    lift: -0.5,
                    scale: (0.4, 1.35),
                    lasts: 0.60,
                },
            );
        }
    }
}

fn show_bump(
    bumped: On<SkiersBumped>,
    assets: Option<Res<SnowAssets>>,
    own: Query<&Skier, With<InputMarker<SkiInput>>>,
    mut impact: ResMut<Impact>,
    mut commands: Commands,
) {
    let (Some(assets), Some(hardness)) = (assets, bump_hardness(bumped.impact)) else {
        return;
    };
    throw_snow(
        &mut commands,
        &assets,
        8 + (18.0 * hardness) as usize,
        bumped.position + Vec3::Y * 0.7,
        Vec3::new(0.0, 1.5, -0.6 * BOOST_SPEED),
        3.0 + 2.5 * hardness,
        0.14,
    );
    if own.iter().any(|skier| bumped.skiers.contains(&skier.owner)) {
        impact.shake(0.35 + 0.35 * hardness);
    }
}

/// Being caught by the avalanche hits you hard.
fn feel_burial(own: Query<&RunStatus, (Own, Changed<RunStatus>)>, mut impact: ResMut<Impact>) {
    if own.iter().any(|status| *status == RunStatus::Buried) {
        impact.knockout(1.0);
    }
}

#[cfg(test)]
mod tests {
    use bevy::math::Vec3;

    use super::{BUMP_FROM, bump_hardness, spray_strength};
    use crate::minigames::skiing::skier::SkierState;

    #[test]
    fn hard_turns_and_braking_throw_up_the_most_snow() {
        let skiing = SkierState {
            speed: 20.0,
            ..SkierState::standing_at(Vec3::ZERO)
        };
        let straight = spray_strength(skiing, 0.0, false);
        let turning = spray_strength(skiing, 2.0, false);
        let braking = spray_strength(skiing, 0.0, true);
        assert!(0.0 < straight && straight < turning && turning < braking);
        let slow = SkierState {
            speed: 2.0,
            ..skiing
        };
        assert!(spray_strength(slow, 2.0, true) <= 0.0);
        let in_air = SkierState {
            grounded: false,
            ..skiing
        };
        assert!(spray_strength(in_air, 2.0, true) <= 0.0);
    }

    #[test]
    fn nudges_are_not_bumps() {
        assert_eq!(bump_hardness(BUMP_FROM - 0.5), None);
        assert!(bump_hardness(5.0) < bump_hardness(12.0));
        assert_eq!(bump_hardness(90.0), Some(1.0));
    }
}
