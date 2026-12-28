//! Match point presentation for two-player Pong: a pulsing `"MATCH POINT"` banner and a gently
//! zoomed-in camera that leans toward the ball on the deciding goal while keeping the arena framed.

use bevy::picking::Pickable;
use bevy::prelude::*;

use super::ball::Ball;
use super::config::PADDLE_X_OFFSET;
use super::score::PongScore;
use super::visuals::{camera_at_rest, sync_ball_transform};
use super::{GOALS_TO_WIN_SETTING, PHASE};
use crate::camera::GameplayCamera;
use crate::config::display::{VIEW_HEIGHT, VIEW_WIDTH};
use crate::minigames::impact::ShakeCameras;
use crate::minigames::settings::PublishedSettings;
use crate::minigames::tabletop::{FitViews, TableView, from_world, to_world};
use crate::ui::callouts::{PrettyGlyph, PrettyText, TextEffect};

/// How much of the usual view the camera shows (see [`TableView::zoom`]) with the ball in the
/// centre of the arena during match point: zoomed in noticeably while still keeping both paddles
/// (`±PADDLE_X_OFFSET`) on screen at serve.
const MATCH_POINT_CENTRE_SCALE: f32 = 0.94;
/// How much it shows as the ball nears either paddle during match point.
const MATCH_POINT_EDGE_SCALE: f32 = 0.88;
/// Share of the ball's vertical offset the zoomed camera follows, before clamping to the arena.
const VERTICAL_FOLLOW: f32 = 0.2;
/// How quickly the camera glides toward its target zoom and position, in inverse seconds.
const CAMERA_GLIDE_RATE: f32 = 5.0;

const BANNER_FONT_SIZE: f32 = 26.0;
const BANNER_BOTTOM_MARGIN: f32 = 18.0;
const BANNER_PULSE_SPEED: f32 = 4.5;
const BANNER_RGB: (f32, f32, f32) = (1.0, 0.84, 0.28);

/// Bottom-centre `"MATCH POINT"` banner shown whenever the next goal can win the match.
#[derive(Component)]
pub struct MatchPointBanner;

/// Adds the `"MATCH POINT"` banner and match-point camera zoom to two-player Pong.
pub(super) struct MatchPointPlugin;

impl Plugin for MatchPointPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(OnEnter(PHASE), spawn_match_point_banner);
        app.add_systems(Update, update_match_point_banner.run_if(in_state(PHASE)));
        app.add_systems(
            PostUpdate,
            update_match_point_camera
                .after(sync_ball_transform)
                .before(ShakeCameras)
                .before(FitViews)
                .run_if(in_state(PHASE)),
        );
    }
}

fn spawn_match_point_banner(mut commands: Commands) {
    let (r, g, b) = BANNER_RGB;
    commands.spawn((
        MatchPointBanner,
        DespawnOnExit(PHASE),
        Visibility::Hidden,
        PrettyText::new(
            "MATCH POINT",
            BANNER_FONT_SIZE,
            Color::srgba(r, g, b, 0.92),
            TextEffect::match_point(),
        ),
        Node {
            position_type: PositionType::Absolute,
            bottom: px(BANNER_BOTTOM_MARGIN),
            width: percent(100.0),
            flex_direction: FlexDirection::Row,
            align_items: AlignItems::Center,
            justify_content: JustifyContent::Center,
            ..default()
        },
        Pickable::IGNORE,
    ));
}

/// Whether the game is currently at match point according to the replicated score and settings.
fn is_match_point(
    score: Option<Single<&PongScore>>,
    settings: Option<Single<&PublishedSettings>>,
) -> bool {
    let (Some(score), Some(settings)) = (score, settings) else {
        return false;
    };
    score.is_match_point(settings.get(GOALS_TO_WIN_SETTING))
}

fn update_match_point_banner(
    time: Res<Time>,
    score: Option<Single<&PongScore>>,
    settings: Option<Single<&PublishedSettings>>,
    mut banner: Single<(&mut Visibility, Option<&Children>), With<MatchPointBanner>>,
    mut glyphs: Query<&mut TextColor, With<PrettyGlyph>>,
) {
    if is_match_point(score, settings) {
        banner.0.set_if_neq(Visibility::Inherited);
        let alpha = 0.72 + 0.28 * (time.elapsed_secs() * BANNER_PULSE_SPEED).sin().abs();
        let (r, g, b) = BANNER_RGB;
        let color = Color::srgba(r, g, b, alpha);
        if let Some(children) = banner.1 {
            for child in children.iter() {
                if let Ok(mut text_color) = glyphs.get_mut(child) {
                    text_color.0 = color;
                }
            }
        }
    } else {
        banner.0.set_if_neq(Visibility::Hidden);
    }
}

/// Target `(lean, scale)` for the Pong camera: how far it's moved over the arena, in world units,
/// and how much of the usual view it shows.
///
/// Outside match point the camera sits at the centre at `1.0` scale. During match point it zooms
/// in smoothly (`MATCH_POINT_CENTRE_SCALE` at mid-court down to `MATCH_POINT_EDGE_SCALE` near a
/// paddle) and leans toward `ball`, no further than the zoom makes room for.
pub fn match_point_camera_target(match_point: bool, ball: Option<Vec2>) -> (Vec2, f32) {
    if !match_point {
        return (Vec2::ZERO, 1.0);
    }
    let ball = ball.unwrap_or(Vec2::ZERO);
    let edge = (ball.x.abs() / PADDLE_X_OFFSET).clamp(0.0, 1.0);
    let scale =
        MATCH_POINT_CENTRE_SCALE + (MATCH_POINT_EDGE_SCALE - MATCH_POINT_CENTRE_SCALE) * edge;
    let max_x = (VIEW_WIDTH / 2.0) * (1.0 - scale);
    let max_y = (VIEW_HEIGHT / 2.0) * (1.0 - scale);
    let position = Vec2::new(
        (ball.x.signum() * edge * max_x).clamp(-max_x, max_x),
        (ball.y * VERTICAL_FOLLOW).clamp(-max_y, max_y),
    );
    (position, scale)
}

/// Exponentially glide `(position, scale)` toward `(target_pos, target_scale)` over `dt` seconds.
fn step_camera(
    position: Vec2,
    scale: f32,
    target_pos: Vec2,
    target_scale: f32,
    dt: f32,
) -> (Vec2, f32) {
    let blend = 1.0 - (-CAMERA_GLIDE_RATE * dt.max(0.0)).exp();
    (
        position.lerp(target_pos, blend),
        scale + (target_scale - scale) * blend,
    )
}

fn update_match_point_camera(
    time: Res<Time>,
    score: Option<Single<&PongScore>>,
    settings: Option<Single<&PublishedSettings>>,
    balls: Query<&Transform, (With<Ball>, Without<GameplayCamera>)>,
    camera: Single<(&mut Transform, &mut TableView), With<GameplayCamera>>,
) {
    let match_point = is_match_point(score, settings);
    let ball = balls.iter().next().map(|ball| from_world(ball.translation));
    let (target_lean, target_scale) = match_point_camera_target(match_point, ball);

    let (mut transform, mut view) = camera.into_inner();
    let rest = camera_at_rest().translation;
    let (lean, scale) = step_camera(
        from_world(transform.translation - rest),
        view.zoom,
        target_lean,
        target_scale,
        time.delta_secs(),
    );
    transform.translation = rest + to_world(lean, 0.0);
    view.zoom = scale;
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use bevy::ecs::system::RunSystemOnce;
    use bevy::prelude::*;

    use super::{
        MATCH_POINT_CENTRE_SCALE, MATCH_POINT_EDGE_SCALE, MatchPointBanner,
        match_point_camera_target, spawn_match_point_banner, step_camera,
        update_match_point_banner, update_match_point_camera,
    };
    use crate::camera::GameplayCamera;
    use crate::config::display::{VIEW_HEIGHT, VIEW_WIDTH};
    use crate::minigames::register_all;
    use crate::minigames::settings::{PublishedSettings, SettingValues};
    use crate::minigames::tabletop::{TableView, to_world};
    use crate::minigames::two_player_pong::GOALS_TO_WIN_SETTING;
    use crate::minigames::two_player_pong::ball::Ball;
    use crate::minigames::two_player_pong::config::PADDLE_X_OFFSET;
    use crate::minigames::two_player_pong::score::PongScore;
    use crate::minigames::two_player_pong::visuals::camera_at_rest;

    fn published_goals(goals: u32) -> PublishedSettings {
        let mut values = SettingValues::default();
        values.set(GOALS_TO_WIN_SETTING, goals);
        PublishedSettings(values)
    }

    #[test]
    fn normal_play_keeps_the_camera_centred_at_full_scale() {
        let (pos, scale) = match_point_camera_target(false, Some(Vec2::new(250.0, 120.0)));
        assert_eq!(pos, Vec2::ZERO);
        assert_eq!(scale, 1.0);
    }

    #[test]
    fn match_point_zooms_in_and_stays_within_arena_bounds() {
        let (centre_pos, centre_scale) = match_point_camera_target(true, Some(Vec2::ZERO));
        assert_eq!(centre_pos, Vec2::ZERO);
        assert_eq!(centre_scale, MATCH_POINT_CENTRE_SCALE);
        // Both paddles stay on screen when the ball is served from the centre.
        assert!((VIEW_WIDTH / 2.0) * centre_scale > PADDLE_X_OFFSET);

        let (edge_pos, edge_scale) =
            match_point_camera_target(true, Some(Vec2::new(PADDLE_X_OFFSET, 140.0)));
        assert_eq!(edge_scale, MATCH_POINT_EDGE_SCALE);
        assert!(edge_pos.x > 0.0);
        assert!(edge_pos.x + (VIEW_WIDTH / 2.0) * edge_scale <= VIEW_WIDTH / 2.0 + 1e-4);
        assert!(edge_pos.y + (VIEW_HEIGHT / 2.0) * edge_scale <= VIEW_HEIGHT / 2.0 + 1e-4);
    }

    #[test]
    fn step_camera_glides_toward_target_without_overshooting() {
        let (pos, scale) = step_camera(Vec2::ZERO, 1.0, Vec2::new(30.0, -10.0), 0.88, 0.1);
        assert!(pos.x > 0.0 && pos.x < 30.0);
        assert!(pos.y < 0.0 && pos.y > -10.0);
        assert!(scale < 1.0 && scale > 0.88);
    }

    #[test]
    fn banner_and_camera_use_published_settings_for_every_peer() {
        register_all();
        let mut world = World::new();
        let mut time = Time::<()>::default();
        time.advance_by(Duration::from_millis(100));
        world.insert_resource(time);
        // No `MinigameSettings` resource at all, matching a joiner whose local resource never
        // holds the host's custom `Goals to win` pick.
        world.spawn(published_goals(2));
        let score = world.spawn(PongScore { left: 0, right: 0 }).id();
        let ball = to_world(Vec2::new(200.0, 40.0), 0.1);
        world.spawn((Ball, Transform::from_translation(ball)));
        world.spawn((GameplayCamera, camera_at_rest(), TableView::new(0.4)));
        world.run_system_once(spawn_match_point_banner).unwrap();

        world.run_system_once(update_match_point_banner).unwrap();
        world.run_system_once(update_match_point_camera).unwrap();
        let vis = *world
            .query_filtered::<&Visibility, With<MatchPointBanner>>()
            .single(&world)
            .unwrap();
        assert_eq!(vis, Visibility::Hidden);
        let mut cameras = world.query::<(&Transform, &TableView)>();
        let (place, view) = cameras.single(&world).unwrap();
        assert_eq!(*place, camera_at_rest());
        assert_eq!(*view, TableView::new(0.4));

        // One goal in a 2-goal game triggers match point for both banner and camera.
        world
            .entity_mut(score)
            .insert(PongScore { left: 1, right: 0 });
        world.run_system_once(update_match_point_banner).unwrap();
        world.run_system_once(update_match_point_camera).unwrap();
        let vis = *world
            .query_filtered::<&Visibility, With<MatchPointBanner>>()
            .single(&world)
            .unwrap();
        assert_eq!(vis, Visibility::Inherited);
        let (place, view) = cameras.single(&world).unwrap();
        assert!(view.zoom < 1.0, "camera should zoom in: {}", view.zoom);
        let lean = place.translation - camera_at_rest().translation;
        assert!(
            lean.x > 0.0 && lean.z < 0.0,
            "camera should lean toward the ball: {lean}"
        );

        world
            .entity_mut(score)
            .insert(PongScore { left: 2, right: 0 });
        world.run_system_once(update_match_point_banner).unwrap();
        let vis = *world
            .query_filtered::<&Visibility, With<MatchPointBanner>>()
            .single(&world)
            .unwrap();
        assert_eq!(vis, Visibility::Hidden);
    }
}
