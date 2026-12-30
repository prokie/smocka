//! Local-only 3D visuals for 3D Shooter: first-person camera, cursor grab, emote anchors, and
//! sub-plugin orchestration. The HUD & name tags, arena with its sky and light, what's beyond its
//! walls, opponents, guns, weapon pads, flying paint and its splats, camera kicks and flashes,
//! being knocked out, and the kill feed have their own files in `visuals/`.
//!
//! Spectators get the same view and HUD through the eyes of the player they watch (see
//! [`spectate`](super::spectate)), and that player's name.

mod backdrop;
mod characters;
mod details;
mod feel;
mod gun;
mod hud;
mod kill_feed;
mod knockout;
mod paint;
mod props;
mod scenery;
mod splats;
mod tiles;
mod weapons;

use avian3d::physics_transform::PhysicsTransformSystems;
use bevy::prelude::*;
use bevy::window::{CursorOptions, PrimaryWindow};
use lightyear::prelude::input::native::InputMarker;

use super::PHASE;
use super::body::{Health, Shooter, ShooterState, look_rotation};
use super::config::{ARENA_HALF_X, ARENA_HALF_Z, EYE_HEIGHT, PLAYER_HEIGHT};
use super::shooter_input::{LookAngles, ShooterInput};
use super::sounds::Shooter3dSoundsPlugin;
use super::spectate::{Viewpoint, Watched};
use backdrop::BackdropPlugin;
use characters::CharactersPlugin;
use feel::{Feel, FeelPlugin};
use gun::{ViewGunPlugin, view_gun};
use hud::{Crosshair, HUD_BG, SCOREBOARD_BG, Shooter3dHudPlugin};
use kill_feed::KillFeedPlugin;
use knockout::{Down, KnockoutPlugin};
use paint::PaintPlugin;
use props::PropsPlugin;
use scenery::SceneryPlugin;
use smocka_shared::camera::{
    GameplayCamera, PlayerFov, apply_cursor_grab, gameplay_camera_3d, release_cursor,
};
use smocka_shared::display::DisplaySettings;
use smocka_shared::emotes::EmoteAnchor;
use smocka_shared::minigames::impact::{ShakeCameras, ShakyCamera, unfrozen};
use smocka_shared::minigames::lighting::{Glow, color_grading};
use smocka_shared::ui::MenuOverlay;
use splats::PaintSplatsPlugin;
use weapons::WeaponPadsPlugin;

/// Behind everything until the arena is known, and with it the sky.
const SKY_COLOR: Color = Color::srgb(0.50, 0.76, 0.95);
/// The glow around bright things. Only what's brighter than anything in plain sunlight gets one, so
/// the rest stays sharp.
const GLOW: Glow = Glow {
    above: 2.6,
    strength: 0.35,
};
/// Makes up for the colour that tonemapping takes away.
const SATURATION: f32 = 1.45;
/// How far a full shake turns the camera (radians).
const SHAKE_ANGLE: f32 = 4.5_f32.to_radians();
/// Offset from the capsule centre to the player's eye level.
const EYE_OFFSET_Y: f32 = EYE_HEIGHT - PLAYER_HEIGHT * 0.5;
/// Height above a player's capsule centre where their floating name tag is anchored.
const NAME_TAG_HEIGHT: f32 = PLAYER_HEIGHT * 0.5 + 0.35;
/// Where the camera waits until there's a player to see through: up in a corner, over every
/// arena's walls and blocks.
const WAITING_VIEW: Vec3 = Vec3::new(-ARENA_HALF_X, 13.0, -ARENA_HALF_Z);

/// Spawns the 3D camera, the arena with its sky and light, opponents, paint balls, HUD, and
/// manages cursor grab while in [`PHASE`]. Kept separate from
/// [`Shooter3dPlugin`](super::Shooter3dPlugin) so headless tests never touch rendering or windows.
pub struct Shooter3dVisualsPlugin;

impl Plugin for Shooter3dVisualsPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            Shooter3dSoundsPlugin,
            Shooter3dHudPlugin,
            FeelPlugin,
            KillFeedPlugin,
            KnockoutPlugin,
            CharactersPlugin,
            ViewGunPlugin,
            WeaponPadsPlugin,
            PaintPlugin,
            PaintSplatsPlugin,
            SceneryPlugin,
            PropsPlugin,
            BackdropPlugin,
        ));
        app.add_systems(OnEnter(PHASE), spawn_camera);
        app.add_systems(OnExit(PHASE), release_cursor);
        app.add_systems(
            Update,
            (sync_cursor_grab, sync_shooter_emote_anchors).run_if(in_state(PHASE)),
        );
        app.add_systems(
            PostUpdate,
            follow_viewed_player
                .after(PhysicsTransformSystems::PositionToTransform)
                .before(ShakeCameras)
                .run_if(in_state(PHASE))
                .run_if(unfrozen),
        );
    }
}

fn sync_shooter_emote_anchors(
    viewpoint: Viewpoint,
    mut shooters: Query<(Entity, &Shooter, &Health, Option<&mut EmoteAnchor>)>,
    mut commands: Commands,
) {
    let height = PLAYER_HEIGHT * 0.5 + 0.45;
    let viewed = viewpoint.player();
    for (entity, shooter, health, anchor) in &mut shooters {
        let active = health.is_alive() && viewed != Some(shooter.owner);
        match anchor {
            Some(mut anchor) => {
                if anchor.active != active {
                    anchor.active = active;
                }
            }
            None => {
                let mut anchor = EmoteAnchor::head_3d(shooter.owner, height);
                anchor.active = active;
                commands.entity(entity).insert(anchor);
            }
        }
    }
}

/// Grab the cursor while actively playing in a focused window with no overlay menu open; release
/// it immediately on Esc/menu, focus loss, or leaving the phase. Spectators, who don't aim, keep
/// theirs.
fn sync_cursor_grab(
    mut window: Option<Single<(&Window, &mut CursorOptions), With<PrimaryWindow>>>,
    overlays: Query<(), MenuOverlay>,
    own_player: Query<(), With<InputMarker<ShooterInput>>>,
) {
    let Some((window, cursor)) = window.as_deref_mut() else {
        return;
    };
    let should_grab = window.focused && overlays.is_empty() && !own_player.is_empty();
    apply_cursor_grab(cursor, should_grab);
}

fn spawn_camera(mut commands: Commands, display: Option<Res<DisplaySettings>>) {
    let display = display.map(|display| *display).unwrap_or_default();
    let mut camera = commands.spawn((
        gameplay_camera_3d(PHASE),
        PlayerFov,
        ShakyCamera::turning(SHAKE_ANGLE),
        GLOW,
        color_grading(0.0, SATURATION, 1.06),
        Projection::Perspective(PerspectiveProjection {
            fov: display.fov_radians(),
            ..default()
        }),
        Camera {
            clear_color: ClearColorConfig::Custom(SKY_COLOR),
            ..default()
        },
        Transform::from_translation(WAITING_VIEW).looking_at(Vec3::ZERO, Vec3::Y),
    ));
    camera.with_child(view_gun());
}

/// Every player's drawn position and look angles, and whether it's this peer's own.
type PlayerView = (
    &'static Shooter,
    &'static ShooterState,
    &'static Transform,
    Has<InputMarker<ShooterInput>>,
);

/// Keep the first-person camera pinned to a player's smoothed eye position. For the local player
/// it's oriented by the instant local [`LookAngles`], so rollback corrections never jerk the view;
/// for a player a spectator watches, by where they look. [`Feel`] kicks it on top of that, and
/// [`Down`] lays it on the floor once they're knocked out.
fn follow_viewed_player(
    feel: Res<Feel>,
    down: Res<Down>,
    look: Res<LookAngles>,
    watched: Res<Watched>,
    players: Query<PlayerView, Without<GameplayCamera>>,
    mut camera: Option<Single<&mut Transform, With<GameplayCamera>>>,
) {
    let viewed = players
        .iter()
        .find(|(shooter, _, _, own)| watched.sees_through(shooter, *own));
    let (Some((_, state, player, own)), Some(camera)) = (viewed, camera.as_deref_mut()) else {
        return;
    };
    let eyes = player.translation + Vec3::Y * EYE_OFFSET_Y;
    let looking = if own && look.initialized {
        look.rotation()
    } else {
        look_rotation(state.yaw, state.pitch)
    };
    let standing = Transform::from_translation(eyes).with_rotation(looking * feel.turn());
    **camera = down.view(standing);
}

#[cfg(test)]
mod tests {
    use bevy::prelude::*;
    use lightyear::prelude::PeerId;
    use lightyear::prelude::input::native::InputMarker;

    use super::{Down, EYE_OFFSET_Y, Feel, follow_viewed_player};
    use crate::body::{Shooter, ShooterState, look_rotation};
    use crate::spectate::Watched;
    use crate::{LookAngles, ShooterInput};
    use smocka_shared::camera::{GameplayCamera, PlayerFov};
    use smocka_shared::display::DisplaySettings;

    const ADA: PeerId = PeerId::Netcode(1);
    const BO: PeerId = PeerId::Netcode(2);

    fn spawn_player(world: &mut World, owner: PeerId, at: Vec3, yaw: f32) -> Entity {
        world
            .spawn((
                Shooter {
                    owner,
                    name: String::new(),
                    color: 0,
                    team: None,
                },
                ShooterState {
                    yaw,
                    pitch: 0.2,
                    grounded: true,
                    life: 0,
                },
                Transform::from_translation(at),
            ))
            .id()
    }

    fn camera_after_following(world: &mut World) -> Transform {
        world.run_system_cached(follow_viewed_player).unwrap();
        *world
            .query_filtered::<&Transform, With<GameplayCamera>>()
            .single(world)
            .unwrap()
    }

    #[test]
    fn camera_sees_through_your_own_eyes_or_the_watched_players() {
        let eye = Vec3::Y * EYE_OFFSET_Y;
        let mut world = World::new();
        world.init_resource::<Feel>();
        world.init_resource::<Down>();
        world.init_resource::<LookAngles>();
        world.init_resource::<Watched>();
        world.spawn((GameplayCamera, Transform::from_xyz(9.0, 9.0, 9.0)));
        let ada = spawn_player(&mut world, ADA, Vec3::new(1.0, 0.9, 2.0), 0.5);
        spawn_player(&mut world, BO, Vec3::new(-3.0, 0.9, 4.0), -1.0);

        // Nobody to look through yet: the camera stays put.
        let camera = camera_after_following(&mut world);
        assert_eq!(camera.translation, Vec3::splat(9.0));

        // Watching Bo: from Bo's eyes, looking where Bo does.
        world.resource_mut::<Watched>().0 = Some(BO);
        let camera = camera_after_following(&mut world);
        assert_eq!(camera.translation, Vec3::new(-3.0, 0.9, 4.0) + eye);
        assert!(camera.rotation.angle_between(look_rotation(-1.0, 0.2)) < 1e-3);

        // Playing as Ada: from Ada's eyes, looking along this peer's own look angles.
        world.resource_mut::<Watched>().0 = None;
        world
            .entity_mut(ada)
            .insert(InputMarker::<ShooterInput>::default());
        world.resource_mut::<LookAngles>().set(1.5, -0.3);
        let camera = camera_after_following(&mut world);
        assert_eq!(camera.translation, Vec3::new(1.0, 0.9, 2.0) + eye);
        assert!(camera.rotation.angle_between(look_rotation(1.5, -0.3)) < 1e-3);
    }

    #[test]
    fn the_camera_sees_as_wide_as_the_display_settings_say() {
        let mut world = World::new();
        world.insert_resource(DisplaySettings {
            fov_degrees: 80,
            ..default()
        });
        let camera = world
            .spawn((
                GameplayCamera,
                PlayerFov,
                Projection::Perspective(PerspectiveProjection::default()),
            ))
            .id();

        world
            .run_system_cached(smocka_shared::camera::sync_player_fov)
            .unwrap();

        let Projection::Perspective(perspective) = world.get::<Projection>(camera).unwrap() else {
            panic!("expected perspective projection");
        };
        assert!((perspective.fov - 80.0_f32.to_radians()).abs() < 1e-5);
    }
}
