//! Board items players can collect on [`TileKind::Item`](super::layout::TileKind::Item) spaces
//! and activate during the simultaneous Planning phase before locking in their roll.

use rand::RngExt;
use serde::{Deserialize, Serialize};

/// Maximum items one player can carry at once.
pub const MAX_ITEMS: usize = 3;
/// HP damage dealt by [`BoardItem::ShockGlove`].
pub const SHOCK_PUNCH_DAMAGE: u32 = 15;
/// HP damage dealt when a rival steps on a [`BoardItem::EmpMine`].
pub const EMP_MINE_DAMAGE: u32 = 15;
/// Maximum bolts stolen by [`BoardItem::BoltMagnet`].
pub const MAGNET_STEAL_BOLTS: u32 = 5;

/// An item usable once during Planning before locking in a roll.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum BoardItem {
    /// Double this round's skill die result (rolls two matching dice, 2–12).
    OverclockDice,
    /// Zap a rival for [`SHOCK_PUNCH_DAMAGE`] HP damage.
    ShockGlove,
    /// Steal up to [`MAGNET_STEAL_BOLTS`] bolts from a rival.
    BoltMagnet,
    /// Swap board positions with a rival.
    WarpLink,
    /// Plant a glowing EMP mine on the user's current tile.
    EmpMine,
    /// Warp directly to the tile behind the Power Battery Station.
    StationWarp,
}

impl BoardItem {
    /// Every available board item.
    pub const ALL: [Self; 6] = [
        Self::OverclockDice,
        Self::ShockGlove,
        Self::BoltMagnet,
        Self::WarpLink,
        Self::EmpMine,
        Self::StationWarp,
    ];

    /// Pick one item uniformly at random.
    pub fn random(rng: &mut impl RngExt) -> Self {
        Self::ALL[rng.random_range(0..Self::ALL.len())]
    }

    /// Display name shown on the board HUD and announcements.
    pub const fn name(self) -> &'static str {
        match self {
            Self::OverclockDice => "Overclock",
            Self::ShockGlove => "Shock Punch",
            Self::BoltMagnet => "Bolt Magnet",
            Self::WarpLink => "Warp Link",
            Self::EmpMine => "EMP Mine",
            Self::StationWarp => "Battery Warp",
        }
    }

    /// Concise effect hint shown next to the item name in the bottom item bar.
    pub const fn short_hint(self) -> &'static str {
        match self {
            Self::OverclockDice => "Roll 2x",
            Self::ShockGlove => "15 dmg",
            Self::BoltMagnet => "Steal 5B",
            Self::WarpLink => "Swap tile",
            Self::EmpMine => "Hidden 15 dmg trap",
            Self::StationWarp => "Near station",
        }
    }

    /// Whether using this item requires choosing a rival player.
    pub const fn needs_target(self) -> bool {
        matches!(self, Self::ShockGlove | Self::BoltMagnet | Self::WarpLink)
    }
}

#[cfg(test)]
mod tests {
    use super::BoardItem;

    #[test]
    fn every_item_has_name_hint_and_targeting_flag() {
        assert_eq!(BoardItem::ALL.len(), 6);
        for item in BoardItem::ALL {
            assert!(!item.name().is_empty());
            assert!(!item.short_hint().is_empty());
        }
        assert!(!BoardItem::OverclockDice.needs_target());
        assert!(!BoardItem::EmpMine.needs_target());
        assert!(!BoardItem::StationWarp.needs_target());
        assert!(BoardItem::ShockGlove.needs_target());
        assert!(BoardItem::BoltMagnet.needs_target());
        assert!(BoardItem::WarpLink.needs_target());
    }
}
