//! The settings of the real minigames, and the host changing them.

use bevy::prelude::*;
use smocka::minigames::settings::{
    ChangeSetting, MinigameSettings, ResetMinigameSettings, SettingId, SettingValues,
};
use smocka::minigames::{Minigame, register_all};

#[test]
fn reset_minigame_settings_only_resets_the_target_game() {
    register_all();
    let mut world = World::new();
    let mut settings = MinigameSettings::default();
    let racing_laps = SettingId::new(Minigame::Racing, 0);
    let pong_goals = SettingId::new(Minigame::TwoPlayerPong, 0);
    settings.set(racing_laps, racing_laps.setting().max);
    settings.set(pong_goals, pong_goals.setting().max);
    world.insert_resource(settings);

    world
        .commands()
        .queue(ResetMinigameSettings(Minigame::Racing));
    world.flush();

    let after = world.resource::<MinigameSettings>();
    assert_eq!(after.get(racing_laps), racing_laps.setting().default);
    assert_eq!(after.get(pong_goals), pong_goals.setting().max);
}

#[test]
fn labelled_settings_name_every_value() {
    register_all();
    for game in Minigame::ALL {
        for id in SettingId::all_of(game) {
            let setting = id.setting();
            if !setting.labels.is_empty() {
                assert_eq!(
                    setting.labels.len() as u32,
                    setting.max - setting.min + 1,
                    "{} {setting:?}",
                    game.info().name
                );
            }
        }
    }
}

#[test]
fn max_label_chars_covers_every_value_of_every_setting() {
    register_all();
    for game in Minigame::ALL {
        for id in SettingId::all_of(game) {
            let setting = id.setting();
            let longest = (setting.min..=setting.max)
                .map(|value| setting.label(value).chars().count())
                .max()
                .unwrap_or(0);
            assert_eq!(setting.max_label_chars(), longest, "{setting:?}");
        }
    }
}

#[test]
fn every_setting_starts_within_its_limits() {
    register_all();
    for game in Minigame::ALL {
        for id in SettingId::all_of(game) {
            let setting = id.setting();
            assert!(
                setting.min <= setting.default && setting.default <= setting.max,
                "{} {setting:?}",
                game.info().name
            );
        }
    }
}

#[test]
fn unpicked_settings_have_their_default_and_picks_stay_within_limits() {
    register_all();
    for game in Minigame::ALL {
        for id in SettingId::all_of(game) {
            let setting = id.setting();
            let mut values = SettingValues::default();
            assert_eq!(values.get(id), setting.default);
            assert_eq!(values.set(id, u32::MAX), setting.max);
            assert_eq!(values.set(id, 0), setting.min);
            assert_eq!(values.get(id), setting.min);
        }
    }
}

#[test]
fn the_host_changes_a_setting_within_its_limits() {
    register_all();
    let id = SettingId::all_of(Minigame::Racing).next().unwrap();
    let setting = id.setting();
    let mut world = World::new();
    world.insert_resource(MinigameSettings::default());
    let mut change = |by| {
        world.commands().queue(ChangeSetting { setting: id, by });
        world.flush();
        world.resource::<MinigameSettings>().get(id)
    };
    assert_eq!(change(1), setting.default + 1);
    assert_eq!(change(-1), setting.default);
    assert_eq!(change(-1000), setting.min);
    assert_eq!(change(1000), setting.max);
}

#[test]
fn the_summary_lists_a_games_settings() {
    register_all();
    let mut values = SettingValues::default();
    let mut racing = SettingId::all_of(Minigame::Racing);
    let (laps, track) = (racing.next().unwrap(), racing.next().unwrap());
    assert_eq!(laps.setting().step_labels(), ("-", "+"));
    assert_eq!(track.setting().step_labels(), ("←", "→"));
    values.set(laps, 4);
    assert_eq!(
        values.summary(Minigame::Racing),
        "Laps: 4 · Track: Figure Eight"
    );
    values.set(track, 1);
    assert_eq!(values.summary(Minigame::Racing), "Laps: 4 · Track: Oval");
    assert_eq!(values.summary(Minigame::TwoPlayerPong), "Goals to win: 5");
}
