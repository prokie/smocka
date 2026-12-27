//! Quick-emote input, world-space speech bubbles, HUD emote feed, clickable lobby keybar and
//! pop sound.
//!
//! During a minigame, an emote from a player who has an active entity on the field (car, gunner,
//! paddle or wrestler) pops in a bouncy speech bubble right above them and follows them smoothly.
//! In the 3D minigames that's a flat picture in the arena that turns to the camera, so walls hide
//! it. Everywhere else (lobby, setup, waiting screens, Mimic, or spectators / knocked-out players
//! during a minigame, and the player whose eyes you see through in 3D Shooter) the emote appears
//! as a compact pill in the top-right HUD feed.

use std::f32::consts::TAU;
use std::time::Duration;

use bevy::ecs::system::SystemParam;
use bevy::input_focus::InputFocus;
use bevy::light::NotShadowCaster;
use bevy::picking::Pickable;
use bevy::picking::hover::Hovered;
use bevy::prelude::*;
use bevy::text::EditableText;
use bevy::ui_widgets::Button;
use lightyear::prelude::PeerId;

use super::MenuButton;
use super::controls::ControlsScreen;
use super::display::DisplayScreen;
use super::minigame_settings::MinigameSettingsScreen;
use super::notices::NOTICE_BACKGROUND;
use super::party_games::PartyGamesScreen;
use super::session_menu::SessionMenuScreen;
use super::sound::SoundScreen;
use super::widgets::{BUTTON_COLOR, HINT_COLOR, HiddenUnderSettings, label};
use crate::app_state::AppState;
use crate::camera::GameplayCamera;
use crate::controls::InputDevice;
use crate::emotes::{BUBBLE_IMAGE, EMOTE_SOUND, Emote, EmoteReceived, SendEmote};
use crate::minigames::Minigame;
use crate::minigames::curvefever::curve::{CurveAlive, CurveHead};
use crate::minigames::dodge;
use crate::minigames::dodge::dodger::Dodger;
use crate::minigames::melee;
use crate::minigames::melee::body::{Fighter, Health as MeleeHealth};
use crate::minigames::minigolf;
use crate::minigames::minigolf::ball::{BallPhase, BallState, GolfBall};
use crate::minigames::obstacle_course;
use crate::minigames::obstacle_course::runner::Runner;
use crate::minigames::pong_royale::ViewerView as RoyaleViewerView;
use crate::minigames::pong_royale::paddles::Paddle as RoyalePaddle;
use crate::minigames::racing::car::Car;
use crate::minigames::shooter3d;
use crate::minigames::shooter3d::body::{Health, Shooter};
use crate::minigames::shooter3d::config::PLAYER_HEIGHT;
use crate::minigames::shooter3d::spectate::Viewpoint;
use crate::minigames::shootout::gunner::Gunner;
use crate::minigames::skiing::skier::Skier;
use crate::minigames::sumo::wrestler::SumoWrestler;
use crate::minigames::two_player_pong::paddles::Paddle as PongPaddle;
use crate::players::player_color;
use crate::session::SessionPhase;
use crate::sound::play_varied_sound;

/// Quick-emote HUD bar, pop sound, world-space speech bubbles, and HUD emote pills.
pub(super) struct EmotesMenuPlugin;

impl Plugin for EmotesMenuPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Startup, load_emote_assets);
        app.add_systems(OnEnter(AppState::InSession), spawn_emote_hud);
        app.add_observer(on_emote_received);
        app.add_systems(
            Update,
            (
                send_emote_on_input,
                sync_emote_bar_visibility,
                update_emote_bar_hints,
                sync_emote_feed_position,
                expire_hud_emote_pills,
            )
                .run_if(in_state(AppState::InSession)),
        );
        app.add_systems(
            PostUpdate,
            (animate_world_bubbles, animate_head_bubbles)
                .before(TransformSystems::Propagate)
                .run_if(in_state(AppState::InSession)),
        );
    }
}

/// How long a world-space speech bubble stays visible before despawning.
const WORLD_BUBBLE_DURATION: Duration = Duration::from_millis(2350);
/// How long a HUD emote pill stays visible before despawning.
const HUD_PILL_DURATION: Duration = Duration::from_millis(2600);
/// Maximum simultaneous HUD emote pills in the top-right feed.
const MAX_HUD_PILLS: usize = 4;

/// Size of the speech bubble and emote icon in world units (640×360 virtual screen).
const WORLD_BUBBLE_SIZE: f32 = 28.0;
const WORLD_ICON_SIZE: f32 = 17.5;
/// Vertical offset above the player's entity, in world units.
const WORLD_BUBBLE_OFFSET_Y: f32 = 24.0;
/// Gentle float bob amplitude, in world units.
const WORLD_BOB_AMPLITUDE: f32 = 1.6;
/// Drawn well above cars, gunners, paddles, health bars and sudden-death borders.
const WORLD_BUBBLE_Z: f32 = 10.0;

/// Pop-in duration and fade-out duration for world bubbles, in seconds.
const POP_IN_SECS: f32 = 0.18;
const FADE_OUT_SECS: f32 = 0.30;

/// How wide the speech bubble and emote icon are over a head in the 3D minigames, in metres, seen
/// from up to [`HEAD_BUBBLE_DISTANCE`] away. Further off they grow, to stay as big on screen.
const HEAD_BUBBLE_SIZE: f32 = 0.6;
const HEAD_ICON_SIZE: f32 = 0.375;
const HEAD_BUBBLE_DISTANCE: f32 = 7.0;
/// How high above a 3D Shooter player's middle the bottom of the bubble is, clear of the name tag.
const SHOOTER_BUBBLE_HEIGHT: f32 = PLAYER_HEIGHT * 0.5 + 0.45;
/// How high above a dodger's feet it is, clear of its name and hearts.
const DODGER_BUBBLE_HEIGHT: f32 = dodge::config::PLAYER_HEIGHT + 1.3;
/// How high above a Sumo wrestler's feet the bubble sits, clear of its topknot and name tag.
const SUMO_BUBBLE_HEIGHT: f32 = 1.65;
/// How high above a 3D Racing car the bubble sits.
const RACING_BUBBLE_HEIGHT: f32 = 0.95;
/// How high above a skier's skis the bubble sits, clear of the name tag.
const SKIER_BUBBLE_HEIGHT: f32 = 2.6;
/// How high above a paddle on a table the bubble sits, and above a curve's head. They're seen from
/// high up, so it's this high to be above them on screen too.
const PADDLE_BUBBLE_HEIGHT: f32 = 2.1;
/// How far inward (toward the table centre) the bubble leans for whichever Pong Royale paddle is
/// visually at the top of the screen, so it isn't clipped above the view or covering the paddle.
const ROYALE_TOP_BUBBLE_LEAN: f32 = 2.5;
/// How far towards the middle of the table the bubble leans over Pong's paddles, which are at the
/// edges of the screen.
const PONG_BUBBLE_LEAN: f32 = 1.5;
const CURVE_BUBBLE_HEIGHT: f32 = 0.9;
/// How high above a Melee fighter's feet the bubble sits, clear of its head and name tag.
const MELEE_BUBBLE_HEIGHT: f32 = melee::config::PLAYER_HEIGHT + 0.55;
/// How high above a Minigolf ball the bubble sits, clear of the aiming line.
const MINIGOLF_BUBBLE_HEIGHT: f32 = 0.75;
/// How high above an Obstacle Course runner's feet the bubble sits, clear of its head.
const OBSTACLE_COURSE_BUBBLE_HEIGHT: f32 = obstacle_course::config::RUNNER_HEIGHT + 0.65;

/// Where the emote feed starts from the top, and where it does in 3D Shooter (below the kill feed)
/// and Minigolf (below the live leaderboard).
const FEED_TOP: Val = Val::Px(56.0);
const FEED_TOP_BELOW_KILLS: Val = Val::Px(172.0);
const FEED_TOP_BELOW_LEADERBOARD: Val = Val::Px(220.0);

/// Gentle volume for the emote pop effect.
const EMOTE_SOUND_VOLUME: f32 = 0.35;

/// Preloaded emote icons, speech bubble and pop sound.
#[derive(Resource)]
pub(super) struct EmoteAssets {
    bubble: Handle<Image>,
    icons: [Handle<Image>; 4],
    sound: Handle<AudioSource>,
}

impl EmoteAssets {
    fn icon(&self, emote: Emote) -> Handle<Image> {
        self.icons[emote as usize].clone()
    }
}

/// Top-right container where HUD emote pills stack cleanly (below single-line corner HUDs).
#[derive(Component)]
pub struct EmoteFeedArea;

/// One emote pill in [`EmoteFeedArea`], despawned when its timer finishes.
#[derive(Component)]
pub struct HudEmotePill(Timer);

/// Bottom-right compact clickable emote keybar (`1`–`4`), hidden during gameplay so it never
/// overlaps minigame HUDs such as Racing's minimap.
#[derive(Component)]
pub struct EmoteBar;

/// A world-space speech bubble floating above `target` (or drifting gently upward from its last
/// position if `target` despawns mid-bubble).
#[derive(Component)]
pub struct WorldEmoteBubble {
    player: PeerId,
    target: Entity,
    last_pos: Vec2,
    elapsed: f32,
    duration: f32,
}

/// A speech bubble over the head of `target` in a 3D minigame, always turned to the camera. Stays
/// where it was if `target` is knocked out or leaves mid-bubble.
#[derive(Component)]
pub struct HeadEmoteBubble {
    player: PeerId,
    target: Entity,
    /// Where its bottom is from where `target` is.
    offset: Vec3,
    /// Where `target` was last seen.
    last_pos: Vec3,
    elapsed: f32,
    /// The bubble's and the icon's, to fade them.
    materials: [Handle<StandardMaterial>; 2],
}

/// Marker on the emote icon child sprite inside a [`WorldEmoteBubble`], so its alpha fades in lockstep.
#[derive(Component)]
pub(super) struct WorldEmoteIcon;

/// Preload emote textures and sound once on startup.
pub(super) fn load_emote_assets(assets: Res<AssetServer>, mut commands: Commands) {
    commands.insert_resource(EmoteAssets {
        bubble: assets.load(BUBBLE_IMAGE),
        icons: Emote::ALL.map(|emote| assets.load(emote.image())),
        sound: assets.load(EMOTE_SOUND),
    });
}

#[derive(Component, Clone, Copy)]
struct EmoteKeyHint(Emote);

/// Spawn the in-session HUD emote feed and the compact bottom-right emote keybar.
pub(super) fn spawn_emote_hud(assets: Option<Res<EmoteAssets>>, mut commands: Commands) {
    commands.spawn((
        EmoteFeedArea,
        DespawnOnExit(AppState::InSession),
        Pickable::IGNORE,
        Node {
            position_type: PositionType::Absolute,
            top: FEED_TOP,
            right: px(14),
            flex_direction: FlexDirection::Column,
            align_items: AlignItems::FlexEnd,
            row_gap: px(6),
            ..default()
        },
    ));

    let Some(assets) = assets else {
        return;
    };

    commands
        .spawn((
            EmoteBar,
            HiddenUnderSettings,
            DespawnOnExit(AppState::InSession),
            Pickable::IGNORE,
            Node {
                position_type: PositionType::Absolute,
                right: px(12),
                bottom: px(8),
                flex_direction: FlexDirection::Row,
                align_items: AlignItems::Center,
                column_gap: px(6),
                ..default()
            },
        ))
        .with_children(|bar| {
            for emote in Emote::ALL {
                bar.spawn((
                    MenuButton::Emote(emote),
                    Button,
                    Hovered::default(),
                    Node {
                        padding: UiRect::axes(px(7), px(4)),
                        column_gap: px(5),
                        align_items: AlignItems::Center,
                        border_radius: BorderRadius::all(px(6)),
                        ..default()
                    },
                    BackgroundColor(BUTTON_COLOR),
                    children![
                        (
                            EmoteKeyHint(emote),
                            label(emote.key_label(), 13.0, HINT_COLOR)
                        ),
                        (
                            Pickable::IGNORE,
                            ImageNode::new(assets.icon(emote)),
                            Node {
                                width: px(20),
                                height: px(20),
                                ..default()
                            },
                        ),
                    ],
                ));
            }
        });
}

fn update_emote_bar_hints(
    device: Option<Res<InputDevice>>,
    mut hints: Query<(&EmoteKeyHint, &mut Text)>,
) {
    let active = device.as_deref().copied().unwrap_or_default();
    for (EmoteKeyHint(emote), mut text) in &mut hints {
        let shown = match active {
            InputDevice::KeyboardMouse => emote.key_label(),
            InputDevice::Gamepad => emote.gamepad_label(),
        };
        if text.0 != shown {
            text.0 = shown.into();
        }
    }
}

/// Show the bottom-right clickable emote bar on menu/waiting screens and hide it during active
/// minigames (where keys `1`–`4` and D-pad still work without cluttering gameplay corners).
pub(super) fn sync_emote_bar_visibility(
    phase: Option<Res<State<SessionPhase>>>,
    mut bars: Query<&mut Node, With<EmoteBar>>,
) {
    let playing = phase.is_some_and(|phase| phase.get().is_minigame());
    let expected = if playing {
        Display::None
    } else {
        Display::Flex
    };
    for mut node in &mut bars {
        if node.display != expected {
            node.display = expected;
        }
    }
}

/// Keep the emote feed clear of 3D Shooter's kill feed and Minigolf's top-right leaderboard.
fn sync_emote_feed_position(
    phase: Option<Res<State<SessionPhase>>>,
    mut feeds: Query<&mut Node, With<EmoteFeedArea>>,
) {
    let expected = match phase.as_deref().map(|phase| *phase.get()) {
        Some(p) if p == shooter3d::PHASE => FEED_TOP_BELOW_KILLS,
        Some(p) if p == minigolf::PHASE => FEED_TOP_BELOW_LEADERBOARD,
        _ => FEED_TOP,
    };
    for mut node in &mut feeds {
        if node.top != expected {
            node.top = expected;
        }
    }
}

/// Maps keyboard `1`–`4` (and numpad `1`–`4`) presses to an [`Emote`].
fn pressed_keyboard_emote(keys: &ButtonInput<KeyCode>) -> Option<Emote> {
    const KEY_MAP: [([KeyCode; 2], Emote); 4] = [
        ([KeyCode::Digit1, KeyCode::Numpad1], Emote::Haha),
        ([KeyCode::Digit2, KeyCode::Numpad2], Emote::Nice),
        ([KeyCode::Digit3, KeyCode::Numpad3], Emote::Whoa),
        ([KeyCode::Digit4, KeyCode::Numpad4], Emote::Salt),
    ];
    for (codes, emote) in KEY_MAP {
        if keys.any_just_pressed(codes) {
            return Some(emote);
        }
    }
    None
}

/// Maps gamepad D-pad presses to an [`Emote`].
fn pressed_gamepad_emote(gamepads: &Query<&Gamepad>) -> Option<Emote> {
    const PAD_MAP: [(GamepadButton, Emote); 4] = [
        (GamepadButton::DPadUp, Emote::Haha),
        (GamepadButton::DPadRight, Emote::Nice),
        (GamepadButton::DPadDown, Emote::Whoa),
        (GamepadButton::DPadLeft, Emote::Salt),
    ];
    for gamepad in gamepads {
        for (button, emote) in PAD_MAP {
            if gamepad.just_pressed(button) {
                return Some(emote);
            }
        }
    }
    None
}

/// Maps keyboard `1`–`4` (and numpad `1`–`4`) or gamepad D-pad presses to an [`Emote`].
#[cfg(test)]
pub fn pressed_emote(keys: &ButtonInput<KeyCode>, gamepads: &Query<&Gamepad>) -> Option<Emote> {
    pressed_keyboard_emote(keys).or_else(|| pressed_gamepad_emote(gamepads))
}

/// Modal overlays that suppress quick-emote hotkeys while open.
#[derive(SystemParam)]
pub(super) struct EmoteBlockers<'w, 's> {
    phase: Option<Res<'w, State<SessionPhase>>>,
    session_menu: Query<'w, 's, (), With<SessionMenuScreen>>,
    controls: Query<'w, 's, (), With<ControlsScreen>>,
    display: Query<'w, 's, (), With<DisplayScreen>>,
    sound: Query<'w, 's, (), With<SoundScreen>>,
    settings: Query<'w, 's, (), With<MinigameSettingsScreen>>,
    party_games: Query<'w, 's, (), With<PartyGamesScreen>>,
    text_fields: Query<'w, 's, (), With<EditableText>>,
    focus: Option<Res<'w, InputFocus>>,
}

impl EmoteBlockers<'_, '_> {
    fn blocked(&self) -> bool {
        !self.session_menu.is_empty()
            || !self.controls.is_empty()
            || !self.display.is_empty()
            || !self.sound.is_empty()
            || !self.settings.is_empty()
            || !self.party_games.is_empty()
            || self
                .focus
                .as_ref()
                .and_then(|focus| focus.get())
                .is_some_and(|entity| self.text_fields.contains(entity))
    }

    fn dpad_navigates_menu(&self) -> bool {
        self.phase.as_deref().is_some_and(|p| {
            matches!(
                p.get(),
                SessionPhase::Lobby | SessionPhase::Setup(_) | SessionPhase::Board
            )
        })
    }
}

/// Sends a quick emote whenever the player presses `1`–`4` or a D-pad direction during a session.
/// On Lobby/Setup screens, the D-pad drives menu navigation instead, while `1`–`4` still emote.
pub(super) fn send_emote_on_input(
    keys: Res<ButtonInput<KeyCode>>,
    gamepads: Query<&Gamepad>,
    blockers: EmoteBlockers,
    mut commands: Commands,
) {
    if blockers.blocked() {
        return;
    }
    let emote = pressed_keyboard_emote(&keys).or_else(|| {
        (!blockers.dpad_navigates_menu())
            .then(|| pressed_gamepad_emote(&gamepads))
            .flatten()
    });
    if let Some(emote) = emote {
        commands.queue(SendEmote(emote));
    }
}

/// The gunners of Shootout, the only 2D action minigame, for anchoring speech bubbles, and the
/// bubbles there are.
#[derive(SystemParam)]
pub(super) struct MinigameTargets<'w, 's> {
    bubbles: Query<'w, 's, (Entity, &'static WorldEmoteBubble)>,
    gunners: Query<'w, 's, (Entity, &'static Gunner, &'static Transform), With<Sprite>>,
}

impl MinigameTargets<'_, '_> {
    fn find(&self, player: PeerId) -> Option<(Entity, Vec2)> {
        self.gunners
            .iter()
            .find(|(_, gunner, _)| gunner.owner == player)
            .map(|(entity, _, at)| (entity, at.translation.truncate()))
    }
}

/// What a speech bubble over a head in the 3D minigames needs. The assets are optional, so the emote
/// feed works without a 3D renderer.
#[derive(SystemParam)]
pub(super) struct HeadBubbles<'w, 's> {
    viewpoint: Viewpoint<'w, 's>,
    shooters: Query<
        'w,
        's,
        (
            Entity,
            &'static Shooter,
            &'static Health,
            &'static Transform,
        ),
    >,
    dodgers: Query<'w, 's, (Entity, &'static Dodger, &'static Transform)>,
    sumo_wrestlers: Query<'w, 's, (Entity, &'static SumoWrestler, &'static Transform)>,
    racing_cars: Query<'w, 's, (Entity, &'static Car, &'static Transform)>,
    skiers: Query<'w, 's, (Entity, &'static Skier, &'static Transform)>,
    pong_paddles: Query<'w, 's, (Entity, &'static PongPaddle, &'static Transform)>,
    royale_paddles: Query<'w, 's, (Entity, &'static RoyalePaddle, &'static Transform)>,
    royale_viewer: Option<Res<'w, RoyaleViewerView>>,
    curve_heads: Query<
        'w,
        's,
        (
            Entity,
            &'static CurveHead,
            &'static CurveAlive,
            &'static Transform,
        ),
    >,
    melee_fighters: Query<
        'w,
        's,
        (
            Entity,
            &'static Fighter,
            &'static MeleeHealth,
            &'static Transform,
        ),
    >,
    golf_balls: Query<
        'w,
        's,
        (
            Entity,
            &'static GolfBall,
            &'static BallState,
            &'static Transform,
        ),
    >,
    obstacle_runners: Query<'w, 's, (Entity, &'static Runner, &'static Transform)>,
    existing: Query<'w, 's, (Entity, &'static HeadEmoteBubble)>,
    meshes: Option<ResMut<'w, Assets<Mesh>>>,
    materials: Option<ResMut<'w, Assets<StandardMaterial>>>,
}

impl HeadBubbles<'_, '_> {
    /// `player`'s figure (or paddle, or curve), where it is, and how far from that a bubble goes.
    /// `None` if there's nothing to see: they're knocked out, or the one this peer sees through in
    /// 3D Shooter.
    fn find(&self, player: PeerId) -> Option<(Entity, Vec3, Vec3)> {
        let seen_through = self.viewpoint.player() == Some(player);
        let shooter = self
            .shooters
            .iter()
            .filter(|_| !seen_through)
            .find(|(_, shooter, health, _)| shooter.owner == player && health.is_alive())
            .map(|(entity, _, _, at)| (entity, at.translation, Vec3::Y * SHOOTER_BUBBLE_HEIGHT));
        let dodger = || {
            self.dodgers
                .iter()
                .find(|(_, dodger, _)| dodger.owner == player)
                .map(|(entity, _, at)| (entity, at.translation, Vec3::Y * DODGER_BUBBLE_HEIGHT))
        };
        let wrestler = || {
            self.sumo_wrestlers
                .iter()
                .find(|(_, wrestler, _)| wrestler.owner == player)
                .map(|(entity, _, at)| (entity, at.translation, Vec3::Y * SUMO_BUBBLE_HEIGHT))
        };
        let car = || {
            self.racing_cars
                .iter()
                .find(|(_, car, _)| car.owner == player)
                .map(|(entity, _, at)| (entity, at.translation, Vec3::Y * RACING_BUBBLE_HEIGHT))
        };
        let skier = || {
            self.skiers
                .iter()
                .find(|(_, skier, _)| skier.owner == player)
                .map(|(entity, _, at)| (entity, at.translation, Vec3::Y * SKIER_BUBBLE_HEIGHT))
        };
        let pong_paddle = || {
            self.pong_paddles
                .iter()
                .find(|(_, paddle, _)| paddle.owner == player)
                .map(|(entity, _, at)| {
                    let at = at.translation;
                    let lean = -at.x.signum() * PONG_BUBBLE_LEAN;
                    (entity, at, Vec3::new(lean, PADDLE_BUBBLE_HEIGHT, 0.0))
                })
        };
        let royale_paddle = || {
            let viewer_yaw = self
                .royale_viewer
                .as_deref()
                .map_or(0.0, |viewer| viewer.yaw);
            let screen_up = Quat::from_rotation_y(viewer_yaw) * Vec3::NEG_Z;
            self.royale_paddles
                .iter()
                .find(|(_, paddle, _)| paddle.owner == player)
                .map(|(entity, _, at)| {
                    let outward =
                        Vec3::new(at.translation.x, 0.0, at.translation.z).normalize_or_zero();
                    let offset = if outward.dot(screen_up) > 0.5 {
                        -outward * ROYALE_TOP_BUBBLE_LEAN
                    } else {
                        Vec3::Y * PADDLE_BUBBLE_HEIGHT
                    };
                    (entity, at.translation, offset)
                })
        };
        let curve = || {
            self.curve_heads
                .iter()
                .find(|(_, head, alive, _)| head.owner == player && alive.0)
                .map(|(entity, _, _, at)| (entity, at.translation, Vec3::Y * CURVE_BUBBLE_HEIGHT))
        };
        let melee_fighter = || {
            self.melee_fighters
                .iter()
                .find(|(_, fighter, health, _)| fighter.owner == player && health.is_alive())
                .map(|(entity, _, _, at)| (entity, at.translation, Vec3::Y * MELEE_BUBBLE_HEIGHT))
        };
        let golf_ball = || {
            self.golf_balls
                .iter()
                .find(|(_, ball, state, _)| {
                    ball.owner == player && state.phase != BallPhase::StrokeLimit
                })
                .map(|(entity, _, _, at)| {
                    (entity, at.translation, Vec3::Y * MINIGOLF_BUBBLE_HEIGHT)
                })
        };
        let obstacle_runner = || {
            self.obstacle_runners
                .iter()
                .find(|(_, runner, _)| runner.owner == player)
                .map(|(entity, _, at)| {
                    (
                        entity,
                        at.translation,
                        Vec3::Y * OBSTACLE_COURSE_BUBBLE_HEIGHT,
                    )
                })
        };
        shooter
            .or_else(dodger)
            .or_else(wrestler)
            .or_else(car)
            .or_else(skier)
            .or_else(pong_paddle)
            .or_else(royale_paddle)
            .or_else(curve)
            .or_else(melee_fighter)
            .or_else(golf_ball)
            .or_else(obstacle_runner)
    }

    /// Pop `icon` over `player`'s head in the minigame played in `phase`, replacing the last one.
    /// Returns whether there's a head to see (see [`find`](Self::find)).
    fn pop(
        &mut self,
        commands: &mut Commands,
        phase: SessionPhase,
        player: PeerId,
        [bubble, icon]: [Handle<Image>; 2],
    ) -> bool {
        let Some((target, at, offset)) = self.find(player) else {
            return false;
        };
        let (Some(meshes), Some(materials)) = (&mut self.meshes, &mut self.materials) else {
            return false;
        };
        for (entity, existing) in &self.existing {
            if existing.player == player {
                commands.entity(entity).despawn();
            }
        }
        let mut picture = |image: Handle<Image>, depth_bias: f32| {
            materials.add(StandardMaterial {
                base_color_texture: Some(image),
                unlit: true,
                alpha_mode: AlphaMode::Blend,
                depth_bias,
                ..default()
            })
        };
        let bubble = picture(bubble, 0.0);
        // Drawn after the bubble it's on.
        let icon = picture(icon, 1.0);
        commands.spawn((
            HeadEmoteBubble {
                player,
                target,
                offset,
                last_pos: at,
                elapsed: 0.0,
                materials: [bubble.clone(), icon.clone()],
            },
            DespawnOnExit(phase),
            Mesh3d(meshes.add(Rectangle::from_length(HEAD_BUBBLE_SIZE))),
            MeshMaterial3d(bubble),
            NotShadowCaster,
            Transform::from_translation(at).with_scale(Vec3::ZERO),
            children![(
                Mesh3d(meshes.add(Rectangle::from_length(HEAD_ICON_SIZE))),
                MeshMaterial3d(icon),
                NotShadowCaster,
                Transform::from_xyz(0.0, HEAD_BUBBLE_SIZE * 0.064, 0.01),
            )],
        ));
        true
    }
}

/// Observer: displays an incoming [`EmoteReceived`] either above the player's minigame entity or
/// in the top-right HUD feed, and plays the soft pop sound (except during Mimic).
pub(super) fn on_emote_received(
    trigger: On<EmoteReceived>,
    assets: Option<Res<EmoteAssets>>,
    phase: Option<Res<State<SessionPhase>>>,
    targets: MinigameTargets,
    mut heads: HeadBubbles,
    feed_areas: Query<(Entity, Option<&Children>), With<EmoteFeedArea>>,
    mut commands: Commands,
) {
    let Some(assets) = assets else {
        return;
    };
    let event = trigger.event();
    let current_phase = phase.as_ref().map(|state| *state.get());

    // Keep Mimic's audio completely clean so emotes never bleed into microphone recordings.
    if current_phase != Some(SessionPhase::Playing(Minigame::Mimic)) {
        play_varied_sound(&mut commands, &assets.sound, EMOTE_SOUND_VOLUME);
    }

    if let Some(current_phase) = current_phase
        && current_phase.is_minigame()
        && let Some((target, pos)) = targets.find(event.player)
    {
        for (entity, bubble) in &targets.bubbles {
            if bubble.player == event.player {
                commands.entity(entity).despawn();
            }
        }
        commands.spawn((
            WorldEmoteBubble {
                player: event.player,
                target,
                last_pos: pos,
                elapsed: 0.0,
                duration: WORLD_BUBBLE_DURATION.as_secs_f32(),
            },
            DespawnOnExit(current_phase),
            Sprite {
                custom_size: Some(Vec2::splat(WORLD_BUBBLE_SIZE)),
                ..Sprite::from_image(assets.bubble.clone())
            },
            Transform::from_xyz(pos.x, pos.y + WORLD_BUBBLE_OFFSET_Y, WORLD_BUBBLE_Z)
                .with_scale(Vec3::splat(0.2)),
            children![(
                WorldEmoteIcon,
                Sprite {
                    custom_size: Some(Vec2::splat(WORLD_ICON_SIZE)),
                    ..Sprite::from_image(assets.icon(event.emote))
                },
                Transform::from_xyz(0.0, 1.8, 0.1),
            )],
        ));
        return;
    }

    if let Some(phase) = current_phase
        && phase.is_minigame()
        && heads.pop(
            &mut commands,
            phase,
            event.player,
            [assets.bubble.clone(), assets.icon(event.emote)],
        )
    {
        return;
    }

    for (area, children) in &feed_areas {
        if let Some(children) = children
            && children.len() >= MAX_HUD_PILLS
        {
            let overflow = children.len() + 1 - MAX_HUD_PILLS;
            for oldest in children.iter().take(overflow) {
                commands.entity(oldest).despawn();
            }
        }
        commands.entity(area).with_child(hud_emote_pill(
            event.name.clone(),
            event.color,
            assets.icon(event.emote),
        ));
    }
}

fn hud_emote_pill(name: String, color: u8, icon: Handle<Image>) -> impl Bundle {
    let accent = player_color(color);
    (
        HudEmotePill(Timer::new(HUD_PILL_DURATION, TimerMode::Once)),
        Pickable::IGNORE,
        Node {
            padding: UiRect::axes(px(12), px(6)),
            column_gap: px(8),
            align_items: AlignItems::Center,
            border: UiRect::left(px(3)),
            border_radius: BorderRadius::all(px(6)),
            ..default()
        },
        BackgroundColor(NOTICE_BACKGROUND),
        BorderColor::all(accent),
        children![
            (
                Pickable::IGNORE,
                Node {
                    width: px(10),
                    height: px(10),
                    border_radius: BorderRadius::MAX,
                    ..default()
                },
                BackgroundColor(accent),
            ),
            (Pickable::IGNORE, label(name, 16.0, Color::WHITE)),
            (
                Pickable::IGNORE,
                ImageNode::new(icon),
                Node {
                    width: px(26),
                    height: px(26),
                    ..default()
                },
            ),
        ],
    )
}

/// Computes `(scale, alpha, bob_y)` for a world speech bubble at `elapsed` out of `duration`.
pub fn bubble_animation(elapsed: f32, duration: f32) -> (f32, f32, f32) {
    let scale = if elapsed < POP_IN_SECS {
        let t = (elapsed / POP_IN_SECS).clamp(0.0, 1.0);
        // Overshoot bounce up to ~1.16, settling cleanly at 1.0.
        let eased = 1.0 - (1.0 - t).powi(3);
        let bounce = (t * std::f32::consts::PI).sin() * 0.18;
        0.2 + 0.8 * eased + bounce
    } else if elapsed > duration - FADE_OUT_SECS {
        ((duration - elapsed) / FADE_OUT_SECS).clamp(0.0, 1.0)
    } else {
        1.0
    };
    let alpha = if elapsed > duration - FADE_OUT_SECS {
        ((duration - elapsed) / FADE_OUT_SECS).clamp(0.0, 1.0)
    } else {
        1.0
    };
    let bob_y = (elapsed * TAU * 0.9).sin() * WORLD_BOB_AMPLITUDE;
    (scale.max(0.0), alpha, bob_y)
}

/// Follows each bubble's target entity in `PostUpdate` (before transform propagation), applies the
/// bouncy pop/bob/fade animation, and despawns expired bubbles.
pub(super) fn animate_world_bubbles(
    time: Res<Time>,
    targets: Query<&Transform, Without<WorldEmoteBubble>>,
    mut bubbles: Query<(
        Entity,
        &mut WorldEmoteBubble,
        &mut Transform,
        &mut Sprite,
        Option<&Children>,
    )>,
    mut icons: Query<&mut Sprite, (With<WorldEmoteIcon>, Without<WorldEmoteBubble>)>,
    mut commands: Commands,
) {
    let dt = time.delta_secs();
    for (entity, mut bubble, mut transform, mut sprite, children) in &mut bubbles {
        bubble.elapsed += dt;
        if bubble.elapsed >= bubble.duration {
            commands.entity(entity).despawn();
            continue;
        }
        if let Ok(target_transform) = targets.get(bubble.target) {
            bubble.last_pos = target_transform.translation.truncate();
        } else {
            // If the target was knocked out mid-bubble, drift gently upward as it finishes.
            bubble.last_pos.y += 12.0 * dt;
        }
        let (scale, alpha, bob_y) = bubble_animation(bubble.elapsed, bubble.duration);
        transform.translation.x = bubble.last_pos.x;
        transform.translation.y = bubble.last_pos.y + WORLD_BUBBLE_OFFSET_Y + bob_y;
        transform.translation.z = WORLD_BUBBLE_Z;
        transform.scale = Vec3::splat(scale);
        sprite.color = Color::WHITE.with_alpha(alpha);
        if let Some(children) = children {
            for child in children.iter() {
                if let Ok(mut icon_sprite) = icons.get_mut(child) {
                    icon_sprite.color = Color::WHITE.with_alpha(alpha);
                }
            }
        }
    }
}

type HeadBubbleTargets<'w, 's> = Query<
    'w,
    's,
    (
        &'static Transform,
        Option<&'static Health>,
        Option<&'static MeleeHealth>,
    ),
    Without<HeadEmoteBubble>,
>;

/// [`animate_world_bubbles`] for the 3D minigames: follows heads, turns to the camera, and animates the
/// same way.
fn animate_head_bubbles(
    time: Res<Time>,
    camera: Query<&Transform, (With<GameplayCamera>, Without<HeadEmoteBubble>)>,
    targets: HeadBubbleTargets,
    mut bubbles: Query<(Entity, &mut HeadEmoteBubble, &mut Transform)>,
    materials: Option<ResMut<Assets<StandardMaterial>>>,
    mut commands: Commands,
) {
    let (Some(mut materials), Some(camera)) = (materials, camera.iter().next()) else {
        return;
    };
    let duration = WORLD_BUBBLE_DURATION.as_secs_f32();
    for (entity, mut bubble, mut transform) in &mut bubbles {
        bubble.elapsed += time.delta_secs();
        if bubble.elapsed >= duration {
            commands.entity(entity).despawn();
            continue;
        }
        if let Ok((target, health, melee_health)) = targets.get(bubble.target)
            && health.is_none_or(|health| health.is_alive())
            && melee_health.is_none_or(|health| health.is_alive())
        {
            bubble.last_pos = target.translation;
        }
        let (scale, alpha, bob) = bubble_animation(bubble.elapsed, duration);
        let distance = camera.translation.distance(bubble.last_pos);
        let size = (distance / HEAD_BUBBLE_DISTANCE).max(1.0);
        let bob = bob * HEAD_BUBBLE_SIZE / WORLD_BUBBLE_SIZE;
        let above = Vec3::Y * size * (HEAD_BUBBLE_SIZE * 0.5 + bob);
        transform.translation = bubble.last_pos + bubble.offset + above;
        transform.rotation = camera.rotation;
        transform.scale = Vec3::splat(scale * size);
        for material in &bubble.materials {
            if let Some(mut material) = materials.get_mut(material) {
                material.base_color = Color::WHITE.with_alpha(alpha);
            }
        }
    }
}

/// Expires HUD emote pills once their timer finishes.
pub(super) fn expire_hud_emote_pills(
    time: Res<Time>,
    mut pills: Query<(Entity, &mut HudEmotePill)>,
    mut commands: Commands,
) {
    for (entity, mut pill) in &mut pills {
        if pill.0.tick(time.delta()).is_finished() {
            commands.entity(entity).despawn();
        }
    }
}

#[cfg(test)]
mod tests {
    use bevy::prelude::*;
    use lightyear::prelude::PeerId;

    use super::{
        EmoteAssets, EmoteFeedArea, FADE_OUT_SECS, HEAD_BUBBLE_SIZE, HeadEmoteBubble, HudEmotePill,
        POP_IN_SECS, RoyaleViewerView, animate_head_bubbles, bubble_animation, on_emote_received,
        pressed_emote,
    };
    use crate::camera::GameplayCamera;
    use crate::emotes::{Emote, EmoteReceived};
    use crate::minigames::curvefever::curve::{CurveAlive, CurveHead};
    use crate::minigames::dodge::dodger::Dodger;
    use crate::minigames::pong_paddle::PaddleShape;
    use crate::minigames::pong_royale::paddles::Paddle as RoyalePaddle;
    use crate::minigames::shooter3d::body::{Health, Shooter};
    use crate::minigames::shooter3d::spectate::Watched;
    use crate::minigames::two_player_pong::paddles::{Paddle as PongPaddle, Side as PongSide};
    use crate::minigames::{curvefever, dodge, pong_royale, shooter3d, two_player_pong};
    use crate::session::SessionPhase;

    /// An app's world in the minigame played in `phase` that shows emotes.
    fn world_with_emotes(phase: SessionPhase) -> World {
        let mut world = World::new();
        world.insert_resource(EmoteAssets {
            bubble: Handle::default(),
            icons: default(),
            sound: Handle::default(),
        });
        world.insert_resource(State::new(phase));
        world.init_resource::<Assets<Mesh>>();
        world.init_resource::<Assets<StandardMaterial>>();
        world.init_resource::<Watched>();
        world.spawn((EmoteFeedArea, Node::default()));
        world.add_observer(on_emote_received);
        world
    }

    #[test]
    fn shooter3d_emotes_pop_over_heads_you_can_see_and_in_the_feed_otherwise() {
        let [ada, bo, cy, dee] = [1, 2, 3, 4].map(PeerId::Netcode);
        let mut world = world_with_emotes(shooter3d::PHASE);
        world.insert_resource(Watched(Some(ada)));
        for (owner, remaining) in [(ada, 4), (bo, 4), (cy, 0)] {
            world.spawn((
                Shooter {
                    owner,
                    name: String::new(),
                    color: 0,
                    team: None,
                },
                Health { remaining, max: 4 },
                Transform::default(),
            ));
        }
        let mut emote = |player| {
            world.trigger(EmoteReceived {
                player,
                name: String::new(),
                color: 0,
                emote: Emote::Haha,
            });
            world.flush();
            (
                world.query::<&HeadEmoteBubble>().iter(&world).count(),
                world.query::<&HudEmotePill>().iter(&world).count(),
            )
        };

        // Bo is up and in view. A second emote replaces the first.
        assert_eq!(emote(bo), (1, 0));
        assert_eq!(emote(bo), (1, 0));
        // This peer sees through Ada's eyes, Cy is knocked out, and Dee only watches.
        assert_eq!(emote(ada), (1, 1));
        assert_eq!(emote(cy), (1, 2));
        assert_eq!(emote(dee), (1, 3));
    }

    #[test]
    fn dodge_emotes_pop_over_heads_and_in_the_feed_once_out() {
        let [ada, bo] = [1, 2].map(PeerId::Netcode);
        let mut world = world_with_emotes(dodge::PHASE);
        // Ada's own peer: nobody sees through anyone's eyes here, so their own head shows too.
        world.insert_resource(Watched(Some(ada)));
        world.spawn((
            Dodger {
                owner: ada,
                name: String::new(),
                color: 0,
            },
            Transform::default(),
        ));
        for (player, expected) in [(ada, (1, 0)), (bo, (1, 1))] {
            world.trigger(EmoteReceived {
                player,
                name: String::new(),
                color: 0,
                emote: Emote::Haha,
            });
            world.flush();
            let shown = (
                world.query::<&HeadEmoteBubble>().iter(&world).count(),
                world.query::<&HudEmotePill>().iter(&world).count(),
            );
            assert_eq!(shown, expected, "{player:?}");
        }
    }

    #[test]
    fn emotes_pop_over_paddles_and_curves_that_are_still_in() {
        let [ada, bo, cy] = [1, 2, 3].map(PeerId::Netcode);
        let pong = |world: &mut World| {
            for (side, owner) in [(PongSide::Left, ada), (PongSide::Right, bo)] {
                world.spawn((
                    PongPaddle {
                        side,
                        owner,
                        name: String::new(),
                        color: 0,
                        shape: PaddleShape::default(),
                    },
                    Transform::default(),
                ));
            }
        };
        let royale = |world: &mut World| {
            for (seat, owner) in [(0, ada), (1, bo)] {
                world.spawn((
                    RoyalePaddle {
                        seat,
                        owner,
                        name: String::new(),
                        color: 0,
                        shape: PaddleShape::default(),
                    },
                    Transform::default(),
                ));
            }
        };
        let curves = |world: &mut World| {
            for (owner, alive) in [(ada, true), (bo, true), (cy, false)] {
                world.spawn((
                    CurveHead {
                        owner,
                        name: String::new(),
                        color: 0,
                    },
                    CurveAlive(alive),
                    Transform::default(),
                ));
            }
        };
        for phase in [
            two_player_pong::PHASE,
            pong_royale::PHASE,
            curvefever::PHASE,
        ] {
            let mut world = world_with_emotes(phase);
            if phase == two_player_pong::PHASE {
                pong(&mut world);
            } else if phase == pong_royale::PHASE {
                royale(&mut world);
            } else {
                curves(&mut world);
            }
            // Cy is out, or only watches.
            for (player, expected) in [(ada, (1, 0)), (bo, (2, 0)), (cy, (2, 1))] {
                world.trigger(EmoteReceived {
                    player,
                    name: String::new(),
                    color: 0,
                    emote: Emote::Haha,
                });
                world.flush();
                let shown = (
                    world.query::<&HeadEmoteBubble>().iter(&world).count(),
                    world.query::<&HudEmotePill>().iter(&world).count(),
                );
                assert_eq!(shown, expected, "{player:?} in {phase:?}");
            }
        }
    }

    #[test]
    fn pong_royale_top_paddle_emote_stays_inside_the_view() {
        use std::time::Duration;

        use crate::minigames::pong_royale::arena::ArenaLayout;
        use bevy::ecs::system::RunSystemOnce;

        for players in [2u8, 4, 6, 8] {
            let layout = ArenaLayout::for_players(players);
            for viewer_seat in 0..players {
                let player = PeerId::Netcode(1);
                let mut world = world_with_emotes(pong_royale::PHASE);
                let mut time = Time::<()>::default();
                // After pop-in so the bubble is at full size.
                time.advance_by(Duration::from_millis(500));
                world.insert_resource(time);
                let yaw = layout.viewer_yaw(viewer_seat);
                world.insert_resource(RoyaleViewerView {
                    yaw,
                    target_yaw: yaw,
                    zoom: layout.camera_zoom(),
                    target_zoom: layout.camera_zoom(),
                    latched: true,
                });

                let turn = Quat::from_rotation_y(yaw);
                let camera = Transform::from_translation(turn * Vec3::new(0.0, 19.0, 9.6))
                    .looking_at(turn * Vec3::new(0.0, 0.0, 0.45), Vec3::Y);
                world.spawn((GameplayCamera, camera));

                let top_seat = (viewer_seat + players / 2) % players;
                let paddle_2d = layout.paddle_centre(top_seat, 0.0);
                let paddle_world = Vec3::new(paddle_2d.x * 0.03, 0.0, -paddle_2d.y * 0.03);
                world.spawn((
                    RoyalePaddle {
                        seat: top_seat,
                        owner: player,
                        name: String::new(),
                        color: 0,
                        shape: PaddleShape::default(),
                    },
                    Transform::from_translation(paddle_world),
                ));

                world.trigger(EmoteReceived {
                    player,
                    name: String::new(),
                    color: 0,
                    emote: Emote::Haha,
                });
                world.flush();
                world.run_system_once(animate_head_bubbles).unwrap();

                let (bubble, bubble_tf) = world
                    .query::<(&HeadEmoteBubble, &Transform)>()
                    .single(&world)
                    .unwrap();
                assert!(
                    bubble.offset.dot(-paddle_world) > 0.0,
                    "{players}p viewer={viewer_seat}: expected inward lean: {:?}",
                    bubble.offset
                );

                let to_cam = camera.to_matrix().inverse();
                let half_height = pong_royale::VIEW_HALF_HEIGHT * layout.camera_zoom();
                let half_extent = HEAD_BUBBLE_SIZE * 0.5 * bubble_tf.scale.y;
                let up = camera.rotation * Vec3::Y;
                for sign in [-1.0, 1.0] {
                    let corner =
                        to_cam.transform_point3(bubble_tf.translation + up * (sign * half_extent));
                    let y = corner.y / -corner.z;
                    assert!(
                        y.abs() < half_height,
                        "{players}p viewer={viewer_seat}: bubble edge clipped: y={y}, half_height={half_height}, corner={corner}"
                    );
                }
            }
        }
    }

    #[test]
    fn pong_left_paddle_emote_at_bottom_corner_stays_inside_the_view() {
        use std::time::Duration;

        use bevy::ecs::system::RunSystemOnce;

        use crate::minigames::two_player_pong::config::{PADDLE_MAX_Y, PADDLE_X_OFFSET};

        let player = PeerId::Netcode(1);
        let mut world = world_with_emotes(two_player_pong::PHASE);
        let mut time = Time::<()>::default();
        time.advance_by(Duration::from_millis(500));
        world.insert_resource(time);

        let camera = Transform::from_translation(Vec3::new(0.0, 18.6, 10.4))
            .looking_at(Vec3::new(0.0, 0.0, 0.65), Vec3::Y);
        world.spawn((GameplayCamera, camera));

        world.spawn((
            PongPaddle {
                side: PongSide::Left,
                owner: player,
                name: String::new(),
                color: 0,
                shape: PaddleShape::default(),
            },
            Transform::from_xyz(-PADDLE_X_OFFSET * 0.03, 0.0, PADDLE_MAX_Y * 0.03),
        ));

        world.trigger(EmoteReceived {
            player,
            name: String::new(),
            color: 0,
            emote: Emote::Haha,
        });
        world.flush();
        world.run_system_once(animate_head_bubbles).unwrap();

        let bubble_tf = world
            .query_filtered::<&Transform, With<HeadEmoteBubble>>()
            .single(&world)
            .unwrap();
        let to_cam = camera.to_matrix().inverse();
        let half_width = 0.32 * (16.0 / 9.0);
        let half_extent = HEAD_BUBBLE_SIZE * 0.5 * bubble_tf.scale.x;
        let right = camera.rotation * Vec3::X;
        for sign in [-1.0, 1.0] {
            let corner =
                to_cam.transform_point3(bubble_tf.translation + right * (sign * half_extent));
            let x = corner.x / -corner.z;
            assert!(
                x.abs() < half_width,
                "bubble edge clipped horizontally: x={x}, half_width={half_width}, corner={corner}"
            );
        }
    }

    #[test]
    fn bubble_animation_pops_in_holds_and_fades_out() {
        let (start_scale, start_alpha, _) = bubble_animation(0.0, 2.0);
        assert!(start_scale < 0.3 && (start_alpha - 1.0).abs() < 1e-4);

        let (mid_pop_scale, _, _) = bubble_animation(POP_IN_SECS * 0.6, 2.0);
        assert!(mid_pop_scale > 0.85, "expected lively pop: {mid_pop_scale}");

        let (hold_scale, hold_alpha, _) = bubble_animation(1.0, 2.0);
        assert!((hold_scale - 1.0).abs() < 1e-4);
        assert!((hold_alpha - 1.0).abs() < 1e-4);

        let (end_scale, end_alpha, _) = bubble_animation(2.0 - FADE_OUT_SECS * 0.5, 2.0);
        assert!(end_scale < 0.6 && end_alpha < 0.6);
    }

    #[test]
    fn number_keys_map_to_the_four_emotes() {
        let mut world = World::new();
        for (key, expected) in [
            (KeyCode::Digit1, Emote::Haha),
            (KeyCode::Digit2, Emote::Nice),
            (KeyCode::Digit3, Emote::Whoa),
            (KeyCode::Digit4, Emote::Salt),
            (KeyCode::Numpad3, Emote::Whoa),
        ] {
            let mut keys = ButtonInput::<KeyCode>::default();
            keys.press(key);
            let mut gamepads = world.query::<&Gamepad>();
            assert_eq!(
                pressed_emote(&keys, &gamepads.query(&world)),
                Some(expected)
            );
        }
    }

    #[test]
    fn dpad_emotes_pause_on_lobby_and_setup() {
        use bevy::ecs::system::RunSystemOnce;

        let mut world = World::new();
        world.insert_resource(State::new(SessionPhase::Lobby));
        assert!(
            world
                .run_system_once(|b: super::EmoteBlockers| b.dpad_navigates_menu())
                .unwrap()
        );
        world.insert_resource(State::new(SessionPhase::Setup(
            crate::minigames::Minigame::Racing,
        )));
        assert!(
            world
                .run_system_once(|b: super::EmoteBlockers| b.dpad_navigates_menu())
                .unwrap()
        );
        world.insert_resource(State::new(two_player_pong::PHASE));
        assert!(
            !world
                .run_system_once(|b: super::EmoteBlockers| b.dpad_navigates_menu())
                .unwrap()
        );
    }

    #[test]
    fn head_bubbles_anchor_to_melee_minigolf_and_obstacle_course_entities() {
        use super::{
            BallPhase, BallState, Fighter, GolfBall, HeadBubbles, MELEE_BUBBLE_HEIGHT,
            MINIGOLF_BUBBLE_HEIGHT, MeleeHealth, OBSTACLE_COURSE_BUBBLE_HEIGHT, Runner,
        };
        use bevy::ecs::system::RunSystemOnce;

        let p1 = PeerId::Netcode(1);
        let p2 = PeerId::Netcode(2);
        let p3 = PeerId::Netcode(3);
        let p4 = PeerId::Netcode(4);
        let p5 = PeerId::Netcode(5);

        let mut world = World::new();
        world.init_resource::<crate::minigames::shooter3d::spectate::Watched>();
        let alive_fighter = world
            .spawn((
                Fighter {
                    owner: p1,
                    name: "Ada".into(),
                    color: 0,
                    team: None,
                },
                MeleeHealth::full(100),
                Transform::from_xyz(1.0, 0.0, 2.0),
            ))
            .id();
        world.spawn((
            Fighter {
                owner: p2,
                name: "Bo".into(),
                color: 1,
                team: None,
            },
            MeleeHealth {
                remaining: 0,
                max: 100,
            },
            Transform::from_xyz(3.0, 0.0, 4.0),
        ));
        let active_ball = world
            .spawn((
                GolfBall {
                    owner: p3,
                    name: "Cy".into(),
                    color: 2,
                },
                BallState::at_tee(0, Vec3::new(5.0, 0.0, 6.0), 0.0),
                Transform::from_xyz(5.0, 0.05, 6.0),
            ))
            .id();
        let mut limited = BallState::at_tee(0, Vec3::ZERO, 0.0);
        limited.phase = BallPhase::StrokeLimit;
        world.spawn((
            GolfBall {
                owner: p4,
                name: "Dan".into(),
                color: 3,
            },
            limited,
            Transform::from_xyz(7.0, 0.05, 8.0),
        ));
        let runner = world
            .spawn((
                Runner {
                    owner: p5,
                    name: "Eve".into(),
                    color: 4,
                    slot: 0,
                    total: 1,
                },
                Transform::from_xyz(9.0, 1.0, 10.0),
            ))
            .id();

        let find = |world: &mut World, player: PeerId| {
            world
                .run_system_once(move |heads: HeadBubbles| heads.find(player))
                .unwrap()
        };
        assert_eq!(
            find(&mut world, p1),
            Some((
                alive_fighter,
                Vec3::new(1.0, 0.0, 2.0),
                Vec3::Y * MELEE_BUBBLE_HEIGHT
            ))
        );
        assert_eq!(find(&mut world, p2), None);
        assert_eq!(
            find(&mut world, p3),
            Some((
                active_ball,
                Vec3::new(5.0, 0.05, 6.0),
                Vec3::Y * MINIGOLF_BUBBLE_HEIGHT
            ))
        );
        assert_eq!(find(&mut world, p4), None);
        assert_eq!(
            find(&mut world, p5),
            Some((
                runner,
                Vec3::new(9.0, 1.0, 10.0),
                Vec3::Y * OBSTACLE_COURSE_BUBBLE_HEIGHT
            ))
        );
    }
}
