//! Sound effects, bursts, camera shake, and world popups driven by replicated [`BoardEvent`]s.

use bevy::prelude::*;
use lightyear::prelude::*;

use super::super::{BoardEvent, BoardItem, BoardState};
use super::{
    BATTERY_CORE_COLOR, BONUS_TILE_COLOR, BoardSounds, DAMAGE_TILE_COLOR, GOLD_COLOR,
    ITEM_TILE_COLOR, LOSE_TILE_COLOR, tile_world,
};
use crate::minigames::bursts::{Bursts, PuffBurst, SparkSpray, Throw};
use crate::minigames::impact::Impact;
use crate::minigames::lighting::brighter;
use crate::players::local_peer_id;
use crate::session::SessionPhase;
use crate::sound::{play_sound, play_varied_sound};
use crate::ui::callouts::{TextEffect, WorldPopupSpec, spawn_world_popup};

/// Cheeky floating world popup text for a board knockout.
pub(crate) fn board_ko_popup_label(killer: Option<PeerId>, bolts_lost: u32) -> String {
    if bolts_lost == 0 {
        return "KO!".into();
    }
    let unit = if bolts_lost == 1 { "BOLT" } else { "BOLTS" };
    if killer.is_some() {
        format!("DONATED {bolts_lost} {unit}!")
    } else {
        format!("DROPPED {bolts_lost} {unit}!")
    }
}

/// Tracks the last [`BoardState::event_seq`] already reacted to in the current board phase so
/// mid-party joiners skip historical buffered events instead of replaying them all at once.
/// `None` until the board is first seen, which is after its round has started.
#[derive(Resource, Default)]
pub(super) struct SeenBoardEvents {
    last_seq: Option<u32>,
}

pub(super) fn react_to_board_events(
    board: Option<Single<&BoardState>>,
    clients: Query<&LocalId, (With<Client>, With<Connected>)>,
    sounds: Option<Res<BoardSounds>>,
    mut impact: Option<ResMut<Impact>>,
    mut bursts: Bursts,
    mut seen: ResMut<SeenBoardEvents>,
    mut commands: Commands,
) {
    let Some(board) = board else {
        return;
    };
    let seen_seq = seen.last_seq.unwrap_or_else(|| match board.last_event() {
        // Nothing else has happened yet, so the round is only just starting for this player too.
        BoardEvent::RoundStarted => board.event_seq.wrapping_sub(1),
        _ => board.event_seq,
    });
    seen.last_seq = Some(board.event_seq);
    let pending = board.events_since(seen_seq);
    if pending.is_empty() {
        return;
    }
    let you = local_peer_id(&clients);
    let sounds = sounds.as_deref();
    for &(_, event) in pending {
        match event {
            BoardEvent::None => {}
            BoardEvent::RoundStarted => {
                if let Some(sounds) = sounds {
                    play_sound(&mut commands, &sounds.turn, 0.35);
                }
            }
            BoardEvent::DiceRolled => {
                if let Some(sounds) = sounds {
                    play_sound(&mut commands, &sounds.roll, 0.5);
                }
            }
            BoardEvent::Stepped => {
                if let Some(sounds) = sounds {
                    play_varied_sound(&mut commands, &sounds.step, 0.4);
                }
            }
            BoardEvent::BatteryClaimed { tile: at_tile, .. } => {
                if let Some(sounds) = sounds {
                    play_sound(&mut commands, &sounds.battery, 0.65);
                }
                if let Some(impact) = impact.as_deref_mut() {
                    impact.shake(0.35);
                }
                let at = tile_world(at_tile, 0.8);
                let glow = brighter(BATTERY_CORE_COLOR, 4.5);
                bursts.shards(
                    at,
                    glow,
                    Throw {
                        count: 24,
                        speed: 6.5,
                        towards: Vec2::ZERO,
                        lasts: 0.75,
                    },
                );
                bursts.ring(tile_world(at_tile, 0.2), glow, (0.4, 3.2), 0.6);
                bursts.light(at, glow, (0.4, 2.2), 0.45);
                bursts.puffs(
                    at,
                    Color::srgba(0.65, 0.96, 1.0, 0.65),
                    PuffBurst {
                        count: 10,
                        speed: 2.8,
                        spread_y: 2.0,
                        drag: 2.6,
                        lift: 1.2,
                        scale: (0.35, 1.25),
                        lasts: 0.65,
                    },
                );
                bursts.sparks(
                    at,
                    brighter(GOLD_COLOR, 6.0),
                    SparkSpray {
                        count: 16,
                        speed: 7.5,
                        gravity: 12.0,
                        lasts: 0.45,
                    },
                );
                bursts.confetti(at + Vec3::Y * 0.4, 34, 6.2, Some(BATTERY_CORE_COLOR));
                spawn_world_popup(
                    &mut commands,
                    SessionPhase::Board,
                    WorldPopupSpec::new(
                        "BATTERY!",
                        tile_world(at_tile, 1.65),
                        Color::srgb(0.45, 0.96, 1.0),
                    )
                    .with_font_size(26.0)
                    .with_duration(1.65)
                    .with_rise_speed(1.7)
                    .with_effect(TextEffect::pop_wave()),
                );
            }
            BoardEvent::BoltsChanged {
                tile: at_tile,
                delta,
                ..
            } => {
                let at = tile_world(at_tile, 0.7);
                if delta > 0 {
                    if let Some(sounds) = sounds {
                        play_sound(&mut commands, &sounds.bonus, 0.5);
                    }
                    let green = brighter(BONUS_TILE_COLOR, 4.0);
                    bursts.sparks(
                        at,
                        brighter(GOLD_COLOR, 5.5),
                        SparkSpray {
                            count: 10,
                            speed: 5.5,
                            gravity: 13.0,
                            lasts: 0.35,
                        },
                    );
                    bursts.shards(
                        at,
                        green,
                        Throw {
                            count: 14,
                            speed: 4.8,
                            towards: Vec2::ZERO,
                            lasts: 0.5,
                        },
                    );
                    bursts.ring(tile_world(at_tile, 0.2), green, (0.3, 2.0), 0.4);
                    let unit = if delta == 1 { "Bolt!" } else { "Bolts!" };
                    spawn_world_popup(
                        &mut commands,
                        SessionPhase::Board,
                        WorldPopupSpec::new(
                            format!("+{delta} {unit}"),
                            tile_world(at_tile, 1.35),
                            Color::srgb(1.0, 0.88, 0.28),
                        )
                        .with_font_size(22.0)
                        .with_effect(TextEffect::pop_wave()),
                    );
                } else if delta < 0 {
                    if let Some(sounds) = sounds {
                        play_sound(&mut commands, &sounds.lose, 0.5);
                    }
                    let red = brighter(LOSE_TILE_COLOR, 4.0);
                    bursts.shards(
                        at,
                        red,
                        Throw {
                            count: 10,
                            speed: 4.0,
                            towards: Vec2::ZERO,
                            lasts: 0.4,
                        },
                    );
                    let unit = if delta == -1 { "Bolt" } else { "Bolts" };
                    spawn_world_popup(
                        &mut commands,
                        SessionPhase::Board,
                        WorldPopupSpec::new(
                            format!("{delta} {unit}"),
                            tile_world(at_tile, 1.35),
                            Color::srgb(1.0, 0.42, 0.40),
                        )
                        .with_font_size(20.0)
                        .with_effect(TextEffect::impact_shake()),
                    );
                }
            }
            BoardEvent::ItemUsed {
                user,
                item,
                tile: at_tile,
            } => {
                if let Some(sounds) = sounds {
                    play_sound(&mut commands, &sounds.item_used, 0.55);
                }
                if item == BoardItem::EmpMine && Some(user) != you {
                    continue;
                }
                let at = tile_world(at_tile, 0.75);
                let cyan = brighter(ITEM_TILE_COLOR, 4.2);
                bursts.shards(
                    at,
                    cyan,
                    Throw {
                        count: 16,
                        speed: 5.2,
                        towards: Vec2::ZERO,
                        lasts: 0.5,
                    },
                );
                bursts.ring(tile_world(at_tile, 0.2), cyan, (0.3, 2.4), 0.45);
                if item == BoardItem::EmpMine {
                    spawn_world_popup(
                        &mut commands,
                        SessionPhase::Board,
                        WorldPopupSpec::new(
                            "TRAP ARMED!",
                            tile_world(at_tile, 1.35),
                            Color::srgb(0.45, 0.96, 1.0),
                        )
                        .with_font_size(20.0)
                        .with_effect(TextEffect::pop_wave()),
                    );
                }
            }
            BoardEvent::ItemGained { tile: at_tile, .. } => {
                if let Some(sounds) = sounds {
                    play_sound(&mut commands, &sounds.item_gained, 0.5);
                }
                let at = tile_world(at_tile, 0.75);
                let cyan = brighter(ITEM_TILE_COLOR, 3.8);
                bursts.ring(tile_world(at_tile, 0.2), cyan, (0.3, 2.0), 0.4);
                bursts.light(at, cyan, (0.3, 1.6), 0.35);
            }
            BoardEvent::Damaged {
                tile: at_tile,
                amount,
                ..
            } => {
                if let Some(sounds) = sounds {
                    play_sound(&mut commands, &sounds.damage, 0.6);
                }
                if let Some(impact) = impact.as_deref_mut() {
                    impact.shake(0.45);
                }
                let at = tile_world(at_tile, 0.7);
                let fire = brighter(DAMAGE_TILE_COLOR, 4.5);
                bursts.shards(
                    at,
                    fire,
                    Throw {
                        count: 18,
                        speed: 5.6,
                        towards: Vec2::ZERO,
                        lasts: 0.55,
                    },
                );
                bursts.light(at, fire, (0.35, 2.0), 0.35);
                spawn_world_popup(
                    &mut commands,
                    SessionPhase::Board,
                    WorldPopupSpec::new(
                        format!("-{amount} HP"),
                        tile_world(at_tile, 1.35),
                        Color::srgb(1.0, 0.46, 0.22),
                    )
                    .with_font_size(20.0)
                    .with_effect(TextEffect::impact_shake()),
                );
            }
            BoardEvent::TileClash { tile: at_tile } => {
                if let Some(sounds) = sounds {
                    play_sound(&mut commands, &sounds.damage, 0.55);
                }
                if let Some(impact) = impact.as_deref_mut() {
                    impact.shake(0.4);
                }
                let at = tile_world(at_tile, 0.75);
                let spark = brighter(GOLD_COLOR, 4.5);
                bursts.shards(
                    at,
                    spark,
                    Throw {
                        count: 20,
                        speed: 6.0,
                        towards: Vec2::ZERO,
                        lasts: 0.5,
                    },
                );
                bursts.ring(tile_world(at_tile, 0.22), spark, (0.3, 2.5), 0.45);
            }
            BoardEvent::KnockedOut {
                tile: at_tile,
                killer,
                bolts_lost,
                ..
            } => {
                if let Some(sounds) = sounds {
                    play_sound(&mut commands, &sounds.knockout, 0.7);
                }
                if let Some(impact) = impact.as_deref_mut() {
                    impact.knockout(0.65);
                }
                let at = tile_world(at_tile, 0.85);
                let blast = brighter(LOSE_TILE_COLOR, 5.0);
                bursts.shards(
                    at,
                    blast,
                    Throw {
                        count: 28,
                        speed: 7.0,
                        towards: Vec2::ZERO,
                        lasts: 0.75,
                    },
                );
                bursts.ring(tile_world(at_tile, 0.2), blast, (0.4, 3.4), 0.6);
                bursts.light(at, blast, (0.5, 2.6), 0.5);
                spawn_world_popup(
                    &mut commands,
                    SessionPhase::Board,
                    WorldPopupSpec::new(
                        board_ko_popup_label(killer, bolts_lost),
                        tile_world(at_tile, 1.55),
                        Color::srgb(1.0, 0.28, 0.28),
                    )
                    .with_font_size(24.0)
                    .with_duration(1.5)
                    .with_effect(TextEffect::impact_shake()),
                );
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use bevy::prelude::*;
    use lightyear::prelude::PeerId;

    use super::super::super::{BoardEvent, BoardState};
    use super::super::scene::load_board_sounds;
    use super::{SeenBoardEvents, board_ko_popup_label, react_to_board_events};
    use crate::minigames::EffectMaterials;
    use crate::players::Player;
    use crate::ui::callouts::WorldPopup;

    #[test]
    fn board_ko_popup_label_highlights_donated_or_dropped_bolts() {
        let ada = PeerId::Netcode(1);
        assert_eq!(board_ko_popup_label(Some(ada), 6), "DONATED 6 BOLTS!");
        assert_eq!(board_ko_popup_label(Some(ada), 1), "DONATED 1 BOLT!");
        assert_eq!(board_ko_popup_label(None, 4), "DROPPED 4 BOLTS!");
        assert_eq!(board_ko_popup_label(Some(ada), 0), "KO!");
    }

    #[test]
    fn every_round_start_plays_its_sound_once() {
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, AssetPlugin::default()));
        app.init_asset::<Mesh>();
        app.init_asset::<StandardMaterial>();
        app.init_asset::<AudioSource>();
        app.init_resource::<EffectMaterials>();
        app.init_resource::<SeenBoardEvents>();
        app.add_systems(Startup, load_board_sounds);
        app.add_systems(Update, react_to_board_events);
        app.update();

        let ada = Player {
            id: PeerId::Netcode(1),
            number: 1,
            name: "Ada".into(),
            color: 0,
        };
        let board = BoardState::new(std::slice::from_ref(&ada), &mut rand::rng());
        let board_entity = app.world_mut().spawn(board).id();

        for round in 1..=3 {
            // The host starts the round on entering the board, before anything reacts to it.
            app.world_mut()
                .get_mut::<BoardState>(board_entity)
                .unwrap()
                .begin_round(&[ada.id]);
            app.update();
            app.update();
            assert_eq!(
                app.world_mut()
                    .query::<&AudioPlayer>()
                    .iter(app.world())
                    .count(),
                round,
                "round {round} should add exactly one sound"
            );
            // Leaving the board forgets what was seen, as `BoardVisualsPlugin` does.
            app.insert_resource(SeenBoardEvents::default());
        }
    }

    #[test]
    fn mid_party_joiner_skips_buffered_events_and_reacts_to_new_ones() {
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, AssetPlugin::default()));
        app.init_asset::<Mesh>();
        app.init_asset::<StandardMaterial>();
        app.init_resource::<EffectMaterials>();
        app.init_resource::<SeenBoardEvents>();
        app.add_systems(Update, react_to_board_events);

        let ada = Player {
            id: PeerId::Netcode(1),
            number: 1,
            name: "Ada".into(),
            color: 0,
        };
        let mut board = BoardState::new(&[ada], &mut rand::rng());
        board.event_seq = 10;
        board.recent_events = (1..=10)
            .map(|seq| {
                (
                    seq,
                    BoardEvent::BoltsChanged {
                        player: PeerId::Netcode(1),
                        delta: 4,
                        tile: 0,
                    },
                )
            })
            .collect();
        let board_entity = app.world_mut().spawn(board).id();

        // First observation adopts board.event_seq without replaying historical events.
        app.update();
        assert_eq!(app.world().resource::<SeenBoardEvents>().last_seq, Some(10));
        assert_eq!(
            app.world_mut()
                .query::<&WorldPopup>()
                .iter(app.world())
                .count(),
            0
        );

        // Subsequent new events play normally.
        let mut board = app.world_mut().get_mut::<BoardState>(board_entity).unwrap();
        board.event_seq = 11;
        board.recent_events.push((
            11,
            BoardEvent::BoltsChanged {
                player: PeerId::Netcode(1),
                delta: 4,
                tile: 0,
            },
        ));
        app.update();
        assert_eq!(app.world().resource::<SeenBoardEvents>().last_seq, Some(11));
        assert_eq!(
            app.world_mut()
                .query::<&WorldPopup>()
                .iter(app.world())
                .count(),
            1
        );
    }
}
