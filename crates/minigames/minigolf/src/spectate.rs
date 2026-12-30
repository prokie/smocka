//! Spectating in Minigolf: once you finish a hole (or if you joined late as a
//! spectator), the camera follows an active rival and you can cycle targets with `Left`, `Right`,
//! `Cancel` (`Block`), or gamepad `LB` / `RB`.

use bevy::prelude::*;
use lightyear::prelude::{Client, Connected, LocalId, PeerId};

use super::PHASE;
use super::ball::{BallState, GolfBall};
use smocka_shared::controls::actions;
use smocka_shared::minigames::spectate::{SpectateSwitch, next_watched};
use smocka_shared::players::local_peer_id;
use smocka_shared::ui::MenuOverlay;

/// Local only: which player's ball this peer is currently watching when spectating.
#[derive(Resource, Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Watched(pub Option<PeerId>);

impl Watched {
    /// Whether this peer's camera should follow `ball`.
    pub fn follows(self, ball: &GolfBall, own: bool, own_playing: bool) -> bool {
        if own_playing {
            own
        } else {
            self.0 == Some(ball.owner)
        }
    }
}

/// Keeps [`Watched`] pointing at a still-playing ball while this peer has finished or is watching.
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
    balls: Query<(&GolfBall, &BallState)>,
    local_client: Query<&LocalId, (With<Client>, With<Connected>)>,
    overlays: Query<(), MenuOverlay>,
    switch: SpectateSwitch<actions::Block>,
    mut watched: ResMut<Watched>,
) {
    let Some(you) = local_peer_id(&local_client) else {
        return;
    };
    let own_playing = balls
        .iter()
        .any(|(b, s)| b.owner == you && !s.is_hole_finished());
    if own_playing {
        watched.0 = None;
        return;
    }
    let mut playing: Vec<PeerId> = balls
        .iter()
        .filter(|(_, s)| !s.is_hole_finished())
        .map(|(b, _)| b.owner)
        .collect();
    playing.sort();
    let step = if overlays.is_empty() {
        switch.step()
    } else {
        0
    };
    let next = next_watched(&playing, watched.0, step);
    if watched.0 != next {
        watched.0 = next;
    }
}
