//! Shared spectator target-cycling helpers for minigames where eliminated or late-joining peers
//! watch through an active player's camera and cycle targets with `Left`, `Right`, an extra
//! minigame-specific action, or gamepad `LB` / `RB`.

use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use bevy_enhanced_input::prelude::{Action, ActionEvents, InputAction};
use lightyear::prelude::PeerId;

use crate::controls::actions;

/// Spectator target-switch controls pressed this frame: `Left` / `Right`, one extra minigame
/// action (`Extra`, e.g. `Fire`, `Block`, or `Interact`), and gamepad `LB` / `RB`.
#[derive(SystemParam)]
pub struct SpectateSwitch<'w, 's, Extra: InputAction> {
    left: Option<Single<'w, 's, &'static ActionEvents, With<Action<actions::Left>>>>,
    right: Option<Single<'w, 's, &'static ActionEvents, With<Action<actions::Right>>>>,
    extra: Option<Single<'w, 's, &'static ActionEvents, With<Action<Extra>>>>,
    gamepads: Query<'w, 's, &'static Gamepad>,
}

impl<Extra: InputAction> SpectateSwitch<'_, '_, Extra> {
    /// How many targets to move by this frame: `1` for Right / `Extra` / `RB`, `-1` for Left / `LB`.
    pub fn step(&self) -> isize {
        let pressed =
            |events: Option<&ActionEvents>| events.is_some_and(|e| e.contains(ActionEvents::START));
        let next = pressed(self.right.as_deref().copied())
            || pressed(self.extra.as_deref().copied())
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

/// Choose who to watch out of `candidates`, moving `step` places from `current` with wraparound,
/// or returning the first candidate if `current` is absent or no longer present.
pub fn next_watched(candidates: &[PeerId], current: Option<PeerId>, step: isize) -> Option<PeerId> {
    let Some(index) = current.and_then(|current| candidates.iter().position(|id| *id == current))
    else {
        return candidates.first().copied();
    };
    let next = (index as isize + step).rem_euclid(candidates.len() as isize);
    candidates.get(next as usize).copied()
}

#[cfg(test)]
mod tests {
    use lightyear::prelude::PeerId;

    use super::next_watched;

    const ADA: PeerId = PeerId::Netcode(1);
    const BO: PeerId = PeerId::Netcode(2);
    const CY: PeerId = PeerId::Netcode(3);

    #[test]
    fn switching_wraps_both_ways_and_recovers_when_target_leaves() {
        let all = [ADA, BO, CY];
        assert_eq!(next_watched(&all, Some(ADA), 0), Some(ADA));
        assert_eq!(next_watched(&all, Some(ADA), 1), Some(BO));
        assert_eq!(next_watched(&all, Some(CY), 1), Some(ADA));
        assert_eq!(next_watched(&all, Some(ADA), -1), Some(CY));
        assert_eq!(next_watched(&[ADA, BO], None, 0), Some(ADA));
        assert_eq!(next_watched(&[ADA, CY], Some(BO), 0), Some(ADA));
        assert_eq!(next_watched(&[], Some(BO), 1), None);
    }
}
