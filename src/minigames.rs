//! The minigames. Each one is a crate in `crates/minigames/`, with its own plugins, constants
//! (`config.rs`), a [`MinigameInfo`] called `INFO` (with the [`settings`] the host can
//! pick), and the [`SessionPhase`](crate::session::SessionPhase) it's played in, called `PHASE`.
//!
//! Shared code only knows them as [`Minigame`]s. Adding one takes a variant there (and in
//! [`Minigame::ALL`]), its crate in `Cargo.toml` and below, its `register` in [`register_all`], its
//! plugins in [`MinigamesPlugin`] and [`MinigameVisualsPlugin`], and its bots' brain in
//! [`BrainPlugin`](crate::bots::BrainPlugin).

pub use smocka_blend_in as blend_in;
pub use smocka_curvefever as curvefever;
pub use smocka_dodge as dodge;
pub use smocka_icefall as icefall;
pub use smocka_melee as melee;
pub use smocka_mimic as mimic;
pub use smocka_minigolf as minigolf;
pub use smocka_obstacle_course as obstacle_course;
pub use smocka_pong_royale as pong_royale;
pub use smocka_racing as racing;
pub use smocka_shooter3d as shooter3d;
pub use smocka_shootout as shootout;
pub use smocka_skiing as skiing;
pub use smocka_sumo as sumo;
pub use smocka_two_player_pong as two_player_pong;

pub use smocka_shared::minigames::*;

use bevy::prelude::*;

/// Registers every minigame, for [`Minigame::info`] and [`Minigame::thumbnail`]. Must run before
/// any plugin is added, as some read them while they're built. Safe to repeat.
pub fn register_all() {
    two_player_pong::register();
    racing::register();
    shootout::register();
    pong_royale::register();
    sumo::register();
    mimic::register();
    curvefever::register();
    shooter3d::register();
    dodge::register();
    skiing::register();
    melee::register();
    minigolf::register();
    obstacle_course::register();
    blend_in::register();
    icefall::register();
}

/// Replicated types must be registered in the same order on every peer: keep the plugin order.
pub struct MinigamesPlugin;

impl Plugin for MinigamesPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            settings::SettingsPlugin,
            countdown::CountdownPlugin,
            pong_paddle::PongPaddlePlugin,
            paddle_skin::PaddleSkinPlugin,
        ));
        app.add_plugins((
            two_player_pong::TwoPlayerPongPlugin,
            racing::RacingPlugin,
            shootout::ShootoutPlugin,
            pong_royale::PongRoyalePlugin,
            sumo::SumoPlugin,
            mimic::MimicPlugin,
            curvefever::CurveFeverPlugin,
            shooter3d::Shooter3dPlugin,
            dodge::DodgePlugin,
            skiing::SkiingPlugin,
            melee::MeleePlugin,
            minigolf::MinigolfPlugin,
            obstacle_course::ObstacleCoursePlugin,
            blend_in::BlendInPlugin,
            icefall::IcefallPlugin,
        ));
    }
}

/// Local-only visuals and sounds. Separate from [`MinigamesPlugin`] so tests can run headless.
pub struct MinigameVisualsPlugin;

impl Plugin for MinigameVisualsPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<effect_materials::EffectMaterials>();
        // What they share.
        app.add_plugins((
            sounds::MinigameSoundsPlugin,
            impact::ImpactPlugin,
            lighting::LightingPlugin,
            surroundings::SurroundingsPlugin,
            surface_grain::SurfaceGrainPlugin,
            water::WaterPlugin,
            wind_sway::WindSwayPlugin,
            world_bar::WorldBarPlugin,
            gltf_models::GltfModelsPlugin,
            runner_figure::RunnerFigurePlugin,
            tabletop::TabletopPlugin,
            bursts::BurstsPlugin,
            paddle_model::PaddleModelPlugin,
            countdown::CountdownVisualsPlugin,
            asset_preload::AssetPreloadPlugin,
        ));
        app.add_plugins((
            shader_preload::ShaderPreloadPlugin,
            outline::OutlinePlugin,
            sky::SkyPlugin,
            tumble::TumblePlugin,
        ));
        app.add_plugins((
            two_player_pong::PongVisualsPlugin,
            racing::RacingVisualsPlugin,
            shootout::ShootoutVisualsPlugin,
            pong_royale::RoyaleVisualsPlugin,
            sumo::SumoVisualsPlugin,
            mimic::MimicVisualsPlugin,
            curvefever::CurveFeverVisualsPlugin,
            shooter3d::Shooter3dVisualsPlugin,
            dodge::DodgeVisualsPlugin,
            skiing::SkiingVisualsPlugin,
            melee::MeleeVisualsPlugin,
            minigolf::MinigolfVisualsPlugin,
            obstacle_course::ObstacleCourseVisualsPlugin,
            blend_in::BlendInVisualsPlugin,
            icefall::IcefallVisualsPlugin,
        ));
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::racing::TRACK_SETTING;
    use super::racing::track::TrackId;

    #[test]
    fn every_minigame_has_non_empty_summary_and_controls_hint() {
        register_all();
        for game in super::Minigame::ALL {
            let info = game.info();
            assert!(!info.summary.trim().is_empty(), "{game:?} summary");
            assert!(
                !info.controls_hint.trim().is_empty(),
                "{game:?} controls_hint"
            );
        }
    }

    #[test]
    fn every_minigame_with_a_countdown_says_what_to_do_in_a_few_words() {
        register_all();
        for game in Minigame::ALL {
            let goal = game.info().goal;
            if game == Minigame::Mimic {
                assert_eq!(goal, "", "Mimic has no countdown to show it in");
                continue;
            }
            assert!((2..=4).contains(&goal.split(' ').count()), "{goal}");
            assert!(goal.ends_with('!'), "{goal}");
            assert_eq!(goal, goal.to_uppercase());
        }
    }

    use super::settings::SettingValues;
    use super::shootout::ARENA_SETTING;
    use super::shootout::arena::ArenaId;
    use super::{
        Minigame, blend_in, curvefever, dodge, icefall, melee, mimic, minigolf, obstacle_course,
        pong_royale, racing, register_all, shooter3d, shootout, skiing, sumo, two_player_pong,
    };
    use crate::session::SessionPhase;

    #[test]
    fn racings_tile_shows_the_picked_track() {
        register_all();
        let mut settings = SettingValues::default();
        assert_eq!(
            Minigame::Racing.thumbnail(&settings),
            Minigame::Racing.info().thumbnail
        );
        for track in TrackId::ALL {
            settings.set(TRACK_SETTING, track as u32);
            assert_eq!(
                Minigame::Racing.thumbnail(&settings),
                track.layout().thumbnail
            );
        }
        // Other minigames' tiles don't change with racing's track.
        assert_eq!(
            Minigame::Shootout.thumbnail(&settings),
            Minigame::Shootout.info().thumbnail
        );
    }

    #[test]
    fn shootouts_tile_shows_the_picked_arena() {
        register_all();
        let mut settings = SettingValues::default();
        assert_eq!(
            Minigame::Shootout.thumbnail(&settings),
            Minigame::Shootout.info().thumbnail
        );
        for arena in ArenaId::ALL {
            settings.set(ARENA_SETTING, arena as u32);
            assert_eq!(
                Minigame::Shootout.thumbnail(&settings),
                arena.layout().thumbnail
            );
        }
        // Other minigames' tiles don't change with shootout's arena.
        assert_eq!(
            Minigame::Racing.thumbnail(&settings),
            Minigame::Racing.info().thumbnail
        );
    }

    #[test]
    fn shooter3ds_tile_shows_the_picked_arena() {
        register_all();
        let mut settings = SettingValues::default();
        assert_eq!(
            Minigame::Shooter3d.thumbnail(&settings),
            Minigame::Shooter3d.info().thumbnail
        );
        for arena in shooter3d::arena::ArenaId::ALL {
            settings.set(shooter3d::ARENA_SETTING, arena as u32);
            assert_eq!(
                Minigame::Shooter3d.thumbnail(&settings),
                arena.layout().thumbnail
            );
        }
        // Shootout has its own arenas.
        assert_eq!(
            Minigame::Shootout.thumbnail(&settings),
            Minigame::Shootout.info().thumbnail
        );
    }

    #[test]
    fn melees_tile_shows_the_picked_arena() {
        register_all();
        let mut settings = SettingValues::default();
        assert_eq!(
            Minigame::Melee.thumbnail(&settings),
            Minigame::Melee.info().thumbnail
        );
        for arena in melee::arena::ArenaId::ALL {
            settings.set(melee::ARENA_SETTING, arena as u32);
            assert_eq!(
                Minigame::Melee.thumbnail(&settings),
                arena.layout().thumbnail
            );
        }
    }

    #[test]
    fn every_thumbnail_a_tile_can_show_exists() {
        register_all();
        let assets = Path::new(env!("CARGO_MANIFEST_DIR")).join("assets");
        let mut thumbnails: Vec<&str> = Minigame::ALL
            .iter()
            .map(|game| game.info().thumbnail)
            .collect();
        thumbnails.extend(TrackId::ALL.map(|track| track.layout().thumbnail));
        thumbnails.extend(ArenaId::ALL.map(|arena| arena.layout().thumbnail));
        thumbnails.extend(shooter3d::arena::ArenaId::ALL.map(|arena| arena.layout().thumbnail));
        thumbnails.extend(melee::arena::ArenaId::ALL.map(|arena| arena.layout().thumbnail));
        for thumbnail in thumbnails {
            assert!(assets.join(thumbnail).is_file(), "{thumbnail} is missing");
        }
    }

    #[test]
    fn every_minigame_module_registers_its_own_info() {
        register_all();
        assert_eq!(Minigame::TwoPlayerPong.info(), two_player_pong::INFO);
        assert_eq!(Minigame::Racing.info(), racing::INFO);
        assert_eq!(Minigame::Shootout.info(), shootout::INFO);
        assert_eq!(Minigame::PongRoyale.info(), pong_royale::INFO);
        assert_eq!(Minigame::Sumo.info(), sumo::INFO);
        assert_eq!(Minigame::Mimic.info(), mimic::INFO);
        assert_eq!(Minigame::CurveFever.info(), curvefever::INFO);
        assert_eq!(Minigame::Shooter3d.info(), shooter3d::INFO);
        assert_eq!(Minigame::Dodge.info(), dodge::INFO);
        assert_eq!(Minigame::Skiing.info(), skiing::INFO);
        assert_eq!(Minigame::Melee.info(), melee::INFO);
        assert_eq!(Minigame::Minigolf.info(), minigolf::INFO);
        assert_eq!(Minigame::ObstacleCourse.info(), obstacle_course::INFO);
        assert_eq!(Minigame::BlendIn.info(), blend_in::INFO);
        assert_eq!(Minigame::IcefallKeep.info(), icefall::INFO);
    }

    #[test]
    fn every_minigame_module_has_its_own_phase() {
        assert_eq!(
            two_player_pong::PHASE,
            SessionPhase::Playing(Minigame::TwoPlayerPong)
        );
        assert_eq!(racing::PHASE, SessionPhase::Playing(Minigame::Racing));
        assert_eq!(shootout::PHASE, SessionPhase::Playing(Minigame::Shootout));
        assert_eq!(
            pong_royale::PHASE,
            SessionPhase::Playing(Minigame::PongRoyale)
        );
        assert_eq!(sumo::PHASE, SessionPhase::Playing(Minigame::Sumo));
        assert_eq!(mimic::PHASE, SessionPhase::Playing(Minigame::Mimic));
        assert_eq!(
            curvefever::PHASE,
            SessionPhase::Playing(Minigame::CurveFever)
        );
        assert_eq!(shooter3d::PHASE, SessionPhase::Playing(Minigame::Shooter3d));
        assert_eq!(dodge::PHASE, SessionPhase::Playing(Minigame::Dodge));
        assert_eq!(skiing::PHASE, SessionPhase::Playing(Minigame::Skiing));
        assert_eq!(melee::PHASE, SessionPhase::Playing(Minigame::Melee));
        assert_eq!(minigolf::PHASE, SessionPhase::Playing(Minigame::Minigolf));
        assert_eq!(
            obstacle_course::PHASE,
            SessionPhase::Playing(Minigame::ObstacleCourse)
        );
        assert_eq!(blend_in::PHASE, SessionPhase::Playing(Minigame::BlendIn));
        assert_eq!(icefall::PHASE, SessionPhase::Playing(Minigame::IcefallKeep));
    }

    #[test]
    fn every_minigame_seats_at_least_its_minimum() {
        register_all();
        for game in Minigame::ALL {
            let info = game.info();
            assert!(info.min_players >= 2, "{game:?}");
            assert!(info.max_players >= info.min_players, "{game:?}");
        }
    }

    #[test]
    fn every_minigame_has_its_own_name() {
        register_all();
        for (i, a) in Minigame::ALL.iter().enumerate() {
            for b in &Minigame::ALL[i + 1..] {
                assert_ne!(a.info().name, b.info().name, "{a:?} and {b:?}");
            }
        }
    }
}
