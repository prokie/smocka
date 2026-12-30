//! Watching a Medieval Melee round: late joiners and eliminated fighters see through an alive
//! fighter's eyes and can switch targets with Left, Right, Strike, or gamepad `LB` / `RB`.

use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use bevy_enhanced_input::prelude::{Action, ActionEvents};
use lightyear::prelude::{Client, Connected, LocalId, PeerId};

use super::PHASE;
use super::body::{Fighter, Health};
use smocka_shared::controls::actions;
use smocka_shared::players::local_peer_id;
use smocka_shared::ui::MenuOverlay;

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
    gamepads: Query<'w, 's, &'static Gamepad>,
}

impl SwitchActions<'_, '_> {
    fn step(&self) -> isize {
        let pressed =
            |events: Option<&ActionEvents>| events.is_some_and(|e| e.contains(ActionEvents::START));
        let next = pressed(self.right.as_deref().copied())
            || pressed(self.fire.as_deref().copied())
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
    let mut alive: Vec<PeerId> = fighters
        .iter()
        .filter(|(_, h)| h.is_alive())
        .map(|(f, _)| f.owner)
        .collect();
    alive.sort();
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

#[cfg(test)]
mod tests {
    use bevy::ecs::system::RunSystemOnce;
    use bevy::prelude::*;
    use lightyear::prelude::{Client, Connected, LocalId, PeerId, RemoteId};

    use super::{Watched, choose_watched};
    use crate::body::{Fighter, Health};
    use smocka_shared::ui::OverlayMenu;

    const SPECTATOR: PeerId = PeerId::Netcode(1);
    const ALICE: PeerId = PeerId::Netcode(2);
    const BOB: PeerId = PeerId::Netcode(3);

    fn fighter(owner: PeerId) -> (Fighter, Health) {
        (
            Fighter {
                owner,
                name: String::new(),
                color: 0,
                team: None,
            },
            Health {
                remaining: 100,
                max: 100,
            },
        )
    }

    #[test]
    fn bumpers_cycle_watched_fighters_unless_menu_open() {
        let mut world = World::new();
        world.init_resource::<Watched>();
        world.spawn((
            LocalId(SPECTATOR),
            RemoteId(PeerId::Server),
            Client,
            Connected,
        ));
        world.spawn(fighter(ALICE));
        world.spawn(fighter(BOB));
        let pad = world.spawn(Gamepad::default()).id();

        world.run_system_once(choose_watched).unwrap();
        assert_eq!(world.resource::<Watched>().0, Some(ALICE));

        // RB switches forward.
        world
            .get_mut::<Gamepad>(pad)
            .unwrap()
            .digital_mut()
            .press(GamepadButton::RightTrigger);
        world.run_system_once(choose_watched).unwrap();
        assert_eq!(world.resource::<Watched>().0, Some(BOB));
        world
            .get_mut::<Gamepad>(pad)
            .unwrap()
            .digital_mut()
            .reset_all();

        // LB switches back.
        world
            .get_mut::<Gamepad>(pad)
            .unwrap()
            .digital_mut()
            .press(GamepadButton::LeftTrigger);
        world.run_system_once(choose_watched).unwrap();
        assert_eq!(world.resource::<Watched>().0, Some(ALICE));
        world
            .get_mut::<Gamepad>(pad)
            .unwrap()
            .digital_mut()
            .reset_all();

        // Ignored while a menu overlay is open.
        world.spawn(OverlayMenu);
        world
            .get_mut::<Gamepad>(pad)
            .unwrap()
            .digital_mut()
            .press(GamepadButton::RightTrigger);
        world.run_system_once(choose_watched).unwrap();
        assert_eq!(world.resource::<Watched>().0, Some(ALICE));
    }
}
