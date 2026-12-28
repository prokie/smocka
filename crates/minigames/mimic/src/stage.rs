//! Mimic's stage: while an attempt plays back, its player's avatar (see
//! [`avatars`](smocka_shared::avatars)) stands in the spotlight, singing along: its mouth opens
//! with how loud the attempt is, and it sways a little. Once the score is revealed it hops for joy
//! if it did well, or droops if it didn't.

use std::f32::consts::PI;

use bevy::prelude::*;
use lightyear::prelude::PeerId;

use super::PHASE;
use super::panel::{Panel, bars_played};
use super::round::{MimicRound, MimicStage};
use super::visuals::StageView;
use smocka_shared::avatars::{
    AVATAR_HEIGHT, AVATAR_WIDTH, AVATARS, MOUTH_IMAGE, MOUTH_OFFSET, MOUTH_SIZE, avatar_for,
};
use smocka_shared::config::display::VIEW_HEIGHT;
use smocka_shared::players::player_color;

/// How much bigger than its usual size an avatar stands on the stage.
const SCALE: f32 = 1.7;
/// The stage floor's front edge, in world units up from the screen's middle: where the
/// backdrop's floor starts (`draw_mimic_backdrop` in `tools/make_art.py`).
const FLOOR_Y: f32 = -VIEW_HEIGHT / 2.0 + 84.0;
/// How far into the floor an avatar's feet go: to the middle of the spotlight's pool.
const FEET_DEPTH: f32 = 14.0;
/// Where the avatar's centre stands.
const AVATAR_POSITION: Vec2 = Vec2::new(0.0, FLOOR_Y - FEET_DEPTH + AVATAR_HEIGHT * SCALE / 2.0);
const AVATAR_Z: f32 = 1.0;
/// How long an avatar takes to pop up onto the stage, in seconds.
const POP_SECS: f32 = 0.3;
/// How far a closed mouth is open, as a share of fully open.
const MOUTH_CLOSED: f32 = 0.15;
/// The lowest score that gets a hop for joy, and the highest that gets a droop.
const GOOD_SCORE: u32 = 60;
const POOR_SCORE: u32 = 25;
/// How high a hop for joy goes, in world units, and how long the hopping lasts.
const HOP_HEIGHT: f32 = 16.0;
const HOP_SECS: f32 = 1.2;

/// An avatar on the stage, for one attempt.
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct OnStage {
    player: PeerId,
    /// The [`MimicRound::step`] of the attempt it's on stage for.
    step: u32,
}

/// The mouth of the avatar on the stage.
#[derive(Component)]
pub(super) struct Mouth;

/// Preloaded avatar textures kept for the length of a Mimic match, so avatars don't reload from
/// disk between attempts and rounds and are freed on exit.
#[derive(Resource)]
pub(super) struct AvatarAssets {
    /// `(body, face)` for each entry in [`AVATARS`], in the same order.
    avatars: Vec<(Handle<Image>, Handle<Image>)>,
    mouth: Handle<Image>,
}

impl AvatarAssets {
    fn images_for(&self, color: u8) -> (&Handle<Image>, &Handle<Image>) {
        let (body, face) = &self.avatars[usize::from(color) % self.avatars.len()];
        (body, face)
    }
}

/// Preload every avatar's images when Mimic starts.
pub(super) fn load_avatars(assets: Res<AssetServer>, mut commands: Commands) {
    commands.insert_resource(AvatarAssets {
        avatars: AVATARS
            .iter()
            .map(|avatar| (assets.load(avatar.body), assets.load(avatar.face)))
            .collect(),
        mouth: assets.load(MOUTH_IMAGE),
    });
}

/// How big an avatar is `secs` after it starts popping up, as a share of its full size: it
/// overshoots a little, then settles.
pub fn pop_scale(secs: f32) -> f32 {
    let t = (secs / POP_SECS).clamp(0.0, 1.0) - 1.0;
    1.0 + 2.7 * t * t * t + 1.7 * t * t
}

/// How far open the mouth is when the attempt is `loudness` (0 to 1) loud.
pub fn mouth_open(loudness: f32) -> f32 {
    MOUTH_CLOSED + (1.0 - MOUTH_CLOSED) * loudness.clamp(0.0, 1.0)
}

/// How high an avatar that scored `score` is off the floor `secs` after its score was revealed.
pub fn hop(secs: f32, score: u32) -> f32 {
    if score < GOOD_SCORE || !(0.0..HOP_SECS).contains(&secs) {
        return 0.0;
    }
    let fade = 1.0 - secs / HOP_SECS;
    (secs * PI * 2.5).sin().abs() * HOP_HEIGHT * fade
}

/// Put the avatar of the attempt playing on the stage, take it off when the attempt is over,
/// and animate it.
pub(super) fn update_stage(
    round: Option<Single<&MimicRound>>,
    view: Res<StageView>,
    panel: Res<Panel>,
    avatar_assets: Res<AvatarAssets>,
    mut avatars: Query<(Entity, &OnStage, &mut Transform), Without<Mouth>>,
    mut mouths: Query<&mut Transform, (With<Mouth>, Without<OnStage>)>,
    mut commands: Commands,
) {
    let attempt = round.as_ref().and_then(|round| match round.stage {
        MimicStage::Attempt(index) => round.scores.get(index),
        _ => None,
    });
    let wanted = attempt.zip(round.as_ref()).map(|(attempt, round)| OnStage {
        player: attempt.player,
        step: round.step,
    });
    let mut on_stage = false;
    for (entity, avatar, _) in &avatars {
        if Some(*avatar) == wanted {
            on_stage = true;
        } else {
            commands.entity(entity).despawn();
        }
    }
    let (Some(round), Some(attempt), Some(wanted)) = (round, attempt, wanted) else {
        return;
    };
    if !on_stage {
        let avatar = avatar_for(attempt.color);
        let (body, face) = avatar_assets.images_for(attempt.color);
        debug!(
            "{}'s avatar ({}) takes the Mimic stage",
            attempt.name, avatar.name
        );
        let size = Vec2::new(AVATAR_WIDTH, AVATAR_HEIGHT);
        commands.spawn((
            wanted,
            DespawnOnExit(PHASE),
            Sprite {
                custom_size: Some(size),
                color: player_color(attempt.color),
                ..Sprite::from_image(body.clone())
            },
            Transform::from_translation(AVATAR_POSITION.extend(AVATAR_Z))
                .with_scale(Vec3::splat(0.0)),
            children![
                (
                    Sprite {
                        custom_size: Some(size),
                        ..Sprite::from_image(face.clone())
                    },
                    Transform::from_xyz(0.0, 0.0, 0.01),
                ),
                (
                    Mouth,
                    Sprite {
                        custom_size: Some(MOUTH_SIZE),
                        ..Sprite::from_image(avatar_assets.mouth.clone())
                    },
                    Transform::from_translation(MOUTH_OFFSET.extend(0.02)).with_scale(Vec3::new(
                        1.0,
                        MOUTH_CLOSED,
                        1.0
                    )),
                ),
            ],
        ));
        return;
    }

    // Singing along while it plays: the mouth follows the attempt's bars.
    let loudness = if view.revealed {
        0.0
    } else {
        panel
            .attempt_bars(round.round, attempt.player)
            .and_then(|bars| bars.0.get(bars_played(view.elapsed)).copied())
            .unwrap_or(0.0)
    };
    let revealed_at = attempt.secs.min(round.step_secs);
    let since_reveal = view.elapsed - revealed_at;
    let score = attempt.similarity.score;
    let (open, tilt) = if !view.revealed {
        (
            mouth_open(loudness),
            (view.elapsed * 7.0).sin() * 0.08 * loudness,
        )
    } else if score >= GOOD_SCORE {
        (0.6, 0.0)
    } else if score <= POOR_SCORE {
        (
            MOUTH_CLOSED,
            -0.15 * (since_reveal / POP_SECS).clamp(0.0, 1.0),
        )
    } else {
        (MOUTH_CLOSED, 0.0)
    };
    for (_, _, mut transform) in &mut avatars {
        let lift = if view.revealed {
            hop(since_reveal, score)
        } else {
            0.0
        };
        transform.translation = (AVATAR_POSITION + Vec2::Y * lift).extend(AVATAR_Z);
        transform.rotation = Quat::from_rotation_z(tilt);
        transform.scale = Vec3::splat(SCALE * pop_scale(view.elapsed));
    }
    for mut transform in &mut mouths {
        transform.scale.y = open;
    }
}

#[cfg(test)]
mod tests {
    use super::{GOOD_SCORE, MOUTH_CLOSED, POP_SECS, hop, mouth_open, pop_scale};

    #[test]
    fn an_avatar_pops_up_past_full_size_then_settles() {
        assert!(pop_scale(0.0).abs() < 1e-6);
        let peak = (1..30)
            .map(|i| pop_scale(POP_SECS * i as f32 / 30.0))
            .fold(0.0f32, f32::max);
        assert!(peak > 1.0 && peak < 1.2, "{peak}");
        assert!((pop_scale(POP_SECS) - 1.0).abs() < 1e-6);
        assert!((pop_scale(5.0) - 1.0).abs() < 1e-6);
    }

    #[test]
    fn the_mouth_opens_wider_the_louder_the_attempt() {
        assert!((mouth_open(0.0) - MOUTH_CLOSED).abs() < 1e-6);
        assert!(mouth_open(0.5) > mouth_open(0.2));
        assert!((mouth_open(2.0) - 1.0).abs() < 1e-6);
    }

    #[test]
    fn only_a_good_score_hops_and_only_for_a_while() {
        assert!(hop(0.2, GOOD_SCORE) > 0.0);
        assert!(hop(0.2, GOOD_SCORE - 1).abs() < 1e-6);
        assert!(hop(10.0, 100).abs() < 1e-6);
        assert!(hop(-0.1, 100).abs() < 1e-6);
    }
}
