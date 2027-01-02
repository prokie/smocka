//! Loading a minigame's files on the screen before it.

use std::time::{Duration, Instant};

use bevy::gltf::Gltf;
use bevy::prelude::*;
use bevy::state::app::StatesPlugin;
use smocka::app_state::AppState;
use smocka::minigames::asset_preload::{AssetPreloadPlugin, PreloadedAssets};
use smocka::minigames::{Minigame, register_all};
use smocka::session::SessionPhase;

/// An app in a session's lobby. It can't read models or pictures, so each fails to load, which is
/// as good as loaded here.
fn app() -> App {
    register_all();
    let mut app = App::new();
    app.add_plugins((MinimalPlugins, StatesPlugin, AssetPlugin::default()));
    app.init_asset::<Gltf>();
    app.init_asset::<Image>();
    app.insert_state(AppState::InSession);
    app.add_sub_state::<SessionPhase>();
    app.add_plugins(AssetPreloadPlugin);
    app.update();
    app
}

fn enter(app: &mut App, phase: SessionPhase) {
    app.world_mut()
        .resource_mut::<NextState<SessionPhase>>()
        .set(phase);
    app.update();
}

fn is_done(app: &App, game: Minigame) -> bool {
    app.world().resource::<PreloadedAssets>().is_done(game)
}

fn wait_for(app: &mut App, game: Minigame) {
    let deadline = Instant::now() + Duration::from_secs(5);
    while !is_done(app, game) {
        assert!(Instant::now() < deadline, "{game:?} never loaded");
        std::thread::sleep(Duration::from_millis(5));
        app.update();
    }
}

#[test]
fn a_minigames_files_are_kept_from_the_screen_before_it_until_its_over() {
    let mut app = app();
    assert!(!is_done(&app, Minigame::Skiing), "in the lobby");
    enter(&mut app, SessionPhase::Setup(Minigame::Skiing));
    wait_for(&mut app, Minigame::Skiing);
    assert!(!is_done(&app, Minigame::Sumo), "only what comes next");

    enter(&mut app, SessionPhase::Playing(Minigame::Skiing));
    assert!(is_done(&app, Minigame::Skiing), "while it's played");
    enter(&mut app, SessionPhase::Results);
    assert!(!is_done(&app, Minigame::Skiing), "it's over");
}

#[test]
fn a_tournaments_files_are_kept_between_its_matches() {
    let mut app = app();
    enter(&mut app, SessionPhase::Setup(Minigame::TwoPlayerPong));
    wait_for(&mut app, Minigame::TwoPlayerPong);
    for phase in [
        SessionPhase::NextMatch,
        SessionPhase::Playing(Minigame::TwoPlayerPong),
        SessionPhase::NextMatch,
    ] {
        enter(&mut app, phase);
        assert!(is_done(&app, Minigame::TwoPlayerPong), "{phase:?}");
    }
}
