//! How bots play the party board: use an item when it helps, roll, and head for the Power
//! Battery Station.

use std::collections::VecDeque;
use std::time::Duration;

use bevy::prelude::*;
use lightyear::prelude::*;
use rand::RngExt;

use crate::party::board::layout::{TILE_COUNT, tile};
use crate::party::board::{
    BATTERY_COST, BoardItem, BoardPhase, BoardPlayer, BoardState, PickBranch, RollDice, UseItem,
};
use crate::players::local_peer_id;
use crate::session::SessionPhase;

/// How long a bot thinks before each move, in seconds: long enough to follow what it does.
const THINKING: std::ops::Range<f32> = 0.4..1.4;
/// How far from the middle of the skill meter a bot can stop it, where 0.5 is the edge.
const ROLL_ERROR: f32 = 0.35;

pub(super) fn plugin(app: &mut App) {
    app.add_systems(Update, play_board.run_if(in_state(SessionPhase::Board)));
}

/// What a bot has done about the board's current prompt.
#[derive(Debug, Default)]
struct Turn {
    /// The prompt, as [`BoardState::phase_seq`].
    prompt: Option<u32>,
    thinking: Timer,
    considered_items: bool,
    answered: bool,
}

fn play_board(
    time: Res<Time<Real>>,
    board: Option<Single<&BoardState>>,
    clients: Query<&LocalId, (With<Client>, With<Connected>)>,
    mut turn: Local<Turn>,
    mut commands: Commands,
) {
    let (Some(board), Some(you)) = (board, local_peer_id(&clients)) else {
        return;
    };
    let Some(me) = board.player(you) else {
        return;
    };
    let think = || {
        let seconds = rand::rng().random_range(THINKING);
        Timer::new(Duration::from_secs_f32(seconds), TimerMode::Once)
    };
    if turn.prompt != Some(board.phase_seq) {
        *turn = Turn {
            prompt: Some(board.phase_seq),
            thinking: think(),
            ..default()
        };
    }
    if turn.answered || !turn.thinking.tick(time.delta()).is_finished() {
        return;
    }
    match board.phase {
        BoardPhase::Planning if me.locked_dice.is_none() => {
            if !turn.considered_items {
                turn.considered_items = true;
                if !me.used_item
                    && let Some(item) = pick_item(&board, me)
                {
                    commands.queue(item);
                    turn.thinking = think();
                    return;
                }
            }
            turn.answered = true;
            let error = rand::rng().random_range(-ROLL_ERROR..=ROLL_ERROR);
            commands.queue(RollDice::new(0.5 + error));
        }
        BoardPhase::ChoosingBranches if me.needs_branch() => {
            turn.answered = true;
            commands.queue(PickBranch(pick_branch(&board, me)));
        }
        _ => {}
    }
}

/// The first item in `me`'s bag worth using now, and on whom.
fn pick_item(board: &BoardState, me: &BoardPlayer) -> Option<UseItem> {
    let rivals = || board.players.iter().filter(|player| player.id != me.id);
    let leader = rivals().max_by_key(|rival| (rival.batteries, rival.bolts))?;
    let to_go = steps_between(me.tile, board.battery_tile);
    let can_buy = me.bolts >= BATTERY_COST;
    (0..).zip(&me.items).find_map(|(slot, item)| {
        let target = match item {
            BoardItem::OverclockDice | BoardItem::EmpMine => None,
            BoardItem::ShockGlove => Some(leader.id),
            // Whoever has the most to take.
            BoardItem::BoltMagnet => {
                let richest = rivals().max_by_key(|rival| rival.bolts)?;
                (richest.bolts > 0).then_some(Some(richest.id))?
            }
            // Take the place of whoever is closest to the station, if that's a big jump ahead.
            BoardItem::WarpLink => {
                let closest =
                    rivals().min_by_key(|rival| steps_between(rival.tile, board.battery_tile))?;
                let saved = to_go.saturating_sub(steps_between(closest.tile, board.battery_tile));
                (can_buy && saved > 4).then_some(Some(closest.id))?
            }
            BoardItem::StationWarp => (can_buy && to_go > 4).then_some(None)?,
        };
        Some(UseItem { slot, target })
    })
}

/// The branch to take where `me` stands: the shorter way to the station with enough bolts to buy
/// a battery there, otherwise either.
fn pick_branch(board: &BoardState, me: &BoardPlayer) -> u8 {
    let ways = tile(me.tile).next;
    if me.bolts < BATTERY_COST {
        return rand::rng().random_range(0..ways.len().max(1)) as u8;
    }
    (0..)
        .zip(ways)
        .min_by_key(|&(_, &next)| steps_between(next, board.battery_tile))
        .map_or(0, |(choice, _)| choice)
}

/// How many steps it takes from tile `from` to tile `to`, the shortest way.
fn steps_between(from: u8, to: u8) -> usize {
    let mut steps = [None; TILE_COUNT];
    steps[usize::from(from) % TILE_COUNT] = Some(0);
    let mut queue = VecDeque::from([from]);
    while let Some(at) = queue.pop_front() {
        let so_far = steps[usize::from(at) % TILE_COUNT].unwrap_or(0);
        if at == to {
            return so_far;
        }
        for &next in tile(at).next {
            let slot = &mut steps[usize::from(next) % TILE_COUNT];
            if slot.is_none() {
                *slot = Some(so_far + 1);
                queue.push_back(next);
            }
        }
    }
    TILE_COUNT
}

#[cfg(test)]
mod tests {
    use lightyear::prelude::PeerId;

    use super::{pick_branch, pick_item, steps_between};
    use crate::party::board::{BATTERY_COST, BoardItem, BoardState};
    use crate::players::Player;

    fn board() -> BoardState {
        let players = [1, 2, 3].map(|number| Player {
            id: PeerId::Netcode(u64::from(number)),
            number,
            name: format!("P{number}"),
            color: number as u8,
        });
        let mut board = BoardState::new(&players, &mut rand::rng());
        for player in &mut board.players {
            player.items.clear();
        }
        board
    }

    #[test]
    fn steps_follow_the_boards_one_way_paths() {
        assert_eq!(steps_between(0, 0), 0);
        assert_eq!(steps_between(0, 3), 3);
        // Against the arrows, it's nearly all the way round.
        assert!(steps_between(1, 0) > 6);
        // The shortcut from 3 to 9 has three tiles, the outer ring five.
        assert_eq!(steps_between(3, 9), 4);
    }

    #[test]
    fn a_bot_with_enough_bolts_takes_the_short_way_to_the_station() {
        let mut board = board();
        board.battery_tile = 9;
        board.players[0].tile = 3;
        board.players[0].bolts = BATTERY_COST;
        assert_eq!(pick_branch(&board, &board.players[0]), 1);
        // The station is on the outer ring, before the shortcut joins it again.
        board.battery_tile = 5;
        assert_eq!(pick_branch(&board, &board.players[0]), 0);
    }

    #[test]
    fn items_go_to_the_rival_theyre_worth_most_on_and_wait_until_theyre_of_use() {
        let mut board = board();
        board.battery_tile = 9;
        board.players[2].bolts = 30;
        board.players[0].bolts = 0;
        board.players[0].items = vec![BoardItem::StationWarp, BoardItem::BoltMagnet];
        // Warping to the station is no use without the bolts for a battery.
        let used = pick_item(&board, &board.players[0]).unwrap();
        assert_eq!((used.slot, used.target), (1, Some(board.players[2].id)));

        board.players[0].bolts = BATTERY_COST;
        let used = pick_item(&board, &board.players[0]).unwrap();
        assert_eq!((used.slot, used.target), (0, None));

        board.players[0].items.clear();
        assert!(pick_item(&board, &board.players[0]).is_none());
    }
}
