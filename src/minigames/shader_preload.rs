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
use std::time::Duration;

use bevy::ecs::system::SystemId;
use bevy::prelude::*;

use super::Minigame;
use crate::display::DisplaySettings;
use crate::party::Party;
use crate::session::SessionPhase;

/// How long a preload is drawn. Its models have to load, and with
/// [`DisplaySettings::high_quality`] a few frames pass before its camera draws. Shaders that aren't
/// ready by then are still made after it's gone.
const DRAWN_FOR: Duration = Duration::from_secs(1);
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
struct Preloads {
    scenes: HashMap<Minigame, SystemId<In<Entity>>>,
    done: HashSet<Wanted>,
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
    left: Timer,
}

/// Draws what minigames [asked for](PreloadShaders::preload_shaders) before they start.
pub(super) struct ShaderPreloadPlugin;

impl Plugin for ShaderPreloadPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Preloads>();
        app.add_systems(
            Update,
            preload_next_minigame.run_if(resource_exists::<State<SessionPhase>>),
        );
    }
}

/// The minigame that starts after this screen, once that's known.
fn next_minigame(phase: SessionPhase, party: Option<&Party>) -> Option<Minigame> {
    match phase {
        SessionPhase::Setup(game) => Some(game),
        SessionPhase::NextRound => party?.next,
        _ => None,
    }
}

fn preload_next_minigame(
    phase: Res<State<SessionPhase>>,
    party: Option<Single<&Party>>,
    display: Option<Res<DisplaySettings>>,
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
        let finished = preload
            .left
            .tick(time.delta().min(LONGEST_FRAME))
            .is_finished();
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
                    left: Timer::new(DRAWN_FOR, TimerMode::Once),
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
    use std::time::Duration;

    use bevy::prelude::*;
    use bevy::state::app::StatesPlugin;
    use bevy::time::TimeUpdateStrategy;

    use super::{DRAWN_FOR, PreloadShaders, ShaderPreloadPlugin, next_minigame};
    use crate::app_state::AppState;
    use crate::display::DisplaySettings;
    use crate::minigames::Minigame;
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

    #[test]
    fn minigames_that_ask_for_nothing_get_nothing() {
        let mut app = app();
        enter(&mut app, SessionPhase::Setup(Minigame::Mimic));
        update_for(&mut app, DRAWN_FOR);
        assert_eq!(drawn(&mut app), 0);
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
