//! Watching a Medieval Melee round: late joiners and eliminated fighters see through an alive
//! fighter's eyes and can switch targets with Left, Right or Strike.

use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use bevy_enhanced_input::prelude::{Action, ActionEvents};
use lightyear::prelude::{Client, Connected, LocalId, PeerId};

use super::PHASE;
use super::body::{Fighter, Health};
use crate::controls::actions;
use crate::menu::MenuOverlay;
use crate::players::local_peer_id;

/// Local only: which fighter this peer is currently watching when spectating.
#[derive(Resource, Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Watched(pub Option<PeerId>);

impl Watched {
    /// Whether this peer's camera sees through `fighter`'s eyes.
    pub fn sees_through(self, fighter: &Fighter, own: bool, own_alive: bool) -> bool {
        if own_alive {
            own
        } else {
            self.0 == Some(fighter.owner)
        }
    }
}

/// Keeps [`Watched`] pointing at a living fighter while this peer isn't alive in the match.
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

#[derive(SystemParam)]
struct SwitchActions<'w, 's> {
    left: Option<Single<'w, 's, &'static ActionEvents, With<Action<actions::Left>>>>,
    right: Option<Single<'w, 's, &'static ActionEvents, With<Action<actions::Right>>>>,
    fire: Option<Single<'w, 's, &'static ActionEvents, With<Action<actions::Fire>>>>,
}

impl SwitchActions<'_, '_> {
    fn step(&self) -> isize {
        let pressed =
            |events: Option<&ActionEvents>| events.is_some_and(|e| e.contains(ActionEvents::START));
        let next =
            pressed(self.right.as_deref().copied()) || pressed(self.fire.as_deref().copied());
        let back = pressed(self.left.as_deref().copied());
        isize::from(next) - isize::from(back)
    }
}

fn choose_watched(
    fighters: Query<(&Fighter, &Health)>,
    local_client: Query<&LocalId, (With<Client>, With<Connected>)>,
    overlays: Query<(), MenuOverlay>,
    switch: SwitchActions,
    mut watched: ResMut<Watched>,
) {
    let Some(you) = local_peer_id(&local_client) else {
        return;
    };
    let own_alive = fighters.iter().any(|(f, h)| f.owner == you && h.is_alive());
    if own_alive {
        watched.0 = None;
        return;
    }
    let alive: Vec<PeerId> = fighters
        .iter()
        .filter(|(_, h)| h.is_alive())
        .map(|(f, _)| f.owner)
        .collect();
    if alive.is_empty() {
        watched.0 = None;
        return;
    }
    let step = if overlays.is_empty() {
        switch.step()
    } else {
        0
    };
    let next = match watched.0.and_then(|id| alive.iter().position(|&a| a == id)) {
        Some(idx) => {
            let len = alive.len() as isize;
            let shifted = (idx as isize + step).rem_euclid(len) as usize;
            Some(alive[shifted])
        }
        None => Some(alive[0]),
    };
    if watched.0 != next {
        watched.0 = next;
    }
}
