//! What it looks like when a curve crashes or takes a power-up in Curve Fever, plus immediate
//! local feedback when the local player's controls flip or return to normal. All local to each
//! peer. Trails break up when they're cleared, see [`trail_meshes`](super::trail_meshes).

use bevy::prelude::*;
use lightyear::prelude::input::native::InputMarker;
use lightyear::prelude::{LocalTimeline, Tick};

use super::powerups::powerup_color;
use super::{CaptionText, fade_caption, spawn_caption};
use crate::minigames::bursts::{Bursts, Throw};
use crate::minigames::curvefever::config::{CurveArena, POWERUP_RADIUS};
use crate::minigames::curvefever::curve::{CurveAlive, CurveCrashed, CurveEffects, CurveState};
use crate::minigames::curvefever::powerups::{PowerupKind, PowerupPickedUp};
use crate::minigames::curvefever::round::CurveFeverBoard;
use crate::minigames::curvefever::{CurveInput, PHASE};
use crate::minigames::impact::{Impact, unfrozen};
use crate::minigames::lighting::brighter;
use crate::minigames::tabletop::{Pinned, WORLD_SCALE, to_world};
use crate::players::player_color;

const CRASH_SHAKE: f32 = 0.5;
const CRASH_THROW: Throw = Throw {
    count: 26,
    speed: 6.0,
    towards: Vec2::ZERO,
    lasts: 0.75,
};
const PICKUP_THROW: Throw = Throw {
    count: 12,
    speed: 4.0,
    towards: Vec2::ZERO,
    lasts: 0.45,
};
/// How much brighter than their colours these are, to glow.
const SHARD_GLOW: f32 = 6.0;
const FLASH_GLOW: f32 = 4.0;

const CLEAR_COLOR: Color = Color::srgba(0.55, 0.9, 1.0, 0.30);
const CLEAR_FLASH_DURATION: f32 = 0.4;
/// How far its ring spreads, as a share of the arena's width. It gets thicker as it does.
const CLEAR_RING_REACH: f32 = 0.22;

const INVERT_FLASH_COLOR: Color = Color::srgba(1.0, 0.22, 0.48, 0.14);
const INVERT_FLASH_DURATION: f32 = 0.28;
const INVERT_CALLOUT_COLOR: Color = Color::srgb(1.0, 0.32, 0.55);
const NORMAL_CALLOUT_COLOR: Color = Color::srgb(0.42, 0.96, 0.70);
const INVERT_SHAKE: f32 = 0.32;

const CALLOUT_DURATION: f32 = 0.95;
/// How far up the screen a callout goes, in world units per second.
const CALLOUT_RISE_SPEED: f32 = 22.0;
const CALLOUT_FONT_SIZE: f32 = 21.0;

/// What a power-up does, rising from where it was.
#[derive(Component)]
struct Callout {
    age: f32,
}

/// Whether the local player's curve had inverted controls on the previous frame, so we trigger
/// the head callout and camera jolt once per transition.
#[derive(Resource, Debug, Default)]
struct LocalInverted(bool);

/// Shows crashes, pickups, and local control-flip transitions.
pub(super) struct EffectsPlugin;

impl Plugin for EffectsPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(OnEnter(PHASE), |mut commands: Commands| {
            commands.insert_resource(LocalInverted::default());
        });
        app.add_systems(OnExit(PHASE), |mut commands: Commands| {
            commands.remove_resource::<LocalInverted>();
        });
        app.add_observer(show_crash);
        app.add_observer(show_pickup);
        app.add_systems(
            Update,
            (notify_local_invert, raise_callouts.run_if(unfrozen)).run_if(in_state(PHASE)),
        );
    }
}

fn show_crash(crashed: On<CurveCrashed>, mut impact: ResMut<Impact>, mut bursts: Bursts) {
    impact.knockout(CRASH_SHAKE);
    let color = player_color(crashed.color);
    let at = to_world(crashed.position, 0.12);
    bursts.shards(at, brighter(color, SHARD_GLOW), CRASH_THROW);
    let flash = brighter(color.with_alpha(0.8), FLASH_GLOW);
    bursts.light(at, flash, (0.15, 0.8), 0.34);
    bursts.ring(at, flash, (0.2, 1.5), 0.45);
    bursts.flash_light(at + Vec3::Y * 0.45, color, 80_000.0, 6.5, 0.35);
}

fn show_pickup(
    taken: On<PowerupPickedUp>,
    board: Option<Single<&CurveFeverBoard>>,
    mut bursts: Bursts,
    mut commands: Commands,
) {
    let color = powerup_color(taken.kind);
    let at = to_world(taken.position, 0.3);
    bursts.shards(at, brighter(color, SHARD_GLOW), PICKUP_THROW);
    let radius = POWERUP_RADIUS * WORLD_SCALE;
    let flash = brighter(color.with_alpha(0.7), FLASH_GLOW);
    bursts.ring(at.with_y(0.05), flash, (radius, 3.0 * radius), 0.4);

    let above = to_world(taken.position + Vec2::Y * 8.0, 0.3);
    let callout = Callout { age: 0.0 };
    let text = taken.kind.callout();
    spawn_caption(
        &mut commands,
        above,
        text,
        CALLOUT_FONT_SIZE,
        color,
        callout,
    );

    let arena = board.map_or_else(CurveArena::default, |b| b.arena());
    if taken.kind == PowerupKind::ClearTrails {
        let centre = to_world(arena.center(), 0.02);
        let size = Vec2::new(arena.width(), arena.height()) * WORLD_SCALE;
        bursts.sheet(centre, CLEAR_COLOR, size, CLEAR_FLASH_DURATION);
        let reach = (0.3, CLEAR_RING_REACH * size.x);
        bursts.ring(at.with_y(0.1), flash, reach, 2.0 * CLEAR_FLASH_DURATION);
    } else if taken.kind == PowerupKind::InvertRivals {
        let centre = to_world(arena.center(), 0.02);
        let size = Vec2::new(arena.width(), arena.height()) * WORLD_SCALE;
        bursts.sheet(centre, INVERT_FLASH_COLOR, size, INVERT_FLASH_DURATION);
    }
}

/// Pop an unmistakable callout + ring + jolt right on the local player's own head when their
/// controls flip, and a brief "NORMAL!" cue when they return to normal.
#[allow(clippy::too_many_arguments)]
fn notify_local_invert(
    timeline: Option<Res<LocalTimeline>>,
    board: Option<Single<&CurveFeverBoard>>,
    own: Query<(&CurveState, &CurveAlive, &CurveEffects), With<InputMarker<CurveInput>>>,
    mut was_inverted: ResMut<LocalInverted>,
    mut impact: ResMut<Impact>,
    mut bursts: Bursts,
    mut commands: Commands,
) {
    let tick = timeline.map_or(Tick(0), |timeline| timeline.tick());
    let round_active = board.is_some_and(|board| board.round_note.is_none());
    let own = own.iter().next();
    let is_inverted =
        round_active && own.is_some_and(|(_, alive, effects)| alive.0 && effects.is_inverted(tick));

    if is_inverted && !was_inverted.0 {
        if let Some((state, _, _)) = own {
            let above = to_world(state.position + Vec2::Y * 14.0, 0.35);
            spawn_caption(
                &mut commands,
                above,
                "⇄ FLIPPED!",
                CALLOUT_FONT_SIZE + 2.0,
                INVERT_CALLOUT_COLOR,
                Callout { age: 0.0 },
            );
            let flash = brighter(INVERT_CALLOUT_COLOR.with_alpha(0.8), FLASH_GLOW);
            bursts.ring(to_world(state.position, 0.08), flash, (0.2, 1.25), 0.45);
        }
        impact.shake(INVERT_SHAKE);
    } else if !is_inverted
        && was_inverted.0
        && round_active
        && let Some((state, alive, _)) = own
        && alive.0
    {
        let above = to_world(state.position + Vec2::Y * 14.0, 0.35);
        spawn_caption(
            &mut commands,
            above,
            "⇄ NORMAL!",
            CALLOUT_FONT_SIZE,
            NORMAL_CALLOUT_COLOR,
            Callout { age: 0.0 },
        );
    }
    was_inverted.0 = is_inverted;
}

fn raise_callouts(
    time: Res<Time>,
    mut callouts: Query<(Entity, &mut Callout, &mut Pinned, &Children)>,
    mut texts: Query<CaptionText>,
    mut commands: Commands,
) {
    for (entity, mut callout, mut pinned, children) in &mut callouts {
        callout.age += time.delta_secs();
        let progress = callout.age / CALLOUT_DURATION;
        if progress >= 1.0 {
            commands.entity(entity).despawn();
            continue;
        }
        let rise = CALLOUT_RISE_SPEED * time.delta_secs() * (1.0 - 0.5 * progress);
        pinned.at += to_world(Vec2::Y * rise, 0.0);
        let alpha = ((1.0 - progress) / 0.35).min(1.0);
        fade_caption(children, &mut texts, alpha);
    }
}

#[cfg(test)]
mod tests {
    use bevy::ecs::system::RunSystemOnce;
    use bevy::prelude::*;
    use lightyear::prelude::input::native::InputMarker;
    use lightyear::prelude::{LocalTimeline, Tick};

    use super::{Callout, LocalInverted, notify_local_invert};
    use crate::minigames::curvefever::CurveInput;
    use crate::minigames::curvefever::config::INVERT_TICKS;
    use crate::minigames::curvefever::curve::{CurveAlive, CurveEffects, CurveState};
    use crate::minigames::curvefever::round::CurveFeverBoard;
    use crate::minigames::effect_materials::EffectMaterials;
    use crate::minigames::impact::Impact;

    #[test]
    fn local_invert_transitions_trigger_callout_shake_and_recovery_cue() {
        let mut world = World::new();
        world.init_resource::<Assets<StandardMaterial>>();
        world.init_resource::<EffectMaterials>();
        world.init_resource::<Impact>();
        world.init_resource::<LocalInverted>();
        let mut timeline = LocalTimeline::default();
        timeline.apply_delta(20);
        world.insert_resource(timeline);
        world.spawn(CurveFeverBoard {
            round: 1,
            total_rounds: 3,
            ..default()
        });
        let curve = world
            .spawn((
                CurveState::spawned(Vec2::ZERO, 0.0, 1),
                CurveAlive(true),
                CurveEffects::default(),
                InputMarker::<CurveInput>::default(),
            ))
            .id();

        let callout_count = |world: &mut World| world.query::<&Callout>().iter(world).count();

        // Not inverted -> no callout, no shake.
        world.run_system_once(notify_local_invert).unwrap();
        assert_eq!(callout_count(&mut world), 0);
        assert_eq!(*world.resource::<Impact>(), Impact::default());

        // Transition false -> true: spawns "FLIPPED!" callout and shakes camera once.
        world
            .get_mut::<CurveEffects>(curve)
            .unwrap()
            .grant_invert(Tick(20));
        world.run_system_once(notify_local_invert).unwrap();
        assert_eq!(callout_count(&mut world), 1);
        assert_ne!(*world.resource::<Impact>(), Impact::default());

        // Still inverted on next frame -> does not spawn another callout.
        world.run_system_once(notify_local_invert).unwrap();
        assert_eq!(callout_count(&mut world), 1);

        // Expires while alive -> spawns "NORMAL!" recovery callout.
        world
            .resource_mut::<LocalTimeline>()
            .apply_delta(INVERT_TICKS as i32);
        world.run_system_once(notify_local_invert).unwrap();
        assert_eq!(callout_count(&mut world), 2);

        // Re-invert then die -> no recovery callout on death.
        let t = Tick(20) + INVERT_TICKS as i32;
        world
            .get_mut::<CurveEffects>(curve)
            .unwrap()
            .grant_invert(t);
        world.run_system_once(notify_local_invert).unwrap();
        assert_eq!(callout_count(&mut world), 3);
        world.get_mut::<CurveAlive>(curve).unwrap().0 = false;
        world.run_system_once(notify_local_invert).unwrap();
        assert_eq!(callout_count(&mut world), 3);
    }
}
