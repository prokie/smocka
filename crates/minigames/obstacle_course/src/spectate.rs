//! Spectating in Obstacle Course: once you finish (or if you joined late), the camera follows a
//! still-running rival and lets you cycle targets with `Left`, `Right`, `Dive` (`Interact`), or
//! gamepad `LB` / `RB`.

use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use bevy_enhanced_input::prelude::{Action, ActionEvents};
use lightyear::prelude::{Client, Connected, LocalId, PeerId};

use super::PHASE;
use super::run::RunStatus;
use super::runner::Runner;
use smocka_shared::controls::actions;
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

#[derive(SystemParam)]
struct SwitchActions<'w, 's> {
    left: Option<Single<'w, 's, &'static ActionEvents, With<Action<actions::Left>>>>,
    right: Option<Single<'w, 's, &'static ActionEvents, With<Action<actions::Right>>>>,
    interact: Option<Single<'w, 's, &'static ActionEvents, With<Action<actions::Interact>>>>,
    gamepads: Query<'w, 's, &'static Gamepad>,
}

impl SwitchActions<'_, '_> {
    fn step(&self) -> isize {
        let pressed =
            |events: Option<&ActionEvents>| events.is_some_and(|e| e.contains(ActionEvents::START));
        let next = pressed(self.right.as_deref().copied())
            || pressed(self.interact.as_deref().copied())
            || self
                .gamepads
                .iter()
                .any(|g| g.just_pressed(GamepadButton::RightTrigger));
        let back = pressed(self.left.as_deref().copied())
            || self
                .gamepads
                .iter()
                .any(|g| g.just_pressed(GamepadButton::LeftTrigger));
        isize::from(next) - isize::from(back)
    }
}

fn choose_watched(
    runners: Query<(&Runner, &RunStatus)>,
    local_client: Query<&LocalId, (With<Client>, With<Connected>)>,
    overlays: Query<(), MenuOverlay>,
    switch: SwitchActions,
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
    if active.is_empty() {
        watched.0 = None;
        return;
    }
    let step = if overlays.is_empty() {
        switch.step()
    } else {
        0
    };
    let next = match watched
        .0
        .and_then(|id| active.iter().position(|&p| p == id))
    {
        Some(idx) => {
            let len = active.len() as isize;
            let shifted = (idx as isize + step).rem_euclid(len) as usize;
            Some(active[shifted])
        }
        None => Some(active[0]),
    };
    if watched.0 != next {
        watched.0 = next;
    }
}
