//! Local-only 3D visuals for Pong: a neon table floating in the dark, the paddles and the ball on
//! it, and in `visuals/` the effects and the HUD. The game itself stays flat (see
//! [`tabletop`](smocka_shared::minigames::tabletop)).

mod effects;
mod hud;

use std::f32::consts::PI;

use bevy::prelude::*;

use super::PHASE;
use super::ball::{Ball, BallPosition};
use super::config::{BALL_MAX_SPEED, BALL_SIZE, PADDLE_HEIGHT, PADDLE_WIDTH, WALL_THICKNESS};
use super::match_point::MatchPointPlugin;
use super::paddles::{Paddle, PaddlePosition, Side};
use super::sounds::PongSoundsPlugin;
use effects::EffectsPlugin;
use hud::HudPlugin;
use smocka_shared::config::display::{VIEW_HEIGHT, VIEW_WIDTH};
use smocka_shared::config::network::TICK_RATE;
use smocka_shared::emotes::EmoteAnchor;
use smocka_shared::minigames::effect_materials::EffectMaterials;
use smocka_shared::minigames::impact::unfrozen;
use smocka_shared::minigames::lighting::brighter;
use smocka_shared::minigames::paddle_model::{
    PaddleLook, PaddleModels, ball_height, spawn_ball_model,
};
use smocka_shared::minigames::smoothing::{
    PreviousTick, Smoothed, remember_previous_tick, smoothed,
};
use smocka_shared::minigames::tabletop::{
    Table, TableView, WORLD_SCALE, facing, spawn_table_lights, table_camera, to_world,
};
use smocka_shared::players::player_color;

const BACKDROP_COLOR: Color = Color::srgb(0.018, 0.026, 0.062);
const FLOOR_COLOR: Color = Color::srgb(0.075, 0.115, 0.235);
const GRID_COLOR: Color = Color::srgb(0.11, 0.17, 0.34);
const SIDE_COLOR: Color = Color::srgb(0.10, 0.13, 0.25);
const RAIL_COLOR: Color = Color::srgb(0.26, 0.33, 0.56);
const LINE_COLOR: Color = Color::srgb(0.30, 0.46, 0.84);
const NEON_COLOR: Color = Color::srgb(0.24, 0.58, 1.0);
const DEPTHS_COLOR: Color = Color::srgb(0.10, 0.17, 0.38);
/// A goal line before its player's paddle has arrived.
const NOBODYS_GOAL_COLOR: Color = Color::srgb(0.4, 0.45, 0.6);
/// How much brighter than their colours what glows is.
const NEON_GLOW: f32 = 5.0;
const GOAL_GLOW: f32 = 4.5;

/// How high the rails along both walls are, in metres.
const RAIL_HEIGHT: f32 = 0.24;
/// How far the table sticks out past the goal lines and the walls, in world units.
const MARGIN: f32 = 8.0;
/// How thick the table is, in metres.
const TABLE_DEPTH: f32 = 0.7;
/// The lines on it: how wide in world units, and how thick in metres.
const LINE_WIDTH: f32 = 1.6;
const LINE_HEIGHT: f32 = 0.012;
const GRID_DIVISIONS: (u32, u32) = (12, 6);
const GRID_LINE_WIDTH: f32 = 0.9;
const GRID_LINE_HEIGHT: f32 = 0.006;
const CENTRE_CIRCLE_RADIUS: f32 = 46.0;
const GOAL_LINE_WIDTH: f32 = 3.0;

/// Where the camera is when it isn't zoomed in or shaking, and what it looks at.
const CAMERA_EYE: Vec3 = Vec3::new(0.0, 18.6, 10.4);
const CAMERA_TARGET: Vec3 = Vec3::new(0.0, 0.0, 0.65);
const VIEW: TableView = TableView::new(0.32);

/// A ball further than this from where the tick before left it was put back in the centre after a
/// goal. Twice as far as it can move in a tick.
const BALL_RESET_STEP: f32 = 2.0 * BALL_MAX_SPEED / TICK_RATE as f32;

/// The glowing line across one side's goal, in the colour of whoever defends it.
#[derive(Component)]
struct GoalLine(Side);

/// Local-only 3D visuals, HUD and sounds for Pong.
pub struct PongVisualsPlugin;

impl Plugin for PongVisualsPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((PongSoundsPlugin, MatchPointPlugin, EffectsPlugin, HudPlugin));
        app.add_systems(OnEnter(PHASE), (spawn_camera_and_lights, spawn_arena));
        app.add_observer(add_paddle_model);
        app.add_observer(add_ball_model);
        app.add_systems(
            FixedFirst,
            (
                remember_previous_tick::<PaddlePosition>,
                remember_previous_tick::<BallPosition>,
            )
                .run_if(in_state(PHASE)),
        );
        app.add_systems(
            Update,
            (color_goal_lines, sync_paddle_emote_anchors).run_if(in_state(PHASE)),
        );
        app.add_systems(
            PostUpdate,
            (sync_paddle_transform, sync_ball_transform)
                .before(TransformSystems::Propagate)
                .run_if(in_state(PHASE))
                .run_if(unfrozen),
        );
    }
}

/// The camera when it isn't zoomed in or shaking.
pub(super) fn camera_at_rest() -> Transform {
    Transform::from_translation(CAMERA_EYE).looking_at(CAMERA_TARGET, Vec3::Y)
}

fn spawn_camera_and_lights(mut commands: Commands) {
    debug!("Spawning the 3D Pong camera and lights");
    commands.spawn(table_camera(
        PHASE,
        camera_at_rest(),
        VIEW,
        BACKDROP_COLOR,
        NEON_COLOR,
    ));
    spawn_table_lights(&mut commands, PHASE);
}

fn spawn_arena(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut effects: ResMut<EffectMaterials>,
) {
    let mut table = Table::default();
    let size = (Vec2::new(VIEW_WIDTH, VIEW_HEIGHT) + 2.0 * MARGIN) * WORLD_SCALE;
    let floor = Vec3::new(size.x, 0.1, size.y);
    table.add_box(floor, FLOOR_COLOR, Vec3::Y * -0.05);
    let body = Vec3::new(size.x + 0.16, TABLE_DEPTH, size.y + 0.16);
    table.add_box(body, SIDE_COLOR, Vec3::Y * -(0.06 + TABLE_DEPTH * 0.5));
    // A neon strip round its edge.
    for side in [-1.0, 1.0] {
        let along_x = Vec3::new(size.x + 0.2, 0.05, 0.05);
        let along_z = Vec3::new(0.05, 0.05, size.y + 0.2);
        let edge = (size + 0.16) * 0.5;
        let front = Vec3::new(0.0, -0.09, side * edge.y);
        table.add_neon(along_x, NEON_COLOR, NEON_GLOW, front);
        let end = Vec3::new(side * edge.x, -0.09, 0.0);
        table.add_neon(along_z, NEON_COLOR, NEON_GLOW, end);
    }

    // The walls: the ball bounces off their inner sides.
    let inner = VIEW_HEIGHT / 2.0 - WALL_THICKNESS;
    let thickness = WALL_THICKNESS + MARGIN;
    for side in [-1.0, 1.0] {
        let middle = Vec2::new(0.0, side * (inner + thickness / 2.0));
        let rail = Vec3::new(size.x, RAIL_HEIGHT, thickness * WORLD_SCALE);
        table.add_box(rail, RAIL_COLOR, to_world(middle, RAIL_HEIGHT * 0.5));
        let strip = Vec3::new(size.x, 0.03, 0.06);
        let along_edge = to_world(Vec2::new(0.0, side * (inner + 1.4)), RAIL_HEIGHT);
        table.add_neon(strip, NEON_COLOR, NEON_GLOW, along_edge);
    }

    // Subtle floor grid matching Curve Fever's tabletop look.
    let playable_height = 2.0 * inner;
    for col in 1..GRID_DIVISIONS.0 {
        let x = -VIEW_WIDTH / 2.0 + VIEW_WIDTH * col as f32 / GRID_DIVISIONS.0 as f32;
        let line = Vec3::new(
            GRID_LINE_WIDTH * WORLD_SCALE,
            GRID_LINE_HEIGHT,
            playable_height * WORLD_SCALE,
        );
        table.add_box(
            line,
            GRID_COLOR,
            to_world(Vec2::new(x, 0.0), GRID_LINE_HEIGHT * 0.5),
        );
    }
    for row in 1..GRID_DIVISIONS.1 {
        let y = -inner + playable_height * row as f32 / GRID_DIVISIONS.1 as f32;
        let line = Vec3::new(
            VIEW_WIDTH * WORLD_SCALE,
            GRID_LINE_HEIGHT,
            GRID_LINE_WIDTH * WORLD_SCALE,
        );
        table.add_box(
            line,
            GRID_COLOR,
            to_world(Vec2::new(0.0, y), GRID_LINE_HEIGHT * 0.5),
        );
    }

    // The lines on the floor.
    let dash = 14.0;
    let dashes = (2.0 * inner / (2.0 * dash)) as i32;
    for index in 0..=dashes {
        let y = (index as f32 - dashes as f32 / 2.0) * 2.0 * dash;
        if y.abs() + dash / 2.0 > inner {
            continue;
        }
        let size = Vec3::new(LINE_WIDTH * WORLD_SCALE, LINE_HEIGHT, dash * WORLD_SCALE);
        table.add_box(size, LINE_COLOR, to_world(Vec2::new(0.0, y), 0.0));
    }
    let circle = Torus {
        major_radius: CENTRE_CIRCLE_RADIUS * WORLD_SCALE,
        minor_radius: LINE_WIDTH * 0.5 * WORLD_SCALE,
    };
    table.solid.add(
        circle.mesh().minor_resolution(8).major_resolution(72),
        LINE_COLOR,
        Transform::from_scale(Vec3::new(1.0, 0.4, 1.0)),
    );
    table.add_depths(size, DEPTHS_COLOR);
    table.spawn(&mut commands, &mut meshes, &mut materials, PHASE);

    let line = Vec3::new(GOAL_LINE_WIDTH, 0.0, 2.0 * inner) * WORLD_SCALE;
    let line = meshes.add(Cuboid::from_size(line.with_y(0.03)));
    for side in [Side::Left, Side::Right] {
        let x = side.x_pos().signum() * (VIEW_WIDTH - GOAL_LINE_WIDTH) / 2.0;
        let color = brighter(NOBODYS_GOAL_COLOR, 1.0);
        commands.spawn((
            GoalLine(side),
            Mesh3d(line.clone()),
            MeshMaterial3d(effects.glowing(&mut materials, color)),
            Transform::from_translation(to_world(Vec2::new(x, 0.0), 0.0)),
            DespawnOnExit(PHASE),
        ));
    }
}

/// Make each goal line glow in the colour of the player defending it, once their paddle is here.
fn color_goal_lines(
    paddles: Query<&Paddle, Added<Paddle>>,
    mut lines: Query<(&GoalLine, &mut MeshMaterial3d<StandardMaterial>)>,
    mut effects: ResMut<EffectMaterials>,
    mut materials: ResMut<Assets<StandardMaterial>>,
) {
    for paddle in &paddles {
        for (GoalLine(side), mut material) in &mut lines {
            if *side == paddle.side {
                let color = brighter(player_color(paddle.color), GOAL_GLOW);
                material.0 = effects.glowing(&mut materials, color);
            }
        }
    }
}

/// Draw a paddle in its owner's colour and
/// [`PaddleSkin`](smocka_shared::minigames::paddle_skin::PaddleSkin).
fn add_paddle_model(trigger: On<Add<Paddle>>, paddles: Query<&Paddle>, mut models: PaddleModels) {
    let Ok(paddle) = paddles.get(trigger.entity) else {
        return;
    };
    let look = PaddleLook {
        owner: paddle.owner,
        color: paddle.color,
        shape: paddle.shape,
        length: PADDLE_HEIGHT,
        thickness: PADDLE_WIDTH,
    };
    let angle = match paddle.side {
        Side::Left => 0.0,
        Side::Right => PI,
    };
    let place = to_world(Vec2::new(paddle.side.x_pos(), 0.0), 0.0);
    let place = Transform::from_translation(place).with_rotation(facing(angle));
    models.dress(trigger.entity, look, place);
}

/// Keep a 3D emote anchor on each paddle leaning inward from the table edge so bubbles stay
/// inside the camera view even in corners.
fn sync_paddle_emote_anchors(
    paddles: Query<(Entity, &Paddle), Without<EmoteAnchor>>,
    mut commands: Commands,
) {
    const PADDLE_BUBBLE_HEIGHT: f32 = 2.1;
    const PONG_BUBBLE_LEAN: f32 = 1.5;
    for (entity, paddle) in &paddles {
        let lean = -paddle.side.x_pos().signum() * PONG_BUBBLE_LEAN;
        commands.entity(entity).insert(EmoteAnchor::head_3d_offset(
            paddle.owner,
            Vec3::new(lean, PADDLE_BUBBLE_HEIGHT, 0.0),
        ));
    }
}

/// Draw each paddle between its last two ticks (see
/// [`smoothing`](smocka_shared::minigames::smoothing)).
fn sync_paddle_transform(
    time: Res<Time<Fixed>>,
    mut paddles: Query<Smoothed<PaddlePosition>, With<Paddle>>,
) {
    for (position, previous, mut transform) in &mut paddles {
        let shown = smoothed(position, previous, time.overstep_fraction());
        transform.translation = to_world(shown.0, 0.0);
    }
}

fn add_ball_model(
    trigger: On<Add<Ball>>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut commands: Commands,
) {
    let ball = trigger.entity;
    spawn_ball_model(&mut commands, &mut meshes, &mut materials, ball, BALL_SIZE);
}

pub(super) fn sync_ball_transform(
    time: Res<Time<Fixed>>,
    mut balls: Query<Smoothed<BallPosition>, With<Ball>>,
) {
    for (position, previous, mut transform) in &mut balls {
        let shown = shown_ball_position(*position, previous, time.overstep_fraction());
        transform.translation = to_world(shown, ball_height(BALL_SIZE));
    }
}

/// Where to draw the ball: between its last two ticks (see
/// [`smoothing`](smocka_shared::minigames::smoothing)), except right after a goal put it back in
/// the centre, so it doesn't slide back across the arena.
fn shown_ball_position(
    position: BallPosition,
    previous: Option<&PreviousTick<BallPosition>>,
    overstep: f32,
) -> Vec2 {
    let previous = previous
        .filter(|PreviousTick(previous)| previous.0.distance(position.0) <= BALL_RESET_STEP);
    smoothed(&position, previous, overstep).0
}

#[cfg(test)]
mod tests {
    use bevy::prelude::*;

    use super::{BallPosition, MARGIN, RAIL_HEIGHT, VIEW, camera_at_rest, shown_ball_position};
    use crate::config::{BALL_MAX_SPEED, GOAL_X};
    use smocka_shared::config::display::{VIEW_HEIGHT, VIEW_WIDTH};
    use smocka_shared::config::network::TICK_RATE;
    use smocka_shared::minigames::smoothing::PreviousTick;
    use smocka_shared::minigames::tabletop::assert_table_in_view;

    #[test]
    fn the_whole_table_is_in_view_on_any_screen() {
        let half = Vec2::new(VIEW_WIDTH, VIEW_HEIGHT) / 2.0 + MARGIN;
        assert_table_in_view(camera_at_rest(), VIEW, [-half, half], RAIL_HEIGHT);
    }

    #[test]
    fn the_ball_is_drawn_between_its_last_two_ticks() {
        let step = BALL_MAX_SPEED / TICK_RATE as f32;
        let previous = PreviousTick(BallPosition(Vec2::new(100.0, 0.0)));
        let shown = shown_ball_position(
            BallPosition(Vec2::new(100.0 + step, 0.0)),
            Some(&previous),
            0.5,
        );
        assert_eq!(shown, Vec2::new(100.0 + step / 2.0, 0.0));
    }

    #[test]
    fn a_ball_put_back_after_a_goal_is_drawn_in_the_centre() {
        let previous = PreviousTick(BallPosition(Vec2::new(GOAL_X, 40.0)));
        let shown = shown_ball_position(BallPosition(Vec2::ZERO), Some(&previous), 0.5);
        assert_eq!(shown, Vec2::ZERO);
    }
}
