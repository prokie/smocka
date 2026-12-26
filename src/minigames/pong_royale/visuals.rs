//! Local-only 3D visuals for Pong Royale: a square neon table floating in the dark with a goal on
//! every side, the paddles, the ball and the walls on it, and in `visuals/` the effects and a
//! label for each player. The game itself stays flat (see
//! [`tabletop`](crate::minigames::tabletop)).

mod effects;
mod labels;

use std::f32::consts::FRAC_PI_2;

use bevy::prelude::*;
use lightyear::prelude::input::native::InputMarker;

use super::arena::{CORNERS, Side};
use super::config::{
    ARENA_HALF, BALL_MAX_SPEED, BALL_SIZE, CORNER_SIZE, GOAL_HALF_WIDTH, PADDLE_LENGTH,
    PADDLE_THICKNESS, WALL_THICKNESS,
};
use super::paddles::{Paddle, PaddlePosition};
use super::play::{Ball, BallPosition, Wall};
use super::sounds::RoyaleSoundsPlugin;
use super::{PHASE, RoyaleInput};
use crate::camera::GameplayCamera;
use crate::config::network::TICK_RATE;
use crate::minigames::effect_materials::EffectMaterials;
use crate::minigames::impact::unfrozen;
use crate::minigames::lighting::brighter;
use crate::minigames::paddle_model::{PaddleLook, PaddleModels, ball_height, spawn_ball_model};
use crate::minigames::smoothing::{PreviousTick, Smoothed, remember_previous_tick, smoothed};
use crate::minigames::tabletop::{
    Table, TableView, WORLD_SCALE, facing, spawn_table_lights, table_camera, to_world,
};
use crate::players::player_color;
use effects::EffectsPlugin;
use labels::LabelsPlugin;

const BACKDROP_COLOR: Color = Color::srgb(0.036, 0.020, 0.062);
const FLOOR_COLOR: Color = Color::srgb(0.170, 0.115, 0.310);
const SIDE_COLOR: Color = Color::srgb(0.14, 0.10, 0.24);
const CORNER_COLOR: Color = Color::srgb(0.36, 0.28, 0.58);
const LINE_COLOR: Color = Color::srgb(0.48, 0.34, 0.82);
const NEON_COLOR: Color = Color::srgb(0.66, 0.34, 1.0);
const DEPTHS_COLOR: Color = Color::srgb(0.22, 0.12, 0.38);
/// A wall across a goal, and that goal's line.
const WALL_COLOR: Color = Color::srgb(0.46, 0.44, 0.58);
/// How much brighter than their colours what glows is.
const NEON_GLOW: f32 = 3.6;
const GOAL_GLOW: f32 = 4.5;

/// How high the corner blocks and the walls are, in metres.
const CORNER_HEIGHT: f32 = 0.5;
const WALL_HEIGHT: f32 = 0.34;
/// How long a wall takes to rise out of the table, in seconds.
const WALL_RISES: f32 = 0.4;
/// How far the table sticks out past the goal lines, in world units.
const MARGIN: f32 = 6.0;
/// How thick the table is, in metres.
const TABLE_DEPTH: f32 = 0.7;
/// The lines on it: how wide in world units, and how thick in metres.
const LINE_WIDTH: f32 = 1.6;
const LINE_HEIGHT: f32 = 0.012;
const CENTRE_CIRCLE_RADIUS: f32 = 34.0;
const GOAL_LINE_WIDTH: f32 = 3.0;

/// Where the camera is when it isn't shaking, and what it looks at: steep, so the top and bottom
/// players see their ball coming as well as the others.
const CAMERA_EYE: Vec3 = Vec3::new(0.0, 19.0, 9.6);
const CAMERA_TARGET: Vec3 = Vec3::new(0.0, 0.0, 0.45);
const VIEW: TableView = TableView::new(0.253);

/// A ball further than this from where the tick before left it was served again from the
/// centre: draw it there rather than sliding it back. Twice as far as it can move in a tick.
const BALL_RESET_STEP: f32 = 2.0 * BALL_MAX_SPEED / TICK_RATE as f32;

/// The glowing line across one side's goal: in its player's colour, or dim if nobody has it.
#[derive(Component)]
struct GoalLine(Side);

/// On a wall that is still coming up out of the table.
#[derive(Component, Default)]
struct Rising {
    age: f32,
}

/// Which arena [`Side`] sits at the bottom of this peer's screen. Defaults to [`Side::Bottom`]
/// (used by spectators and until the local paddle replicates), then latches onto the local
/// player's side for the rest of the match so their view doesn't spin if they go out.
#[derive(Resource, Debug, Clone, Copy, PartialEq, Eq)]
pub struct ViewerSide(pub Side);

impl Default for ViewerSide {
    fn default() -> Self {
        Self(Side::Bottom)
    }
}

/// Local-only 3D visuals, labels and sounds for Pong Royale.
pub struct RoyaleVisualsPlugin;

impl Plugin for RoyaleVisualsPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((RoyaleSoundsPlugin, EffectsPlugin, LabelsPlugin));
        app.add_systems(OnEnter(PHASE), (spawn_camera_and_lights, spawn_arena));
        app.add_systems(OnExit(PHASE), |mut commands: Commands| {
            commands.remove_resource::<ViewerSide>();
        });
        app.add_observer(add_paddle_model);
        app.add_observer(add_ball_model);
        app.add_observer(add_wall_model);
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
            (
                orient_camera.before(labels::update_labels),
                color_goal_lines,
                raise_walls.run_if(unfrozen),
            )
                .run_if(in_state(PHASE)),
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

/// The camera when it isn't shaking, rotated so `viewer` sits at the bottom middle of the screen.
pub(crate) fn camera_at_rest(viewer: Side) -> Transform {
    let turn = Quat::from_rotation_y(viewer.viewer_yaw());
    Transform::from_translation(turn * CAMERA_EYE).looking_at(turn * CAMERA_TARGET, Vec3::Y)
}

fn spawn_camera_and_lights(mut commands: Commands) {
    debug!("Spawning the 3D Pong Royale camera and lights");
    commands.insert_resource(ViewerSide::default());
    commands.spawn(table_camera(
        PHASE,
        camera_at_rest(Side::Bottom),
        VIEW,
        BACKDROP_COLOR,
    ));
    spawn_table_lights(&mut commands, PHASE);
}

/// Rotate the local gameplay camera once the local player's paddle arrives, putting their side at
/// the bottom middle of the screen for the rest of the match.
fn orient_camera(
    own: Query<&Paddle, With<InputMarker<RoyaleInput>>>,
    mut viewer: ResMut<ViewerSide>,
    mut cameras: Query<&mut Transform, With<GameplayCamera>>,
) {
    let Some(paddle) = own.iter().next() else {
        return;
    };
    if viewer.0 == paddle.side {
        return;
    }
    viewer.0 = paddle.side;
    debug!("Orienting Pong Royale camera for {:?} side", paddle.side);
    let place = camera_at_rest(paddle.side);
    for mut transform in &mut cameras {
        *transform = place;
    }
}

/// A box lying along `side`: `out` world units from the centre, this `long` and `thick` in world
/// units, and `height` metres high.
fn along_side(side: Side, out: f32, [long, thick]: [f32; 2], height: f32) -> (Vec3, Vec3) {
    let size = (side.tangent() * long + side.normal().abs() * thick) * WORLD_SCALE;
    (
        Vec3::new(size.x, height, size.y),
        to_world(side.normal() * out, 0.0),
    )
}

fn spawn_arena(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut effects: ResMut<EffectMaterials>,
) {
    let mut table = Table::default();
    let size = 2.0 * (ARENA_HALF + MARGIN) * WORLD_SCALE;
    table.add_box(Vec3::new(size, 0.1, size), FLOOR_COLOR, Vec3::Y * -0.05);
    let body = Vec3::new(size + 0.16, TABLE_DEPTH, size + 0.16);
    table.add_box(body, SIDE_COLOR, Vec3::Y * -(0.06 + TABLE_DEPTH * 0.5));

    for corner in CORNERS {
        // They fill the corners of the table too, past the goal lines.
        let outer = corner.centre + corner.centre.signum() * MARGIN / 2.0;
        let width = (CORNER_SIZE + MARGIN) * WORLD_SCALE;
        let block = Vec3::new(width, CORNER_HEIGHT, width);
        table.add_box(block, CORNER_COLOR, to_world(outer, CORNER_HEIGHT * 0.5));
        let lid = Vec3::new(width * 0.42, 0.03, width * 0.42);
        table.add_neon(lid, NEON_COLOR, NEON_GLOW, to_world(outer, CORNER_HEIGHT));
    }

    for side in Side::ALL {
        // A neon strip round its edge.
        let (strip, at) = along_side(side, ARENA_HALF + MARGIN, [size / WORLD_SCALE, 1.7], 0.05);
        let edge = at + to_world(side.normal(), 0.0) * (0.08 / WORLD_SCALE);
        table.add_neon(strip, NEON_COLOR, NEON_GLOW, edge - Vec3::Y * 0.09);

        // How far out the paddles are.
        let long = 2.0 * GOAL_HALF_WIDTH;
        let (line, at) = along_side(side, GOAL_HALF_WIDTH, [long, LINE_WIDTH], LINE_HEIGHT);
        table.add_box(line, LINE_COLOR, at);
    }
    let circle = Torus {
        major_radius: CENTRE_CIRCLE_RADIUS * WORLD_SCALE,
        minor_radius: LINE_WIDTH * 0.5 * WORLD_SCALE,
    };
    table.solid.add(
        circle.mesh().minor_resolution(8).major_resolution(64),
        LINE_COLOR,
        Transform::from_scale(Vec3::new(1.0, 0.4, 1.0)),
    );
    table.add_depths(Vec2::splat(size), DEPTHS_COLOR);
    table.spawn(&mut commands, &mut meshes, &mut materials, PHASE);

    for side in Side::ALL {
        let out = ARENA_HALF - GOAL_LINE_WIDTH / 2.0;
        let long = 2.0 * GOAL_HALF_WIDTH;
        let (line, at) = along_side(side, out, [long, GOAL_LINE_WIDTH], 0.03);
        commands.spawn((
            GoalLine(side),
            Mesh3d(meshes.add(Cuboid::from_size(line))),
            MeshMaterial3d(effects.glowing(&mut materials, WALL_COLOR)),
            Transform::from_translation(at),
            DespawnOnExit(PHASE),
        ));
    }
}

/// Make each goal line glow in the colour of the player defending it, and go dim without one.
fn color_goal_lines(
    paddles: Query<&Paddle>,
    mut lines: Query<(&GoalLine, &mut MeshMaterial3d<StandardMaterial>)>,
    mut effects: ResMut<EffectMaterials>,
    mut materials: ResMut<Assets<StandardMaterial>>,
) {
    for (GoalLine(side), mut material) in &mut lines {
        let color = paddles
            .iter()
            .find(|paddle| paddle.side == *side)
            .map_or(WALL_COLOR, |paddle| {
                brighter(player_color(paddle.color), GOAL_GLOW)
            });
        let wanted = MeshMaterial3d(effects.glowing(&mut materials, color));
        material.set_if_neq(wanted);
    }
}

/// Draw a paddle in its owner's colour and [`PaddleSkin`](crate::minigames::paddle_skin::PaddleSkin),
/// its front towards the middle of the arena.
fn add_paddle_model(trigger: On<Add<Paddle>>, paddles: Query<&Paddle>, mut models: PaddleModels) {
    let Ok(paddle) = paddles.get(trigger.entity) else {
        return;
    };
    let look = PaddleLook {
        owner: paddle.owner,
        color: paddle.color,
        shape: paddle.shape,
        length: PADDLE_LENGTH,
        thickness: PADDLE_THICKNESS,
    };
    let place = to_world(paddle.side.paddle_centre(0.0), 0.0);
    let inward = (-paddle.side.normal()).to_angle();
    let place = Transform::from_translation(place).with_rotation(facing(inward));
    models.dress(trigger.entity, look, place);
}

/// Draw each paddle between its last two ticks (see [`smoothing`](crate::minigames::smoothing)).
fn sync_paddle_transform(
    time: Res<Time<Fixed>>,
    mut paddles: Query<(&Paddle, Smoothed<PaddlePosition>)>,
) {
    for (paddle, (position, previous, mut transform)) in &mut paddles {
        let shown = smoothed(position, previous, time.overstep_fraction());
        transform.translation = to_world(paddle.side.paddle_centre(shown.0), 0.0);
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

fn sync_ball_transform(
    time: Res<Time<Fixed>>,
    mut balls: Query<Smoothed<BallPosition>, With<Ball>>,
) {
    for (position, previous, mut transform) in &mut balls {
        // Right after a serve, draw it in the centre, not sliding back from the goal.
        let previous = previous
            .filter(|PreviousTick(previous)| previous.0.distance(position.0) <= BALL_RESET_STEP);
        let shown = smoothed(position, previous, time.overstep_fraction()).0;
        transform.translation = to_world(shown, ball_height(BALL_SIZE));
    }
}

/// Which way a side's wall is turned: those on the bottom and top lie across the others.
fn side_rotation(side: Side) -> Quat {
    match side {
        Side::Left | Side::Right => Quat::IDENTITY,
        Side::Bottom | Side::Top => facing(FRAC_PI_2),
    }
}

fn add_wall_model(
    trigger: On<Add<Wall>>,
    walls: Query<&Wall>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut commands: Commands,
) {
    let Ok(Wall(side)) = walls.get(trigger.entity) else {
        return;
    };
    let size = Vec3::new(
        WALL_THICKNESS * WORLD_SCALE,
        WALL_HEIGHT,
        2.0 * GOAL_HALF_WIDTH * WORLD_SCALE,
    );
    let centre = side.normal() * (ARENA_HALF - WALL_THICKNESS / 2.0);
    commands.entity(trigger.entity).insert((
        Rising::default(),
        Mesh3d(meshes.add(Cuboid::from_size(size))),
        MeshMaterial3d(materials.add(StandardMaterial {
            base_color: WALL_COLOR,
            perceptual_roughness: 0.6,
            ..default()
        })),
        Transform::from_translation(to_world(centre, -WALL_HEIGHT))
            .with_rotation(side_rotation(*side)),
    ));
}

/// Bring new walls up out of the table, fast and then slower.
fn raise_walls(
    time: Res<Time>,
    mut walls: Query<(Entity, &mut Rising, &mut Transform)>,
    mut commands: Commands,
) {
    for (wall, mut rising, mut transform) in &mut walls {
        rising.age += time.delta_secs();
        let progress = (rising.age / WALL_RISES).min(1.0);
        let up = 1.0 - (1.0 - progress).powi(3);
        transform.translation.y = WALL_HEIGHT * (up - 0.5);
        if progress >= 1.0 {
            commands.entity(wall).remove::<Rising>();
        }
    }
}

#[cfg(test)]
mod tests {
    use bevy::ecs::system::RunSystemOnce;
    use bevy::prelude::*;
    use lightyear::prelude::PeerId;
    use lightyear::prelude::input::native::InputMarker;

    use super::{
        CORNER_HEIGHT, MARGIN, VIEW, ViewerSide, WALL_THICKNESS, along_side, camera_at_rest,
        orient_camera, side_rotation,
    };
    use crate::camera::GameplayCamera;
    use crate::minigames::pong_paddle::PaddleShape;
    use crate::minigames::pong_royale::RoyaleInput;
    use crate::minigames::pong_royale::arena::Side;
    use crate::minigames::pong_royale::config::ARENA_HALF;
    use crate::minigames::pong_royale::paddles::Paddle;
    use crate::minigames::tabletop::{assert_table_in_view, to_world};

    #[test]
    fn the_whole_table_is_in_view_on_any_screen() {
        let half = Vec2::splat(ARENA_HALF + MARGIN);
        for side in Side::ALL {
            assert_table_in_view(camera_at_rest(side), VIEW, [-half, half], CORNER_HEIGHT);
        }
    }

    #[test]
    fn rotated_camera_puts_each_side_at_bottom_and_aligns_screen_right() {
        for side in Side::ALL {
            let camera = camera_at_rest(side);
            assert!(
                camera.translation.dot(to_world(side.normal(), 0.0)) > 0.0,
                "{side:?}: camera not behind side: {:?}",
                camera.translation
            );
            let move_right = to_world(side.tangent() * side.screen_right_sign(), 0.0).normalize();
            let camera_right = camera.right().as_vec3();
            assert!(
                move_right.dot(camera_right) > 0.999,
                "{side:?}: move_right={move_right} camera_right={camera_right}"
            );
        }
    }

    #[test]
    fn orient_camera_latches_onto_local_paddle_and_stays_after_knockout() {
        let mut world = World::new();
        world.insert_resource(ViewerSide::default());
        let camera = world
            .spawn((GameplayCamera, camera_at_rest(Side::Bottom)))
            .id();
        let paddle = world
            .spawn((
                Paddle {
                    owner: PeerId::Netcode(1),
                    name: "Ada".into(),
                    color: 0,
                    side: Side::Left,
                    shape: PaddleShape::Classic,
                },
                InputMarker::<RoyaleInput>::default(),
            ))
            .id();

        world.run_system_once(orient_camera).unwrap();
        assert_eq!(world.resource::<ViewerSide>().0, Side::Left);
        assert_eq!(
            *world.get::<Transform>(camera).unwrap(),
            camera_at_rest(Side::Left)
        );

        // Despawning the paddle (knockout) keeps the camera oriented for the rest of the match.
        world.despawn(paddle);
        world.run_system_once(orient_camera).unwrap();
        assert_eq!(world.resource::<ViewerSide>().0, Side::Left);
        assert_eq!(
            *world.get::<Transform>(camera).unwrap(),
            camera_at_rest(Side::Left)
        );
    }

    #[test]
    fn walls_and_lines_lie_along_their_side() {
        for side in Side::ALL {
            let along = to_world(side.tangent(), 0.0).normalize();
            let wall = side_rotation(side) * Vec3::Z;
            assert!(wall.dot(along).abs() > 0.999, "{side:?}");
            let (size, at) = along_side(side, 100.0, [80.0, WALL_THICKNESS], 0.1);
            assert!((size * along).length() > 2.0, "{side:?}: {size}");
            assert!(at.dot(along).abs() < 1e-4, "{side:?}: {at}");
        }
    }
}
