//! HUD spawning and live updates for the party board: round banner, timing meter, item/target
//! bars, branch picker, legend, and standings list.

use bevy::ecs::system::SystemParam;
use bevy::picking::Pickable;
use bevy::prelude::*;
use bevy::ui_widgets::Button;
use lightyear::prelude::*;

use super::super::layout::tile;
use super::super::{
    BATTERY_COST, BoardItem, BoardPhase, BoardPlayer, BoardState, board_standings, skill_die_value,
};
use super::{
    BATTERY_CORE_COLOR, BONUS_TILE_COLOR, BUTTON_BG, BUTTON_BORDER, BoardAnnouncementText,
    BoardBranchButtonText, BoardBranchPrompt, BoardButton, BoardItemBar, BoardMeterNeedle,
    BoardMeterPreviewText, BoardRollButtonText, BoardRollPrompt, BoardRoundText,
    BoardScoreboardList, BoardTargetBar, BoardTurnText, DAMAGE_TILE_COLOR, GOLD_COLOR,
    HINT_TEXT_COLOR, HUD_ACTIVE_BG, HUD_BG, ITEM_BUTTON_BG, ITEM_BUTTON_BORDER, ITEM_TILE_COLOR,
    LOW_HP_TEXT_COLOR, METER_BAR_HEIGHT, METER_BAR_WIDTH, METER_NEEDLE_WIDTH, METER_ZONES,
    MYSTERY_TILE_COLOR, PendingItemTarget, RollMeter, STORM_HAZARD_COLOR, TARGET_BUTTON_BG,
    TARGET_BUTTON_BORDER,
};
use crate::party::Party;
use crate::players::{local_peer_id, player_color};
use crate::session::SessionPhase;

fn hud_button(action: BoardButton, text: &str, text_marker: Option<u8>) -> impl Bundle {
    (
        action,
        Button,
        Node {
            padding: UiRect::axes(px(22), px(12)),
            border: UiRect::all(px(2)),
            border_radius: BorderRadius::all(px(10)),
            justify_content: JustifyContent::Center,
            align_items: AlignItems::Center,
            ..default()
        },
        BackgroundColor(BUTTON_BG),
        BorderColor::all(BUTTON_BORDER),
        children![(
            BoardBranchButtonText(text_marker.unwrap_or(u8::MAX)),
            Text::new(text),
            TextFont::from_font_size(20.0),
            TextColor(Color::WHITE),
            Pickable::IGNORE,
        )],
    )
}

fn meter_zone_cell(width_pct: f32, face_label: &str, color: Color) -> impl Bundle {
    (
        Pickable::IGNORE,
        Node {
            width: percent(width_pct),
            height: percent(100),
            justify_content: JustifyContent::Center,
            align_items: AlignItems::Center,
            ..default()
        },
        BackgroundColor(color),
        children![(
            Pickable::IGNORE,
            Text::new(face_label),
            TextFont::from_font_size(13.0),
            TextColor(Color::srgb(0.06, 0.08, 0.12)),
        )],
    )
}

pub(super) fn spawn_board_hud(commands: &mut Commands) {
    let meter_zones_parent = commands
        .spawn((
            Pickable::IGNORE,
            Node {
                width: px(METER_BAR_WIDTH),
                height: px(METER_BAR_HEIGHT),
                flex_direction: FlexDirection::Row,
                border: UiRect::all(px(2)),
                border_radius: BorderRadius::all(px(6)),
                overflow: Overflow::clip(),
                ..default()
            },
            BackgroundColor(HUD_BG),
            BorderColor::all(Color::WHITE),
        ))
        .with_children(|parent| {
            for (width_pct, face_label, color) in METER_ZONES {
                parent.spawn(meter_zone_cell(width_pct, face_label, color));
            }
            parent.spawn((
                BoardMeterNeedle,
                Pickable::IGNORE,
                Node {
                    position_type: PositionType::Absolute,
                    top: px(-2),
                    left: px((METER_BAR_WIDTH - METER_NEEDLE_WIDTH) * 0.5),
                    width: px(METER_NEEDLE_WIDTH),
                    height: px(METER_BAR_HEIGHT + 4.0),
                    border_radius: BorderRadius::all(px(2)),
                    ..default()
                },
                BackgroundColor(Color::WHITE),
            ));
        })
        .id();

    let roll_prompt = commands
        .spawn((
            BoardRollPrompt,
            Visibility::Hidden,
            Pickable::IGNORE,
            Node {
                position_type: PositionType::Absolute,
                bottom: px(22),
                width: percent(100),
                flex_direction: FlexDirection::Column,
                align_items: AlignItems::Center,
                row_gap: px(8),
                ..default()
            },
            children![
                (
                    BoardMeterPreviewText,
                    Text::new("Skill Roll: 6"),
                    TextFont::from_font_size(16.0),
                    TextColor(GOLD_COLOR),
                    Pickable::IGNORE,
                ),
                (
                    BoardButton::Roll,
                    Button,
                    Node {
                        padding: UiRect::axes(px(22), px(10)),
                        border: UiRect::all(px(2)),
                        border_radius: BorderRadius::all(px(10)),
                        justify_content: JustifyContent::Center,
                        align_items: AlignItems::Center,
                        ..default()
                    },
                    BackgroundColor(BUTTON_BG),
                    BorderColor::all(BUTTON_BORDER),
                    children![(
                        BoardRollButtonText,
                        Text::new("Lock Roll  [Space]"),
                        TextFont::from_font_size(20.0),
                        TextColor(Color::WHITE),
                        Pickable::IGNORE,
                    )],
                ),
                (
                    BoardItemBar,
                    Pickable::IGNORE,
                    Node {
                        flex_direction: FlexDirection::Row,
                        justify_content: JustifyContent::Center,
                        column_gap: px(10),
                        ..default()
                    },
                ),
                (
                    BoardTargetBar,
                    Pickable::IGNORE,
                    Node {
                        flex_direction: FlexDirection::Row,
                        justify_content: JustifyContent::Center,
                        align_items: AlignItems::Center,
                        column_gap: px(10),
                        ..default()
                    },
                ),
            ],
        ))
        .id();
    // Place the timing meter bar directly between the preview text and the Lock Roll button.
    commands
        .entity(roll_prompt)
        .insert_children(1, &[meter_zones_parent]);

    let root = commands
        .spawn((
            DespawnOnExit(SessionPhase::Board),
            Pickable::IGNORE,
            Node {
                position_type: PositionType::Absolute,
                width: percent(100),
                height: percent(100),
                ..default()
            },
            children![
                // Top-center banner: round, simultaneous phase, and event announcement.
                (
                    Pickable::IGNORE,
                    Node {
                        position_type: PositionType::Absolute,
                        top: px(16),
                        left: percent(50),
                        margin: UiRect::left(px(-220)),
                        width: px(440),
                        flex_direction: FlexDirection::Column,
                        align_items: AlignItems::Center,
                        row_gap: px(4),
                        padding: UiRect::axes(px(18), px(10)),
                        border_radius: BorderRadius::all(px(10)),
                        ..default()
                    },
                    BackgroundColor(HUD_BG),
                    children![
                        (
                            BoardRoundText,
                            Text::new("Board Round"),
                            TextFont::from_font_size(15.0),
                            TextColor(HINT_TEXT_COLOR),
                            Pickable::IGNORE,
                        ),
                        (
                            BoardTurnText,
                            Text::new(""),
                            TextFont::from_font_size(24.0),
                            TextColor(Color::WHITE),
                            Pickable::IGNORE,
                        ),
                        (
                            BoardAnnouncementText,
                            Text::new(""),
                            TextFont::from_font_size(16.0),
                            TextColor(GOLD_COLOR),
                            Pickable::IGNORE,
                        ),
                    ],
                ),
                // Top-right player scoreboard (Power Batteries & Bolts).
                (
                    Pickable::IGNORE,
                    Node {
                        position_type: PositionType::Absolute,
                        top: px(16),
                        right: px(16),
                        flex_direction: FlexDirection::Column,
                        row_gap: px(6),
                        padding: UiRect::axes(px(14), px(10)),
                        border_radius: BorderRadius::all(px(10)),
                        min_width: px(250),
                        ..default()
                    },
                    BackgroundColor(HUD_BG),
                    children![
                        (
                            Text::new(format!("Battery = {BATTERY_COST} Bolts")),
                            TextFont::from_font_size(14.0),
                            TextColor(GOLD_COLOR),
                            Pickable::IGNORE,
                        ),
                        (
                            BoardScoreboardList,
                            Node {
                                flex_direction: FlexDirection::Column,
                                row_gap: px(5),
                                ..default()
                            },
                            Pickable::IGNORE,
                        ),
                    ],
                ),
                // Bottom-center Branch prompt (when local player is at a junction).
                (
                    BoardBranchPrompt,
                    Visibility::Hidden,
                    Pickable::IGNORE,
                    Node {
                        position_type: PositionType::Absolute,
                        bottom: px(28),
                        width: percent(100),
                        justify_content: JustifyContent::Center,
                        column_gap: px(16),
                        ..default()
                    },
                    children![
                        hud_button(BoardButton::Branch(0), "[A] Left", Some(0)),
                        hud_button(BoardButton::Branch(1), "[D] Right", Some(1)),
                    ],
                ),
                // Compact bottom-left tile color legend (above the "Esc: menu" hint).
                (
                    Pickable::IGNORE,
                    Node {
                        position_type: PositionType::Absolute,
                        left: px(12),
                        bottom: px(34),
                        flex_direction: FlexDirection::Row,
                        column_gap: px(12),
                        padding: UiRect::axes(px(12), px(6)),
                        border_radius: BorderRadius::all(px(8)),
                        ..default()
                    },
                    BackgroundColor(HUD_BG),
                    children![
                        legend_dot(BONUS_TILE_COLOR, "+4B"),
                        legend_dot(ITEM_TILE_COLOR, "Item"),
                        legend_dot(DAMAGE_TILE_COLOR, "-10HP"),
                        legend_dot(MYSTERY_TILE_COLOR, "Mystery"),
                        legend_dot(STORM_HAZARD_COLOR, "Storm"),
                    ],
                ),
            ],
        ))
        .id();
    commands.entity(root).add_child(roll_prompt);
}

fn legend_dot(color: Color, label: &str) -> impl Bundle {
    (
        Pickable::IGNORE,
        Node {
            flex_direction: FlexDirection::Row,
            align_items: AlignItems::Center,
            column_gap: px(5),
            ..default()
        },
        children![
            (
                Pickable::IGNORE,
                Node {
                    width: px(10),
                    height: px(10),
                    border_radius: BorderRadius::all(px(5)),
                    ..default()
                },
                BackgroundColor(color),
            ),
            (
                Pickable::IGNORE,
                Text::new(label),
                TextFont::from_font_size(13.0),
                TextColor(HINT_TEXT_COLOR),
            ),
        ],
    )
}

#[derive(Resource, Default)]
pub(super) struct ShownBoardHud {
    scoreboard: Vec<(PeerId, String, bool, bool)>,
    items: Vec<BoardItem>,
    targets: Option<(BoardItem, Vec<(PeerId, String)>)>,
}

type RoundTextFilter = (
    With<BoardRoundText>,
    Without<BoardTurnText>,
    Without<BoardAnnouncementText>,
);
type TurnTextFilter = (
    With<BoardTurnText>,
    Without<BoardRoundText>,
    Without<BoardAnnouncementText>,
);
type AnnouncementTextFilter = (
    With<BoardAnnouncementText>,
    Without<BoardRoundText>,
    Without<BoardTurnText>,
);

#[derive(SystemParam)]
pub(super) struct BannerHudTexts<'w, 's> {
    round: Single<'w, 's, &'static mut Text, RoundTextFilter>,
    turn: Single<'w, 's, (&'static mut Text, &'static mut TextColor), TurnTextFilter>,
    announcement: Single<'w, 's, &'static mut Text, AnnouncementTextFilter>,
}

/// Update the top-center round, phase, and announcement banner.
pub(super) fn update_board_banner_hud(
    (party, board): (Option<Single<&Party>>, Option<Single<&BoardState>>),
    clients: Query<&LocalId, (With<Client>, With<Connected>)>,
    mut hud: BannerHudTexts,
) {
    let Some(board) = board else {
        return;
    };
    let local_player = local_peer_id(&clients).and_then(|id| board.player(id));

    let round_str = match party {
        Some(party) if party.round() >= party.rounds => "Final round — Board".into(),
        Some(party) => format!("Round {} of {} — Board", party.round(), party.rounds),
        None => "Board".into(),
    };
    if hud.round.0 != round_str {
        hud.round.0 = round_str;
    }

    let (turn_str, turn_color) = match board.phase {
        BoardPhase::Planning => {
            if local_player.is_some_and(|p| p.locked_dice.is_some()) {
                ("Locked in! Waiting for others...".into(), HINT_TEXT_COLOR)
            } else {
                let color = local_player.map_or(Color::WHITE, |p| player_color(p.color));
                ("Plan & Time Your Roll!".into(), color)
            }
        }
        BoardPhase::Rolling => ("Rolling!".into(), GOLD_COLOR),
        BoardPhase::Stepping => ("Everyone Moves!".into(), Color::WHITE),
        BoardPhase::ChoosingBranches => {
            if local_player.is_some_and(BoardPlayer::needs_branch) {
                let color = local_player.map_or(GOLD_COLOR, |p| player_color(p.color));
                ("Choose Your Path!".into(), color)
            } else {
                ("Waiting for branch picks...".into(), HINT_TEXT_COLOR)
            }
        }
        BoardPhase::CelebratingBattery => ("Power Battery Claimed!".into(), BATTERY_CORE_COLOR),
        BoardPhase::Resolving => ("Tile Effects!".into(), GOLD_COLOR),
        BoardPhase::RoundComplete => ("Minigame Next!".into(), Color::WHITE),
    };
    if hud.turn.0.0 != turn_str {
        hud.turn.0.0 = turn_str;
    }
    hud.turn.1.set_if_neq(TextColor(turn_color));

    if hud.announcement.0 != board.announcement {
        hud.announcement.0.clone_from(&board.announcement);
    }
}

/// Update the roll timing meter prompt during [`BoardPhase::Planning`].
#[allow(clippy::too_many_arguments)]
pub(super) fn update_roll_prompt_hud(
    board: Option<Single<&BoardState>>,
    clients: Query<&LocalId, (With<Client>, With<Connected>)>,
    meter: Res<RollMeter>,
    mut roll_prompt: Single<&mut Visibility, With<BoardRollPrompt>>,
    mut meter_needle: Single<&mut Node, With<BoardMeterNeedle>>,
    mut roll_button_text: Single<
        &mut Text,
        (With<BoardRollButtonText>, Without<BoardMeterPreviewText>),
    >,
    mut meter_preview: Single<
        &mut Text,
        (With<BoardMeterPreviewText>, Without<BoardRollButtonText>),
    >,
) {
    let Some(board) = board else {
        return;
    };
    let local_player = local_peer_id(&clients).and_then(|id| board.player(id));

    let show_roll = board.phase == BoardPhase::Planning
        && local_player.is_some_and(|p| p.locked_dice.is_none());
    roll_prompt.set_if_neq(if show_roll {
        Visibility::Inherited
    } else {
        Visibility::Hidden
    });

    if show_roll {
        let m = meter.current();
        let face = skill_die_value(m);
        let overclocked = local_player.is_some_and(|p| p.overclocked);
        let preview = if overclocked {
            format!("Skill Roll: {face} x2 ({})", face * 2)
        } else {
            format!("Skill Roll: {face}")
        };
        if meter_preview.0 != preview {
            meter_preview.0 = preview;
        }
        let needle_x = m * (METER_BAR_WIDTH - METER_NEEDLE_WIDTH);
        meter_needle.left = px(needle_x);

        let roll_label = if overclocked {
            "Lock 2x Roll  [Space]"
        } else {
            "Lock Roll  [Space]"
        };
        if roll_button_text.0 != roll_label {
            roll_button_text.0 = roll_label.into();
        }
    }
}

/// Update the junction branch picker prompt and button labels.
pub(super) fn update_branch_prompt_hud(
    board: Option<Single<&BoardState>>,
    clients: Query<&LocalId, (With<Client>, With<Connected>)>,
    mut branch_prompt: Single<&mut Visibility, With<BoardBranchPrompt>>,
    mut branch_labels: Query<(&BoardBranchButtonText, &mut Text)>,
) {
    let Some(board) = board else {
        return;
    };
    let local_player = local_peer_id(&clients).and_then(|id| board.player(id));

    let show_branch = board.phase == BoardPhase::ChoosingBranches
        && local_player.is_some_and(BoardPlayer::needs_branch);
    branch_prompt.set_if_neq(if show_branch {
        Visibility::Inherited
    } else {
        Visibility::Hidden
    });
    if show_branch && let Some(player) = local_player {
        let labels = tile(player.tile).branch_labels;
        for (BoardBranchButtonText(choice), mut text) in &mut branch_labels {
            let key_hint = if *choice == 0 { "A / ←" } else { "D / →" };
            if let Some(name) = labels.get(usize::from(*choice)) {
                let wanted = format!("[{key_hint}] {name}");
                if text.0 != wanted {
                    text.0 = wanted;
                }
            }
        }
    }
}

/// Rebuild dynamic child lists (item buttons, rival target picker, and standings rows) only when
/// their rendered content changes.
#[allow(clippy::too_many_arguments)]
pub(super) fn update_board_lists_hud(
    board: Option<Single<&BoardState>>,
    clients: Query<&LocalId, (With<Client>, With<Connected>)>,
    pending: Res<PendingItemTarget>,
    scoreboard: Single<Entity, With<BoardScoreboardList>>,
    item_bar: Single<Entity, With<BoardItemBar>>,
    target_bar: Single<Entity, With<BoardTargetBar>>,
    mut shown: ResMut<ShownBoardHud>,
    mut commands: Commands,
) {
    let Some(board) = board else {
        return;
    };
    let you = local_peer_id(&clients);
    let local_player = you.and_then(|id| board.player(id));
    let show_roll = board.phase == BoardPhase::Planning
        && local_player.is_some_and(|p| p.locked_dice.is_none());

    let active_items: Vec<BoardItem> = if show_roll
        && pending.slot.is_none()
        && let Some(player) = local_player
        && !player.used_item
    {
        player.items.clone()
    } else {
        Vec::new()
    };
    if shown.items != active_items {
        shown.items.clone_from(&active_items);
        commands.entity(*item_bar).despawn_children();
        for (slot, item) in active_items.iter().enumerate() {
            let label_text = format!("[{}] {} ({})", slot + 1, item.name(), item.short_hint());
            commands.entity(*item_bar).with_child((
                BoardButton::UseItem(slot as u8),
                Button,
                Node {
                    padding: UiRect::axes(px(14), px(8)),
                    border: UiRect::all(px(2)),
                    border_radius: BorderRadius::all(px(8)),
                    justify_content: JustifyContent::Center,
                    align_items: AlignItems::Center,
                    ..default()
                },
                BackgroundColor(ITEM_BUTTON_BG),
                BorderColor::all(ITEM_BUTTON_BORDER),
                children![(
                    Text::new(label_text),
                    TextFont::from_font_size(15.0),
                    TextColor(Color::WHITE),
                    Pickable::IGNORE,
                )],
            ));
        }
    }

    let wanted_targets = if show_roll
        && let Some(slot) = pending.slot
        && let Some(player) = local_player
        && let Some(&item) = player.items.get(usize::from(slot))
    {
        let rivals: Vec<(PeerId, String)> = board
            .players
            .iter()
            .filter(|p| p.id != player.id)
            .enumerate()
            .map(|(i, p)| {
                (
                    p.id,
                    format!("[{}] {} ({} HP, {}B)", i + 1, p.name, p.hp, p.bolts),
                )
            })
            .collect();
        Some((item, rivals))
    } else {
        None
    };
    if shown.targets != wanted_targets {
        shown.targets.clone_from(&wanted_targets);
        commands.entity(*target_bar).despawn_children();
        if let Some((item, rivals)) = &wanted_targets {
            commands.entity(*target_bar).with_child((
                Text::new(format!("Target for {}:", item.name())),
                TextFont::from_font_size(15.0),
                TextColor(GOLD_COLOR),
                Pickable::IGNORE,
            ));
            for (id, label_text) in rivals {
                commands.entity(*target_bar).with_child((
                    BoardButton::PickTarget(*id),
                    Button,
                    Node {
                        padding: UiRect::axes(px(12), px(7)),
                        border: UiRect::all(px(2)),
                        border_radius: BorderRadius::all(px(8)),
                        ..default()
                    },
                    BackgroundColor(TARGET_BUTTON_BG),
                    BorderColor::all(TARGET_BUTTON_BORDER),
                    children![(
                        Text::new(label_text.clone()),
                        TextFont::from_font_size(15.0),
                        TextColor(Color::WHITE),
                        Pickable::IGNORE,
                    )],
                ));
            }
            commands.entity(*target_bar).with_child((
                BoardButton::CancelTarget,
                Button,
                Node {
                    padding: UiRect::axes(px(12), px(7)),
                    border: UiRect::all(px(1)),
                    border_radius: BorderRadius::all(px(8)),
                    ..default()
                },
                BackgroundColor(HUD_BG),
                BorderColor::all(HINT_TEXT_COLOR),
                children![(
                    Text::new("Cancel"),
                    TextFont::from_font_size(14.0),
                    TextColor(HINT_TEXT_COLOR),
                    Pickable::IGNORE,
                )],
            ));
        }
    }

    let rows: Vec<(PeerId, String, bool, bool)> = board_standings(&board)
        .into_iter()
        .map(|standing| {
            let p = standing.player;
            let suffix = if Some(p.id) == you { " (you)" } else { "" };
            let ready = if board.phase == BoardPhase::Planning && p.locked_dice.is_some() {
                " [OK]"
            } else {
                ""
            };
            let line = format!(
                "{}{suffix}  Bat:{}  Bolts:{}  HP:{}{ready}",
                p.name, p.batteries, p.bolts, p.hp
            );
            (p.id, line, Some(p.id) == you, p.hp <= 10)
        })
        .collect();
    if shown.scoreboard != rows {
        shown.scoreboard.clone_from(&rows);
        commands.entity(*scoreboard).despawn_children();
        for (id, line, is_you, low_hp) in &rows {
            let color = board
                .player(*id)
                .map_or(Color::WHITE, |p| player_color(p.color));
            let bg = if *is_you { HUD_ACTIVE_BG } else { Color::NONE };
            let text_color = if *low_hp {
                LOW_HP_TEXT_COLOR
            } else {
                Color::WHITE
            };
            commands.entity(*scoreboard).with_child((
                Node {
                    padding: UiRect::axes(px(8), px(4)),
                    column_gap: px(8),
                    align_items: AlignItems::Center,
                    border_radius: BorderRadius::all(px(6)),
                    ..default()
                },
                BackgroundColor(bg),
                Pickable::IGNORE,
                children![
                    (
                        Node {
                            width: px(12),
                            height: px(12),
                            border_radius: BorderRadius::all(px(3)),
                            ..default()
                        },
                        BackgroundColor(color),
                        Pickable::IGNORE,
                    ),
                    (
                        Text::new(line.clone()),
                        TextFont::from_font_size(15.0),
                        TextColor(text_color),
                        Pickable::IGNORE,
                    ),
                ],
            ));
        }
    }
}
