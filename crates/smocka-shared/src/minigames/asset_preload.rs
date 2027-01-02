//! Loads a minigame's models and pictures while players wait on the screen before it.
//!
//! A minigame asks for its models as it starts. Without this they'd only be read from then on, and
//! appear bit by bit, which takes longest on a slow computer. Here all of them in its
//! [`assets`](super::MinigameInfo::assets) are loaded on the setup screen or a party's next-round
//! screen, and kept until the minigame is over, so that they're there when the minigame asks. (Its
//! sounds are loaded as the game starts.)
//!
//! [`PreloadStatus`] says whether all of that is done. A party's rounds wait for it: see
//! [`loading`](crate::party::loading).

use std::path::Path;

use bevy::asset::{RecursiveDependencyLoadState, UntypedHandle};
use bevy::ecs::system::SystemParam;
use bevy::gltf::Gltf;
use bevy::prelude::*;

use super::Minigame;
use super::gltf_models::asset_files;
use super::shader_preload::{Preloads, next_minigame};
use crate::app_state::AppState;
use crate::display::DisplaySettings;
use crate::party::Party;
use crate::session::SessionPhase;

/// What's loaded for the coming minigame, or the one being played. Only on peers that draw: others
/// have nothing to load.
#[derive(Resource, Default)]
pub struct PreloadedAssets(Option<Preloaded>);

/// The files of one minigame. They stay loaded for as long as this is kept.
struct Preloaded {
    game: Minigame,
    files: Vec<UntypedHandle>,
    /// Whether all of them are here, or failed to load.
    done: bool,
}

impl PreloadedAssets {
    /// Whether everything `game` uses is here. What couldn't be loaded doesn't count: the minigame
    /// has to do without it, however long it waits.
    pub fn is_done(&self, game: Minigame) -> bool {
        self.0
            .as_ref()
            .is_some_and(|preloaded| preloaded.game == game && preloaded.done)
    }
}

/// Whether this peer is ready to play a minigame. One without a window always is.
#[derive(SystemParam)]
pub struct PreloadStatus<'w> {
    assets: Option<Res<'w, PreloadedAssets>>,
    shaders: Option<Res<'w, Preloads>>,
    display: Option<Res<'w, DisplaySettings>>,
}

impl PreloadStatus<'_> {
    /// Whether `game`'s files are loaded, and the shaders it
    /// [asked for](super::shader_preload::PreloadShaders::preload_shaders) made.
    pub fn is_done(&self, game: Minigame) -> bool {
        let display = self.display.as_deref().copied().unwrap_or_default();
        self.assets
            .as_ref()
            .is_none_or(|assets| assets.is_done(game))
            && self
                .shaders
                .as_ref()
                .is_none_or(|shaders| shaders.is_done(game, display))
    }
}

/// Loads each minigame's [`assets`](super::MinigameInfo::assets) before it starts.
pub struct AssetPreloadPlugin;

impl Plugin for AssetPreloadPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<PreloadedAssets>();
        app.add_systems(
            Update,
            preload_assets.run_if(resource_exists::<State<SessionPhase>>),
        );
        app.add_systems(
            OnExit(AppState::InSession),
            |mut preloaded: ResMut<PreloadedAssets>| preloaded.0 = None,
        );
    }
}

fn preload_assets(
    phase: Res<State<SessionPhase>>,
    party: Option<Single<&Party>>,
    server: Res<AssetServer>,
    time: Res<Time<Real>>,
    mut started: Local<f32>,
    mut preloaded: ResMut<PreloadedAssets>,
) {
    let phase = *phase.get();
    let current = preloaded.0.as_ref().map(|preloaded| preloaded.game);
    match next_minigame(phase, party.as_deref().copied()) {
        Some(game) if current != Some(game) => {
            *started = time.elapsed_secs();
            preloaded.0 = Some(Preloaded {
                game,
                files: game
                    .info()
                    .assets
                    .iter()
                    .flat_map(|folder| asset_files(folder))
                    .filter_map(|file| load_file(&server, file))
                    .collect(),
                done: false,
            });
        }
        Some(_) => {}
        // A tournament's matches all need the same.
        None if phase == SessionPhase::NextMatch => {}
        None if current.is_some_and(|game| phase == SessionPhase::Playing(game)) => {}
        None => preloaded.0 = None,
    }

    if let Some(preloaded) = preloaded.0.as_mut()
        && !preloaded.done
        && preloaded.files.iter().all(|file| {
            matches!(
                server.recursive_dependency_load_state(file),
                RecursiveDependencyLoadState::Loaded | RecursiveDependencyLoadState::Failed(_)
            )
        })
    {
        preloaded.done = true;
        debug!(
            "Loaded {} files for {:?} in {:.2} s",
            preloaded.files.len(),
            preloaded.game,
            time.elapsed_secs() - *started
        );
    }
}

/// Start loading the model or picture at `path`. `None` for any other file.
fn load_file(server: &AssetServer, path: String) -> Option<UntypedHandle> {
    match Path::new(&path).extension()?.to_str()? {
        "glb" => Some(server.load::<Gltf>(path).untyped()),
        "png" => Some(server.load::<Image>(path).untyped()),
        _ => None,
    }
}
