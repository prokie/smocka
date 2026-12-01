//! Paddle skins for Two-Player Pong and Pong Royale: how a paddle looks, as opposed to its
//! [`PaddleShape`], which decides how it plays. Every player picks one on the setup screen, and it
//! stays on their [`Player`] as [`PlayerPaddleSkin`], replicated to everyone.
//!
//! A skin is drawn in two layers, each with one image per shape:
//! - the **colour layer**, tinted with the player's colour, and
//! - the **art** on top of it, drawn as it is (optional).
//!
//! `assets/minigames/two_player_pong/skins/README.md` explains how to draw a new skin.

use bevy::prelude::*;
use lightyear::prelude::{server::ClientOf, *};
use serde::{Deserialize, Serialize};

use super::pong_paddle::{PADDLE_SPRITE_HEIGHT, PADDLE_SPRITE_WIDTH, PaddleShape};
use crate::network::is_host;
use crate::players::{Player, ProfileChannel};

/// Folder in `assets/` with one subfolder per skin (see [`PaddleSkin::color_layer`]).
const SKINS_FOLDER: &str = "minigames/two_player_pong/skins";

/// How far in front of the paddle's colour layer its skin art is drawn.
const ART_OFFSET_Z: f32 = 0.1;

/// How a player's paddle looks in Pong and Pong Royale. Only looks: hits and bounces depend on
/// the [`PaddleShape`] alone.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum PaddleSkin {
    /// The shapes' own white sprites, all in the player's colour.
    #[default]
    Plain,
    /// Wood with end caps in the player's colour. The example skin for artists to copy.
    Wood,
}

impl PaddleSkin {
    /// Every skin, in the order the setup screen offers them.
    pub const ALL: [Self; 2] = [Self::Plain, Self::Wood];

    /// Short display name for the setup screen.
    pub const fn name(self) -> &'static str {
        match self {
            Self::Plain => "Plain",
            Self::Wood => "Wood",
        }
    }

    /// Brief description shown under the skin name on the setup screen.
    pub const fn summary(self) -> &'static str {
        match self {
            Self::Plain => "All in your colour",
            Self::Wood => "Your colour on the caps",
        }
    }

    /// This skin's subfolder of [`SKINS_FOLDER`], or `None` for [`Self::Plain`].
    const fn folder(self) -> Option<&'static str> {
        match self {
            Self::Plain => None,
            Self::Wood => Some("wood"),
        }
    }

    /// Asset path of the layer tinted with the player's colour: `skins/<skin>/<shape>_color.png`,
    /// or the shape's own sprite for [`Self::Plain`].
    pub fn color_layer(self, shape: PaddleShape) -> String {
        match self.folder() {
            None => shape.image().to_owned(),
            Some(folder) => format!("{SKINS_FOLDER}/{folder}/{}_color.png", file_stem(shape)),
        }
    }

    /// Asset path of the art drawn untinted on top of the [colour layer](Self::color_layer):
    /// `skins/<skin>/<shape>.png`. [`Self::Plain`] has none.
    pub fn art(self, shape: PaddleShape) -> Option<String> {
        self.folder()
            .map(|folder| format!("{SKINS_FOLDER}/{folder}/{}.png", file_stem(shape)))
    }
}

/// The file name a shape's images have in every skin's folder.
const fn file_stem(shape: PaddleShape) -> &'static str {
    match shape {
        PaddleShape::Classic => "classic",
        PaddleShape::Bumper => "bumper",
        PaddleShape::Wedge => "wedge",
        PaddleShape::Split => "split",
    }
}

/// The skin `owner` picked, or [`PaddleSkin::Plain`] if they're not here.
pub fn skin_of(owner: PeerId, players: &Query<(&Player, &PlayerPaddleSkin)>) -> PaddleSkin {
    players
        .iter()
        .find(|(player, _)| player.id == owner)
        .map_or_else(PaddleSkin::default, |(_, skin)| skin.0)
}

/// Local child sprite of a paddle drawing `art` (see [`PaddleSkin::art`]) just in front of the
/// paddle's colour layer, mirrored like it with `flip_x`.
pub fn skin_art_sprite(art: Handle<Image>, flip_x: bool) -> impl Bundle {
    (
        // The paddle is replicated: keep this sprite on this peer.
        DisableReplicateHierarchy,
        Sprite {
            custom_size: Some(Vec2::new(PADDLE_SPRITE_WIDTH, PADDLE_SPRITE_HEIGHT)),
            flip_x,
            ..Sprite::from_image(art)
        },
        Transform::from_xyz(0.0, 0.0, ART_OFFSET_Z),
    )
}

/// Replicated on every [`Player`]: the [`PaddleSkin`] this player picked for Pong and Pong Royale.
#[derive(Component, Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PlayerPaddleSkin(pub PaddleSkin);

/// Client to host: "I'd like to use this [`PaddleSkin`] in Pong / Pong Royale".
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
pub struct PaddleSkinRequest(pub PaddleSkin);

/// Command: this player picks `skin` for Pong and Pong Royale. The host applies its own pick
/// straight away; a joiner sends a [`PaddleSkinRequest`] over [`ProfileChannel`].
#[derive(Debug, Clone, Copy)]
pub struct PickPaddleSkin(pub PaddleSkin);

impl Command for PickPaddleSkin {
    type Out = ();

    fn apply(self, world: &mut World) {
        let PickPaddleSkin(skin) = self;
        if world.run_system_cached(is_host).unwrap_or(false) {
            let mut players = world.query::<(&Player, &mut PlayerPaddleSkin)>();
            if let Some((player, mut chosen)) =
                players.iter_mut(world).find(|(player, _)| player.is_host())
                && chosen.0 != skin
            {
                info!(
                    "{} ({:?}) picked paddle skin {:?}",
                    player.name, player.id, skin
                );
                chosen.0 = skin;
            }
            return;
        }
        let mut senders = world.query_filtered::<&mut MessageSender<PaddleSkinRequest>, (
            With<Client>,
            With<Connected>,
        )>();
        match senders.iter_mut(world).next() {
            Some(mut sender) => {
                debug!("Asking the host for paddle skin {skin:?}");
                sender.send::<ProfileChannel>(PaddleSkinRequest(skin));
            }
            None => warn!("Can't pick a paddle skin: not connected"),
        }
    }
}

/// Registers [`PlayerPaddleSkin`] and [`PaddleSkinRequest`], and applies joiners' picks on the
/// host.
pub struct PaddleSkinPlugin;

impl Plugin for PaddleSkinPlugin {
    fn build(&self, app: &mut App) {
        app.component::<PlayerPaddleSkin>().replicate();
        app.register_message::<PaddleSkinRequest>()
            .add_direction(NetworkDirection::ClientToServer);
        app.add_systems(Update, apply_paddle_skin_requests.run_if(is_host));
    }
}

/// Host only: apply paddle skin picks sent by joiners.
fn apply_paddle_skin_requests(
    mut links: Query<(Entity, &mut MessageReceiver<PaddleSkinRequest>), With<ClientOf>>,
    mut players: Query<(&Player, &mut PlayerPaddleSkin, &ControlledBy)>,
) {
    for (link, mut receiver) in &mut links {
        for PaddleSkinRequest(skin) in receiver.receive() {
            let Some((player, mut chosen, _)) = players
                .iter_mut()
                .find(|(_, _, controlled_by)| controlled_by.owner == link)
            else {
                warn!("Ignoring paddle skin {skin:?} from a link with no player");
                continue;
            };
            if chosen.0 != skin {
                info!(
                    "{} ({:?}) picked paddle skin {:?}",
                    player.name, player.id, skin
                );
                chosen.0 = skin;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};

    use super::{PaddleShape, PaddleSkin};

    fn asset(path: &str) -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("assets")
            .join(path)
    }

    /// Width and height from a PNG's header.
    fn png_size(path: &Path) -> (u32, u32) {
        let bytes = std::fs::read(path).unwrap_or_else(|err| panic!("{}: {err}", path.display()));
        let word = |at: usize| u32::from_be_bytes(bytes[at..at + 4].try_into().unwrap());
        (word(16), word(20))
    }

    #[test]
    fn plain_uses_the_shapes_own_sprites_and_no_art() {
        for shape in PaddleShape::ALL {
            assert_eq!(PaddleSkin::Plain.color_layer(shape), shape.image());
            assert_eq!(PaddleSkin::Plain.art(shape), None);
        }
    }

    /// Every skin needs both layers for every shape, drawn on the same canvas as the shapes'
    /// sprites, or the game stretches them.
    #[test]
    fn every_skin_has_both_layers_for_every_shape_at_the_paddle_sprite_size() {
        for shape in PaddleShape::ALL {
            let expected = png_size(&asset(shape.image()));
            for skin in PaddleSkin::ALL {
                let layers = [Some(skin.color_layer(shape)), skin.art(shape)];
                for path in layers.into_iter().flatten() {
                    assert!(asset(&path).is_file(), "{path} is missing");
                    assert_eq!(
                        png_size(&asset(&path)),
                        expected,
                        "{path} must be the same size as {}",
                        shape.image()
                    );
                }
            }
        }
    }
}
