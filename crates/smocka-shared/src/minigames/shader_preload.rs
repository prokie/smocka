//! Makes a minigame's shaders while players wait on the screen before it.
//!
//! Each combination of material, mesh and camera settings needs shaders of its own. Bevy makes them
//! one at a time the first time something is drawn with them, and draws without it until then: half
//! a second to over a second in which a 3D minigame appears bit by bit. Once made, they're kept until
//! the game is closed.
//!
//! So a minigame can say what it draws, with [`PreloadShaders::preload_shaders`]. It's drawn once by
//! a [`PreloadCamera`](crate::camera::PreloadCamera), for nobody to see, on the setup screen or a
//! party's next-round screen.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use bevy::ecs::system::SystemId;
use bevy::prelude::*;
use bevy::render::render_resource::PipelineCache;
use bevy::render::{Render, RenderApp, RenderSystems};

use super::Minigame;
use super::asset_preload::PreloadedAssets;
use crate::display::DisplaySettings;
use crate::party::Party;
use crate::session::SessionPhase;

/// How long a preload is drawn at least, once its models have loaded. With
/// [`DisplaySettings::high_quality`] a few frames pass before its camera draws.
const DRAWN_FOR: Duration = Duration::from_secs(1);
/// How long it's drawn at most, if its shaders still aren't made. They are after it's gone too.
const DRAWN_FOR_AT_MOST: Duration = Duration::from_secs(5);
/// The most a frame counts for, so that one that takes long doesn't end it before it's drawn.
const LONGEST_FRAME: Duration = Duration::from_millis(50);

/// Adds [`preload_shaders`](Self::preload_shaders) to [`App`].
pub trait PreloadShaders {
    /// Before `game` starts, have `scene` spawn one of each kind of thing it draws, and a
    /// [`preload_camera_3d`](crate::camera::preload_camera_3d) that sees them, as children of the
    /// entity it's given.
    ///
    /// Only what `scene` draws the way the minigame does helps, so it should use the same materials,
    /// and the same [`NotShadowCaster`](bevy::light::NotShadowCaster)s.
    fn preload_shaders<M>(
        &mut self,
        game: Minigame,
        scene: impl IntoSystem<In<Entity>, (), M> + 'static,
    ) -> &mut Self;
}

impl PreloadShaders for App {
    fn preload_shaders<M>(
        &mut self,
        game: Minigame,
        scene: impl IntoSystem<In<Entity>, (), M> + 'static,
    ) -> &mut Self {
        let scene = self.register_system(scene);
        let mut preloads = self.world_mut().get_resource_or_init::<Preloads>();
        preloads.scenes.insert(game, scene);
        self
    }
}

/// What to preload, and what already has been.
#[derive(Resource, Default)]
pub struct Preloads {
    scenes: HashMap<Minigame, SystemId<In<Entity>>>,
    done: HashSet<Wanted>,
}

impl Preloads {
    /// Whether the shaders `game` asked for with these settings are made. One that didn't ask for
    /// any has none to wait for.
    pub fn is_done(&self, game: Minigame, display: DisplaySettings) -> bool {
        !self.scenes.contains_key(&game) || self.done.contains(&Wanted::new(game, display))
    }
}

/// How many shaders are still being made, for anything that's drawn. Counted in the render world,
/// and read in the main one.
#[derive(Resource, Default, Clone)]
pub struct WaitingShaders(Arc<AtomicUsize>);

impl WaitingShaders {
    /// Whether everything drawn so far has its shaders.
    pub fn is_idle(&self) -> bool {
        self.0.load(Ordering::Relaxed) == 0
    }
}

fn count_shaders(cache: Res<PipelineCache>, waiting: Res<WaitingShaders>) {
    waiting
        .0
        .store(cache.waiting_pipelines().count(), Ordering::Relaxed);
}

/// A minigame, and the settings that change which shaders it needs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct Wanted {
    game: Minigame,
    shadows: bool,
    glow: bool,
    high_quality: bool,
}

impl Wanted {
    fn new(game: Minigame, display: DisplaySettings) -> Self {
        Self {
            game,
            shadows: display.shadows,
            glow: display.glow,
            high_quality: display.high_quality,
        }
    }
}

/// The parent of everything in the preload being drawn.
#[derive(Component)]
struct Preload {
    wanted: Wanted,
    drawn: Duration,
}

/// Draws what minigames [asked for](PreloadShaders::preload_shaders) before they start.
pub struct ShaderPreloadPlugin;

impl Plugin for ShaderPreloadPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Preloads>();
        let waiting = WaitingShaders::default();
        app.insert_resource(waiting.clone());
        // There is none without a window, as in tests.
        if let Some(render_app) = app.get_sub_app_mut(RenderApp) {
            render_app.insert_resource(waiting);
            render_app.add_systems(Render, count_shaders.in_set(RenderSystems::Cleanup));
        }
        app.add_systems(
            Update,
            preload_next_minigame.run_if(resource_exists::<State<SessionPhase>>),
        );
    }
}

/// The minigame that starts after this screen, once that's known.
pub(super) fn next_minigame(phase: SessionPhase, party: Option<&Party>) -> Option<Minigame> {
    match phase {
        SessionPhase::Setup(game) => Some(game),
        SessionPhase::NextRound => party?.next,
        _ => None,
    }
}

#[allow(clippy::too_many_arguments)]
fn preload_next_minigame(
    phase: Res<State<SessionPhase>>,
    party: Option<Single<&Party>>,
    display: Option<Res<DisplaySettings>>,
    assets: Option<Res<PreloadedAssets>>,
    waiting: Res<WaitingShaders>,
    time: Res<Time<Real>>,
    mut preloads: ResMut<Preloads>,
    mut drawn: Query<(Entity, &mut Preload)>,
    mut commands: Commands,
) {
    let phase = *phase.get();
    let display = display.map(|display| *display).unwrap_or_default();
    let wanted = next_minigame(phase, party.as_deref().copied())
        .map(|game| Wanted::new(game, display))
        .filter(|wanted| !preloads.done.contains(wanted));

    let mut drawing = false;
    for (root, mut preload) in &mut drawn {
        // Without its models, it's not all drawn yet.
        if assets
            .as_ref()
            .is_none_or(|assets| assets.is_done(preload.wanted.game))
        {
            preload.drawn += time.delta().min(LONGEST_FRAME);
        }
        let finished =
            preload.drawn >= DRAWN_FOR && (waiting.is_idle() || preload.drawn >= DRAWN_FOR_AT_MOST);
        if finished {
            debug!("Preloaded the shaders for {:?}", preload.wanted);
            preloads.done.insert(preload.wanted);
        }
        // The settings can be changed meanwhile.
        if finished || Some(preload.wanted) != wanted {
            commands.entity(root).despawn();
        } else {
            drawing = true;
        }
    }
    if let Some(wanted) = wanted
        && !drawing
        && !preloads.done.contains(&wanted)
        && let Some(&scene) = preloads.scenes.get(&wanted.game)
    {
        let root = commands
            .spawn((
                Preload {
                    wanted,
                    drawn: Duration::ZERO,
                },
                Transform::default(),
                Visibility::default(),
                DespawnOnExit(phase),
            ))
            .id();
        commands.run_system_with(scene, root);
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::Ordering;
    use std::time::Duration;

    use bevy::prelude::*;
    use bevy::state::app::StatesPlugin;
    use bevy::time::TimeUpdateStrategy;

    use super::{
        DRAWN_FOR, DRAWN_FOR_AT_MOST, PreloadShaders, Preloads, ShaderPreloadPlugin,
        WaitingShaders, next_minigame,
    };
    use crate::app_state::AppState;
    use crate::display::DisplaySettings;
    use crate::minigames::Minigame;
    use crate::minigames::asset_preload::PreloadedAssets;
    use crate::party::Party;
    use crate::session::SessionPhase;

    /// Something in the preload of a minigame.
    #[derive(Component)]
    struct Drawn;

    /// How many preloads were started.
    #[derive(Resource, Default)]
    struct Started(usize);

    fn app() -> App {
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, StatesPlugin));
        app.insert_resource(TimeUpdateStrategy::ManualDuration(Duration::from_millis(
            20,
        )));
        app.insert_state(AppState::InSession);
        app.add_sub_state::<SessionPhase>();
        app.init_resource::<DisplaySettings>();
        app.init_resource::<Started>();
        app.add_plugins(ShaderPreloadPlugin);
        app.preload_shaders(
            Minigame::Skiing,
            |In(root): In<Entity>, mut started: ResMut<Started>, mut commands: Commands| {
                started.0 += 1;
                commands.spawn((Drawn, ChildOf(root)));
            },
        );
        app.update();
        app
    }

    fn enter(app: &mut App, phase: SessionPhase) {
        app.world_mut()
            .resource_mut::<NextState<SessionPhase>>()
            .set(phase);
        app.update();
    }

    fn update_for(app: &mut App, duration: Duration) {
        for _ in 0..duration.as_millis() / 20 {
            app.update();
        }
    }

    fn drawn(app: &mut App) -> usize {
        let world = app.world_mut();
        world.query::<&Drawn>().iter(world).len()
    }

    fn started(app: &App) -> usize {
        app.world().resource::<Started>().0
    }

    #[test]
    fn a_minigame_is_preloaded_once_on_the_screen_before_it() {
        let mut app = app();
        assert_eq!(drawn(&mut app), 0, "in the lobby");
        enter(&mut app, SessionPhase::Setup(Minigame::Skiing));
        assert_eq!(drawn(&mut app), 1);
        update_for(&mut app, DRAWN_FOR / 2);
        assert_eq!(drawn(&mut app), 1, "it takes a while");
        update_for(&mut app, DRAWN_FOR);
        assert_eq!(drawn(&mut app), 0, "it's no longer needed");

        enter(&mut app, SessionPhase::Lobby);
        enter(&mut app, SessionPhase::Setup(Minigame::Skiing));
        update_for(&mut app, DRAWN_FOR / 2);
        assert_eq!(drawn(&mut app), 0, "the shaders are kept");
        assert_eq!(started(&app), 1);
    }

    #[test]
    fn other_settings_need_other_shaders() {
        let mut app = app();
        enter(&mut app, SessionPhase::Setup(Minigame::Skiing));
        app.world_mut()
            .resource_mut::<DisplaySettings>()
            .high_quality = true;
        update_for(&mut app, DRAWN_FOR / 4);
        assert_eq!(
            (drawn(&mut app), started(&app)),
            (1, 2),
            "changed meanwhile"
        );
        update_for(&mut app, DRAWN_FOR);
        assert_eq!(drawn(&mut app), 0);

        app.world_mut().resource_mut::<DisplaySettings>().show_fps ^= true;
        update_for(&mut app, DRAWN_FOR / 4);
        assert_eq!(started(&app), 2, "that one makes no difference");
    }

    #[test]
    fn it_goes_when_the_minigame_starts_early() {
        let mut app = app();
        enter(&mut app, SessionPhase::Setup(Minigame::Skiing));
        assert_eq!(drawn(&mut app), 1);
        enter(&mut app, SessionPhase::Playing(Minigame::Skiing));
        assert_eq!(drawn(&mut app), 0);
        assert_eq!(started(&app), 1);
    }

    fn is_done(app: &App, game: Minigame) -> bool {
        let display = *app.world().resource::<DisplaySettings>();
        app.world().resource::<Preloads>().is_done(game, display)
    }

    #[test]
    fn it_is_drawn_until_its_shaders_are_made_but_not_forever() {
        let mut app = app();
        let waiting = app.world().resource::<WaitingShaders>().clone();
        waiting.0.store(3, Ordering::Relaxed);
        enter(&mut app, SessionPhase::Setup(Minigame::Skiing));
        update_for(&mut app, DRAWN_FOR * 2);
        assert!(!is_done(&app, Minigame::Skiing), "three are still missing");
        waiting.0.store(0, Ordering::Relaxed);
        app.update();
        assert!(is_done(&app, Minigame::Skiing));

        waiting.0.store(1, Ordering::Relaxed);
        app.world_mut()
            .resource_mut::<DisplaySettings>()
            .high_quality = true;
        update_for(&mut app, DRAWN_FOR_AT_MOST / 2);
        assert!(!is_done(&app, Minigame::Skiing));
        update_for(&mut app, DRAWN_FOR_AT_MOST);
        assert!(is_done(&app, Minigame::Skiing), "one never comes");
    }

    #[test]
    fn it_waits_for_the_models_before_it_counts_as_drawn() {
        let mut app = app();
        // Nothing fills this in without the plugin that loads them.
        app.init_resource::<PreloadedAssets>();
        enter(&mut app, SessionPhase::Setup(Minigame::Skiing));
        update_for(&mut app, DRAWN_FOR_AT_MOST * 2);
        assert_eq!(drawn(&mut app), 1);
        assert!(!is_done(&app, Minigame::Skiing));
    }

    #[test]
    fn minigames_that_ask_for_nothing_get_nothing() {
        let mut app = app();
        enter(&mut app, SessionPhase::Setup(Minigame::Mimic));
        update_for(&mut app, DRAWN_FOR);
        assert_eq!(drawn(&mut app), 0);
        assert!(
            is_done(&app, Minigame::Mimic),
            "there's nothing to wait for"
        );
    }

    #[test]
    fn a_partys_next_minigame_is_known_once_its_picked() {
        let mut party = Party::new(3);
        let next = |party: &Party| next_minigame(SessionPhase::NextRound, Some(party));
        assert_eq!(next(&party), None);
        party.next = Some(Minigame::Skiing);
        assert_eq!(next(&party), Some(Minigame::Skiing));
        assert_eq!(next_minigame(SessionPhase::Board, Some(&party)), None);
        assert_eq!(next_minigame(SessionPhase::NextRound, None), None);
    }
}
