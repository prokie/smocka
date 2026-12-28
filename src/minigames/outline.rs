//! Contextual inverted-hull selection outlines and depth-fail occlusion silhouettes.
//!
//! - [`MeshOutline`] attaches a front-face-culled extruded shell ([`OutlineMaterial`]) around any
//!   mesh or `.glb` hierarchy for crisp pickup, active-token, and branch highlights.
//! - [`OcclusionSilhouette`] attaches a depth-fail Fresnel silhouette
//!   ([`OcclusionSilhouetteMaterial`]) that renders strictly behind closer opaque geometry so
//!   occluded Minigolf balls and team allies stay readable through hills, ramps, and walls.

use bevy::light::NotShadowCaster;
use bevy::mesh::MeshVertexBufferLayoutRef;
use bevy::pbr::{MaterialPipeline, MaterialPipelineKey};
use bevy::prelude::*;
use bevy::render::render_resource::{
    AsBindGroup, CompareFunction, Face, RenderPipelineDescriptor, SpecializedMeshPipelineError,
};
use bevy::shader::ShaderRef;

use super::world_bar::WorldBar;

/// Path under `assets/` for the inverted-hull [`OutlineMaterial`] WESL shader.
pub const OUTLINE_SHADER_PATH: &str = "shaders/outline.wesl";
/// Path under `assets/` for the depth-fail [`OcclusionSilhouetteMaterial`] WESL shader.
pub const OCCLUSION_SHADER_PATH: &str = "shaders/occlusion_silhouette.wesl";

/// Unlit front-face-culled extruded shell material for contextual selection outlines.
#[derive(Asset, TypePath, AsBindGroup, Debug, Clone, PartialEq)]
pub struct OutlineMaterial {
    /// Linear RGBA outline tint (values above `1.0` bloom softly when glow is enabled).
    #[uniform(0)]
    pub color: Vec4,
    /// `x`: extrusion width (metres), `y`: pulse amplitude, `z`: pulse speed (rad/s), `w`: unused.
    #[uniform(1)]
    pub params: Vec4,
}

impl Material for OutlineMaterial {
    fn vertex_shader() -> ShaderRef {
        OUTLINE_SHADER_PATH.into()
    }

    fn fragment_shader() -> ShaderRef {
        OUTLINE_SHADER_PATH.into()
    }

    fn alpha_mode(&self) -> AlphaMode {
        AlphaMode::Opaque
    }

    fn specialize(
        _pipeline: &MaterialPipeline,
        descriptor: &mut RenderPipelineDescriptor,
        _layout: &MeshVertexBufferLayoutRef,
        _key: MaterialPipelineKey<Self>,
    ) -> Result<(), SpecializedMeshPipelineError> {
        descriptor.primitive.cull_mode = Some(Face::Front);
        if let Some(depth_stencil) = descriptor.depth_stencil.as_mut() {
            // In Bevy's reverse-Z depth buffer, a small negative bias nudges the shell slightly
            // away from the camera so coplanar edges never z-fight with the main mesh.
            depth_stencil.bias.constant = -2;
        }
        Ok(())
    }
}

/// Depth-fail translucent Fresnel silhouette material rendered strictly behind closer opaque
/// geometry.
#[derive(Asset, TypePath, AsBindGroup, Debug, Clone, PartialEq)]
pub struct OcclusionSilhouetteMaterial {
    /// Linear RGBA silhouette tint (alpha scales overall silhouette opacity).
    #[uniform(0)]
    pub color: Vec4,
    /// `x`: Fresnel rim boost, `y`: shimmer amplitude, `z`: shimmer speed (rad/s), `w`: unused.
    #[uniform(1)]
    pub params: Vec4,
}

impl Material for OcclusionSilhouetteMaterial {
    fn vertex_shader() -> ShaderRef {
        OCCLUSION_SHADER_PATH.into()
    }

    fn fragment_shader() -> ShaderRef {
        OCCLUSION_SHADER_PATH.into()
    }

    fn alpha_mode(&self) -> AlphaMode {
        AlphaMode::Blend
    }

    fn specialize(
        _pipeline: &MaterialPipeline,
        descriptor: &mut RenderPipelineDescriptor,
        _layout: &MeshVertexBufferLayoutRef,
        _key: MaterialPipelineKey<Self>,
    ) -> Result<(), SpecializedMeshPipelineError> {
        descriptor.primitive.cull_mode = Some(Face::Back);
        if let Some(depth_stencil) = descriptor.depth_stencil.as_mut() {
            depth_stencil.depth_write_enabled = Some(false);
            // Reverse-Z: `GreaterEqual` draws visible pixels; `Less` draws only occluded pixels.
            depth_stencil.depth_compare = Some(CompareFunction::Less);
        }
        Ok(())
    }
}

/// Attaches a pulsing or static inverted-hull outline shell to this entity's [`Mesh3d`] (and
/// optionally all descendant meshes, including asynchronously loaded `.glb` scenes).
#[derive(Component, Debug, Clone, Copy, PartialEq)]
pub struct MeshOutline {
    pub enabled: bool,
    pub color: Color,
    pub width: f32,
    pub pulse_amp: f32,
    pub pulse_speed: f32,
    pub recursive: bool,
}

impl MeshOutline {
    /// Create a static outline of `width` metres tinted with `color`.
    pub fn new(color: Color, width: f32) -> Self {
        Self {
            enabled: true,
            color,
            width,
            pulse_amp: 0.0,
            pulse_speed: 0.0,
            recursive: true,
        }
    }

    /// Create a gently pulsing contextual selection outline.
    pub fn selection(color: Color, width: f32) -> Self {
        Self {
            enabled: true,
            color,
            width,
            pulse_amp: 0.18,
            pulse_speed: 5.5,
            recursive: true,
        }
    }

    /// Set whether the outline starts enabled.
    pub fn with_enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }

    /// Restrict the outline to this entity's own [`Mesh3d`] without descending into children.
    pub fn shallow(mut self) -> Self {
        self.recursive = false;
        self
    }

    fn to_material(self) -> OutlineMaterial {
        OutlineMaterial {
            color: color_vec4(self.color),
            params: Vec4::new(self.width.max(0.0), self.pulse_amp, self.pulse_speed, 0.0),
        }
    }
}

/// Attaches a depth-fail Fresnel occlusion silhouette so this entity remains readable behind
/// hills, ramps, pillars, and arena walls.
#[derive(Component, Debug, Clone, Copy, PartialEq)]
pub struct OcclusionSilhouette {
    pub enabled: bool,
    pub color: Color,
    pub rim_boost: f32,
    pub recursive: bool,
}

impl OcclusionSilhouette {
    /// Create an enabled occlusion silhouette tinted with `color`.
    pub fn new(color: Color) -> Self {
        Self {
            enabled: true,
            color,
            rim_boost: 1.6,
            recursive: true,
        }
    }

    /// Set whether the silhouette starts enabled.
    pub fn with_enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }

    /// Restrict the silhouette to this entity's own [`Mesh3d`] without descending into children.
    pub fn shallow(mut self) -> Self {
        self.recursive = false;
        self
    }

    fn to_material(self) -> OcclusionSilhouetteMaterial {
        OcclusionSilhouetteMaterial {
            color: color_vec4(self.color),
            params: Vec4::new(self.rim_boost, 0.08, 3.4, 0.0),
        }
    }
}

fn color_vec4(color: Color) -> Vec4 {
    Vec4::from_array(color.to_linear().to_f32_array())
}

#[derive(Component)]
struct OutlineState {
    material: Handle<OutlineMaterial>,
}

#[derive(Component)]
struct OcclusionState {
    material: Handle<OcclusionSilhouetteMaterial>,
}

#[derive(Component)]
struct OutlineShell {
    owner: Entity,
}

#[derive(Component)]
struct OcclusionShell {
    owner: Entity,
}

/// Registers [`OutlineMaterial`], [`OcclusionSilhouetteMaterial`], and shell synchronization
/// systems.
pub struct OutlinePlugin;

impl Plugin for OutlinePlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            MaterialPlugin::<OutlineMaterial>::default(),
            MaterialPlugin::<OcclusionSilhouetteMaterial>::default(),
        ));
        app.add_systems(Update, (sync_outline_shells, sync_occlusion_shells));
    }
}

type OutlineTargetQuery<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        Ref<'static, MeshOutline>,
        Option<&'static OutlineState>,
    ),
>;
type EligibleMeshQuery<'w, 's> = Query<
    'w,
    's,
    &'static Mesh3d,
    (
        Without<OutlineShell>,
        Without<OcclusionShell>,
        Without<WorldBar>,
    ),
>;
type AddedEligibleMeshQuery<'w, 's> = Query<
    'w,
    's,
    (),
    (
        Added<Mesh3d>,
        Without<OutlineShell>,
        Without<OcclusionShell>,
        Without<WorldBar>,
    ),
>;

#[allow(clippy::too_many_arguments)]
fn sync_outline_shells(
    targets: OutlineTargetQuery,
    changed_targets: Query<(), Changed<MeshOutline>>,
    added_meshes: AddedEligibleMeshQuery,
    meshes: EligibleMeshQuery,
    children_q: Query<&Children>,
    mut shells: Query<(&OutlineShell, &mut Visibility)>,
    mut materials: Option<ResMut<Assets<OutlineMaterial>>>,
    mut commands: Commands,
) {
    if targets.is_empty() || (changed_targets.is_empty() && added_meshes.is_empty()) {
        return;
    }
    let Some(materials) = materials.as_deref_mut() else {
        return;
    };

    for (root, outline, state) in &targets {
        let mat_handle = if let Some(state) = state {
            if outline.is_changed() {
                if let Some(mut mat) = materials.get_mut(&state.material) {
                    *mat = outline.to_material();
                }
                let desired = if outline.enabled {
                    Visibility::Inherited
                } else {
                    Visibility::Hidden
                };
                for (shell, mut vis) in &mut shells {
                    if shell.owner == root {
                        vis.set_if_neq(desired);
                    }
                }
            }
            state.material.clone()
        } else {
            let handle = materials.add(outline.to_material());
            commands.entity(root).insert(OutlineState {
                material: handle.clone(),
            });
            handle
        };

        let shell_vis = if outline.enabled {
            Visibility::Inherited
        } else {
            Visibility::Hidden
        };
        let mut stack = vec![root];
        while let Some(entity) = stack.pop() {
            if let Ok(mesh) = meshes.get(entity) {
                let already_attached = children_q.get(entity).is_ok_and(|kids| {
                    kids.iter()
                        .any(|k| shells.get(k).is_ok_and(|(s, _)| s.owner == root))
                });
                if !already_attached {
                    commands.entity(entity).with_child((
                        OutlineShell { owner: root },
                        Mesh3d(mesh.0.clone()),
                        MeshMaterial3d(mat_handle.clone()),
                        NotShadowCaster,
                        Transform::IDENTITY,
                        shell_vis,
                    ));
                }
            }
            if outline.recursive
                && let Ok(kids) = children_q.get(entity)
            {
                stack.extend(kids.iter());
            }
        }
    }
}

type OcclusionTargetQuery<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        Ref<'static, OcclusionSilhouette>,
        Option<&'static OcclusionState>,
    ),
>;

#[allow(clippy::too_many_arguments)]
fn sync_occlusion_shells(
    targets: OcclusionTargetQuery,
    changed_targets: Query<(), Changed<OcclusionSilhouette>>,
    added_meshes: AddedEligibleMeshQuery,
    meshes: EligibleMeshQuery,
    children_q: Query<&Children>,
    mut shells: Query<(&OcclusionShell, &mut Visibility)>,
    mut materials: Option<ResMut<Assets<OcclusionSilhouetteMaterial>>>,
    mut commands: Commands,
) {
    if targets.is_empty() || (changed_targets.is_empty() && added_meshes.is_empty()) {
        return;
    }
    let Some(materials) = materials.as_deref_mut() else {
        return;
    };

    for (root, silhouette, state) in &targets {
        let mat_handle = if let Some(state) = state {
            if silhouette.is_changed() {
                if let Some(mut mat) = materials.get_mut(&state.material) {
                    *mat = silhouette.to_material();
                }
                let desired = if silhouette.enabled {
                    Visibility::Inherited
                } else {
                    Visibility::Hidden
                };
                for (shell, mut vis) in &mut shells {
                    if shell.owner == root {
                        vis.set_if_neq(desired);
                    }
                }
            }
            state.material.clone()
        } else {
            let handle = materials.add(silhouette.to_material());
            commands.entity(root).insert(OcclusionState {
                material: handle.clone(),
            });
            handle
        };

        let shell_vis = if silhouette.enabled {
            Visibility::Inherited
        } else {
            Visibility::Hidden
        };
        let mut stack = vec![root];
        while let Some(entity) = stack.pop() {
            if let Ok(mesh) = meshes.get(entity) {
                let already_attached = children_q.get(entity).is_ok_and(|kids| {
                    kids.iter()
                        .any(|k| shells.get(k).is_ok_and(|(s, _)| s.owner == root))
                });
                if !already_attached {
                    commands.entity(entity).with_child((
                        OcclusionShell { owner: root },
                        Mesh3d(mesh.0.clone()),
                        MeshMaterial3d(mat_handle.clone()),
                        NotShadowCaster,
                        Transform::IDENTITY,
                        shell_vis,
                    ));
                }
            }
            if silhouette.recursive
                && let Ok(kids) = children_q.get(entity)
            {
                stack.extend(kids.iter());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use bevy::prelude::*;

    use super::{
        MeshOutline, OcclusionShell, OcclusionSilhouette, OcclusionSilhouetteMaterial,
        OutlineMaterial, OutlineShell, OutlineState, sync_occlusion_shells, sync_outline_shells,
    };
    use crate::minigames::world_bar::WorldBar;

    fn test_app() -> App {
        let mut app = App::new();
        app.insert_resource(Assets::<Mesh>::default());
        app.insert_resource(Assets::<OutlineMaterial>::default());
        app.insert_resource(Assets::<OcclusionSilhouetteMaterial>::default());
        app.add_systems(Update, (sync_outline_shells, sync_occlusion_shells));
        app
    }

    #[test]
    fn mesh_outline_spawns_shell_and_syncs_visibility_and_material() {
        let mut app = test_app();
        let mesh = app
            .world_mut()
            .resource_mut::<Assets<Mesh>>()
            .add(Cuboid::default());
        let entity = app
            .world_mut()
            .spawn((
                Mesh3d(mesh),
                MeshOutline::selection(Color::srgb(1.0, 0.85, 0.2), 0.03),
            ))
            .id();

        app.update();
        let mut shells = app.world_mut().query::<(&OutlineShell, &Visibility)>();
        let items: Vec<_> = shells.iter(app.world()).collect();
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].0.owner, entity);
        assert_eq!(*items[0].1, Visibility::Inherited);

        {
            let mut outline = app
                .world_mut()
                .entity_mut(entity)
                .into_mut::<MeshOutline>()
                .unwrap();
            outline.enabled = false;
            outline.width = 0.05;
        }
        app.update();

        let vis = *app
            .world_mut()
            .query_filtered::<&Visibility, With<OutlineShell>>()
            .single(app.world())
            .unwrap();
        assert_eq!(vis, Visibility::Hidden);

        let mat_handle = app
            .world()
            .get::<OutlineState>(entity)
            .unwrap()
            .material
            .clone();
        let mat = app
            .world()
            .resource::<Assets<OutlineMaterial>>()
            .get(&mat_handle)
            .unwrap();
        assert!((mat.params.x - 0.05).abs() < 1e-5);
    }

    #[test]
    fn occlusion_silhouette_respects_shallow_and_recursive_modes() {
        let mut app = test_app();
        let mesh = app
            .world_mut()
            .resource_mut::<Assets<Mesh>>()
            .add(Sphere::new(0.5));

        // Shallow mode: only the root mesh gets an occlusion shell, not its child mesh.
        let shallow_root = app
            .world_mut()
            .spawn((
                Mesh3d(mesh.clone()),
                OcclusionSilhouette::new(Color::srgba(0.2, 0.8, 1.0, 0.7)).shallow(),
                children![Mesh3d(mesh.clone())],
            ))
            .id();

        // Recursive mode: both root and child meshes get shells, while a `WorldBar` child is skipped.
        let recursive_root = app
            .world_mut()
            .spawn((
                Mesh3d(mesh.clone()),
                OcclusionSilhouette::new(Color::srgba(1.0, 0.4, 0.2, 0.7)),
                children![
                    Mesh3d(mesh.clone()),
                    (Mesh3d(mesh), WorldBar::new(Vec2::ONE, Color::WHITE)),
                ],
            ))
            .id();

        app.update();
        let mut shells = app.world_mut().query::<&OcclusionShell>();
        let shallow_count = shells
            .iter(app.world())
            .filter(|s| s.owner == shallow_root)
            .count();
        let recursive_count = shells
            .iter(app.world())
            .filter(|s| s.owner == recursive_root)
            .count();
        assert_eq!(shallow_count, 1);
        assert_eq!(recursive_count, 2);
    }

    #[test]
    fn despawning_outlined_entity_cleans_up_shells_and_materials() {
        let mut app = test_app();
        let mesh = app
            .world_mut()
            .resource_mut::<Assets<Mesh>>()
            .add(Cuboid::default());
        let entity = app
            .world_mut()
            .spawn((
                Mesh3d(mesh),
                MeshOutline::new(Color::WHITE, 0.02),
                OcclusionSilhouette::new(Color::srgba(1.0, 1.0, 1.0, 0.6)),
            ))
            .id();

        app.update();
        assert_eq!(
            app.world_mut()
                .query::<&OutlineShell>()
                .iter(app.world())
                .count(),
            1
        );
        assert_eq!(
            app.world_mut()
                .query::<&OcclusionShell>()
                .iter(app.world())
                .count(),
            1
        );

        app.world_mut().entity_mut(entity).despawn();
        app.update();
        assert_eq!(
            app.world_mut()
                .query::<&OutlineShell>()
                .iter(app.world())
                .count(),
            0
        );
        assert_eq!(
            app.world_mut()
                .query::<&OcclusionShell>()
                .iter(app.world())
                .count(),
            0
        );
    }
}
