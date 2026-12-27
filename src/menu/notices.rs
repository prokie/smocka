use std::time::Duration;

use bevy::picking::Pickable;
use bevy::prelude::*;

use super::widgets::label;
use crate::app_state::AppState;
use crate::players::PlayerLeft;

/// In-session toast notices (such as a player leaving) and their expiration timer.
pub(super) struct NoticesPlugin;

impl Plugin for NoticesPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(OnEnter(AppState::InSession), spawn_notice_area);
        app.add_observer(notice_player_left);
        app.add_systems(Update, expire_notices);
    }
}

pub const NOTICE_DURATION: Duration = Duration::from_secs(4);
/// Behind notices and other lines drawn over a minigame, so they read over any art.
pub const NOTICE_BACKGROUND: Color = Color::srgba(0.1, 0.1, 0.12, 0.85);

/// Where notices (such as "Player 2 left.") stack up, newest last.
#[derive(Component)]
pub struct NoticeArea;

/// A notice on screen, and how long it has left.
#[derive(Component)]
pub struct Notice(Timer);

pub(super) fn spawn_notice_area(mut commands: Commands) {
    commands.spawn((
        NoticeArea,
        DespawnOnExit(AppState::InSession),
        GlobalZIndex(5),
        Pickable::IGNORE,
        Node {
            position_type: PositionType::Absolute,
            top: px(72),
            width: percent(100),
            flex_direction: FlexDirection::Column,
            align_items: AlignItems::Center,
            row_gap: px(8),
            ..default()
        },
    ));
}

pub(super) fn notice_player_left(
    trigger: On<PlayerLeft>,
    area: Query<Entity, With<NoticeArea>>,
    mut commands: Commands,
) {
    let PlayerLeft(player) = trigger.event();
    for area in &area {
        commands
            .entity(area)
            .with_child(notice(format!("{} left.", player.name())));
    }
}

fn notice(text: String) -> impl Bundle {
    (
        Notice(Timer::new(NOTICE_DURATION, TimerMode::Once)),
        Pickable::IGNORE,
        Node {
            padding: UiRect::axes(px(16), px(8)),
            border_radius: BorderRadius::all(px(6)),
            ..default()
        },
        BackgroundColor(NOTICE_BACKGROUND),
        children![(Pickable::IGNORE, label(text, 20.0, Color::WHITE))],
    )
}

pub(super) fn expire_notices(
    time: Res<Time>,
    mut notices: Query<(Entity, &mut Notice)>,
    mut commands: Commands,
) {
    for (entity, mut notice) in &mut notices {
        if notice.0.tick(time.delta()).is_finished() {
            commands.entity(entity).despawn();
        }
    }
}
