//! A minigame's settings screen, shown over the lobby to the host: one row per setting the
//! minigame lists (see [`settings`](crate::minigames::settings)), each with "-" and "+".

use bevy::input_focus::tab_navigation::TabGroup;
use bevy::input_focus::{AutoFocus, FocusCause, InputFocus};
use bevy::prelude::*;
use bevy::ui::InteractionDisabled;

use super::MenuButton;
use super::lobby::{picker, setting_name_width, show_pick};
use super::widgets::{label, menu_button};
use crate::minigames::Minigame;
use crate::minigames::settings::{MinigameSettings, SettingId};
use crate::session::SessionPhase;
use crate::ui::OverlayMenu;

/// Host-only minigame settings overlay screen.
pub(super) struct MinigameSettingsMenuPlugin;

impl Plugin for MinigameSettingsMenuPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (update_setting_values, close_on_escape)
                .run_if(any_with_component::<MinigameSettingsScreen>),
        );
    }
}

/// The settings screen of a minigame.
#[derive(Component, Debug)]
#[require(OverlayMenu)]
pub struct MinigameSettingsScreen(pub Minigame);

/// Shows the value of one setting on the settings screen.
#[derive(Component, Debug)]
pub struct SettingValue(pub SettingId);

/// Command: show `.0`'s settings screen over the lobby, unless a settings screen is already there.
#[derive(Debug, Clone, Copy)]
pub struct OpenMinigameSettings(pub Minigame);

impl Command for OpenMinigameSettings {
    type Out = ();

    fn apply(self, world: &mut World) {
        let open = world
            .query_filtered::<(), With<MinigameSettingsScreen>>()
            .iter(world)
            .next()
            .is_some();
        if open {
            return;
        }
        let game = self.0;
        debug!("Opening the {} settings screen", game.info().name);
        let screen = world
            .spawn((
                MinigameSettingsScreen(game),
                DespawnOnExit(SessionPhase::Lobby),
                // `Tab` stays on this screen.
                TabGroup::modal(),
                // Matches Display, Sound, and Controls overlay backdrops.
                GlobalZIndex(20),
                Node {
                    position_type: PositionType::Absolute,
                    width: percent(100),
                    height: percent(100),
                    flex_direction: FlexDirection::Column,
                    align_items: AlignItems::Center,
                    justify_content: JustifyContent::Center,
                    row_gap: px(16),
                    ..default()
                },
                BackgroundColor(Color::srgba(0.05, 0.07, 0.12, 0.96)),
            ))
            .with_child(label(
                format!("{} settings", game.info().name),
                48.0,
                Color::WHITE,
            ))
            .id();
        let mut commands = world.commands();
        let name_width = setting_name_width(game);
        let rows = commands
            .spawn(Node {
                flex_direction: FlexDirection::Column,
                align_items: AlignItems::FlexStart,
                row_gap: px(16),
                ..default()
            })
            .id();
        for (row_index, id) in SettingId::all_of(game).enumerate() {
            let setting = id.setting();
            let change = move |by| MenuButton::ChangeSetting(id, by);
            let row = picker(
                setting.name,
                Some(name_width),
                SettingValue(id),
                setting.step_labels(),
                setting.max_label_chars(),
                Some(change),
                &mut commands,
            );
            if row_index == 0 {
                focus_first_button(row, &mut commands);
            }
            commands.entity(rows).add_child(row);
        }
        commands.entity(screen).add_child(rows).with_child((
            Node {
                column_gap: px(12),
                ..default()
            },
            children![
                menu_button(MenuButton::ResetMinigameSettings(game), "Defaults"),
                menu_button(MenuButton::CloseMinigameSettings, "Back"),
            ],
        ));
        world.flush();
    }
}

/// Give keyboard focus to the first button in `row` (its "-") once it's spawned.
fn focus_first_button(row: Entity, commands: &mut Commands) {
    commands.queue(move |world: &mut World| {
        let first = world.get::<Children>(row).and_then(|children| {
            children
                .iter()
                .find(|child| world.get::<MenuButton>(*child).is_some())
        });
        if let Some(button) = first {
            world.entity_mut(button).insert(AutoFocus);
        }
    });
}

/// Command: close the settings screen, and give keyboard focus back to the lobby's Settings
/// button for its minigame.
#[derive(Debug, Clone, Copy)]
pub struct CloseMinigameSettings;

impl Command for CloseMinigameSettings {
    type Out = ();

    fn apply(self, world: &mut World) {
        let screens: Vec<(Entity, Minigame)> = world
            .query::<(Entity, &MinigameSettingsScreen)>()
            .iter(world)
            .map(|(entity, screen)| (entity, screen.0))
            .collect();
        let Some(&(_, game)) = screens.first() else {
            return;
        };
        for (screen, _) in screens {
            world.despawn(screen);
        }
        debug!("Closed the {} settings screen", game.info().name);
        let button = world
            .query::<(Entity, &MenuButton)>()
            .iter(world)
            .find(|(_, button)| **button == MenuButton::MinigameSettings(game))
            .map(|(entity, _)| entity);
        if let (Some(button), Some(mut focus)) = (button, world.get_resource_mut::<InputFocus>()) {
            focus.set(button, FocusCause::Navigated);
        }
    }
}

/// Show each setting's value, and disable "-" and "+" at its limits.
pub(super) fn update_setting_values(
    settings: Res<MinigameSettings>,
    mut values: Query<(&SettingValue, &mut Text)>,
    buttons: Query<(Entity, &MenuButton, Has<InteractionDisabled>)>,
    mut commands: Commands,
) {
    for (SettingValue(id), mut text) in &mut values {
        let setting = id.setting();
        let value = settings.get(*id);
        show_pick(
            value,
            setting.label(value),
            (setting.min, setting.max),
            &mut text,
            &buttons,
            &mut commands,
            |action| match action {
                MenuButton::ChangeSetting(button_id, by) if button_id == id => Some(*by),
                _ => None,
            },
        );
    }
}

/// `Esc` or gamepad `B` closes the screen, instead of leaving the session.
pub(super) fn close_on_escape(
    keys: Res<ButtonInput<KeyCode>>,
    gamepads: Query<&Gamepad>,
    mut commands: Commands,
) {
    let close = keys.just_pressed(KeyCode::Escape)
        || gamepads
            .iter()
            .any(|gamepad| gamepad.just_pressed(GamepadButton::East));
    if close {
        commands.queue(CloseMinigameSettings);
    }
}

#[cfg(test)]
mod tests {
    use bevy::ecs::system::RunSystemOnce;
    use bevy::prelude::*;

    use super::{
        CloseMinigameSettings, MinigameSettingsScreen, OpenMinigameSettings, SettingValue,
        update_setting_values,
    };
    use crate::menu::MenuButton;
    use crate::menu::widgets::tests::text_layout_app;
    use crate::minigames::racing::track::TrackId;
    use crate::minigames::racing::{LAPS_SETTING, TRACK_SETTING};
    use crate::minigames::settings::{MinigameSettings, SettingId};
    use crate::minigames::{Minigame, register_all};
    use bevy::ui::UiGlobalTransform;

    fn screens(world: &mut World) -> usize {
        world
            .query_filtered::<(), With<MinigameSettingsScreen>>()
            .iter(world)
            .count()
    }

    #[test]
    fn opens_once_and_closes() {
        register_all();
        let mut world = World::new();
        world
            .commands()
            .queue(OpenMinigameSettings(Minigame::Racing));
        world
            .commands()
            .queue(OpenMinigameSettings(Minigame::TwoPlayerPong));
        world.flush();
        assert_eq!(screens(&mut world), 1);
        world.commands().queue(CloseMinigameSettings);
        world.flush();
        assert_eq!(screens(&mut world), 0);
    }

    #[test]
    fn shows_one_row_per_setting_with_the_hosts_pick() {
        register_all();
        let mut world = World::new();
        let mut settings = MinigameSettings::default();
        settings.set(LAPS_SETTING, 7);
        settings.set(TRACK_SETTING, TrackId::Oval as u32);
        world.insert_resource(settings);
        world
            .commands()
            .queue(OpenMinigameSettings(Minigame::Racing));
        world.flush();
        world.run_system_once(update_setting_values).unwrap();
        let shown: Vec<String> = world
            .query_filtered::<&Text, With<SettingValue>>()
            .iter(&world)
            .map(|text| text.0.clone())
            .collect();
        assert_eq!(shown, ["7", "Oval"]);
    }

    #[test]
    fn stepping_any_setting_never_moves_its_buttons_or_changes_value_size() {
        register_all();
        for game in Minigame::ALL {
            if game.info().settings.is_empty() {
                continue;
            }
            let mut app = text_layout_app(1280, 720);
            app.init_resource::<MinigameSettings>();
            app.add_systems(Update, update_setting_values);
            app.world_mut().commands().queue(OpenMinigameSettings(game));
            app.update();

            let snapshot = |world: &mut World| {
                let mut buttons: Vec<(MenuButton, Vec2)> = world
                    .query::<(&MenuButton, &UiGlobalTransform)>()
                    .iter(world)
                    .map(|(button, at)| (*button, at.translation))
                    .collect();
                buttons.sort_by_key(|(button, _)| format!("{button:?}"));
                let mut slots: Vec<(SettingId, Vec2, f32)> = world
                    .query::<(&SettingValue, &ComputedNode, &ChildOf)>()
                    .iter(world)
                    .map(|(SettingValue(id), text_node, parent)| {
                        let slot_size = world.get::<ComputedNode>(parent.parent()).unwrap().size();
                        (*id, slot_size, text_node.size().y)
                    })
                    .collect();
                slots.sort_by_key(|(id, _, _)| *id);
                (buttons, slots)
            };

            let baseline = snapshot(app.world_mut());
            assert!(
                baseline
                    .1
                    .iter()
                    .all(|(_, slot_size, text_h)| slot_size.x > 0.0 && *text_h > 0.0),
                "font must measure text: {baseline:?}"
            );
            for id in SettingId::all_of(game) {
                let setting = id.setting();
                for value in setting.min..=setting.max {
                    app.world_mut()
                        .resource_mut::<MinigameSettings>()
                        .set(id, value);
                    app.update();
                    let now = snapshot(app.world_mut());
                    assert_eq!(
                        now,
                        baseline,
                        "{} {} = {:?}",
                        game.info().name,
                        setting.name,
                        setting.label(value)
                    );
                }
            }
        }
    }

    #[test]
    fn short_values_stay_centred_inside_their_reserved_picker_slot() {
        register_all();
        let mut app = text_layout_app(1280, 720);
        let mut settings = MinigameSettings::default();
        settings.set(TRACK_SETTING, TrackId::Oval as u32);
        app.insert_resource(settings);
        app.add_systems(Update, update_setting_values);
        app.world_mut()
            .commands()
            .queue(OpenMinigameSettings(Minigame::Racing));
        app.update();

        let (text_at, slot_at, slot_size) = app
            .world_mut()
            .query::<(&SettingValue, &UiGlobalTransform, &ChildOf)>()
            .iter(app.world())
            .find(|(SettingValue(id), _, _)| *id == TRACK_SETTING)
            .map(|(_, text_at, parent)| {
                let slot_at = app
                    .world()
                    .get::<UiGlobalTransform>(parent.parent())
                    .unwrap()
                    .translation;
                let slot_size = app
                    .world()
                    .get::<ComputedNode>(parent.parent())
                    .unwrap()
                    .size();
                (text_at.translation, slot_at, slot_size)
            })
            .unwrap();
        assert!(
            (text_at.x - slot_at.x).abs() < 1.0,
            "expected Oval (x={}) to be centred in its reserved slot (x={}, width={})",
            text_at.x,
            slot_at.x,
            slot_size.x
        );
    }
}
