//! Local-only 3D visuals for Curve Fever: a neon grid floating in the dark inside low walls. In
//! `visuals/` are the trails, the glowing heads that leave them, the power-ups, the effects and
//! the scoreboard. The game itself stays flat (see [`tabletop`](crate::minigames::tabletop)).

mod effects;
mod heads;
mod hud;
mod powerups;
mod trail_meshes;

use bevy::prelude::*;

use super::PHASE;
use super::config::{
    ARENA_BOTTOM, ARENA_CENTER_X, ARENA_CENTER_Y, ARENA_HEIGHT, ARENA_LEFT, ARENA_RIGHT, ARENA_TOP,
    ARENA_WIDTH,
};
use super::sounds::CurveSoundsPlugin;
use crate::minigames::tabletop::{
    Table, TableView, WORLD_SCALE, pinned, spawn_table_lights, table_camera, to_world,
};

const BACKDROP_COLOR: Color = Color::srgb(0.010, 0.028, 0.050);
const FLOOR_COLOR: Color = Color::srgb(0.070, 0.135, 0.215);
const GRID_COLOR: Color = Color::srgb(0.115, 0.255, 0.360);
const SIDE_COLOR: Color = Color::srgb(0.07, 0.12, 0.19);
const WALL_COLOR: Color = Color::srgb(0.20, 0.36, 0.46);
const NEON_COLOR: Color = Color::srgb(0.30, 0.88, 0.96);
const DEPTHS_COLOR: Color = Color::srgb(0.06, 0.22, 0.32);
/// How much brighter than its colour the neon is.
const NEON_GLOW: f32 = 3.6;

/// Size of the walls: how thick in world units, and how high in metres. Low, so the near one
/// doesn't hide a curve that runs along it.
const WALL_THICKNESS: f32 = 4.0;
const WALL_HEIGHT: f32 = 0.10;
/// How far the table sticks out past the arena, in world units.
const MARGIN: f32 = 8.0;
/// How thick the table is, in metres.
const TABLE_DEPTH: f32 = 0.6;
/// How many squares the grid on the floor has across and along, how wide its lines are in world
/// units, and how high in metres: too low to cast shadows.
const GRID: (u32, u32) = (16, 8);
const GRID_LINE_WIDTH: f32 = 0.9;
const GRID_LINE_HEIGHT: f32 = 0.006;

/// Where the camera is when it isn't shaking, and what it looks at.
const CAMERA_EYE: Vec3 = Vec3::new(0.0, 19.0, 9.8);
const CAMERA_TARGET: Vec3 = Vec3::new(0.0, 0.0, 0.75);
const VIEW: TableView = TableView::new(0.285);

/// Local-only 3D visuals, HUD and sounds for Curve Fever.
pub struct CurveFeverVisualsPlugin;

impl Plugin for CurveFeverVisualsPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            CurveSoundsPlugin,
            trail_meshes::TrailMeshesPlugin,
            heads::HeadsPlugin,
            powerups::PowerupVisualsPlugin,
            effects::EffectsPlugin,
            hud::HudPlugin,
        ));
        app.add_systems(OnEnter(PHASE), (spawn_camera_and_lights, spawn_arena));
    }
}

/// The camera when it isn't shaking.
fn camera_at_rest() -> Transform {
    Transform::from_translation(CAMERA_EYE).looking_at(CAMERA_TARGET, Vec3::Y)
}

fn spawn_camera_and_lights(mut commands: Commands) {
    debug!("Spawning the 3D Curve Fever camera and lights");
    commands.spawn(table_camera(PHASE, camera_at_rest(), VIEW, BACKDROP_COLOR));
    spawn_table_lights(&mut commands, PHASE);
}

fn spawn_arena(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
) {
    let mut table = Table::default();
    let centre = Vec2::new(ARENA_CENTER_X, ARENA_CENTER_Y);
    let arena = Vec2::new(ARENA_WIDTH, ARENA_HEIGHT);
    // A box this large in world units, and so high and with its bottom this far up in metres.
    let block = |size: Vec2, height: f32, at: Vec2, bottom: f32| {
        let size = size * WORLD_SCALE;
        (
            Vec3::new(size.x, height, size.y),
            to_world(at, bottom + height * 0.5),
        )
    };

    let outer = arena + 2.0 * MARGIN;
    let (floor, at) = block(outer, 0.1, centre, -0.1);
    table.add_box(floor, FLOOR_COLOR, at);
    let (body, at) = block(outer + 5.0, TABLE_DEPTH, centre, -0.12 - TABLE_DEPTH);
    table.add_box(body, SIDE_COLOR, at);
    // Neon under the rim, all the way round.
    let (rim, at) = block(outer + 7.0, 0.04, centre, -0.12);
    table.add_neon(rim, NEON_COLOR, NEON_GLOW, at);

    for column in 1..GRID.0 {
        let x = ARENA_LEFT.lerp(ARENA_RIGHT, column as f32 / GRID.0 as f32);
        let size = Vec2::new(GRID_LINE_WIDTH, ARENA_HEIGHT);
        let (line, at) = block(size, GRID_LINE_HEIGHT, centre.with_x(x), 0.0);
        table.add_box(line, GRID_COLOR, at);
    }
    for row in 1..GRID.1 {
        let y = ARENA_BOTTOM.lerp(ARENA_TOP, row as f32 / GRID.1 as f32);
        let size = Vec2::new(ARENA_WIDTH, GRID_LINE_WIDTH);
        let (line, at) = block(size, GRID_LINE_HEIGHT, centre.with_y(y), 0.0);
        table.add_box(line, GRID_COLOR, at);
    }

    let across = Vec2::new(ARENA_WIDTH + 2.0 * WALL_THICKNESS, WALL_THICKNESS);
    let along = Vec2::new(WALL_THICKNESS, ARENA_HEIGHT);
    let half = WALL_THICKNESS / 2.0;
    for (size, at) in [
        (across, centre.with_y(ARENA_BOTTOM - half)),
        (across, centre.with_y(ARENA_TOP + half)),
        (along, centre.with_x(ARENA_LEFT - half)),
        (along, centre.with_x(ARENA_RIGHT + half)),
    ] {
        let (wall, place) = block(size, WALL_HEIGHT, at, 0.0);
        table.add_box(wall, WALL_COLOR, place);
        let thinner = size - WALL_THICKNESS * 0.55;
        let (neon, place) = block(thinner, 0.015, at, WALL_HEIGHT);
        table.add_neon(neon, NEON_COLOR, NEON_GLOW, place);
    }
    table.add_depths(outer * WORLD_SCALE, DEPTHS_COLOR);
    table.spawn(&mut commands, &mut meshes, &mut materials, PHASE);
}

/// Put `text` over `at` on screen, on an entity that also gets `extra`. Fade it with
/// [`fade_caption`].
fn spawn_caption(
    commands: &mut Commands,
    at: Vec3,
    text: impl Into<String>,
    font_size: f32,
    color: Color,
    extra: impl Bundle,
) {
    commands.spawn((pinned(PHASE, at), extra)).with_child((
        Text::new(text),
        TextFont::from_font_size(font_size),
        TextLayout::justify(Justify::Center),
        TextColor(color),
        // Trails are bright too.
        TextShadow {
            offset: Vec2::splat(1.5),
            color: Color::BLACK.with_alpha(0.8 * color.alpha()),
        },
        Pickable::IGNORE,
    ));
}

/// The parts of a caption's text that fade.
type CaptionText = (&'static mut TextColor, &'static mut TextShadow);

/// Make a caption, given its `children`, this opaque.
fn fade_caption(children: &Children, texts: &mut Query<CaptionText>, alpha: f32) {
    for child in children {
        if let Ok((mut color, mut shadow)) = texts.get_mut(*child)
            && (color.0.alpha() - alpha).abs() > 1e-3
        {
            color.0.set_alpha(alpha);
            shadow.color.set_alpha(0.8 * alpha);
        }
    }
}

#[cfg(test)]
mod tests {
    use bevy::prelude::*;

    use super::{MARGIN, VIEW, WALL_HEIGHT, camera_at_rest};
    use crate::minigames::curvefever::config::{
        ARENA_BOTTOM, ARENA_LEFT, ARENA_RIGHT, ARENA_TOP, HEAD_RADIUS,
    };
    use crate::minigames::tabletop::{WORLD_SCALE, assert_table_in_view, to_world};

    #[test]
    fn the_whole_arena_is_in_view_on_any_screen() {
        let min = Vec2::new(ARENA_LEFT, ARENA_BOTTOM) - MARGIN;
        let max = Vec2::new(ARENA_RIGHT, ARENA_TOP) + MARGIN;
        assert_table_in_view(camera_at_rest(), VIEW, [min, max], 0.4);
    }

    #[test]
    fn the_near_wall_does_not_hide_a_curve_beside_it() {
        // The top of the head of a curve about to hit it, and the wall's edge in front of it.
        let head = Vec2::new(0.0, ARENA_BOTTOM + HEAD_RADIUS);
        let head = to_world(head, HEAD_RADIUS * WORLD_SCALE);
        let wall = to_world(Vec2::new(0.0, ARENA_BOTTOM), 0.0);
        let sight = camera_at_rest().translation - head;
        let over_wall = head + sight * ((wall.z - head.z) / sight.z);
        assert!(over_wall.y > WALL_HEIGHT, "{over_wall}");
    }
}
