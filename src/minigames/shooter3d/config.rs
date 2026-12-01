//! Tunable constants for 3D Shooter (in metres and seconds, Y-up).

/// Half the playable arena's width along X (metres).
pub const ARENA_HALF_X: f32 = 16.0;
/// Half the playable arena's depth along Z (metres).
pub const ARENA_HALF_Z: f32 = 12.0;
/// Height of the outer perimeter walls (metres).
pub const WALL_HEIGHT: f32 = 4.0;
/// Thickness of the outer perimeter walls and floor slab (metres).
pub const WALL_THICKNESS: f32 = 1.0;

/// Radius of a player's capsule collider (metres).
pub const PLAYER_RADIUS: f32 = 0.4;
/// Total standing height of a player's capsule (metres).
pub const PLAYER_HEIGHT: f32 = 1.8;
/// Eye height above the player's feet, used for the first-person camera (metres).
pub const EYE_HEIGHT: f32 = 1.55;
