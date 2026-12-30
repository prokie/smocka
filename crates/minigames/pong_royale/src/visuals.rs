//! Local-only 3D visuals for Pong Royale: a procedural neon polygon table floating in the dark
//! with a goal on every active side, circular corner posts at each vertex, the paddles, the ball,
//! and in `visuals/` the effects and radial player labels. Whenever a player goes out or leaves,
//! the arena rebuilds for the smaller polygon and every camera smoothly turns to keep the local
//! player's paddle at the bottom.

mod effects;
mod labels;

use std::f32::consts::{PI, TAU};

use bevy::asset::RenderAssetUsages;
use bevy::light::NotShadowCaster;
use bevy::mesh::{Indices, PrimitiveTopology};
use bevy::prelude::*;
use lightyear::prelude::LocalTimeline;
use lightyear::prelude::input::native::InputMarker;

use super::arena::ArenaLayout;
use super::config::{BALL_MAX_SPEED, BALL_SIZE, PADDLE_LENGTH, PADDLE_THICKNESS, WALL_THICKNESS};
use super::paddles::{Paddle, PaddlePosition};
use super::play::{ArenaState, Ball, BallPosition};
use super::sounds::RoyaleSoundsPlugin;
use super::{PHASE, RoyaleInput};
use effects::EffectsPlugin;
use labels::LabelsPlugin;
use smocka_shared::camera::GameplayCamera;
use smocka_shared::config::network::TICK_RATE;
use smocka_shared::emotes::EmoteAnchor;
use smocka_shared::minigames::effect_materials::EffectMaterials;
use smocka_shared::minigames::impact::unfrozen;
use smocka_shared::minigames::lighting::brighter;
use smocka_shared::minigames::model::surface;
use smocka_shared::minigames::paddle_model::{
    PaddleLook, PaddleModels, ball_height, spawn_ball_model,
};
use smocka_shared::minigames::smoothing::{
    PreviousTick, Smoothed, remember_previous_tick, smoothed,
};
use smocka_shared::minigames::tabletop::{
    Table, TableView, WORLD_SCALE, facing, spawn_table_lights, table_camera, table_solid_material,
    to_world,
};
use smocka_shared::players::player_color;

const BACKDROP_COLOR: Color = Color::srgb(0.036, 0.020, 0.062);
const FLOOR_COLOR: Color = Color::srgb(0.170, 0.115, 0.310);
const GRID_COLOR: Color = Color::srgb(0.24, 0.16, 0.44);
const SIDE_COLOR: Color = Color::srgb(0.14, 0.10, 0.24);
const CORNER_COLOR: Color = Color::srgb(0.36, 0.28, 0.58);
const LINE_COLOR: Color = Color::srgb(0.48, 0.34, 0.82);
const NEON_COLOR: Color = Color::srgb(0.66, 0.34, 1.0);
const DEPTHS_COLOR: Color = Color::srgb(0.22, 0.12, 0.38);
/// Static side walls in the 2-player square arena, and dim goal lines.
const WALL_COLOR: Color = Color::srgb(0.46, 0.44, 0.58);
/// How much brighter than their colours what glows is.
const NEON_GLOW: f32 = 3.6;
const GOAL_GLOW: f32 = 4.5;

/// How high the corner posts and 2-player side walls are, in metres.
const CORNER_HEIGHT: f32 = 0.5;
const WALL_HEIGHT: f32 = 0.34;
/// How far the table sticks out past the goal lines, in world units.
const MARGIN: f32 = 6.0;
/// How thick the table is, in metres.
const TABLE_DEPTH: f32 = 0.7;
/// The lines on it: how wide in world units, and how thick in metres.
const LINE_WIDTH: f32 = 1.6;
const LINE_HEIGHT: f32 = 0.012;
const GRID_WIDTH: f32 = 1.0;
const GRID_HEIGHT: f32 = 0.006;
const CENTRE_CIRCLE_RADIUS: f32 = 34.0;
const GOAL_LINE_WIDTH: f32 = 3.0;
/// How long the pop-in animation lasts when the polygon shrinks, in seconds.
const RESHAPE_ANIM_SECS: f32 = 0.35;
/// Exponential damping rate for camera yaw and zoom transitions.
const CAMERA_DAMP_RATE: f32 = 12.0;

/// Polygon depth frames under the table: extra radius and vertical drop, in metres.
const DEPTHS: [(f32, f32); 4] = [(1.6, -4.5), (3.0, -9.0), (4.8, -14.5), (7.0, -21.0)];
const DEPTHS_THICKNESS: f32 = 0.08;

/// Where the camera is when it isn't shaking, and what it looks at: steep enough that every side
/// around the polygon reads clearly.
const CAMERA_EYE: Vec3 = Vec3::new(0.0, 19.0, 9.6);
const CAMERA_TARGET: Vec3 = Vec3::new(0.0, 0.0, 0.45);
pub const VIEW_HALF_HEIGHT: f32 = 0.49;
const VIEW: TableView = TableView::new(VIEW_HALF_HEIGHT);

/// A ball further than this from where the tick before left it was served again from the
/// centre: draw it there rather than sliding it back. Twice as far as it can move in a tick.
const BALL_RESET_STEP: f32 = 2.0 * BALL_MAX_SPEED / TICK_RATE as f32;

/// Marks every 3D entity belonging to the current polygon table so it can be cleanly replaced
/// when the arena shrinks.
#[derive(Component)]
struct ArenaVisual;

/// The glowing line across `seat`'s goal: in its player's colour, or dim if nobody has it.
#[derive(Component)]
struct GoalLine(u8);

/// Attached to newly spawned arena visuals after a mid-match shrink for a crisp ease-out settle.
#[derive(Component, Default)]
struct Reshaping {
    age: f32,
}

/// Which arena version is currently drawn on this peer.
#[derive(Resource, Debug, Default)]
struct ShownArena {
    revision: Option<u32>,
    players: u8,
}

/// Which direction sits at the bottom of this peer's screen, and how wide the arena is.
/// Snaps onto the local player's seat on first arrival, smoothly turns whenever the polygon
/// shrinks, and stays put if the local player is knocked out.
#[derive(Resource, Debug, Clone, Copy, PartialEq)]
pub struct ViewerView {
    /// Current camera yaw around `+Y`, in radians.
    pub yaw: f32,
    /// Target camera yaw around `+Y`, in radians.
    pub target_yaw: f32,
    /// Current camera zoom factor.
    pub zoom: f32,
    /// Target camera zoom factor.
    pub target_zoom: f32,
    /// Whether the local player's initial seat has been latched yet.
    pub latched: bool,
}

impl Default for ViewerView {
    fn default() -> Self {
        Self {
            yaw: 0.0,
            target_yaw: 0.0,
            zoom: 1.0,
            target_zoom: 1.0,
            latched: false,
        }
    }
}

/// Local-only 3D visuals, labels and sounds for Pong Royale.
pub struct RoyaleVisualsPlugin;

impl Plugin for RoyaleVisualsPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((RoyaleSoundsPlugin, EffectsPlugin, LabelsPlugin));
        app.add_systems(OnEnter(PHASE), spawn_camera_and_lights);
        app.add_systems(OnExit(PHASE), |mut commands: Commands| {
            commands.remove_resource::<ViewerView>();
            commands.remove_resource::<ShownArena>();
        });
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
            (
                sync_arena_visuals,
                orient_camera.before(labels::update_labels),
                sync_paddle_emote_anchors.after(orient_camera),
                color_goal_lines,
                animate_reshaping.run_if(unfrozen),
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

/// Shortest signed angular delta from `from` to `to`, in `(-π, π]`.
fn shortest_angle_diff(from: f32, to: f32) -> f32 {
    (to - from + PI).rem_euclid(TAU) - PI
}

/// The camera when it isn't shaking, rotated by `yaw` radians around `+Y`.
pub(crate) fn camera_at_rest(yaw: f32) -> Transform {
    let turn = Quat::from_rotation_y(yaw);
    Transform::from_translation(turn * CAMERA_EYE).looking_at(turn * CAMERA_TARGET, Vec3::Y)
}

fn spawn_camera_and_lights(mut commands: Commands) {
    debug!("Spawning the 3D Pong Royale camera and lights");
    commands.insert_resource(ViewerView::default());
    commands.insert_resource(ShownArena::default());
    commands.spawn(table_camera(
        PHASE,
        camera_at_rest(0.0),
        VIEW,
        BACKDROP_COLOR,
        NEON_COLOR,
    ));
    spawn_table_lights(&mut commands, PHASE);
}

/// Rotate and zoom the local gameplay camera so the local player's seat stays at the bottom
/// middle of the screen, smoothly tracking seat changes when the polygon shrinks and staying put
/// after knockout.
fn orient_camera(
    time: Res<Time>,
    arena: Option<Single<&ArenaState>>,
    own: Query<&Paddle, With<InputMarker<RoyaleInput>>>,
    mut viewer: ResMut<ViewerView>,
    mut cameras: Query<(&mut Transform, &mut TableView), With<GameplayCamera>>,
) {
    let layout = arena.map(|arena| arena.layout());
    if let Some(layout) = layout {
        viewer.target_zoom = layout.camera_zoom();
        if !viewer.latched {
            viewer.zoom = viewer.target_zoom;
        }
    }
    if let (Some(layout), Some(paddle)) = (layout, own.iter().next()) {
        let target_yaw = layout.viewer_yaw(paddle.seat);
        viewer.target_yaw = target_yaw;
        if !viewer.latched {
            viewer.yaw = target_yaw;
            viewer.zoom = viewer.target_zoom;
            viewer.latched = true;
            debug!(
                "Orienting Pong Royale camera for seat {} ({} players)",
                paddle.seat,
                layout.players()
            );
        }
    }

    let dt = time.delta_secs();
    let alpha = if dt > 0.0 {
        1.0 - (-CAMERA_DAMP_RATE * dt).exp()
    } else {
        1.0
    };
    let yaw_delta = shortest_angle_diff(viewer.yaw, viewer.target_yaw);
    if yaw_delta.abs() < 1e-4 {
        viewer.yaw = viewer.target_yaw;
    } else {
        viewer.yaw += yaw_delta * alpha;
    }
    if (viewer.target_zoom - viewer.zoom).abs() < 1e-4 {
        viewer.zoom = viewer.target_zoom;
    } else {
        viewer.zoom += (viewer.target_zoom - viewer.zoom) * alpha;
    }

    let place = camera_at_rest(viewer.yaw);
    for (mut transform, mut view) in &mut cameras {
        *transform = place;
        view.zoom = viewer.zoom;
    }
}

/// Build a closed regular-polygon prism from counter-clockwise 2D `vertices` (in world units),
/// spanning vertically from `bottom_y` to `top_y` (in metres).
fn prism_mesh(vertices: &[Vec2], bottom_y: f32, top_y: f32) -> Mesh {
    let count = vertices.len();
    // `surface` expects clockwise rings seen from above; `vertices` is counter-clockwise.
    let cw: Vec<Vec2> = vertices.iter().rev().copied().collect();
    let bottom_ring: Vec<Vec3> = cw.iter().map(|&v| to_world(v, bottom_y)).collect();
    let top_ring: Vec<Vec3> = cw.iter().map(|&v| to_world(v, top_y)).collect();
    let side_mesh = surface(&[bottom_ring, top_ring]);

    let mut positions: Vec<Vec3> = side_mesh
        .attribute(Mesh::ATTRIBUTE_POSITION)
        .and_then(|v| v.as_float3())
        .map(|pts| pts.iter().map(|&p| Vec3::from(p)).collect())
        .unwrap_or_default();
    let mut indices: Vec<u32> = side_mesh
        .indices()
        .map(|idx| idx.iter().map(|i| i as u32).collect())
        .unwrap_or_default();

    // Top cap (+Y): counter-clockwise fan seen from above.
    let top_centre = positions.len() as u32;
    positions.push(Vec3::new(0.0, top_y, 0.0));
    let top_start = positions.len() as u32;
    for &v in vertices {
        positions.push(to_world(v, top_y));
    }
    for i in 0..count as u32 {
        let next = (i + 1) % count as u32;
        indices.extend([top_centre, top_start + i, top_start + next]);
    }

    // Bottom cap (-Y): clockwise fan seen from above.
    let bottom_centre = positions.len() as u32;
    positions.push(Vec3::new(0.0, bottom_y, 0.0));
    let bottom_start = positions.len() as u32;
    for &v in &cw {
        positions.push(to_world(v, bottom_y));
    }
    for i in 0..count as u32 {
        let next = (i + 1) % count as u32;
        indices.extend([bottom_centre, bottom_start + i, bottom_start + next]);
    }

    Mesh::new(
        PrimitiveTopology::TriangleList,
        RenderAssetUsages::MAIN_WORLD,
    )
    .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, positions)
    .with_inserted_indices(Indices::U32(indices))
}

/// Transform for a strip lying along a polygon side with outward `normal`, `out` world units from
/// the centre, at vertical height `y` metres. A cuboid of `(thick, height, length)` rotated by
/// this transform has `thick` along `normal` and `length` along `normal.perp()`.
fn side_strip_transform(normal: Vec2, out: f32, y: f32) -> Transform {
    Transform::from_translation(to_world(normal * out, y)).with_rotation(facing(normal.to_angle()))
}

/// Rebuild the 3D polygon table whenever [`ArenaState`] first arrives or changes revision.
#[allow(clippy::too_many_arguments)]
fn sync_arena_visuals(
    arena: Option<Single<&ArenaState>>,
    mut shown: ResMut<ShownArena>,
    existing: Query<Entity, With<ArenaVisual>>,
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut effects: ResMut<EffectMaterials>,
) {
    let Some(arena) = arena else {
        return;
    };
    if shown.revision == Some(arena.revision) && shown.players == arena.players {
        return;
    }
    let animate = shown.revision.is_some();
    shown.revision = Some(arena.revision);
    shown.players = arena.players;

    for entity in &existing {
        commands.entity(entity).despawn();
    }
    spawn_arena_for(
        arena.layout(),
        animate,
        &mut commands,
        &mut meshes,
        &mut materials,
        &mut effects,
    );
}

fn spawn_arena_for(
    layout: ArenaLayout,
    animate: bool,
    commands: &mut Commands,
    meshes: &mut Assets<Mesh>,
    materials: &mut Assets<StandardMaterial>,
    effects: &mut EffectMaterials,
) {
    let mut table = Table::default();
    let sides = layout.polygon_sides();
    let cos_half = (PI / sides as f32).cos();
    let sin_half = (PI / sides as f32).sin();

    // Floor deck and thicker body underneath.
    let outer_radius = (layout.apothem() + MARGIN) / cos_half;
    let outer_verts = layout.polygon_vertices(outer_radius);
    table.solid.add_flat(
        prism_mesh(&outer_verts, -0.10, 0.0),
        FLOOR_COLOR,
        Transform::IDENTITY,
    );

    let body_radius = outer_radius + (0.16 / WORLD_SCALE) / cos_half;
    let body_verts = layout.polygon_vertices(body_radius);
    table.solid.add_flat(
        prism_mesh(&body_verts, -(0.06 + TABLE_DEPTH), -0.06),
        SIDE_COLOR,
        Transform::IDENTITY,
    );

    // Circular corner posts, glowing caps, and mid-height neon trim rings at every polygon vertex.
    let post_r = layout.post_radius() * WORLD_SCALE;
    let post_mesh = Cylinder::new(post_r, CORNER_HEIGHT).mesh().resolution(20);
    let cap_mesh = Cylinder::new(post_r * 0.45, 0.03).mesh().resolution(16);
    let trim_mesh = Torus {
        major_radius: post_r * 1.02,
        minor_radius: 0.018,
    }
    .mesh()
    .minor_resolution(8)
    .major_resolution(24);
    for vertex in layout.vertices() {
        table.solid.add(
            post_mesh,
            CORNER_COLOR,
            Transform::from_translation(to_world(vertex, CORNER_HEIGHT * 0.5)),
        );
        table.neon.add(
            cap_mesh,
            brighter(NEON_COLOR, NEON_GLOW),
            Transform::from_translation(to_world(vertex, CORNER_HEIGHT)),
        );
        table.neon.add(
            trim_mesh.clone(),
            brighter(NEON_COLOR, NEON_GLOW * 0.75),
            Transform::from_translation(to_world(vertex, CORNER_HEIGHT * 0.55)),
        );

        // Subtle radial spoke from the centre circle out to each corner post.
        let dist = vertex.length();
        let spoke_len = (dist - CENTRE_CIRCLE_RADIUS - layout.post_radius()).max(0.0);
        if spoke_len > 1.0 {
            let dir = vertex / dist;
            let mid = dir * (CENTRE_CIRCLE_RADIUS + spoke_len * 0.5);
            let spoke = Cuboid::new(
                spoke_len * WORLD_SCALE,
                GRID_HEIGHT,
                GRID_WIDTH * WORLD_SCALE,
            );
            table.solid.add(
                spoke,
                GRID_COLOR,
                Transform::from_translation(to_world(mid, GRID_HEIGHT * 0.5))
                    .with_rotation(facing(dir.to_angle())),
            );
        }
    }

    // Outer neon rim, inner paddle-track guide lines, and an intermediate polygon floor ring.
    let outer_edge_len = 2.0 * outer_radius * sin_half;
    let inner_edge_len = 2.0 * layout.goal_half_width();
    let ring_apothem = layout.apothem() * 0.55;
    let ring_edge_len = 2.0 * ring_apothem * (PI / sides as f32).tan();
    for i in 0..sides {
        let angle = -std::f32::consts::FRAC_PI_2 + TAU * i as f32 / sides as f32;
        let normal = Vec2::from_angle(angle);

        let rim = Cuboid::new(1.7 * WORLD_SCALE, 0.05, outer_edge_len * WORLD_SCALE);
        table.neon.add(
            rim,
            brighter(NEON_COLOR, NEON_GLOW),
            side_strip_transform(
                normal,
                layout.apothem() + MARGIN + 0.08 / WORLD_SCALE,
                -0.09,
            ),
        );

        let guide = Cuboid::new(
            LINE_WIDTH * WORLD_SCALE,
            LINE_HEIGHT,
            inner_edge_len * WORLD_SCALE,
        );
        table.solid.add(
            guide,
            LINE_COLOR,
            side_strip_transform(normal, layout.paddle_distance(), 0.0),
        );

        let ring_bar = Cuboid::new(
            GRID_WIDTH * WORLD_SCALE,
            GRID_HEIGHT,
            ring_edge_len * WORLD_SCALE,
        );
        table.solid.add(
            ring_bar,
            GRID_COLOR,
            side_strip_transform(normal, ring_apothem, GRID_HEIGHT * 0.5),
        );
    }

    // Static side walls in the 2-player square arena.
    for &normal in layout.wall_normals() {
        let wall = Cuboid::new(
            WALL_THICKNESS * WORLD_SCALE,
            WALL_HEIGHT,
            2.0 * layout.goal_half_width() * WORLD_SCALE,
        );
        table.solid.add(
            wall,
            WALL_COLOR,
            side_strip_transform(
                normal,
                layout.apothem() - WALL_THICKNESS / 2.0,
                WALL_HEIGHT * 0.5,
            ),
        );
    }

    // Centre circle.
    let circle = Torus {
        major_radius: CENTRE_CIRCLE_RADIUS * WORLD_SCALE,
        minor_radius: LINE_WIDTH * 0.5 * WORLD_SCALE,
    };
    table.solid.add(
        circle.mesh().minor_resolution(8).major_resolution(64),
        LINE_COLOR,
        Transform::from_scale(Vec3::new(1.0, 0.4, 1.0)),
    );

    // Polygon depth frames going down into the dark.
    for (wider, down) in DEPTHS {
        let r = outer_radius * WORLD_SCALE + wider;
        let edge_len = 2.0 * r * sin_half;
        let apothem_m = r * cos_half;
        let bar = Cuboid::new(DEPTHS_THICKNESS, DEPTHS_THICKNESS, edge_len);
        for i in 0..sides {
            let angle = -std::f32::consts::FRAC_PI_2 + TAU * i as f32 / sides as f32;
            let normal = Vec2::from_angle(angle);
            let at = Vec3::new(normal.x * apothem_m, down, -normal.y * apothem_m);
            table.neon.add(
                bar,
                DEPTHS_COLOR,
                Transform::from_translation(at).with_rotation(facing(normal.to_angle())),
            );
        }
    }

    let solid_material = materials.add(table_solid_material());
    let neon_material = materials.add(StandardMaterial {
        unlit: true,
        ..default()
    });

    let solid_entity = commands
        .spawn((
            ArenaVisual,
            Mesh3d(meshes.add(table.solid.build())),
            MeshMaterial3d(solid_material),
            Transform::default(),
            DespawnOnExit(PHASE),
        ))
        .id();
    let neon_entity = commands
        .spawn((
            ArenaVisual,
            Mesh3d(meshes.add(table.neon.build())),
            MeshMaterial3d(neon_material),
            NotShadowCaster,
            Transform::default(),
            DespawnOnExit(PHASE),
        ))
        .id();
    if animate {
        commands.entity(solid_entity).insert(Reshaping::default());
        commands.entity(neon_entity).insert(Reshaping::default());
    }

    // Glowing goal lines on every open player seat.
    let goal_mesh = meshes.add(Cuboid::new(
        GOAL_LINE_WIDTH * WORLD_SCALE,
        0.03,
        2.0 * layout.goal_half_width() * WORLD_SCALE,
    ));
    for seat in 0..layout.players() {
        let normal = layout.seat_normal(seat);
        let entity = commands
            .spawn((
                ArenaVisual,
                GoalLine(seat),
                Mesh3d(goal_mesh.clone()),
                MeshMaterial3d(effects.glowing(materials, WALL_COLOR)),
                side_strip_transform(normal, layout.apothem() - GOAL_LINE_WIDTH / 2.0, 0.0),
                DespawnOnExit(PHASE),
            ))
            .id();
        if animate {
            commands.entity(entity).insert(Reshaping::default());
        }
    }
}

/// Crisp ease-out settle on XZ when the polygon shrinks after an elimination.
fn animate_reshaping(
    time: Res<Time>,
    mut items: Query<(Entity, &mut Reshaping, &mut Transform)>,
    mut commands: Commands,
) {
    for (entity, mut reshaping, mut transform) in &mut items {
        reshaping.age += time.delta_secs();
        let progress = (reshaping.age / RESHAPE_ANIM_SECS).min(1.0);
        let eased = 1.0 - (1.0 - progress).powi(3);
        let scale = 1.06_f32.lerp(1.0, eased);
        transform.scale = Vec3::new(scale, 1.0, scale);
        if progress >= 1.0 {
            transform.scale = Vec3::ONE;
            commands.entity(entity).remove::<Reshaping>();
        }
    }
}

/// Make each goal line glow in the colour of the player defending it, and go dim without one.
fn color_goal_lines(
    paddles: Query<&Paddle>,
    mut lines: Query<(&GoalLine, &mut MeshMaterial3d<StandardMaterial>)>,
    mut effects: ResMut<EffectMaterials>,
    mut materials: ResMut<Assets<StandardMaterial>>,
) {
    for (GoalLine(seat), mut material) in &mut lines {
        let color = paddles
            .iter()
            .find(|paddle| paddle.seat == *seat)
            .map_or(WALL_COLOR, |paddle| {
                brighter(player_color(paddle.color), GOAL_GLOW)
            });
        let wanted = MeshMaterial3d(effects.glowing(&mut materials, color));
        material.set_if_neq(wanted);
    }
}

/// Draw a paddle in its owner's colour and
/// [`PaddleSkin`](smocka_shared::minigames::paddle_skin::PaddleSkin), its front towards the middle
/// of the arena.
fn add_paddle_model(
    trigger: On<Add<Paddle>>,
    arena: Option<Single<&ArenaState>>,
    paddles: Query<&Paddle>,
    mut models: PaddleModels,
) {
    let Ok(paddle) = paddles.get(trigger.entity) else {
        return;
    };
    let layout = arena.map_or_else(|| ArenaLayout::for_players(4), |arena| arena.layout());
    let look = PaddleLook {
        owner: paddle.owner,
        color: paddle.color,
        shape: paddle.shape,
        length: PADDLE_LENGTH,
        thickness: PADDLE_THICKNESS,
    };
    let place = to_world(layout.paddle_centre(paddle.seat, 0.0), 0.0);
    let inward = (-layout.seat_normal(paddle.seat)).to_angle();
    let place = Transform::from_translation(place).with_rotation(facing(inward));
    models.dress(trigger.entity, look, place);
}

/// Emote bubble offset for a Pong Royale paddle at `paddle_pos` when the camera is rotated by
/// `viewer_yaw`: paddles at the top of the screen lean inward so bubbles stay inside the view.
pub fn paddle_emote_offset(paddle_pos: Vec3, viewer_yaw: f32) -> Vec3 {
    const PADDLE_BUBBLE_HEIGHT: f32 = 2.1;
    const ROYALE_TOP_BUBBLE_LEAN: f32 = 2.5;
    let screen_up = Quat::from_rotation_y(viewer_yaw) * Vec3::NEG_Z;
    let outward = Vec3::new(paddle_pos.x, 0.0, paddle_pos.z).normalize_or_zero();
    if outward.dot(screen_up) > 0.5 {
        -outward * ROYALE_TOP_BUBBLE_LEAN
    } else {
        Vec3::Y * PADDLE_BUBBLE_HEIGHT
    }
}

fn sync_paddle_emote_anchors(
    viewer: Option<Res<ViewerView>>,
    mut paddles: Query<(Entity, &Paddle, &Transform, Option<&mut EmoteAnchor>)>,
    mut commands: Commands,
) {
    let viewer_yaw = viewer.as_deref().map_or(0.0, |v| v.yaw);
    for (entity, paddle, at, anchor) in &mut paddles {
        let offset = paddle_emote_offset(at.translation, viewer_yaw);
        match anchor {
            Some(mut anchor) => {
                if anchor.offset != offset {
                    anchor.offset = offset;
                }
            }
            None => {
                commands
                    .entity(entity)
                    .insert(EmoteAnchor::head_3d_offset(paddle.owner, offset));
            }
        }
    }
}

/// Draw each paddle between its last two ticks (see
/// [`smoothing`](smocka_shared::minigames::smoothing)), keeping its position and inward orientation
/// synced with the current polygon layout.
fn sync_paddle_transform(
    time: Res<Time<Fixed>>,
    timeline: Res<LocalTimeline>,
    arena: Option<Single<&ArenaState>>,
    mut paddles: Query<(&Paddle, Smoothed<PaddlePosition>)>,
) {
    let Some(arena) = arena else {
        return;
    };
    let layout = arena.layout();
    let paused = timeline.tick() < arena.resume_tick;
    for (paddle, (position, previous, mut transform)) in &mut paddles {
        let shown = if paused {
            position.0
        } else {
            smoothed(position, previous, time.overstep_fraction()).0
        };
        transform.translation = to_world(layout.paddle_centre(paddle.seat, shown), 0.0);
        let inward = (-layout.seat_normal(paddle.seat)).to_angle();
        transform.rotation = facing(inward);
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

#[cfg(test)]
mod tests {
    use std::f32::consts::PI;

    use bevy::ecs::system::RunSystemOnce;
    use bevy::prelude::*;
    use lightyear::prelude::input::native::InputMarker;
    use lightyear::prelude::{PeerId, Tick};

    use super::{
        CORNER_HEIGHT, MARGIN, VIEW, VIEW_HALF_HEIGHT, ViewerView, camera_at_rest, orient_camera,
        prism_mesh, side_strip_transform,
    };
    use crate::RoyaleInput;
    use crate::arena::ArenaLayout;
    use crate::config::{MAX_PLAYERS, MIN_PLAYERS};
    use crate::paddles::Paddle;
    use crate::play::ArenaState;
    use smocka_shared::camera::GameplayCamera;
    use smocka_shared::minigames::lighting::ARENA_SHADOW_DISTANCE;
    use smocka_shared::minigames::model::Model;
    use smocka_shared::minigames::pong_paddle::PaddleShape;
    use smocka_shared::minigames::tabletop::to_world;

    #[test]
    fn the_whole_table_is_in_view_on_any_screen() {
        const VIEW_ASPECT: f32 = 16.0 / 9.0;
        const DEPTHS_FADE_START: f32 = 29.0;
        for players in MIN_PLAYERS as u8..=MAX_PLAYERS as u8 {
            let layout = ArenaLayout::for_players(players);
            let outer_radius =
                (layout.apothem() + MARGIN) / (PI / layout.polygon_sides() as f32).cos();
            let verts = layout.polygon_vertices(outer_radius);
            let zoomed_half = VIEW_HALF_HEIGHT * layout.camera_zoom();
            for seat in 0..players {
                let cam_inv = camera_at_rest(layout.viewer_yaw(seat))
                    .to_matrix()
                    .inverse();
                for &vert in &verts {
                    for height in [0.0, CORNER_HEIGHT] {
                        let point = cam_inv.transform_point3(to_world(vert, height));
                        assert!(
                            -point.z < ARENA_SHADOW_DISTANCE,
                            "{players}p seat {seat}: {point} past shadow distance"
                        );
                        assert!(
                            point.length() < DEPTHS_FADE_START,
                            "{players}p seat {seat}: {point} enters fog"
                        );
                        for aspect in [1.0, 4.0 / 3.0, VIEW_ASPECT, 21.0 / 9.0] {
                            let half_height = zoomed_half * (VIEW_ASPECT / aspect).max(1.0);
                            let (x, y) = (point.x / -point.z, point.y / -point.z);
                            assert!(
                                y.abs() < half_height,
                                "{players}p seat {seat} aspect {aspect}: y={y} >= {half_height}"
                            );
                            assert!(
                                x.abs() < half_height * aspect,
                                "{players}p seat {seat} aspect {aspect}: x={x} >= {}",
                                half_height * aspect
                            );
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn rotated_camera_puts_each_seat_at_bottom_and_aligns_screen_right() {
        for players in MIN_PLAYERS as u8..=MAX_PLAYERS as u8 {
            let layout = ArenaLayout::for_players(players);
            for seat in 0..players {
                let camera = camera_at_rest(layout.viewer_yaw(seat));
                assert!(
                    camera
                        .translation
                        .dot(to_world(layout.seat_normal(seat), 0.0))
                        > 0.0,
                    "{players}p seat {seat}: camera not behind seat: {:?}",
                    camera.translation
                );
                let move_right = to_world(layout.seat_tangent(seat), 0.0).normalize();
                let camera_right = camera.right().as_vec3();
                assert!(
                    move_right.dot(camera_right) > 0.999,
                    "{players}p seat {seat}: move_right={move_right} camera_right={camera_right}"
                );
            }
        }
    }

    #[test]
    fn orient_camera_tracks_seat_changes_and_stays_after_knockout() {
        let mut world = World::new();
        world.insert_resource(Time::<()>::default());
        world.insert_resource(ViewerView::default());
        let camera = world
            .spawn((GameplayCamera, camera_at_rest(0.0), VIEW))
            .id();
        let arena = world
            .spawn(ArenaState {
                players: 4,
                revision: 0,
                resume_tick: Tick(0),
                last_knockout: None,
            })
            .id();
        let paddle = world
            .spawn((
                Paddle {
                    owner: PeerId::Netcode(1),
                    name: "Ada".into(),
                    color: 0,
                    seat: 1,
                    shape: PaddleShape::Classic,
                },
                InputMarker::<RoyaleInput>::default(),
            ))
            .id();

        world.run_system_once(orient_camera).unwrap();
        let layout4 = ArenaLayout::for_players(4);
        assert!((world.resource::<ViewerView>().yaw - layout4.viewer_yaw(1)).abs() < 1e-5);
        assert_eq!(
            *world.get::<Transform>(camera).unwrap(),
            camera_at_rest(layout4.viewer_yaw(1))
        );

        // Shrinking to 3 players updates target_yaw to the new seat angle.
        world.get_mut::<ArenaState>(arena).unwrap().players = 3;
        world.get_mut::<Paddle>(paddle).unwrap().seat = 2;
        world.run_system_once(orient_camera).unwrap();
        let layout3 = ArenaLayout::for_players(3);
        assert!((world.resource::<ViewerView>().target_yaw - layout3.viewer_yaw(2)).abs() < 1e-5);

        // Despawning the paddle (knockout) keeps the camera target yaw locked.
        let locked_yaw = world.resource::<ViewerView>().target_yaw;
        world.despawn(paddle);
        world.run_system_once(orient_camera).unwrap();
        assert!((world.resource::<ViewerView>().target_yaw - locked_yaw).abs() < 1e-5);
    }

    #[test]
    fn side_strips_align_along_every_polygon_side() {
        for players in MIN_PLAYERS as u8..=MAX_PLAYERS as u8 {
            let layout = ArenaLayout::for_players(players);
            for seat in 0..players {
                let normal = layout.seat_normal(seat);
                let tangent = layout.seat_tangent(seat);
                let transform = side_strip_transform(normal, layout.apothem(), 0.0);
                let strip_along = transform.rotation * Vec3::Z;
                let world_tangent = to_world(tangent, 0.0).normalize();
                assert!(
                    strip_along.dot(world_tangent).abs() > 0.999,
                    "{players}p seat {seat}"
                );
            }
        }
    }

    #[test]
    fn prism_mesh_faces_outwards_for_every_polygon() {
        for players in 3..=MAX_PLAYERS as u8 {
            let layout = ArenaLayout::for_players(players);
            let verts = layout.polygon_vertices(layout.circumradius());
            let mut model = Model::default();
            model.add_flat(
                prism_mesh(&verts, -0.5, 0.5),
                LinearRgba::WHITE,
                Transform::IDENTITY,
            );
            for corners in model.indices.chunks(3) {
                let [a, b, c] = [0, 1, 2].map(|i| corners[i] as usize);
                let [p, q, r] = [a, b, c].map(|i| model.positions[i]);
                let centre = (p + q + r) / 3.0;
                let normal = model.normals[a];
                assert!(
                    centre.dot(normal) > 0.0,
                    "{players}-gon triangle at {centre} has inward normal {normal}"
                );
            }
        }
    }
}
