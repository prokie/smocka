//! Players' avatars: a little character for each player colour, so a player's avatar follows
//! their colour and is theirs alone while there are colours enough to go round. Each is drawn in
//! two layers: a body in white and grey that the game tints in the player's colour, and a face
//! drawn as it is. Every avatar has the same [`MOUTH_IMAGE`] over that, at [`MOUTH_OFFSET`], which
//! a minigame can open and close. The images are made by `tools/make_art.py`. 3D Shooter has a 3D
//! figure of each, in `shooter3d/visuals/characters.rs`.

use bevy::prelude::*;

use crate::players::PLAYER_COLORS;

/// An avatar's width in world units.
pub const AVATAR_WIDTH: f32 = 56.0;
/// An avatar's height in world units, feet to ear tips.
pub const AVATAR_HEIGHT: f32 = 72.0;
/// The mouth every avatar shares, drawn open; squash it to close it.
pub const MOUTH_IMAGE: &str = "avatars/mouth.png";
/// The mouth's size in world units, fully open.
pub const MOUTH_SIZE: Vec2 = Vec2::new(16.0, 10.0);
/// Where the mouth goes, from the avatar's centre, in world units.
pub const MOUTH_OFFSET: Vec2 = Vec2::new(0.0, -8.0);

/// One avatar's images, under `assets/`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Avatar {
    /// What it is, for logs.
    pub name: &'static str,
    /// The body, in white and grey, for tinting.
    pub body: &'static str,
    /// The eyes and trimmings, drawn as they are over the body.
    pub face: &'static str,
}

const fn avatar(name: &'static str, body: &'static str, face: &'static str) -> Avatar {
    Avatar { name, body, face }
}

/// Every avatar, one per [`PLAYER_COLORS`] entry, in the same order.
pub const AVATARS: [Avatar; 8] = [
    avatar("blob", "avatars/blob.png", "avatars/blob_face.png"),
    avatar("bear", "avatars/bear.png", "avatars/bear_face.png"),
    avatar("bunny", "avatars/bunny.png", "avatars/bunny_face.png"),
    avatar("robot", "avatars/robot.png", "avatars/robot_face.png"),
    avatar("cat", "avatars/cat.png", "avatars/cat_face.png"),
    avatar("ghost", "avatars/ghost.png", "avatars/ghost_face.png"),
    avatar("alien", "avatars/alien.png", "avatars/alien_face.png"),
    avatar("bird", "avatars/bird.png", "avatars/bird_face.png"),
];

/// The avatar of a player whose colour is `color`, an index into [`PLAYER_COLORS`].
pub fn avatar_for(color: u8) -> Avatar {
    AVATARS[usize::from(color) % AVATARS.len()]
}

const _: () = assert!(AVATARS.len() == PLAYER_COLORS.len());

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::{AVATARS, MOUTH_IMAGE, avatar_for};

    #[test]
    fn every_avatars_images_exist() {
        let assets = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets");
        for avatar in AVATARS {
            for image in [avatar.body, avatar.face] {
                assert!(assets.join(image).is_file(), "{image} is missing");
            }
        }
        assert!(assets.join(MOUTH_IMAGE).is_file());
    }

    #[test]
    fn every_colour_has_its_own_avatar() {
        for a in 0..8u8 {
            for b in a + 1..8 {
                assert_ne!(avatar_for(a), avatar_for(b));
            }
        }
        assert_eq!(avatar_for(8), avatar_for(0));
    }
}
