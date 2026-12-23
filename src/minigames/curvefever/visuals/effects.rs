//! What it looks like when a curve crashes or takes a power-up in Curve Fever. All local to each
//! peer. Trails break up when they're cleared, see [`trail_meshes`](super::trail_meshes).

use bevy::prelude::*;

use super::powerups::powerup_color;
use super::{CaptionText, fade_caption, spawn_caption};
use crate::minigames::bursts::{Bursts, Throw};
use crate::minigames::curvefever::PHASE;
use crate::minigames::curvefever::config::{
    ARENA_CENTER_X, ARENA_CENTER_Y, ARENA_HEIGHT, ARENA_WIDTH, POWERUP_RADIUS,
};
use crate::minigames::curvefever::curve::CurveCrashed;
use crate::minigames::curvefever::powerups::{PowerupKind, PowerupPickedUp};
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

const CALLOUT_DURATION: f32 = 0.95;
/// How far up the screen a callout goes, in world units per second.
const CALLOUT_RISE_SPEED: f32 = 22.0;
const CALLOUT_FONT_SIZE: f32 = 21.0;

/// What a power-up does, rising from where it was.
#[derive(Component)]
struct Callout {
    age: f32,
}

/// Shows crashes and pickups.
pub(super) struct EffectsPlugin;

impl Plugin for EffectsPlugin {
    fn build(&self, app: &mut App) {
        app.add_observer(show_crash);
        app.add_observer(show_pickup);
        app.add_systems(
            Update,
            raise_callouts.run_if(in_state(PHASE)).run_if(unfrozen),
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
}

fn show_pickup(taken: On<PowerupPickedUp>, mut bursts: Bursts, mut commands: Commands) {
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

    if taken.kind == PowerupKind::ClearTrails {
        let centre = to_world(Vec2::new(ARENA_CENTER_X, ARENA_CENTER_Y), 0.02);
        let size = Vec2::new(ARENA_WIDTH, ARENA_HEIGHT) * WORLD_SCALE;
        bursts.sheet(centre, CLEAR_COLOR, size, CLEAR_FLASH_DURATION);
        let reach = (0.3, CLEAR_RING_REACH * size.x);
        bursts.ring(at.with_y(0.1), flash, reach, 2.0 * CLEAR_FLASH_DURATION);
    }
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
