//! 3D camera-facing billboard progress/health/charge bars rendered with a single unlit fragment
//! shader ([`WorldBarMaterial`]).
//!
//! Each [`WorldBar`] supports a primary fill (`0..=1`), a smoothly decaying trailing damage bar,
//! rounded borders, and distance-compensated scaling so bars remain legible from across 3D arenas.

use bevy::light::NotShadowCaster;
use bevy::prelude::*;
use bevy::render::render_resource::AsBindGroup;
use bevy::shader::ShaderRef;

use super::impact::unfrozen;
use crate::camera::GameplayCamera;
use crate::session::SessionPhase;

/// Path under `assets/` for the shared [`WorldBarMaterial`] WESL fragment shader.
pub const SHADER_ASSET_PATH: &str = "shaders/world_bar.wesl";

/// Default dark slate background colour for a [`WorldBar`].
pub const DEFAULT_BG_COLOR: Color = Color::srgba(0.07, 0.09, 0.14, 0.85);
/// Default bright warm-white trailing drain colour for a [`WorldBar`].
pub const DEFAULT_TRAIL_COLOR: Color = Color::srgba(1.0, 0.92, 0.72, 0.95);

/// Unlit custom material drawing a rounded-capsule 3D billboard bar with a trailing damage layer.
#[derive(Asset, TypePath, AsBindGroup, Debug, Clone, PartialEq)]
pub struct WorldBarMaterial {
    /// `x`: fill `0..1`, `y`: trailing fill `0..1`, `z`: aspect `width / height`, `w`: opacity.
    #[uniform(0)]
    pub values: Vec4,
    #[uniform(1)]
    pub fill_color: Vec4,
    #[uniform(2)]
    pub trail_color: Vec4,
    #[uniform(3)]
    pub bg_color: Vec4,
}

impl Material for WorldBarMaterial {
    fn fragment_shader() -> ShaderRef {
        SHADER_ASSET_PATH.into()
    }

    fn alpha_mode(&self) -> AlphaMode {
        AlphaMode::Blend
    }
}

/// Shared unit 1×1 quad mesh reused by every [`WorldBar`].
#[derive(Resource, Debug, Clone)]
pub struct WorldBarMesh(pub Handle<Mesh>);

/// World-space 3D billboard bar state, synchronized into its [`WorldBarMaterial`] each frame.
#[derive(Component, Debug, Clone)]
pub struct WorldBar {
    pub fill: f32,
    pub trail: f32,
    /// How quickly [`Self::trail`] decays down toward [`Self::fill`] (units per second).
    pub trail_speed: f32,
    /// Base world-space width and height in metres at [`Self::min_scale_distance`].
    pub size: Vec2,
    /// Distance beyond which the bar gently scales up to stay readable on screen.
    pub min_scale_distance: f32,
    pub fill_color: Color,
    pub trail_color: Color,
    pub bg_color: Color,
    pub opacity: f32,
}

impl WorldBar {
    /// Create a full [`WorldBar`] of `size` (metres) tinted with `fill_color`.
    pub fn new(size: Vec2, fill_color: Color) -> Self {
        Self {
            fill: 1.0,
            trail: 1.0,
            trail_speed: 1.6,
            size,
            min_scale_distance: 7.0,
            fill_color,
            trail_color: DEFAULT_TRAIL_COLOR,
            bg_color: DEFAULT_BG_COLOR,
            opacity: 1.0,
        }
    }

    /// Update [`Self::fill`] (clamped to `0..=1`). Upward changes snap [`Self::trail`] immediately
    /// while downward drops let [`Self::trail`] lag behind for crisp damage feedback.
    pub fn set_fill(&mut self, fill: f32) {
        self.fill = fill.clamp(0.0, 1.0);
        if self.fill > self.trail {
            self.trail = self.fill;
        }
    }

    /// Snap both fill and trail immediately (for respawns or mode switches).
    pub fn reset_fill(&mut self, fill: f32) {
        let clamped = fill.clamp(0.0, 1.0);
        self.fill = clamped;
        self.trail = clamped;
    }

    fn to_material(&self) -> WorldBarMaterial {
        let aspect = (self.size.x / self.size.y.max(1e-4)).max(1.0);
        WorldBarMaterial {
            values: Vec4::new(
                self.fill.clamp(0.0, 1.0),
                self.trail.clamp(0.0, 1.0),
                aspect,
                self.opacity.clamp(0.0, 1.0),
            ),
            fill_color: color_vec4(self.fill_color),
            trail_color: color_vec4(self.trail_color),
            bg_color: color_vec4(self.bg_color),
        }
    }
}

fn color_vec4(color: Color) -> Vec4 {
    Vec4::from_array(color.to_linear().to_f32_array())
}

/// Colour gradient for health bars: emerald (high) → amber (mid) → crimson (low).
pub fn health_bar_color(fraction: f32) -> Color {
    let f = fraction.clamp(0.0, 1.0);
    if f > 0.5 {
        Color::srgb(0.96, 0.78, 0.18).mix(&Color::srgb(0.22, 0.88, 0.38), (f - 0.5) * 2.0)
    } else {
        Color::srgb(0.94, 0.22, 0.22).mix(&Color::srgb(0.96, 0.78, 0.18), f * 2.0)
    }
}

/// Spawn a [`WorldBar`] entity that despawns automatically when leaving `phase`.
pub fn spawn_world_bar(
    commands: &mut Commands,
    mesh: &WorldBarMesh,
    materials: &mut Assets<WorldBarMaterial>,
    bar: WorldBar,
    position: Vec3,
    phase: SessionPhase,
) -> Entity {
    let material = materials.add(bar.to_material());
    let size = bar.size;
    commands
        .spawn((
            bar,
            Mesh3d(mesh.0.clone()),
            MeshMaterial3d(material),
            NotShadowCaster,
            Transform::from_translation(position).with_scale(Vec3::new(size.x, size.y, 1.0)),
            Visibility::Hidden,
            DespawnOnExit(phase),
        ))
        .id()
}

/// Registers [`WorldBarMaterial`], its shared unit quad, and billboard + trail update systems.
pub struct WorldBarPlugin;

impl Plugin for WorldBarPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(MaterialPlugin::<WorldBarMaterial>::default());
        app.add_systems(Startup, init_world_bar_mesh);
        app.add_systems(Update, sync_world_bars.run_if(unfrozen));
        app.add_systems(
            PostUpdate,
            billboard_world_bars.before(TransformSystems::Propagate),
        );
    }
}

fn init_world_bar_mesh(mut meshes: ResMut<Assets<Mesh>>, mut commands: Commands) {
    commands.insert_resource(WorldBarMesh(meshes.add(Rectangle::new(1.0, 1.0))));
}

fn sync_world_bars(
    time: Option<Res<Time>>,
    mut materials: Option<ResMut<Assets<WorldBarMaterial>>>,
    mut bars: Query<(&mut WorldBar, &MeshMaterial3d<WorldBarMaterial>)>,
) {
    let dt = time.map_or(0.0, |t| t.delta_secs());
    let Some(materials) = materials.as_deref_mut() else {
        return;
    };
    for (mut bar, handle) in &mut bars {
        if bar.trail > bar.fill && dt > 0.0 {
            bar.trail = (bar.trail - bar.trail_speed * dt).max(bar.fill);
        } else if bar.trail < bar.fill {
            bar.trail = bar.fill;
        }
        let target = bar.to_material();
        if let Some(mat) = materials.get(&handle.0)
            && mat.values.distance_squared(target.values) < 1e-8
            && mat.fill_color.distance_squared(target.fill_color) < 1e-8
            && mat.trail_color.distance_squared(target.trail_color) < 1e-8
            && mat.bg_color.distance_squared(target.bg_color) < 1e-8
        {
            continue;
        }
        if let Some(mut mat) = materials.get_mut(&handle.0) {
            *mat = target;
        }
    }
}

fn billboard_world_bars(
    cameras: Query<&GlobalTransform, With<GameplayCamera>>,
    mut bars: Query<(&WorldBar, &mut Transform)>,
) {
    let Some(camera_tf) = cameras.iter().next() else {
        return;
    };
    let (_, cam_rot, cam_pos) = camera_tf.to_scale_rotation_translation();
    for (bar, mut transform) in &mut bars {
        let distance = transform.translation.distance(cam_pos);
        let dist_scale = (distance / bar.min_scale_distance.max(0.1)).clamp(1.0, 2.6);
        transform.rotation = cam_rot;
        transform.scale = Vec3::new(bar.size.x * dist_scale, bar.size.y * dist_scale, 1.0);
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use bevy::ecs::system::RunSystemOnce;
    use bevy::prelude::*;

    use super::{
        SHADER_ASSET_PATH, WorldBar, WorldBarMaterial, WorldBarMesh, billboard_world_bars,
        health_bar_color, init_world_bar_mesh, spawn_world_bar, sync_world_bars,
    };
    use crate::camera::GameplayCamera;
    use crate::minigames::Minigame;
    use crate::minigames::gltf_models::asset_exists;
    use crate::session::SessionPhase;

    #[test]
    fn world_bar_shader_exists_and_set_fill_trails_down_but_snaps_up() {
        assert!(asset_exists(SHADER_ASSET_PATH));
        let mut bar = WorldBar::new(Vec2::new(0.8, 0.12), health_bar_color(1.0));
        bar.set_fill(0.4);
        assert!((bar.fill - 0.4).abs() < 1e-5);
        assert!((bar.trail - 1.0).abs() < 1e-5);

        bar.set_fill(0.85);
        assert!((bar.fill - 0.85).abs() < 1e-5);
        assert!((bar.trail - 1.0).abs() < 1e-5);

        bar.reset_fill(0.2);
        bar.set_fill(0.7);
        assert!((bar.trail - 0.7).abs() < 1e-5);
    }

    #[test]
    fn world_bar_decays_trail_and_billboards_toward_camera() {
        let mut world = World::new();
        world.init_resource::<Time>();
        world.init_resource::<Assets<Mesh>>();
        world.init_resource::<Assets<WorldBarMaterial>>();
        world.run_system_once(init_world_bar_mesh).unwrap();

        let cam_rot = Quat::from_euler(EulerRot::YXZ, 0.5, -0.3, 0.0);
        world.spawn((
            GameplayCamera,
            GlobalTransform::from(Transform::from_xyz(0.0, 0.0, 14.0).with_rotation(cam_rot)),
        ));

        let mut bar = WorldBar::new(Vec2::new(1.0, 0.14), Color::WHITE);
        bar.set_fill(0.25);

        let spawned = world
            .run_system_once(
                move |mut commands: Commands,
                      mesh: Res<WorldBarMesh>,
                      mut materials: ResMut<Assets<WorldBarMaterial>>| {
                    spawn_world_bar(
                        &mut commands,
                        &mesh,
                        &mut materials,
                        bar.clone(),
                        Vec3::ZERO,
                        SessionPhase::Playing(Minigame::Melee),
                    )
                },
            )
            .unwrap();

        world
            .resource_mut::<Time>()
            .advance_by(Duration::from_secs_f32(0.25));
        world.run_system_once(sync_world_bars).unwrap();
        world.run_system_once(billboard_world_bars).unwrap();

        let updated = world.get::<WorldBar>(spawned).unwrap();
        assert!(updated.trail < 1.0 && updated.trail > 0.25);

        let tf = world.get::<Transform>(spawned).unwrap();
        assert!(tf.rotation.angle_between(cam_rot) < 1e-4);
        // 14m away with min_scale_distance 7m -> 2.0x scale.
        assert!((tf.scale.x - 2.0).abs() < 1e-4, "{:?}", tf.scale);
    }
}
