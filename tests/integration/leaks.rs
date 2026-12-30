//! Steady-state and cross-round entity, mesh, and material leak regression tests across all
//! minigames.

use std::time::Duration;

use bevy::asset::AssetPlugin;
use bevy::audio::PlaybackMode;
use bevy::gizmos::GizmoPlugin;
use bevy::gltf::GltfPlugin;
use bevy::image::ImagePlugin;
use bevy::input::InputPlugin;
use bevy::mesh::MeshPlugin;
use bevy::prelude::*;
use bevy::state::app::StatesPlugin;
use bevy::transform::TransformPlugin;
use bevy::window::{CursorOptions, PrimaryWindow};
use bevy::world_serialization::WorldSerializationPlugin;
use smocka::SmockaPlugin;
use smocka::display::DisplaySettings;
use smocka::minigames::blend_in::round::BlendInRules;
use smocka::minigames::curvefever::round::CurveFeverRules;
use smocka::minigames::dodge::round::DodgeRules;
use smocka::minigames::icefall::round::SiegeRules;
use smocka::minigames::melee::round::MeleeRules;
use smocka::minigames::minigolf::round::MinigolfRules;
use smocka::minigames::obstacle_course::run::ObstacleRules;
use smocka::minigames::pong_royale::RoyaleRules;
use smocka::minigames::racing::race::RaceRules;
use smocka::minigames::shooter3d::round::Shooter3dRules;
use smocka::minigames::shootout::round::ShootoutRules;
use smocka::minigames::skiing::run::RunRules;
use smocka::minigames::sumo::round::SumoRules;
use smocka::minigames::two_player_pong::PongRules;
use smocka::minigames::{BurstEffect, EffectMaterials, Minigame, MinigameVisualsPlugin};
use smocka::party::{BoardRules, BoardVisualsPlugin, StartParty};
use smocka::session::{ReturnToLobby, SessionPhase};

use crate::common::{TestApp, connected_pair, update_until};

const MAX_STEADY_UNCACHED_MATERIALS: usize = 20;
const MAX_STEADY_MESHES: usize = 20;
const MAX_STEADY_ENTITIES: u32 = 40;
const MAX_STEADY_EFFECT_MATERIALS: usize = 32;

/// Exhaustive classifier so every future [`Minigame`] must be classified here.
fn has_3d_visuals(game: Minigame) -> bool {
    match game {
        Minigame::TwoPlayerPong
        | Minigame::Racing
        | Minigame::Shootout
        | Minigame::PongRoyale
        | Minigame::Sumo
        | Minigame::CurveFever
        | Minigame::Shooter3d
        | Minigame::Dodge
        | Minigame::Skiing
        | Minigame::Melee
        | Minigame::Minigolf
        | Minigame::ObstacleCourse
        | Minigame::BlendIn
        | Minigame::IcefallKeep => true,
        // Mimic's visuals open the physical microphone through cpal, so test its simulation only.
        Minigame::Mimic => false,
    }
}

#[derive(Debug, Clone, Copy)]
struct LeakSnapshot {
    entities: u32,
    /// How many of `entities` are [`BurstEffect`]s.
    burst_effects: u32,
    meshes: usize,
    effect_materials: usize,
    uncached_materials: usize,
}

impl LeakSnapshot {
    fn take(app: &TestApp) -> Self {
        let world = app.0.world();
        let effect_materials = world.resource::<EffectMaterials>().len();
        let total_materials = world.resource::<Assets<StandardMaterial>>().len();
        // No query means none have been shown yet.
        let burst_effects = world
            .try_query_filtered::<(), With<BurstEffect>>()
            .map_or(0, |mut effects| effects.iter(world).count());
        Self {
            entities: world.entities().count_spawned(),
            burst_effects: burst_effects as u32,
            meshes: world.resource::<Assets<Mesh>>().len(),
            effect_materials,
            uncached_materials: total_materials.saturating_sub(effect_materials),
        }
    }

    /// Entities other than [`BurstEffect`]s, for comparing two moments in the same round: a single
    /// burst is dozens of entities, so one that happens to be showing at the end looks like a leak.
    /// That they go away by themselves is tested where they're made, in `minigames::bursts`.
    fn lasting_entities(&self) -> u32 {
        self.entities - self.burst_effects
    }
}

/// Mirror `AudioPlugin`'s `PlaybackMode::Despawn` cleanup without opening an audio device.
/// Looping sounds (`PlaybackMode::Loop`) are intentionally left alone so leaks are caught.
fn drain_headless_oneshot_sounds(
    sounds: Query<(Entity, &PlaybackSettings), With<AudioPlayer>>,
    mut commands: Commands,
) {
    for (entity, settings) in &sounds {
        if matches!(settings.mode, PlaybackMode::Despawn) {
            commands.entity(entity).despawn();
        }
    }
}

fn visual_app() -> TestApp {
    let mut app = App::new();
    app.add_plugins((
        MinimalPlugins,
        TransformPlugin,
        InputPlugin,
        StatesPlugin,
        AssetPlugin::default(),
        ImagePlugin::default(),
        MeshPlugin,
        WorldSerializationPlugin,
        GltfPlugin::default(),
        GizmoPlugin,
    ));
    app.init_asset::<StandardMaterial>();
    app.init_asset::<ColorMaterial>();
    app.init_asset::<AudioSource>();
    app.init_asset::<Font>();
    app.init_resource::<DisplaySettings>();
    app.init_resource::<UiScale>();
    app.add_plugins((SmockaPlugin, MinigameVisualsPlugin, BoardVisualsPlugin));
    app.insert_resource(PongRules {
        countdown: Duration::ZERO,
    });
    app.insert_resource(RoyaleRules {
        countdown: Duration::ZERO,
        reshape_pause: Duration::ZERO,
    });
    app.insert_resource(RaceRules {
        countdown: Duration::ZERO,
        ..default()
    });
    app.insert_resource(ShootoutRules {
        countdown: Duration::ZERO,
        ..default()
    });
    app.insert_resource(SumoRules {
        countdown: Duration::ZERO,
        ..default()
    });
    app.insert_resource(CurveFeverRules {
        countdown: Duration::ZERO,
        ..default()
    });
    app.insert_resource(Shooter3dRules {
        countdown: Duration::ZERO,
        ..default()
    });
    app.insert_resource(DodgeRules {
        countdown: Duration::ZERO,
        ..default()
    });
    app.insert_resource(RunRules {
        countdown: Duration::ZERO,
        seed: Some(1),
        ..default()
    });
    app.insert_resource(MeleeRules {
        countdown: Duration::ZERO,
        ..default()
    });
    app.insert_resource(MinigolfRules {
        countdown: Duration::ZERO,
        ..default()
    });
    app.insert_resource(ObstacleRules {
        countdown: Duration::ZERO,
        seed: Some(1),
        ..default()
    });
    app.insert_resource(BlendInRules {
        countdown: Duration::ZERO,
        ..default()
    });
    app.insert_resource(SiegeRules {
        countdown: Duration::ZERO,
        ..default()
    });
    app.world_mut()
        .spawn((Window::default(), PrimaryWindow, CursorOptions::default()));
    app.add_systems(Last, drain_headless_oneshot_sounds);
    app.finish();
    app.cleanup();
    TestApp(app)
}

pub fn connected_visual_pair() -> (TestApp, TestApp) {
    let mut host = visual_app();
    let addr = host.start_hosting();
    let mut client = visual_app();
    client.start_joining(addr);
    update_until(&mut [&mut host, &mut client], |apps| {
        apps[0].connected_remote_links() == 1
            && apps[1].connected_clients() == 1
            && apps.iter_mut().all(|app| app.players() == 2)
            && apps
                .iter()
                .all(|app| app.phase() == Some(SessionPhase::Lobby))
    });
    (host, client)
}

fn step_both(host: &mut TestApp, client: &mut TestApp, frames: usize) {
    for _ in 0..frames {
        host.0.update();
        client.0.update();
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn assert_steady_growth(game: Minigame, role: &str, start: LeakSnapshot, end: LeakSnapshot) {
    let uncached_growth = end
        .uncached_materials
        .saturating_sub(start.uncached_materials);
    let mesh_growth = end.meshes.saturating_sub(start.meshes);
    let entity_growth = end
        .lasting_entities()
        .saturating_sub(start.lasting_entities());
    let effect_growth = end.effect_materials.saturating_sub(start.effect_materials);

    assert!(
        uncached_growth <= MAX_STEADY_UNCACHED_MATERIALS,
        "{game:?} ({role}): uncached StandardMaterial grew by {uncached_growth} over 60 frames \
         (start={start:?}, end={end:?})"
    );
    assert!(
        mesh_growth <= MAX_STEADY_MESHES,
        "{game:?} ({role}): Mesh assets grew by {mesh_growth} over 60 frames \
         (start={start:?}, end={end:?})"
    );
    assert!(
        entity_growth <= MAX_STEADY_ENTITIES,
        "{game:?} ({role}): spawned entities grew by {entity_growth} over 60 frames \
         (start={start:?}, end={end:?})"
    );
    assert!(
        effect_growth <= MAX_STEADY_EFFECT_MATERIALS,
        "{game:?} ({role}): EffectMaterials grew by {effect_growth} over 60 frames \
         (start={start:?}, end={end:?})"
    );
}

fn assert_no_cross_round_leak(game: Minigame, role: &str, r1: LeakSnapshot, r2: LeakSnapshot) {
    assert!(
        r2.entities <= r1.entities,
        "{game:?} ({role}): entity leak across rounds (lobby_r1={r1:?}, lobby_r2={r2:?})"
    );
    assert!(
        r2.meshes <= r1.meshes,
        "{game:?} ({role}): mesh asset leak across rounds (lobby_r1={r1:?}, lobby_r2={r2:?})"
    );
    assert!(
        r2.uncached_materials <= r1.uncached_materials,
        "{game:?} ({role}): uncached StandardMaterial leak across rounds \
         (lobby_r1={r1:?}, lobby_r2={r2:?})"
    );
}

#[test]
fn visual_minigames_stay_steady_and_clean_up_across_rounds() {
    let (mut host, mut client) = connected_visual_pair();

    for game in Minigame::ALL {
        if !has_3d_visuals(game) {
            continue;
        }

        // Round 1: warm up one-time asset caches and settle initial spawns.
        host.start_minigame(game);
        update_until(&mut [&mut host, &mut client], |apps| {
            apps.iter()
                .all(|app| app.phase() == Some(SessionPhase::Playing(game)))
        });
        step_both(&mut host, &mut client, 40);

        ReturnToLobby.apply(host.0.world_mut());
        update_until(&mut [&mut host, &mut client], |apps| {
            apps.iter()
                .all(|app| app.phase() == Some(SessionPhase::Lobby))
        });
        step_both(&mut host, &mut client, 15);
        let host_r1 = LeakSnapshot::take(&host);
        let client_r1 = LeakSnapshot::take(&client);

        // Round 2: check steady-state growth during play, then strict teardown back in lobby.
        host.start_minigame(game);
        update_until(&mut [&mut host, &mut client], |apps| {
            apps.iter()
                .all(|app| app.phase() == Some(SessionPhase::Playing(game)))
        });
        step_both(&mut host, &mut client, 20);
        let host_start = LeakSnapshot::take(&host);
        let client_start = LeakSnapshot::take(&client);

        step_both(&mut host, &mut client, 60);
        assert_eq!(
            host.phase(),
            Some(SessionPhase::Playing(game)),
            "{game:?} (host): ended before steady-state window completed"
        );
        assert_eq!(
            client.phase(),
            Some(SessionPhase::Playing(game)),
            "{game:?} (client): ended before steady-state window completed"
        );
        let host_end = LeakSnapshot::take(&host);
        let client_end = LeakSnapshot::take(&client);

        assert_steady_growth(game, "host", host_start, host_end);
        assert_steady_growth(game, "client", client_start, client_end);

        ReturnToLobby.apply(host.0.world_mut());
        update_until(&mut [&mut host, &mut client], |apps| {
            apps.iter()
                .all(|app| app.phase() == Some(SessionPhase::Lobby))
        });
        step_both(&mut host, &mut client, 15);
        let host_r2 = LeakSnapshot::take(&host);
        let client_r2 = LeakSnapshot::take(&client);

        assert_no_cross_round_leak(game, "host", host_r1, host_r2);
        assert_no_cross_round_leak(game, "client", client_r1, client_r2);
    }
}

#[test]
fn mimic_cleans_up_entities_across_rounds() {
    let (mut host, mut client, _) = connected_pair();
    update_until(&mut [&mut host, &mut client], |apps| {
        apps.iter_mut().all(|app| app.players() == 2)
            && apps
                .iter()
                .all(|app| app.phase() == Some(SessionPhase::Lobby))
    });

    // Round 1
    host.start_minigame(Minigame::Mimic);
    update_until(&mut [&mut host, &mut client], |apps| {
        apps.iter()
            .all(|app| app.phase() == Some(SessionPhase::Playing(Minigame::Mimic)))
    });
    step_both(&mut host, &mut client, 20);
    ReturnToLobby.apply(host.0.world_mut());
    update_until(&mut [&mut host, &mut client], |apps| {
        apps.iter()
            .all(|app| app.phase() == Some(SessionPhase::Lobby))
    });
    step_both(&mut host, &mut client, 10);
    let host_r1 = host.0.world().entities().count_spawned();
    let client_r1 = client.0.world().entities().count_spawned();

    // Round 2
    host.start_minigame(Minigame::Mimic);
    update_until(&mut [&mut host, &mut client], |apps| {
        apps.iter()
            .all(|app| app.phase() == Some(SessionPhase::Playing(Minigame::Mimic)))
    });
    step_both(&mut host, &mut client, 20);
    ReturnToLobby.apply(host.0.world_mut());
    update_until(&mut [&mut host, &mut client], |apps| {
        apps.iter()
            .all(|app| app.phase() == Some(SessionPhase::Lobby))
    });
    step_both(&mut host, &mut client, 10);
    let host_r2 = host.0.world().entities().count_spawned();
    let client_r2 = client.0.world().entities().count_spawned();

    assert!(
        host_r2 <= host_r1,
        "Mimic (host): entity leak across rounds (r1={host_r1}, r2={host_r2})"
    );
    assert!(
        client_r2 <= client_r1,
        "Mimic (client): entity leak across rounds (r1={client_r1}, r2={client_r2})"
    );
}

#[test]
fn board_visuals_stay_steady_and_clean_up_across_rounds() {
    let (mut host, mut client) = connected_visual_pair();
    host.0.world_mut().insert_resource(BoardRules {
        plan_timeout: Duration::from_secs(60),
        ..default()
    });

    // Round 1: warm up one-time board sound handles and settle initial spawns.
    StartParty.apply(host.0.world_mut());
    update_until(&mut [&mut host, &mut client], |apps| {
        apps.iter()
            .all(|app| app.phase() == Some(SessionPhase::Board))
    });
    step_both(&mut host, &mut client, 30);

    ReturnToLobby.apply(host.0.world_mut());
    update_until(&mut [&mut host, &mut client], |apps| {
        apps.iter()
            .all(|app| app.phase() == Some(SessionPhase::Lobby))
    });
    step_both(&mut host, &mut client, 15);
    let host_r1 = LeakSnapshot::take(&host);
    let client_r1 = LeakSnapshot::take(&client);

    // Round 2: check steady-state growth on the board, then strict teardown back in lobby.
    StartParty.apply(host.0.world_mut());
    update_until(&mut [&mut host, &mut client], |apps| {
        apps.iter()
            .all(|app| app.phase() == Some(SessionPhase::Board))
    });
    step_both(&mut host, &mut client, 20);
    let host_start = LeakSnapshot::take(&host);
    let client_start = LeakSnapshot::take(&client);

    step_both(&mut host, &mut client, 60);
    assert_eq!(host.phase(), Some(SessionPhase::Board));
    assert_eq!(client.phase(), Some(SessionPhase::Board));
    let host_end = LeakSnapshot::take(&host);
    let client_end = LeakSnapshot::take(&client);

    for (role, start, end) in [
        ("host", host_start, host_end),
        ("client", client_start, client_end),
    ] {
        assert!(
            end.uncached_materials
                .saturating_sub(start.uncached_materials)
                <= MAX_STEADY_UNCACHED_MATERIALS,
            "Board ({role}): uncached material growth (start={start:?}, end={end:?})"
        );
        assert!(
            end.meshes.saturating_sub(start.meshes) <= MAX_STEADY_MESHES,
            "Board ({role}): mesh growth (start={start:?}, end={end:?})"
        );
        assert!(
            end.lasting_entities()
                .saturating_sub(start.lasting_entities())
                <= MAX_STEADY_ENTITIES,
            "Board ({role}): entity growth (start={start:?}, end={end:?})"
        );
    }

    ReturnToLobby.apply(host.0.world_mut());
    update_until(&mut [&mut host, &mut client], |apps| {
        apps.iter()
            .all(|app| app.phase() == Some(SessionPhase::Lobby))
    });
    step_both(&mut host, &mut client, 15);
    let host_r2 = LeakSnapshot::take(&host);
    let client_r2 = LeakSnapshot::take(&client);

    for (role, r1, r2) in [("host", host_r1, host_r2), ("client", client_r1, client_r2)] {
        assert!(
            r2.entities <= r1.entities,
            "Board ({role}): entity leak across rounds (r1={r1:?}, r2={r2:?})"
        );
        assert!(
            r2.meshes <= r1.meshes,
            "Board ({role}): mesh leak across rounds (r1={r1:?}, r2={r2:?})"
        );
        assert!(
            r2.uncached_materials <= r1.uncached_materials,
            "Board ({role}): material leak across rounds (r1={r1:?}, r2={r2:?})"
        );
    }
}
