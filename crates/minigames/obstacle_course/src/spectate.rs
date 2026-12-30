//! Spectating in Obstacle Course: once you finish (or if you joined late), the camera follows a
//! still-running rival and lets you cycle targets with `Left`, `Right`, `Dive` (`Interact`), or
//! gamepad `LB` / `RB`.

use bevy::prelude::*;
use lightyear::prelude::{Client, Connected, LocalId, PeerId};

use super::PHASE;
use super::run::RunStatus;
use super::runner::Runner;
use smocka_shared::controls::actions;
use smocka_shared::minigames::spectate::{SpectateSwitch, next_watched};
use smocka_shared::players::local_peer_id;
use smocka_shared::ui::MenuOverlay;

/// Local only: which runner this peer is currently watching when spectating.
#[derive(Resource, Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Watched(pub Option<PeerId>);

impl Watched {
    /// Whether this peer's camera should follow `runner`.
    pub fn follows(self, runner: &Runner, own: bool, own_running: bool) -> bool {
        if own_running {
            own
        } else {
            self.0 == Some(runner.owner)
        }
    }
}

/// Keeps [`Watched`] pointing at a still-running player while this peer has finished or is watching.
pub struct SpectatePlugin;

impl Plugin for SpectatePlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Watched>();
        app.add_systems(Update, choose_watched.run_if(in_state(PHASE)));
        app.add_systems(OnExit(PHASE), |mut watched: ResMut<Watched>| {
            *watched = Watched::default();
        });
    }
}

fn choose_watched(
    runners: Query<(&Runner, &RunStatus)>,
    local_client: Query<&LocalId, (With<Client>, With<Connected>)>,
    overlays: Query<(), MenuOverlay>,
    switch: SpectateSwitch<actions::Interact>,
    mut watched: ResMut<Watched>,
) {
    let Some(you) = local_peer_id(&local_client) else {
        return;
    };
    let own_running = runners
        .iter()
        .any(|(r, s)| r.owner == you && *s == RunStatus::Running);
    if own_running {
        watched.0 = None;
        return;
    }
    let mut active: Vec<PeerId> = runners
        .iter()
        .filter(|(_, s)| **s == RunStatus::Running)
        .map(|(r, _)| r.owner)
        .collect();
    active.sort();
    let step = if overlays.is_empty() {
        switch.step()
    } else {
        0
    };
    let next = next_watched(&active, watched.0, step);
    if watched.0 != next {
        watched.0 = next;
    }
}
