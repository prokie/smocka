//! Who this player watches while they don't play themselves.

use bevy::prelude::*;
use lightyear::prelude::{Client, Connected, LocalId, PeerId};

use super::PHASE;
use super::body::{Hero, Vitals};
use smocka_shared::controls::actions;
use smocka_shared::minigames::spectate::{SpectateSwitch, next_watched};
use smocka_shared::players::local_peer_id;
use smocka_shared::ui::MenuOverlay;

/// Local only: whose hero the camera follows. Someone who's knocked out still sees their own, as
/// they're about to get up again.
#[derive(Resource, Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Watched(pub Option<PeerId>);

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
    heroes: Query<(&Hero, &Vitals)>,
    clients: Query<&LocalId, (With<Client>, With<Connected>)>,
    overlays: Query<(), MenuOverlay>,
    switch: SpectateSwitch<actions::Fire>,
    mut watched: ResMut<Watched>,
) {
    let you = local_peer_id(&clients);
    let plays = |id: &PeerId| heroes.iter().any(|(hero, _)| hero.owner == *id);
    let next = if let Some(you) = you.filter(plays) {
        Some(you)
    } else {
        let mut all: Vec<PeerId> = heroes.iter().map(|(hero, _)| hero.owner).collect();
        all.sort();
        let step = if overlays.is_empty() {
            switch.step()
        } else {
            0
        };
        next_watched(&all, watched.0, step)
    };
    watched.set_if_neq(Watched(next));
}
