//! The kill feed: who knocked out whom lately, in the top-right corner, newest at the bottom.

use std::time::Duration;

use bevy::prelude::*;

use super::{HUD_BG, SCOREBOARD_BG};
use crate::minigames::shooter3d::PHASE;
use crate::minigames::shooter3d::body::ShooterKnockedOut;
use crate::minigames::shooter3d::round::Scoreboard;
use crate::minigames::shooter3d::spectate::Viewpoint;
use crate::players::player_color;

/// How long a knockout stays in the feed.
const ROW_DURATION: Duration = Duration::from_secs(5);
/// The most rows at once: the oldest makes room. `menu/emotes.rs` keeps its emotes below them.
const MAX_ROWS: usize = 4;

/// The corner the rows stack in.
#[derive(Component)]
struct KillFeed;

/// One knockout in the feed, removed when its timer runs out.
#[derive(Component)]
struct KillFeedRow(Timer);

/// Lists knockouts as this peer sees them.
pub(super) struct KillFeedPlugin;

impl Plugin for KillFeedPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(OnEnter(PHASE), spawn_feed);
        app.add_observer(add_row);
        app.add_systems(Update, expire_rows.run_if(in_state(PHASE)));
    }
}

fn spawn_feed(mut commands: Commands) {
    commands.spawn((
        KillFeed,
        Pickable::IGNORE,
        Node {
            position_type: PositionType::Absolute,
            // Below the FPS counter.
            top: px(44.0),
            right: px(14.0),
            flex_direction: FlexDirection::Column,
            align_items: AlignItems::FlexEnd,
            row_gap: px(4.0),
            ..default()
        },
        DespawnOnExit(PHASE),
    ));
}

/// "Ada → Bo", each in their colour. Rows with the player this peer sees through stand out.
fn add_row(
    knockout: On<ShooterKnockedOut>,
    viewpoint: Viewpoint,
    boards: Query<&Scoreboard>,
    feeds: Query<(Entity, Option<&Children>), With<KillFeed>>,
    mut commands: Commands,
) {
    let (Some(board), Ok((feed, rows))) = (boards.iter().next(), feeds.single()) else {
        return;
    };
    let (Some(shooter), Some(victim)) =
        (board.entry(knockout.shooter), board.entry(knockout.victim))
    else {
        return;
    };
    if let Some(rows) = rows {
        let overflow = (rows.len() + 1).saturating_sub(MAX_ROWS);
        for oldest in rows.iter().take(overflow) {
            commands.entity(oldest).despawn();
        }
    }
    let viewed = viewpoint.player();
    let involved = viewed == Some(shooter.player) || viewed == Some(victim.player);
    let text = |text: &str, color: Color| {
        (
            Text::new(text),
            TextFont::from_font_size(16.0),
            TextColor(color),
        )
    };
    commands.entity(feed).with_child((
        KillFeedRow(Timer::new(ROW_DURATION, TimerMode::Once)),
        Node {
            column_gap: px(8.0),
            padding: UiRect::axes(px(10.0), px(3.0)),
            border: UiRect::all(px(1.0)),
            border_radius: BorderRadius::all(px(5.0)),
            ..default()
        },
        BackgroundColor(if involved { SCOREBOARD_BG } else { HUD_BG }),
        BorderColor::all(if involved { Color::WHITE } else { Color::NONE }),
        children![
            text(&shooter.name, player_color(shooter.color)),
            text("→", Color::WHITE),
            text(&victim.name, player_color(victim.color)),
        ],
    ));
}

fn expire_rows(
    time: Res<Time>,
    mut rows: Query<(Entity, &mut KillFeedRow)>,
    mut commands: Commands,
) {
    for (entity, mut row) in &mut rows {
        if row.0.tick(time.delta()).is_finished() {
            commands.entity(entity).despawn();
        }
    }
}

#[cfg(test)]
mod tests {
    use bevy::prelude::*;
    use lightyear::prelude::PeerId;

    use super::{KillFeed, KillFeedRow, MAX_ROWS, add_row};
    use crate::minigames::shooter3d::body::ShooterKnockedOut;
    use crate::minigames::shooter3d::round::{ScoreEntry, Scoreboard};
    use crate::minigames::shooter3d::spectate::Watched;

    /// Every row's text, oldest first.
    fn rows(world: &mut World) -> Vec<String> {
        world.flush();
        let feed = world
            .query_filtered::<&Children, With<KillFeed>>()
            .single(world)
            .unwrap();
        feed.iter()
            .map(|row| {
                assert!(world.get::<KillFeedRow>(row).is_some());
                let words: Vec<&str> = world
                    .get::<Children>(row)
                    .unwrap()
                    .iter()
                    .map(|word| world.get::<Text>(word).unwrap().0.as_str())
                    .collect();
                words.join(" ")
            })
            .collect()
    }

    #[test]
    fn lists_the_latest_knockouts() {
        let [ada, bo] = [1, 2].map(PeerId::Netcode);
        let mut world = World::new();
        world.init_resource::<Watched>();
        world.add_observer(add_row);
        world.spawn((KillFeed, Node::default()));
        world.spawn(Scoreboard {
            mode: Default::default(),
            entries: [(ada, "Ada"), (bo, "Bo")]
                .map(|(player, name)| ScoreEntry {
                    player,
                    name: name.into(),
                    color: 0,
                    team: None,
                    knockouts: 0,
                    deaths: 0,
                    knocked_out_by: None,
                })
                .into(),
        });

        world.trigger(ShooterKnockedOut {
            shooter: bo,
            victim: ada,
        });
        assert_eq!(rows(&mut world), ["Bo → Ada"]);

        for _ in 0..MAX_ROWS {
            world.trigger(ShooterKnockedOut {
                shooter: ada,
                victim: bo,
            });
            world.flush();
        }
        assert_eq!(rows(&mut world), ["Ada → Bo"; MAX_ROWS]);
    }
}
