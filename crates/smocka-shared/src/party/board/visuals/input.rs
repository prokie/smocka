//! Keyboard, gamepad, and UI button input handling for the party board.

use bevy::prelude::*;
use bevy::ui_widgets::Activate;
use lightyear::prelude::*;

use super::super::{BoardPhase, BoardState, PickBranch, RollDice, UseItem};
use super::{BoardButton, PendingItemTarget, RollMeter};
use crate::players::local_peer_id;

fn activate_item_slot(
    board: &BoardState,
    actor_id: PeerId,
    slot: u8,
    pending: &mut PendingItemTarget,
    commands: &mut Commands,
) {
    let Some(actor) = board.player(actor_id) else {
        return;
    };
    let Some(&item) = actor.items.get(usize::from(slot)) else {
        return;
    };
    if !item.needs_target() {
        pending.slot = None;
        commands.queue(UseItem { slot, target: None });
        return;
    }
    let rivals: Vec<PeerId> = board
        .players
        .iter()
        .filter(|p| p.id != actor_id)
        .map(|p| p.id)
        .collect();
    if rivals.len() == 1 {
        pending.slot = None;
        commands.queue(UseItem {
            slot,
            target: Some(rivals[0]),
        });
    } else if !rivals.is_empty() {
        pending.slot = Some(slot);
    }
}

pub(super) fn on_board_button(
    trigger: On<Activate>,
    buttons: Query<&BoardButton>,
    board: Option<Single<&BoardState>>,
    clients: Query<&LocalId, (With<Client>, With<Connected>)>,
    (mut pending, mut meter): (ResMut<PendingItemTarget>, ResMut<RollMeter>),
    mut commands: Commands,
) {
    let Ok(button) = buttons.get(trigger.entity) else {
        return;
    };
    match *button {
        BoardButton::Roll => {
            pending.slot = None;
            let value = meter.current();
            meter.frozen = Some(value);
            commands.queue(RollDice::new(value));
        }
        BoardButton::Branch(choice) => commands.queue(PickBranch(choice)),
        BoardButton::UseItem(slot) => {
            if let (Some(board), Some(you)) = (board, local_peer_id(&clients)) {
                activate_item_slot(&board, you, slot, &mut pending, &mut commands);
            }
        }
        BoardButton::PickTarget(target) => {
            if let Some(slot) = pending.slot.take() {
                commands.queue(UseItem {
                    slot,
                    target: Some(target),
                });
            }
        }
        BoardButton::CancelTarget => {
            pending.slot = None;
        }
    }
}

pub(super) fn handle_board_input(
    keys: Option<Res<ButtonInput<KeyCode>>>,
    gamepads: Query<&Gamepad>,
    board: Option<Single<&BoardState>>,
    clients: Query<&LocalId, (With<Client>, With<Connected>)>,
    (mut pending, mut meter): (ResMut<PendingItemTarget>, ResMut<RollMeter>),
    mut commands: Commands,
) {
    let Some(board) = board else {
        return;
    };
    let Some(you) = local_peer_id(&clients) else {
        return;
    };
    let Some(local_player) = board.player(you) else {
        return;
    };

    match board.phase {
        BoardPhase::Planning => {
            if local_player.locked_dice.is_some() {
                if pending.slot.is_some() {
                    pending.slot = None;
                }
                return;
            }
            if let Some(slot) = pending.slot {
                let cancel = keys.as_deref().is_some_and(|keys| {
                    keys.just_pressed(KeyCode::Backspace) || keys.just_pressed(KeyCode::KeyC)
                }) || gamepads
                    .iter()
                    .any(|pad| pad.just_pressed(GamepadButton::East));
                if cancel {
                    pending.slot = None;
                    return;
                }
                let rivals: Vec<PeerId> = board
                    .players
                    .iter()
                    .filter(|p| p.id != you)
                    .map(|p| p.id)
                    .collect();
                let picked = keys.as_deref().and_then(|keys| {
                    [
                        KeyCode::Digit1,
                        KeyCode::Digit2,
                        KeyCode::Digit3,
                        KeyCode::Digit4,
                    ]
                    .iter()
                    .position(|&code| keys.just_pressed(code))
                });
                if let Some(idx) = picked
                    && let Some(&target) = rivals.get(idx)
                {
                    pending.slot = None;
                    commands.queue(UseItem {
                        slot,
                        target: Some(target),
                    });
                }
                return;
            }

            if !local_player.used_item {
                let item_key = keys.as_deref().and_then(|keys| {
                    [KeyCode::Digit1, KeyCode::Digit2, KeyCode::Digit3]
                        .iter()
                        .position(|&code| keys.just_pressed(code))
                });
                if let Some(slot) = item_key {
                    activate_item_slot(&board, you, slot as u8, &mut pending, &mut commands);
                    return;
                }
            }

            let key_roll = keys.as_deref().is_some_and(|keys| {
                keys.just_pressed(KeyCode::Space) || keys.just_pressed(KeyCode::Enter)
            });
            let pad_roll = gamepads
                .iter()
                .any(|pad| pad.just_pressed(GamepadButton::South));
            if key_roll || pad_roll {
                let value = meter.current();
                meter.frozen = Some(value);
                commands.queue(RollDice::new(value));
            }
        }
        BoardPhase::ChoosingBranches => {
            if pending.slot.is_some() {
                pending.slot = None;
            }
            if !local_player.needs_branch() {
                return;
            }
            let key_left = keys.as_deref().is_some_and(|keys| {
                keys.just_pressed(KeyCode::KeyA)
                    || keys.just_pressed(KeyCode::ArrowLeft)
                    || keys.just_pressed(KeyCode::Digit1)
            });
            let key_right = keys.as_deref().is_some_and(|keys| {
                keys.just_pressed(KeyCode::KeyD)
                    || keys.just_pressed(KeyCode::ArrowRight)
                    || keys.just_pressed(KeyCode::Digit2)
            });
            let pad_left = gamepads
                .iter()
                .any(|pad| pad.just_pressed(GamepadButton::DPadLeft));
            let pad_right = gamepads
                .iter()
                .any(|pad| pad.just_pressed(GamepadButton::DPadRight));
            if key_left || pad_left {
                commands.queue(PickBranch(0));
            } else if key_right || pad_right {
                commands.queue(PickBranch(1));
            }
        }
        _ => {
            if pending.slot.is_some() {
                pending.slot = None;
            }
        }
    }
}
