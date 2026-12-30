//! Focused animation systems for the 3D party board: skill meter, hopping tokens, halo, scenery
//! props, 3D dice, branch indicators, and camera tracking.

use std::f32::consts::{PI, TAU};

use bevy::prelude::*;
use lightyear::prelude::*;

use super::super::layout::tile;
use super::super::{BoardPhase, BoardState};
use super::models::die_rotation_for_face;
use super::scene::token_slot_offset;
use super::{
    BoardActiveHalo, BoardBatteryStation, BoardBranchArrow, BoardBranchHighlight,
    BoardBrazierFlame, BoardCamera, BoardDie, BoardHazardVisual, BoardMineVisual, BoardToken,
    CAMERA_LERP_SPEED, CAMERA_OFFSET, CAMERA_OVERVIEW_OFFSET, CAMERA_TRACK_RATIO,
    DIE_SETTLE_POP_DURATION, DIE_SPIN_DURATION, GOLD_COLOR, HOP_DURATION, HOP_HEIGHT, METER_SPEED,
    PendingItemTarget, RollMeter, tile_world,
};
use crate::camera::GameplayCamera;
use crate::minigames::lighting::brighter;
use crate::minigames::outline::MeshOutline;
use crate::players::local_peer_id;

/// Advance or reset the local oscillating skill timing meter during [`BoardPhase::Planning`].
pub(super) fn advance_roll_meter(
    time: Res<Time>,
    board: Option<Single<&BoardState>>,
    clients: Query<&LocalId, (With<Client>, With<Connected>)>,
    mut meter: ResMut<RollMeter>,
) {
    let Some(board) = board else {
        return;
    };
    if board.phase != BoardPhase::Planning {
        return;
    }
    let local_player = local_peer_id(&clients).and_then(|id| board.player(id));
    if meter.last_phase_seq != board.phase_seq {
        meter.last_phase_seq = board.phase_seq;
        meter.frozen = None;
        meter.phase = 0.0;
    }
    if local_player.is_some_and(|p| p.locked_dice.is_none()) && meter.frozen.is_none() {
        meter.phase += time.delta_secs() * METER_SPEED;
    } else if local_player.is_some_and(|p| p.locked_dice.is_some()) && meter.frozen.is_none() {
        meter.frozen = Some(meter.current());
    }
}

/// Hop player tokens between tiles, face travel direction, and toggle interactive selection
/// outlines.
pub(super) fn animate_board_tokens(
    time: Res<Time>,
    board: Option<Single<&BoardState>>,
    clients: Query<&LocalId, (With<Client>, With<Connected>)>,
    pending: Res<PendingItemTarget>,
    mut tokens: Query<(&mut BoardToken, &mut Transform, &mut MeshOutline)>,
) {
    let Some(board) = board else {
        return;
    };
    let dt = time.delta_secs();
    let elapsed = time.elapsed_secs();
    let you = local_peer_id(&clients);

    for (mut token, mut transform, mut outline) in &mut tokens {
        let Some(player) = board.player(token.player) else {
            continue;
        };
        let is_local = Some(player.id) == you;
        let want_local = is_local
            && ((board.phase == BoardPhase::Planning && player.locked_dice.is_none())
                || (board.phase == BoardPhase::ChoosingBranches && player.needs_branch()));
        let want_target = pending.slot.is_some() && !is_local && player.hp > 0;
        let (want_enabled, want_color) = if want_target {
            (true, brighter(Color::srgb(1.0, 0.34, 0.26), 1.5))
        } else if want_local {
            (true, brighter(GOLD_COLOR, 1.45))
        } else {
            (false, outline.color)
        };
        if outline.enabled != want_enabled || (want_enabled && outline.color != want_color) {
            outline.enabled = want_enabled;
            outline.color = want_color;
        }
        if token.to_tile != player.tile {
            token.from_tile = token.to_tile;
            token.to_tile = player.tile;
            token.hop_elapsed = 0.0;
        }
        token.hop_elapsed = (token.hop_elapsed + dt).min(HOP_DURATION);
        let progress = (token.hop_elapsed / HOP_DURATION).clamp(0.0, 1.0);
        let slot = token_slot_offset(&board.players, player);
        let start = tile_world(token.from_tile, 0.16) + slot;
        let end = tile_world(token.to_tile, 0.16) + slot;
        let mut pos = start.lerp(end, progress);
        if progress < 1.0 {
            let arc = (progress * PI).sin();
            pos.y += arc * HOP_HEIGHT;
            let stretch = 1.0 + arc * 0.14;
            let squeeze = 1.0 / stretch.sqrt();
            transform.scale = Vec3::new(squeeze, stretch, squeeze);
        } else {
            transform.scale = Vec3::ONE;
            if is_local {
                pos.y += (elapsed * 4.5).sin().abs() * 0.18;
            }
        }
        transform.translation = pos;

        // Face direction of movement when hopping (`runner.glb` faces `+X`, fallback faces `+Z`).
        let travel = end - start;
        if travel.length_squared() > 0.01 {
            let yaw = if token.uses_runner_glb {
                (-travel.z).atan2(travel.x)
            } else {
                travel.x.atan2(travel.z)
            };
            transform.rotation = Quat::from_rotation_y(yaw);
        }
    }
}

/// Pulse the golden halo beneath the local player's token.
pub(super) fn animate_active_halo(
    time: Res<Time>,
    clients: Query<&LocalId, (With<Client>, With<Connected>)>,
    tokens: Query<(&BoardToken, &Transform), Without<BoardActiveHalo>>,
    mut halos: Query<(&mut Transform, &mut Visibility), With<BoardActiveHalo>>,
) {
    let you = local_peer_id(&clients);
    let local_ground = you.and_then(|id| {
        tokens
            .iter()
            .find(|(token, _)| token.player == id)
            .map(|(_, tf)| Vec3::new(tf.translation.x, 0.22, tf.translation.z))
    });
    let pulse = 1.0 + (time.elapsed_secs() * 5.0).sin() * 0.08;
    for (mut transform, mut visibility) in &mut halos {
        if let Some(ground) = local_ground {
            transform.translation = ground;
            transform.scale = Vec3::splat(pulse);
            visibility.set_if_neq(Visibility::Inherited);
        } else {
            visibility.set_if_neq(Visibility::Hidden);
        }
    }
}

/// Flicker Start Plaza brazier flames.
pub(super) fn animate_brazier_flames(
    time: Res<Time>,
    mut flames: Query<(&BoardBrazierFlame, &mut Transform)>,
) {
    let elapsed = time.elapsed_secs();
    for (flame, mut transform) in &mut flames {
        let flicker = 0.88 + (elapsed * 13.0 + flame.phase).sin() * 0.18;
        transform.scale = Vec3::new(1.0, flicker, 1.0);
    }
}

/// Gently pulse armed EMP mines.
pub(super) fn animate_board_mines(
    time: Res<Time>,
    mut mines: Query<(&BoardMineVisual, &mut Transform)>,
) {
    let elapsed = time.elapsed_secs();
    for (mine, mut transform) in &mut mines {
        let base = if mine.uses_bomb_glb { 0.85 } else { 1.0 };
        let pulse = base * (1.0 + (elapsed * 5.5 + f32::from(mine.tile)).sin() * 0.06);
        transform.scale = Vec3::splat(pulse);
    }
}

/// Pulse and rotate Shrine Storm hazard rings.
pub(super) fn animate_board_hazards(
    time: Res<Time>,
    mut hazards: Query<(&BoardHazardVisual, &mut Transform)>,
) {
    let elapsed = time.elapsed_secs();
    for (hazard, mut transform) in &mut hazards {
        let phase = elapsed * 4.5 + f32::from(hazard.tile);
        transform.translation = tile_world(hazard.tile, 0.28 + phase.sin().abs() * 0.16);
        transform.rotation = Quat::from_rotation_y(elapsed * 2.2);
        transform.scale = Vec3::splat(1.0 + phase.cos() * 0.06);
    }
}

/// Bob and slowly rotate the Power Battery Station.
pub(super) fn animate_battery_station(
    time: Res<Time>,
    board: Option<Single<&BoardState>>,
    mut stations: Query<&mut Transform, With<BoardBatteryStation>>,
) {
    let Some(board) = board else {
        return;
    };
    let elapsed = time.elapsed_secs();
    let station_pos = tile_world(board.battery_tile, 0.16);
    for mut transform in &mut stations {
        transform.translation = station_pos + Vec3::Y * (0.08 + (elapsed * 2.6).sin() * 0.14);
        transform.rotation = Quat::from_rotation_y(elapsed * 1.1);
    }
}

/// Spin and smoothly settle every player's 3D die/dice simultaneously during
/// [`BoardPhase::Rolling`].
pub(super) fn animate_board_dice(
    time: Res<Time>,
    board: Option<Single<&BoardState>>,
    tokens: Query<(&BoardToken, &Transform), Without<BoardDie>>,
    mut dice: Query<(&mut BoardDie, &mut Transform, &mut Visibility)>,
) {
    let Some(board) = board else {
        return;
    };
    let dt = time.delta_secs();
    let is_rolling = board.phase == BoardPhase::Rolling;

    for (mut die, mut transform, mut visibility) in &mut dice {
        let rolled = if is_rolling {
            board
                .player(die.player)
                .and_then(|p| p.locked_dice.as_deref())
        } else {
            None
        };
        let Some(rolled) = rolled else {
            visibility.set_if_neq(Visibility::Hidden);
            continue;
        };
        let Some(&face) = rolled.get(die.index) else {
            visibility.set_if_neq(Visibility::Hidden);
            continue;
        };
        visibility.set_if_neq(Visibility::Inherited);
        if die.last_seq != board.event_seq {
            die.last_seq = board.event_seq;
            die.roll_elapsed = 0.0;
        }
        die.roll_elapsed += dt;

        let t = (die.roll_elapsed / DIE_SPIN_DURATION).clamp(0.0, 1.0);
        let rem = (1.0 - t).powi(3);
        let sign = if die.index == 0 { 1.0 } else { -1.0 };
        let target = die_rotation_for_face(face);
        let spin = Quat::from_euler(
            EulerRot::YXZ,
            rem * TAU * 2.0 * sign,
            rem * TAU * 1.5,
            rem * TAU * 1.0 * sign,
        );
        transform.rotation = target * spin;

        let owner_pos = tokens
            .iter()
            .find(|(token, _)| token.player == die.player)
            .map_or(Vec3::ZERO, |(_, tf)| tf.translation);
        let x_offset = if rolled.len() >= 2 {
            if die.index == 0 { -0.62 } else { 0.62 }
        } else {
            0.0
        };
        let bounce = (t * PI).sin() * 0.45;
        transform.translation = owner_pos + Vec3::new(x_offset, 2.35 + bounce, 0.0);

        let settle_t =
            ((die.roll_elapsed - DIE_SPIN_DURATION) / DIE_SETTLE_POP_DURATION).clamp(0.0, 1.0);
        let pop = if die.roll_elapsed >= DIE_SPIN_DURATION && settle_t < 1.0 {
            1.0 + (settle_t * PI).sin() * 0.16
        } else {
            1.0
        };
        transform.scale = Vec3::splat(pop);
    }
}

/// Show glowing 3D arrows when the local player needs to pick a branch at a junction.
pub(super) fn animate_branch_arrows(
    time: Res<Time>,
    board: Option<Single<&BoardState>>,
    clients: Query<&LocalId, (With<Client>, With<Connected>)>,
    mut arrows: Query<(&BoardBranchArrow, &mut Transform, &mut Visibility)>,
) {
    let Some(board) = board else {
        return;
    };
    let elapsed = time.elapsed_secs();
    let local_branch = if board.phase == BoardPhase::ChoosingBranches {
        local_peer_id(&clients)
            .and_then(|id| board.player(id))
            .filter(|p| p.needs_branch())
            .map(|p| (p.tile, tile(p.tile).next))
    } else {
        None
    };

    for (BoardBranchArrow(choice), mut transform, mut visibility) in &mut arrows {
        let target = local_branch.and_then(|(from, options)| {
            let to = *options.get(usize::from(*choice))?;
            Some((from, to))
        });
        if let Some((from, to)) = target {
            let start = tile_world(from, 1.15);
            let end = tile_world(to, 1.15);
            let dir = (end - start).normalize_or_zero();
            let pulse = 1.65 + (elapsed * 5.0).sin() * 0.25;
            transform.translation = start + dir * pulse;
            transform.rotation = Quat::from_rotation_y(dir.x.atan2(dir.z));
            visibility.set_if_neq(Visibility::Inherited);
        } else {
            visibility.set_if_neq(Visibility::Hidden);
        }
    }
}

/// Highlight the candidate destination tiles when the local player is picking a branch.
pub(super) fn animate_branch_highlights(
    time: Res<Time>,
    board: Option<Single<&BoardState>>,
    clients: Query<&LocalId, (With<Client>, With<Connected>)>,
    mut highlights: Query<(&BoardBranchHighlight, &mut Transform, &mut Visibility)>,
) {
    let Some(board) = board else {
        return;
    };
    let elapsed = time.elapsed_secs();
    let local_options = if board.phase == BoardPhase::ChoosingBranches {
        local_peer_id(&clients)
            .and_then(|id| board.player(id))
            .filter(|p| p.needs_branch())
            .map(|p| tile(p.tile).next)
    } else {
        None
    };

    for (BoardBranchHighlight(choice), mut transform, mut visibility) in &mut highlights {
        if let Some(to) = local_options.and_then(|options| options.get(usize::from(*choice))) {
            transform.translation = tile_world(*to, 0.22);
            transform.scale = Vec3::splat(1.0 + (elapsed * 5.0).sin() * 0.05);
            visibility.set_if_neq(Visibility::Inherited);
        } else {
            visibility.set_if_neq(Visibility::Hidden);
        }
    }
}

/// Frame the local player during interactive phases, and pull out to an island overview when
/// everyone hops and resolves simultaneously.
pub(super) fn update_board_camera(
    time: Res<Time>,
    board: Option<Single<&BoardState>>,
    clients: Query<&LocalId, (With<Client>, With<Connected>)>,
    tokens: Query<(&BoardToken, &Transform), Without<GameplayCamera>>,
    mut cameras: Query<(&mut BoardCamera, &mut Transform), With<GameplayCamera>>,
) {
    let Some(board) = board else {
        return;
    };
    let you = local_peer_id(&clients);
    let local_pos = you
        .and_then(|id| {
            tokens
                .iter()
                .find(|(token, _)| token.player == id)
                .map(|(_, tf)| tf.translation)
        })
        .unwrap_or(Vec3::ZERO);
    let station_pos = tile_world(board.battery_tile, 0.16);

    let (desired_focus, desired_offset) = match board.phase {
        BoardPhase::CelebratingBattery => (
            Vec3::new(
                station_pos.x * CAMERA_TRACK_RATIO,
                0.0,
                station_pos.z * CAMERA_TRACK_RATIO,
            ),
            CAMERA_OFFSET,
        ),
        BoardPhase::Stepping | BoardPhase::Resolving | BoardPhase::RoundComplete => {
            (Vec3::ZERO, CAMERA_OVERVIEW_OFFSET)
        }
        BoardPhase::Planning | BoardPhase::Rolling | BoardPhase::ChoosingBranches => (
            Vec3::new(
                local_pos.x * CAMERA_TRACK_RATIO,
                0.0,
                local_pos.z * CAMERA_TRACK_RATIO,
            ),
            CAMERA_OFFSET,
        ),
    };
    let factor = (CAMERA_LERP_SPEED * time.delta_secs()).min(1.0);
    for (mut cam, mut transform) in &mut cameras {
        cam.focus = cam.focus.lerp(desired_focus, factor);
        cam.offset = cam.offset.lerp(desired_offset, factor);
        *transform =
            Transform::from_translation(cam.focus + cam.offset).looking_at(cam.focus, Vec3::Y);
    }
}
