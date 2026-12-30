//! Screen-edge clamped 3D waypoint arrows: directional indicators pointing toward off-screen
//! objectives (Party Board Power Battery station, Obstacle Course checkpoints/finish) and off-screen
//! rivals (Medieval Melee, 3D Shooter).

use std::f32::consts::FRAC_PI_4;

use bevy::picking::Pickable;
use bevy::prelude::*;

use crate::camera::GameplayCamera;
use crate::session::SessionPhase;
use crate::ui::MenuOverlay;
use crate::ui::hud::{HUD_PANEL_BG, HUD_SHADOW};
use crate::ui::scale::{ui_viewport_size, world_to_ui};

/// Default inset from the viewport edges, in UI pixels.
pub const WAYPOINT_EDGE_MARGIN: f32 = 52.0;
/// Targets inside this inset of the viewport (and in front of the camera) count as on-screen.
const ON_SCREEN_INSET: f32 = 20.0;
/// Below overlay menus and floating world popups.
const WAYPOINT_Z: i32 = 120;
/// Fallback pill size before the first UI layout pass computes exact dimensions.
const DEFAULT_BADGE_SIZE: Vec2 = Vec2::new(72.0, 26.0);
/// How far outside its pill a chevron reaches, in UI pixels.
const CHEVRON_REACH: f32 = 16.0;

/// When [`WaypointsPlugin`] projects [`OffscreenWaypoint`]s onto the viewport in `PostUpdate`.
/// Mode-specific sync systems that update [`OffscreenWaypoint::world_pos`] in `PostUpdate` should
/// run `.before(ProjectWaypoints)`.
#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
pub struct ProjectWaypoints;

/// A 3D world position that shows a screen-edge directional arrow whenever it falls outside the
/// active [`GameplayCamera`] viewport.
#[derive(Component, Debug, Clone)]
pub struct OffscreenWaypoint {
    pub world_pos: Vec3,
    pub label: String,
    pub color: Color,
    pub show_distance: bool,
    pub enabled: bool,
    pub margin: f32,
}

impl OffscreenWaypoint {
    /// Create a disabled waypoint with `label`, `color`, and [`WAYPOINT_EDGE_MARGIN`].
    pub fn new(label: impl Into<String>, color: Color) -> Self {
        Self {
            world_pos: Vec3::ZERO,
            label: label.into(),
            color,
            show_distance: false,
            enabled: false,
            margin: WAYPOINT_EDGE_MARGIN,
        }
    }

    /// Append rounded metres (e.g. `"FINISH 42m"`) to the waypoint pill label.
    pub fn with_distance(mut self) -> Self {
        self.show_distance = true;
        self
    }
}

/// Result of projecting an off-screen 3D waypoint onto the inset viewport edge.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WaypointProjection {
    /// Clamped viewport coordinates, in UI pixels (`+X` right, `+Y` down).
    pub position: Vec2,
    /// Unit UI-space direction from screen center toward the target.
    pub dir: Vec2,
    /// Clockwise angle in radians from `+X` (right) in UI space.
    pub angle: f32,
    /// World-space distance from the camera to the target, in metres.
    pub distance: f32,
}

#[derive(Component, Debug, Clone, Copy)]
struct WaypointParts {
    pill: Entity,
    label_text: Entity,
    chevron: Entity,
}

#[derive(Component)]
struct WaypointPill;

#[derive(Component)]
struct WaypointLabel;

#[derive(Component)]
struct WaypointChevron;

/// Intersect a ray from the viewport center along `dir` with the rectangle inset by `margin`,
/// returning `(edge_position, angle_radians)`.
pub fn clamp_to_viewport_edge(viewport_size: Vec2, margin: f32, dir: Vec2) -> (Vec2, f32) {
    let center = viewport_size * 0.5;
    let half = (center - Vec2::splat(margin)).max(Vec2::splat(16.0));
    let unit = dir.normalize_or(Vec2::Y);
    let tx = if unit.x.abs() > 1e-5 {
        half.x / unit.x.abs()
    } else {
        f32::INFINITY
    };
    let ty = if unit.y.abs() > 1e-5 {
        half.y / unit.y.abs()
    } else {
        f32::INFINITY
    };
    let t = tx.min(ty);
    (center + unit * t, unit.y.atan2(unit.x))
}

/// Move a waypoint pill's center in from the viewport edges for as much as a long label needs to be
/// readable, along with the chevron next to it.
pub fn keep_badge_inside(position: Vec2, badge_size: Vec2, viewport_size: Vec2) -> Vec2 {
    let room = (badge_size * 0.5 + Vec2::splat(CHEVRON_REACH)).min(viewport_size * 0.5);
    position.clamp(room, viewport_size - room)
}

/// Offset from a waypoint pill's center to place its directional chevron snugly outside its border.
pub fn chevron_offset(badge_size: Vec2, dir: Vec2) -> Vec2 {
    let unit = dir.normalize_or(Vec2::Y);
    let half = badge_size * 0.5 + Vec2::splat(9.0);
    let tx = if unit.x.abs() > 1e-5 {
        half.x / unit.x.abs()
    } else {
        f32::INFINITY
    };
    let ty = if unit.y.abs() > 1e-5 {
        half.y / unit.y.abs()
    } else {
        f32::INFINITY
    };
    unit * tx.min(ty)
}

/// Text shown inside a waypoint pill, optionally appending rounded metres.
pub fn format_waypoint_text(label: &str, distance: f32, show_distance: bool) -> String {
    if !show_distance {
        return label.to_string();
    }
    let metres = distance.round().max(1.0) as u32;
    if label.is_empty() {
        format!("{metres}m")
    } else {
        format!("{label} {metres}m")
    }
}

/// Project `world_pos` against `camera`: returns `None` when the target is already visible inside
/// the viewport, or `Some(WaypointProjection)` clamped to the screen edge when off-screen or behind
/// the camera.
pub fn project_offscreen_waypoint(
    camera: &Camera,
    camera_transform: &GlobalTransform,
    ui_scale: &UiScale,
    world_pos: Vec3,
    margin: f32,
) -> Option<WaypointProjection> {
    let viewport_size = ui_viewport_size(camera, ui_scale)?;
    if viewport_size.x <= 1.0 || viewport_size.y <= 1.0 {
        return None;
    }
    let local = camera_transform
        .affine()
        .inverse()
        .transform_point3(world_pos);
    let in_front = local.z < -0.01;
    let dir =
        if in_front && let Some(vp) = world_to_ui(camera, camera_transform, ui_scale, world_pos) {
            if vp.x >= ON_SCREEN_INSET
                && vp.x <= viewport_size.x - ON_SCREEN_INSET
                && vp.y >= ON_SCREEN_INSET
                && vp.y <= viewport_size.y - ON_SCREEN_INSET
            {
                return None;
            }
            (vp - viewport_size * 0.5).normalize_or(Vec2::Y)
        } else {
            // Behind the camera: keep horizontal direction (+X right) and clamp vertically downward
            // so targets directly behind point along the side/bottom edges instead of flipping up.
            Vec2::new(local.x, (-local.y).max(0.0)).normalize_or(Vec2::Y)
        };
    let (position, angle) = clamp_to_viewport_edge(viewport_size, margin, dir);
    Some(WaypointProjection {
        position,
        dir,
        angle,
        distance: camera_transform.translation().distance(world_pos),
    })
}

/// Spawn an off-screen 3D waypoint UI indicator that cleans up automatically on exiting `phase`.
pub fn spawn_waypoint(
    commands: &mut Commands,
    phase: SessionPhase,
    waypoint: OffscreenWaypoint,
) -> Entity {
    let accent = waypoint.color;
    let label_text = commands
        .spawn((
            WaypointLabel,
            Text::new(waypoint.label.clone()),
            TextFont::from_font_size(13.0),
            TextColor(accent),
            TextLayout::no_wrap(),
            HUD_SHADOW,
            Pickable::IGNORE,
        ))
        .id();
    let pill = commands
        .spawn((
            WaypointPill,
            Node {
                padding: UiRect::axes(px(8), px(3)),
                border: UiRect::all(px(2)),
                border_radius: BorderRadius::all(px(10)),
                flex_shrink: 0.0,
                align_items: AlignItems::Center,
                justify_content: JustifyContent::Center,
                ..default()
            },
            BackgroundColor(HUD_PANEL_BG),
            BorderColor::all(accent),
            Pickable::IGNORE,
        ))
        .add_child(label_text)
        .id();
    let chevron = commands
        .spawn((
            WaypointChevron,
            Node {
                position_type: PositionType::Absolute,
                width: px(10),
                height: px(10),
                border: UiRect {
                    top: px(3),
                    right: px(3),
                    left: px(0),
                    bottom: px(0),
                },
                ..default()
            },
            BorderColor::all(accent),
            UiTransform::default(),
            Pickable::IGNORE,
        ))
        .id();

    commands
        .spawn((
            waypoint,
            WaypointParts {
                pill,
                label_text,
                chevron,
            },
            Node {
                position_type: PositionType::Absolute,
                width: px(0),
                height: px(0),
                justify_content: JustifyContent::Center,
                align_items: AlignItems::Center,
                overflow: Overflow::visible(),
                ..default()
            },
            Visibility::Hidden,
            ZIndex(WAYPOINT_Z),
            Pickable::IGNORE,
            DespawnOnExit(phase),
        ))
        .add_children(&[pill, chevron])
        .id()
}

/// Projects all active [`OffscreenWaypoint`]s onto the viewport edges in `PostUpdate`.
pub struct WaypointsPlugin;

impl Plugin for WaypointsPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            PostUpdate,
            project_offscreen_waypoints
                .in_set(ProjectWaypoints)
                .after(TransformSystems::Propagate),
        );
    }
}

type WaypointRootQuery<'w, 's> = Query<
    'w,
    's,
    (
        &'static OffscreenWaypoint,
        &'static WaypointParts,
        &'static mut Node,
        &'static mut Visibility,
    ),
>;

#[allow(clippy::too_many_arguments, clippy::type_complexity)]
fn project_offscreen_waypoints(
    camera: Option<Single<(&Camera, &GlobalTransform), With<GameplayCamera>>>,
    ui_scale: Res<UiScale>,
    overlays: Query<(), MenuOverlay>,
    mut waypoints: WaypointRootQuery,
    mut pills: Query<
        (&mut BorderColor, &ComputedNode),
        (With<WaypointPill>, Without<WaypointChevron>),
    >,
    mut labels: Query<(&mut Text, &mut TextColor), With<WaypointLabel>>,
    mut chevrons: Query<
        (&mut BorderColor, &mut UiTransform),
        (With<WaypointChevron>, Without<WaypointPill>),
    >,
) {
    let overlay_open = !overlays.is_empty();
    let Some(camera) = camera.filter(|_| !overlay_open) else {
        for (_, _, _, mut visibility) in &mut waypoints {
            visibility.set_if_neq(Visibility::Hidden);
        }
        return;
    };
    let (camera, camera_transform) = *camera;

    for (waypoint, parts, mut node, mut visibility) in &mut waypoints {
        if !waypoint.enabled {
            visibility.set_if_neq(Visibility::Hidden);
            continue;
        }
        let Some(proj) = project_offscreen_waypoint(
            camera,
            camera_transform,
            &ui_scale,
            waypoint.world_pos,
            waypoint.margin,
        ) else {
            visibility.set_if_neq(Visibility::Hidden);
            continue;
        };

        visibility.set_if_neq(Visibility::Inherited);

        let mut badge_size = DEFAULT_BADGE_SIZE;
        if let Ok((mut border, computed)) = pills.get_mut(parts.pill) {
            border.set_if_neq(BorderColor::all(waypoint.color));
            let size = computed.size() * computed.inverse_scale_factor;
            if size.x > 1.0 && size.y > 1.0 {
                badge_size = size;
            }
        }
        let position = ui_viewport_size(camera, &ui_scale).map_or(proj.position, |viewport| {
            keep_badge_inside(proj.position, badge_size, viewport)
        });
        node.left = px(position.x);
        node.top = px(position.y);
        if let Ok((mut text, mut color)) = labels.get_mut(parts.label_text) {
            let formatted =
                format_waypoint_text(&waypoint.label, proj.distance, waypoint.show_distance);
            if text.0 != formatted {
                text.0 = formatted;
            }
            color.set_if_neq(TextColor(waypoint.color));
        }
        if let Ok((mut border, mut tf)) = chevrons.get_mut(parts.chevron) {
            border.set_if_neq(BorderColor::all(waypoint.color));
            let off = chevron_offset(badge_size, proj.dir);
            tf.translation = Val2::px(off.x, off.y);
            tf.rotation = Rot2::radians(proj.angle + FRAC_PI_4);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::f32::consts::{FRAC_PI_2, PI};

    use bevy::camera::{CameraProjection, ComputedCameraValues, RenderTargetInfo};
    use bevy::prelude::*;

    use super::{
        DEFAULT_BADGE_SIZE, WAYPOINT_EDGE_MARGIN, chevron_offset, clamp_to_viewport_edge,
        format_waypoint_text, keep_badge_inside, project_offscreen_waypoint,
    };

    fn test_camera(width: u32, height: u32) -> (Camera, GlobalTransform) {
        let mut projection = PerspectiveProjection::default();
        projection.update(width as f32, height as f32);
        let camera = Camera {
            computed: ComputedCameraValues {
                clip_from_view: projection.get_clip_from_view(),
                target_info: Some(RenderTargetInfo {
                    physical_size: UVec2::new(width, height),
                    scale_factor: 1.0,
                }),
                ..default()
            },
            ..default()
        };
        let transform = GlobalTransform::from(Transform::IDENTITY);
        (camera, transform)
    }

    #[test]
    fn clamp_to_viewport_edge_clamps_cardinals_and_diagonals_inside_margin() {
        let size = Vec2::new(1280.0, 720.0);
        let m = 50.0;

        let (right, angle_r) = clamp_to_viewport_edge(size, m, Vec2::X);
        assert!((right - Vec2::new(1230.0, 360.0)).length() < 1e-4);
        assert!(angle_r.abs() < 1e-4);

        let (down, angle_d) = clamp_to_viewport_edge(size, m, Vec2::Y);
        assert!((down - Vec2::new(640.0, 670.0)).length() < 1e-4);
        assert!((angle_d - FRAC_PI_2).abs() < 1e-4);

        let (left, angle_l) = clamp_to_viewport_edge(size, m, Vec2::NEG_X);
        assert!((left - Vec2::new(50.0, 360.0)).length() < 1e-4);
        assert!((angle_l.abs() - PI).abs() < 1e-4);

        let (diag, _) = clamp_to_viewport_edge(size, m, Vec2::new(1.0, 1.0));
        assert!(diag.x >= m - 1e-4 && diag.x <= size.x - m + 1e-4);
        assert!((diag.y - (size.y - m)).abs() < 1e-4);
    }

    #[test]
    fn chevron_offset_stays_outside_badge_bounds() {
        let badge = Vec2::new(80.0, 26.0);
        let right = chevron_offset(badge, Vec2::X);
        assert!(right.x > badge.x * 0.5);
        assert!(right.y.abs() < 1e-4);

        let up = chevron_offset(badge, Vec2::NEG_Y);
        assert!(up.y < -badge.y * 0.5);
        assert!(up.x.abs() < 1e-4);
    }

    #[test]
    fn a_long_label_is_kept_inside_the_viewport_and_a_short_one_stays_put() {
        let size = Vec2::new(1280.0, 720.0);
        let edge = Vec2::new(size.x - WAYPOINT_EDGE_MARGIN, 300.0);
        assert_eq!(keep_badge_inside(edge, DEFAULT_BADGE_SIZE, size), edge);

        let long = Vec2::new(180.0, 26.0);
        let kept = keep_badge_inside(edge, long, size);
        assert!(kept.x + long.x * 0.5 < size.x);
        assert!((kept.y - edge.y).abs() < 1e-4);
        // Wider than the window: there's nowhere better than the middle.
        let kept = keep_badge_inside(edge, Vec2::new(2000.0, 26.0), size);
        assert!((kept.x - size.x * 0.5).abs() < 1e-4);
    }

    #[test]
    fn format_waypoint_text_handles_optional_distance() {
        assert_eq!(format_waypoint_text("BATTERY", 14.4, false), "BATTERY");
        assert_eq!(format_waypoint_text("FINISH", 41.6, true), "FINISH 42m");
        assert_eq!(format_waypoint_text("", 0.2, true), "1m");
    }

    #[test]
    fn project_offscreen_waypoint_hides_onscreen_and_clamps_offscreen_and_behind_targets() {
        let (camera, cam_tf) = test_camera(1280, 720);

        // Straight ahead (-Z) is on-screen -> hidden (None).
        assert_eq!(
            project_offscreen_waypoint(
                &camera,
                &cam_tf,
                &UiScale(1.0),
                Vec3::new(0.0, 0.0, -10.0),
                WAYPOINT_EDGE_MARGIN
            ),
            None
        );

        // Far to the right in front -> clamped to the right edge pointing right.
        let right = project_offscreen_waypoint(
            &camera,
            &cam_tf,
            &UiScale(1.0),
            Vec3::new(30.0, 0.0, -5.0),
            WAYPOINT_EDGE_MARGIN,
        )
        .expect("off-screen right should project");
        assert!((right.position.x - (1280.0 - WAYPOINT_EDGE_MARGIN)).abs() < 1e-3);
        assert!(right.angle.abs() < 0.2);

        // With UI twice as big, the window is half as many UI pixels wide.
        let bigger = project_offscreen_waypoint(
            &camera,
            &cam_tf,
            &UiScale(2.0),
            Vec3::new(30.0, 0.0, -5.0),
            WAYPOINT_EDGE_MARGIN,
        )
        .expect("off-screen right should project");
        assert!((bigger.position.x - (640.0 - WAYPOINT_EDGE_MARGIN)).abs() < 1e-3);
        assert!((bigger.angle - right.angle).abs() < 1e-3);

        // Directly behind (+Z) -> clamped to bottom center pointing down.
        let behind = project_offscreen_waypoint(
            &camera,
            &cam_tf,
            &UiScale(1.0),
            Vec3::new(0.0, 0.0, 12.0),
            WAYPOINT_EDGE_MARGIN,
        )
        .expect("behind-camera target should project");
        assert!((behind.position.x - 640.0).abs() < 1e-3);
        assert!((behind.position.y - (720.0 - WAYPOINT_EDGE_MARGIN)).abs() < 1e-3);
        assert!((behind.angle - FRAC_PI_2).abs() < 1e-3);
        assert!((behind.distance - 12.0).abs() < 1e-3);
    }
}
