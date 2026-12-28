//! The minigames. Each one lives in its own folder, with its own plugins, constants
//! (`config.rs`), a [`MinigameInfo`] called `INFO` (with the [`settings`] the host can
//! pick), and the [`SessionPhase`](crate::session::SessionPhase) it's played in, called `PHASE`.

pub(crate) mod bursts;
pub mod countdown;
pub mod curvefever;
pub mod dodge;
mod effect_materials;
pub use bursts::BurstEffect;
pub use effect_materials::EffectMaterials;
pub(crate) mod gltf_models;
pub mod impact;
pub(crate) mod lighting;
pub mod melee;
pub mod mimic;
pub mod minigolf;
mod mipmaps;
pub(crate) mod model;
pub mod obstacle_course;
pub mod outcome;
pub mod outline;
mod paddle_model;
pub mod paddle_skin;
pub mod pong_paddle;
pub mod pong_royale;
pub mod racing;
pub mod settings;
pub mod shader_preload;
pub mod shooter3d;
pub mod shootout;
pub mod skiing;
pub mod smoothing;
pub mod sounds;
pub mod sumo;
pub mod surface_grain;
pub(crate) mod surroundings;
mod tabletop;
pub mod teams;
pub mod two_player_pong;
pub mod util;
pub mod water;
pub mod wind_sway;
pub mod world_bar;

use bevy::prelude::*;
use lightyear::prelude::Controlled;
use lightyear::prelude::input::native::InputMarker;
use serde::{Deserialize, Serialize};

use crate::controls::ControlInfo;

/// A minigame the host can start from the lobby. This is also how peers name it to each other.
///
/// It's played in [`SessionPhase::Playing`](crate::session::SessionPhase::Playing). Adding a
/// minigame takes a variant here (and in [`ALL`](Self::ALL)), its module's `INFO` in
/// [`info`](Self::info), and its plugins in [`MinigamesPlugin`] and [`MinigameVisualsPlugin`].
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Minigame {
    /// Two-player Pong: the two lowest-numbered players play, everyone else watches.
    TwoPlayerPong,
    /// A top-down race for every player.
    Racing,
    /// A top-down shootout for every player: the last one standing wins.
    Shootout,
    /// Pong for up to eight in a shrinking polygon arena: each knockout removes a side; last one
    /// standing wins.
    PongRoyale,
    /// Bumper cars on a shrinking round platform: the last car on it wins.
    Sumo,
    /// Everyone hears a sound and records themselves copying it: the closest copies score most.
    Mimic,
    /// Steer a glowing trail with random gaps and power-ups; survive crashes to score points.
    CurveFever,
    /// First-person 3D paint-ball arena with respawns: most knockouts wins.
    Shooter3d,
    /// Jump lasers and run from cannonballs and bombs in 3D: the last one standing wins.
    Dodge,
    /// A 3D downhill race through a forest, ahead of an avalanche: first to the bottom wins.
    Skiing,
    /// Third-person 3D medieval fighting arena with swords, axes, spears and shields.
    Melee,
    /// Simultaneous 3D adventure miniature golf across handcrafted courses: fewest strokes wins.
    Minigolf,
    /// Simultaneous 3D floating sky-parkour obstacle gauntlet: first across the finish line wins.
    ObstacleCourse,
}

/// What the session and the menus need to know about a minigame. Each minigame's module has one,
/// called `INFO`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MinigameInfo {
    /// The name shown to players, for example on the lobby's start buttons.
    pub name: &'static str,
    /// One-line objective shown in the lobby preview, setup screen, and next-round screen.
    pub summary: &'static str,
    /// Concise default controls summary shown on the setup and next-round screens.
    pub controls_hint: &'static str,
    /// The fewest players it can be started with.
    pub min_players: usize,
    /// The most players who can play it at once. With more in the session, the rest watch, or
    /// for a minigame that seats two, it's played as a
    /// [`Tournament`](crate::tournament::Tournament).
    pub max_players: usize,
    /// The picture on its tile in the lobby: a 16:9 image under `assets/`, made by
    /// `tools/make_art.py`. A minigame whose look depends on its settings shows another picture
    /// once they're known: see [`Minigame::thumbnail`].
    pub thumbnail: &'static str,
    /// What the host can pick before it's played, in the order its settings screen shows them.
    /// The minigame names each with a [`SettingId`](settings::SettingId) const.
    pub settings: &'static [settings::Setting],
    /// What players can bind controls to, in the order the Controls screen lists them. Each
    /// [`Verb`](crate::controls::Verb) at most once. Empty for a minigame played without
    /// controls, such as [`Mimic`](Minigame::Mimic).
    pub controls: &'static [ControlInfo],
}

impl Minigame {
    /// Every minigame, in the order the lobby offers them.
    pub const ALL: [Minigame; 13] = [
        Minigame::TwoPlayerPong,
        Minigame::Racing,
        Minigame::Shootout,
        Minigame::PongRoyale,
        Minigame::Sumo,
        Minigame::Mimic,
        Minigame::CurveFever,
        Minigame::Shooter3d,
        Minigame::Dodge,
        Minigame::Skiing,
        Minigame::Melee,
        Minigame::Minigolf,
        Minigame::ObstacleCourse,
    ];

    /// What the session and the menus need to know about this minigame.
    pub const fn info(self) -> MinigameInfo {
        match self {
            Minigame::TwoPlayerPong => two_player_pong::INFO,
            Minigame::Racing => racing::INFO,
            Minigame::Shootout => shootout::INFO,
            Minigame::PongRoyale => pong_royale::INFO,
            Minigame::Sumo => sumo::INFO,
            Minigame::Mimic => mimic::INFO,
            Minigame::CurveFever => curvefever::INFO,
            Minigame::Shooter3d => shooter3d::INFO,
            Minigame::Dodge => dodge::INFO,
            Minigame::Skiing => skiing::INFO,
            Minigame::Melee => melee::INFO,
            Minigame::Minigolf => minigolf::INFO,
            Minigame::ObstacleCourse => obstacle_course::INFO,
        }
    }

    /// The picture on this minigame's lobby tile with `settings` picked, such as the picked
    /// track for racing or arena for the shooters. Otherwise its [`MinigameInfo::thumbnail`].
    pub fn thumbnail(self, settings: &settings::SettingValues) -> &'static str {
        match self {
            Minigame::Racing => racing::thumbnail(settings),
            Minigame::Shootout => shootout::thumbnail(settings),
            Minigame::Shooter3d => shooter3d::thumbnail(settings),
            Minigame::Melee => melee::thumbnail(settings),
            Minigame::TwoPlayerPong
            | Minigame::PongRoyale
            | Minigame::Sumo
            | Minigame::Mimic
            | Minigame::CurveFever
            | Minigame::Dodge
            | Minigame::Skiing
            | Minigame::Minigolf
            | Minigame::ObstacleCourse => self.info().thumbnail,
        }
    }
}

/// Gives [`InputMarker<I>`] to any [`Controlled`] entity that also has `M`, so Lightyear buffers
/// this peer's input for it.
///
/// `Controlled` is used on entities across the app (lobby players, paddles, cars, gunners), so
/// each minigame adds `mark_controlled::<ItsMarker, ItsInput>` as an observer to react only to its
/// own.
pub fn mark_controlled<M: Component, I: Default + Send + Sync + 'static>(
    trigger: On<Add<Controlled>>,
    entities: Query<(), With<M>>,
    mut commands: Commands,
) {
    if entities.contains(trigger.entity) {
        commands
            .entity(trigger.entity)
            .insert(InputMarker::<I>::default());
    }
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
            tabletop::TabletopPlugin,
            bursts::BurstsPlugin,
            paddle_model::PaddleModelPlugin,
            countdown::CountdownVisualsPlugin,
            shader_preload::ShaderPreloadPlugin,
        ));
        app.add_plugins(outline::OutlinePlugin);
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
        for game in super::Minigame::ALL {
            let info = game.info();
            assert!(!info.summary.trim().is_empty(), "{game:?} summary");
            assert!(
                !info.controls_hint.trim().is_empty(),
                "{game:?} controls_hint"
            );
        }
    }
    use super::settings::SettingValues;
    use super::shootout::ARENA_SETTING;
    use super::shootout::arena::ArenaId;
    use super::{
        Minigame, curvefever, dodge, melee, mimic, minigolf, obstacle_course, pong_royale, racing,
        shooter3d, shootout, skiing, sumo, two_player_pong,
    };
    use crate::session::SessionPhase;

    #[test]
    fn racings_tile_shows_the_picked_track() {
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
    }

    #[test]
    fn every_minigame_seats_at_least_its_minimum() {
        for game in Minigame::ALL {
            let info = game.info();
            assert!(info.min_players >= 2, "{game:?}");
            assert!(info.max_players >= info.min_players, "{game:?}");
        }
    }

    #[test]
    fn every_minigame_has_its_own_name() {
        for (i, a) in Minigame::ALL.iter().enumerate() {
            for b in &Minigame::ALL[i + 1..] {
                assert_ne!(a.info().name, b.info().name, "{a:?} and {b:?}");
            }
        }
    }

    #[test]
    fn mark_controlled_inserts_input_marker_only_for_matching_entities() {
        use bevy::prelude::*;
        use lightyear::prelude::Controlled;
        use lightyear::prelude::input::native::InputMarker;

        #[derive(Component)]
        struct Thing;
        #[derive(Component)]
        struct Other;
        #[derive(Default)]
        struct ThingInput;

        let mut world = World::new();
        world.add_observer(super::mark_controlled::<Thing, ThingInput>);

        let thing = world.spawn((Thing, Controlled)).id();
        let other = world.spawn((Other, Controlled)).id();
        assert!(world.get::<InputMarker<ThingInput>>(thing).is_some());
        assert!(world.get::<InputMarker<ThingInput>>(other).is_none());
    }
}
