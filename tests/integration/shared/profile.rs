//! Saving and loading the player's settings file, which has the controls of every minigame.

use std::path::PathBuf;

use bevy::prelude::GamepadButton;
use smocka::controls::{AimSettings, BindingColumn, Control, ControlAction, Controls, Verb};
use smocka::display::{DisplaySettings, FpsCap};
use smocka::minigames::{Minigame, register_all};
use smocka::profile::{LEGACY_NAME_FILE, LoadedSettings, SETTINGS_FILE, SavedSettings};
use smocka::sound::VolumeSettings;

/// An empty folder of its own for one test, under the system's temp folder.
fn empty_dir(test: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("smocka-{test}-{}", std::process::id()));
    // Left over from an earlier run, if it's there at all.
    std::fs::remove_dir_all(&dir).ok();
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn settings_survive_a_save() {
    register_all();
    let dir = empty_dir("settings-round-trip");
    let mut controls = Controls::default();
    controls.bind(
        ControlAction::new(Minigame::Racing, Verb::Throttle),
        BindingColumn::Gamepad,
        Control::Button(GamepadButton::South),
    );
    let saved = SavedSettings {
        name: "Åsa \"Ö\"".into(),
        last_address: Some("192.168.1.42".into()),
        controls,
        aim: AimSettings {
            mouse_sensitivity: 160,
            gamepad_sensitivity: 80,
            invert_y: true,
        },
        display: DisplaySettings {
            fullscreen: true,
            vsync: false,
            fps_cap: FpsCap::Fps144,
            show_fps: true,
            fov_degrees: 75,
            shadows: false,
            glow: false,
            high_quality: false,
            high_quality_chosen: Some(true),
        },
        volume: VolumeSettings {
            master: 7,
            effects: 0,
            music: 3,
        },
        check_for_updates: false,
    };
    saved.write(&dir).unwrap();
    assert!(!dir.join(format!("{SETTINGS_FILE}.tmp")).exists());
    let read_back = SavedSettings::read(&dir);
    assert_eq!(read_back, saved);
    let loaded = LoadedSettings::from_saved(read_back);
    assert_eq!(loaded.profile.name, "Åsa \"Ö\"");
    assert_eq!(loaded.last_address.0, "192.168.1.42");
    assert!(!loaded.updates.check_for_updates);
    assert!(loaded.display.high_quality);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn missing_or_broken_settings_load_as_defaults() {
    register_all();
    let dir = empty_dir("settings-defaults");
    assert_eq!(SavedSettings::read(&dir), SavedSettings::default());

    std::fs::write(dir.join(SETTINGS_FILE), "name = \"Ada\"\n").unwrap();
    let saved = SavedSettings::read(&dir);
    assert_eq!((saved.name.as_str(), saved.last_address), ("Ada", None));
    assert_eq!(saved.aim, AimSettings::default());
    assert_eq!(saved.display, DisplaySettings::default());
    assert!(saved.check_for_updates);

    std::fs::write(dir.join(SETTINGS_FILE), "this isn't toml").unwrap();
    assert_eq!(SavedSettings::read(&dir), SavedSettings::default());
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_name_saved_by_an_older_version_is_kept() {
    register_all();
    let dir = empty_dir("settings-legacy-name");
    std::fs::write(dir.join(LEGACY_NAME_FILE), "Pontus").unwrap();
    assert_eq!(SavedSettings::read(&dir).name, "Pontus");
    std::fs::remove_dir_all(&dir).unwrap();
}
