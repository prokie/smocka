//! Watching a round: a peer that isn't one of its [`Participants`] (it joined mid-round, or there
//! were more players than spawn points) sees it through a player's eyes, and switches between
//! players with the Strafe and Fire controls or gamepad `LB` / `RB`.
//!
//! Local only: the host never knows who anyone is watching. Knocked-out players don't watch
//! others; their view stays where they went down until they respawn.

use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use bevy_enhanced_input::prelude::{Action, ActionEvents};
use lightyear::prelude::{Client, Connected, LocalId, PeerId};

use super::PHASE;
use super::body::Shooter;
use smocka_shared::controls::actions;
use smocka_shared::minigames::outcome::Participants;
use smocka_shared::players::local_peer_id;
use smocka_shared::ui::MenuOverlay;

/// Local only: the player this peer watches, by [`Shooter::owner`]. `None` while playing, and
/// while there's nobody to watch yet.
#[derive(Resource, Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Watched(pub Option<PeerId>);

impl Watched {
    /// Whether this peer sees through `shooter`'s eyes: its `own`, or the player it watches.
    pub fn sees_through(self, shooter: &Shooter, own: bool) -> bool {
        own || self.0 == Some(shooter.owner)
    }
}

/// Local only: whose eyes this peer sees through.
#[derive(SystemParam)]
pub struct Viewpoint<'w, 's> {
    watched: Res<'w, Watched>,
    local_client: Query<'w, 's, &'static LocalId, (With<Client>, With<Connected>)>,
}

impl Viewpoint<'_, '_> {
    /// This peer's own player, or the one it watches. A spectator with nobody to watch yet gets
    /// its own id, which no shooter has.
    pub fn player(&self) -> Option<PeerId> {
        self.watched.0.or_else(|| local_peer_id(&self.local_client))
    }
}

/// Keeps [`Watched`] on a player who is still in the round.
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

/// The controls that switch between players, as pressed this frame.
#[derive(SystemParam)]
struct SwitchActions<'w, 's> {
    left: Option<Single<'w, 's, &'static ActionEvents, With<Action<actions::Left>>>>,
    right: Option<Single<'w, 's, &'static ActionEvents, With<Action<actions::Right>>>>,
    fire: Option<Single<'w, 's, &'static ActionEvents, With<Action<actions::Fire>>>>,
    gamepads: Query<'w, 's, &'static Gamepad>,
}

impl SwitchActions<'_, '_> {
    /// How many players to move on by: `1` for Strafe right, Fire or `RB`, `-1` for Strafe left
    /// or `LB`.
    fn step(&self) -> isize {
        let pressed = |events: Option<&ActionEvents>| {
            events.is_some_and(|events| events.contains(ActionEvents::START))
        };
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

/// Watch the first player in seat order, then whoever the controls switch to. Presses while a menu
/// is open are for the menu.
fn choose_watched(
    participants: Option<Single<&Participants>>,
    shooters: Query<&Shooter>,
    local_client: Query<&LocalId, (With<Client>, With<Connected>)>,
    overlays: Query<(), MenuOverlay>,
    switch: SwitchActions,
    mut watched: ResMut<Watched>,
) {
    let (Some(participants), Some(you)) = (participants, local_peer_id(&local_client)) else {
        return;
    };
    let next = if participants.contains(you) {
        None
    } else {
        let present: Vec<PeerId> = participants
            .0
            .iter()
            .copied()
            .filter(|id| shooters.iter().any(|shooter| shooter.owner == *id))
            .collect();
        let step = if overlays.is_empty() {
            switch.step()
        } else {
            0
        };
        next_watched(&present, watched.0, step)
    };
    if watched.0 == next {
        return;
    }
    watched.0 = next;
    if let Some(shooter) = shooters.iter().find(|shooter| Some(shooter.owner) == next) {
        debug!("Watching {} ({:?})", shooter.name, shooter.owner);
    }
}

/// Who to watch out of the players `present`, `step` places on from `current` and wrapping around.
/// The first of them if `current` isn't there (any more).
pub fn next_watched(present: &[PeerId], current: Option<PeerId>, step: isize) -> Option<PeerId> {
    let Some(index) = current.and_then(|current| present.iter().position(|id| *id == current))
    else {
        return present.first().copied();
    };
    let next = (index as isize + step).rem_euclid(present.len() as isize);
    present.get(next as usize).copied()
}

#[cfg(test)]
mod tests {
    use bevy::ecs::system::RunSystemOnce;
    use bevy::prelude::*;
    use lightyear::prelude::{Client, Connected, LocalId, PeerId, RemoteId};

    use super::{Watched, choose_watched, next_watched};
    use crate::body::Shooter;
    use smocka_shared::minigames::outcome::Participants;
    use smocka_shared::ui::OverlayMenu;

    const ADA: PeerId = PeerId::Netcode(1);
    const BO: PeerId = PeerId::Netcode(2);
    const CY: PeerId = PeerId::Netcode(3);

    fn shooter(owner: PeerId, name: &str) -> Shooter {
        Shooter {
            owner,
            name: name.into(),
            color: 0,
            team: None,
        }
    }

    #[test]
    fn switching_goes_round_the_players_both_ways() {
        let all = [ADA, BO, CY];
        assert_eq!(next_watched(&all, Some(ADA), 0), Some(ADA));
        assert_eq!(next_watched(&all, Some(ADA), 1), Some(BO));
        assert_eq!(next_watched(&all, Some(CY), 1), Some(ADA));
        assert_eq!(next_watched(&all, Some(ADA), -1), Some(CY));
    }

    #[test]
    fn watches_the_first_player_at_the_start_and_when_the_watched_one_leaves() {
        assert_eq!(next_watched(&[ADA, BO], None, 0), Some(ADA));
        assert_eq!(next_watched(&[ADA, CY], Some(BO), 0), Some(ADA));
        assert_eq!(next_watched(&[], Some(BO), 1), None);
    }

    #[test]
    fn bumpers_cycle_watched_shooters_unless_menu_open() {
        let mut world = World::new();
        world.init_resource::<Watched>();
        world.spawn((LocalId(ADA), RemoteId(PeerId::Server), Client, Connected));
        world.spawn(Participants(vec![BO, CY]));
        world.spawn(shooter(BO, "Bo"));
        world.spawn(shooter(CY, "Cy"));
        let pad = world.spawn(Gamepad::default()).id();

        world.run_system_once(choose_watched).unwrap();
        assert_eq!(world.resource::<Watched>().0, Some(BO));

        world
            .get_mut::<Gamepad>(pad)
            .unwrap()
            .digital_mut()
            .press(GamepadButton::RightTrigger);
        world.run_system_once(choose_watched).unwrap();
        assert_eq!(world.resource::<Watched>().0, Some(CY));
        world
            .get_mut::<Gamepad>(pad)
            .unwrap()
            .digital_mut()
            .reset_all();

        world
            .get_mut::<Gamepad>(pad)
            .unwrap()
            .digital_mut()
            .press(GamepadButton::LeftTrigger);
        world.run_system_once(choose_watched).unwrap();
        assert_eq!(world.resource::<Watched>().0, Some(BO));
        world
            .get_mut::<Gamepad>(pad)
            .unwrap()
            .digital_mut()
            .reset_all();

        world.spawn(OverlayMenu);
        world
            .get_mut::<Gamepad>(pad)
            .unwrap()
            .digital_mut()
            .press(GamepadButton::RightTrigger);
        world.run_system_once(choose_watched).unwrap();
        assert_eq!(world.resource::<Watched>().0, Some(BO));
    }
}
