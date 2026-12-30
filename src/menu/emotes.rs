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
use super::notices::NOTICE_BACKGROUND;
use super::widgets::{BUTTON_COLOR, HINT_COLOR, HiddenUnderSettings, label};
use crate::app_state::AppState;
use crate::camera::GameplayCamera;
use crate::controls::InputDevice;
use crate::emotes::{
    BUBBLE_IMAGE, EMOTE_SOUND, Emote, EmoteAnchor, EmoteBubbleMode, EmoteReceived, SendEmote,
};
use crate::minigames::Minigame;
use crate::players::player_color;
use crate::session::SessionPhase;
use crate::sound::play_varied_sound;
use crate::ui::MenuOverlay;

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
        Some(SessionPhase::Playing(Minigame::Shooter3d)) => FEED_TOP_BELOW_KILLS,
        Some(SessionPhase::Playing(Minigame::Minigolf)) => FEED_TOP_BELOW_LEADERBOARD,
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
    overlays: Query<'w, 's, (), MenuOverlay>,
    text_fields: Query<'w, 's, (), With<EditableText>>,
    focus: Option<Res<'w, InputFocus>>,
}

impl EmoteBlockers<'_, '_> {
    fn blocked(&self) -> bool {
        !self.overlays.is_empty()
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

/// Active 2D and 3D emote anchors published by whichever minigame is currently running, plus
/// existing bubbles and optional 3D assets so the emote feed still works without a 3D renderer.
#[derive(SystemParam)]
pub(super) struct EmoteTargets<'w, 's> {
    anchors: Query<'w, 's, (Entity, &'static EmoteAnchor, &'static Transform)>,
    world_bubbles: Query<'w, 's, (Entity, &'static WorldEmoteBubble)>,
    head_bubbles: Query<'w, 's, (Entity, &'static HeadEmoteBubble)>,
    meshes: Option<ResMut<'w, Assets<Mesh>>>,
    materials: Option<ResMut<'w, Assets<StandardMaterial>>>,
}

impl EmoteTargets<'_, '_> {
    /// Active [`EmoteAnchor`] for `player`, returning `(entity, position, offset, mode)`.
    fn find(&self, player: PeerId) -> Option<(Entity, Vec3, Vec3, EmoteBubbleMode)> {
        self.anchors
            .iter()
            .find(|(_, anchor, _)| anchor.owner == player && anchor.active)
            .map(|(entity, anchor, at)| (entity, at.translation, anchor.offset, anchor.mode))
    }

    /// Pop a 3D head bubble on `target`, replacing any previous head bubble for `player`.
    #[allow(clippy::too_many_arguments)]
    fn pop_head(
        &mut self,
        commands: &mut Commands,
        phase: SessionPhase,
        player: PeerId,
        target: Entity,
        at: Vec3,
        offset: Vec3,
        [bubble, icon]: [Handle<Image>; 2],
    ) -> bool {
        let (Some(meshes), Some(materials)) =
            (self.meshes.as_deref_mut(), self.materials.as_deref_mut())
        else {
            return false;
        };
        for (entity, existing) in &self.head_bubbles {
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
    mut targets: EmoteTargets,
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
        && let Some((target, pos, offset, mode)) = targets.find(event.player)
    {
        match mode {
            EmoteBubbleMode::World2d => {
                for (entity, bubble) in &targets.world_bubbles {
                    if bubble.player == event.player {
                        commands.entity(entity).despawn();
                    }
                }
                let pos2 = pos.truncate();
                commands.spawn((
                    WorldEmoteBubble {
                        player: event.player,
                        target,
                        last_pos: pos2,
                        elapsed: 0.0,
                        duration: WORLD_BUBBLE_DURATION.as_secs_f32(),
                    },
                    DespawnOnExit(current_phase),
                    Sprite {
                        custom_size: Some(Vec2::splat(WORLD_BUBBLE_SIZE)),
                        ..Sprite::from_image(assets.bubble.clone())
                    },
                    Transform::from_xyz(pos2.x, pos2.y + WORLD_BUBBLE_OFFSET_Y, WORLD_BUBBLE_Z)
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
            EmoteBubbleMode::Head3d => {
                if targets.pop_head(
                    &mut commands,
                    current_phase,
                    event.player,
                    target,
                    pos,
                    offset,
                    [assets.bubble.clone(), assets.icon(event.emote)],
                ) {
                    return;
                }
            }
        }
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

type HeadBubbleTargets<'w, 's> =
    Query<'w, 's, (&'static Transform, Option<&'static EmoteAnchor>), Without<HeadEmoteBubble>>;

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
        if let Ok((target, anchor)) = targets.get(bubble.target)
            && anchor.is_none_or(|anchor| anchor.active)
        {
            bubble.last_pos = target.translation;
            if let Some(anchor) = anchor {
                bubble.offset = anchor.offset;
            }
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
        POP_IN_SECS, WorldEmoteBubble, animate_head_bubbles, bubble_animation, on_emote_received,
        pressed_emote,
    };
    use crate::camera::GameplayCamera;
    use crate::emotes::{Emote, EmoteAnchor, EmoteReceived};
    use crate::minigames::{dodge, pong_royale, shooter3d, shootout, two_player_pong};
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
        world.spawn((EmoteFeedArea, Node::default()));
        world.add_observer(on_emote_received);
        world
    }

    #[test]
    fn active_head_anchors_pop_over_heads_and_inactive_or_missing_fall_back_to_feed() {
        let [ada, bo, cy, dee] = [1, 2, 3, 4].map(PeerId::Netcode);
        let mut world = world_with_emotes(shooter3d::PHASE);
        for (owner, active) in [(ada, false), (bo, true), (cy, false)] {
            let mut anchor = EmoteAnchor::head_3d(owner, 1.45);
            anchor.active = active;
            world.spawn((anchor, Transform::default()));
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

        // Bo is active. A second emote replaces the first.
        assert_eq!(emote(bo), (1, 0));
        assert_eq!(emote(bo), (1, 0));
        // Inactive anchors (viewed-through Ada, knocked-out Cy) and unanchored Dee fall back to HUD.
        assert_eq!(emote(ada), (1, 1));
        assert_eq!(emote(cy), (1, 2));
        assert_eq!(emote(dee), (1, 3));
    }

    #[test]
    fn world_2d_anchors_spawn_world_sprite_bubbles_and_replace_prior_ones() {
        let ada = PeerId::Netcode(1);
        let mut world = world_with_emotes(shootout::PHASE);
        world.spawn((
            EmoteAnchor::world_2d(ada),
            Transform::from_xyz(10.0, 20.0, 0.0),
        ));
        for _ in 0..2 {
            world.trigger(EmoteReceived {
                player: ada,
                name: String::new(),
                color: 0,
                emote: Emote::Nice,
            });
            world.flush();
            assert_eq!(world.query::<&WorldEmoteBubble>().iter(&world).count(), 1);
            assert_eq!(world.query::<&HudEmotePill>().iter(&world).count(), 0);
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

                let turn = Quat::from_rotation_y(yaw);
                let camera = Transform::from_translation(turn * Vec3::new(0.0, 19.0, 9.6))
                    .looking_at(turn * Vec3::new(0.0, 0.0, 0.45), Vec3::Y);
                world.spawn((GameplayCamera, camera));

                let top_seat = (viewer_seat + players / 2) % players;
                let paddle_2d = layout.paddle_centre(top_seat, 0.0);
                let paddle_world = Vec3::new(paddle_2d.x * 0.03, 0.0, -paddle_2d.y * 0.03);
                let offset = pong_royale::paddle_emote_offset(paddle_world, yaw);
                world.spawn((
                    EmoteAnchor::head_3d_offset(player, offset),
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
            EmoteAnchor::head_3d_offset(player, Vec3::new(1.5, 2.1, 0.0)),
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
        world.insert_resource(State::new(dodge::PHASE));
        assert!(
            !world
                .run_system_once(|b: super::EmoteBlockers| b.dpad_navigates_menu())
                .unwrap()
        );
    }
}
