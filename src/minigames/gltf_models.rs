//! Blender `.glb` model loading with runtime fallback to procedural [`Model`](super::model::Model)
//! meshes and automatic `TeamColor` material tinting.
//!
//! Any `.glb` placed under `assets/` is loaded from disk in dev builds (with hot-reload via
//! `bevy/file_watcher`) and automatically embedded into single-file release builds by `build.rs`.
//! At runtime, if a `.glb` file is absent, callers fall back to their procedural mesh so the game
//! always runs cleanly. In this repository, every referenced model is shipped under
//! `assets/minigames/`, and `every_glb_asset_exists_and_is_referenced` verifies that code
//! references and shipped files stay in sync.
//!
//! # Blender export conventions
//! - Export format: **glTF Binary (`.glb`)**, `+Y Up`.
//! - Any material named `TeamColor` (or `TeamColor.001`, etc., case-insensitive) has its
//!   `base_color` replaced with the owning fighter's player or team colour when the scene spawns.

use bevy::asset::io::file::FileAssetReader;
use bevy::gltf::GltfMaterialName;
use bevy::light::NotShadowCaster;
use bevy::prelude::*;
use bevy::world_serialization::{WorldAsset, WorldAssetRoot, WorldInstanceReady};

/// Optional PBR surface finish applied to spawned `.glb` materials by [`TeamColorTint`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MaterialFinish {
    /// Leave the `.glb` material's roughness, metallic, and clearcoat values untouched.
    #[default]
    Default,
    /// Glossy clearcoat paint finish on `TeamColor` surfaces (cars, paint guns, skis).
    GlossyPaint,
    /// Polished metallic sheen on `TeamColor` and metallic surfaces (armor, blades, iron cannons).
    PolishedMetal,
    /// Subtle satin clearcoat on `TeamColor` surfaces (belts, painted gear).
    Satin,
}

/// Marker placed alongside [`WorldAssetRoot`] so [`GltfModelsPlugin`] tints any `TeamColor`
/// materials, optionally disables shadow casting, optionally applies a `depth_bias`, and
/// optionally applies a [`MaterialFinish`] once the `.glb` finishes spawning.
#[derive(Component, Clone, Copy, Debug)]
pub struct TeamColorTint {
    pub color: Color,
    pub no_shadow: bool,
    pub depth_bias: f32,
    pub finish: MaterialFinish,
}

impl TeamColorTint {
    /// For a model without a `TeamColor`, or with one that's to be left white.
    pub const NONE: Self = Self::new(Color::WHITE);

    /// Standard team-colour tint with shadows enabled and no depth bias.
    pub const fn new(color: Color) -> Self {
        Self {
            color,
            no_shadow: false,
            depth_bias: 0.0,
            finish: MaterialFinish::Default,
        }
    }

    /// The same without shadows: for what has its own drawn on the floor.
    pub const fn without_shadow(self) -> Self {
        Self {
            no_shadow: true,
            ..self
        }
    }

    /// Apply a PBR [`MaterialFinish`] to matching materials when the `.glb` spawns.
    pub const fn with_finish(self, finish: MaterialFinish) -> Self {
        Self { finish, ..self }
    }
}

/// Installs the [`WorldInstanceReady`] observer that applies [`TeamColorTint`] to spawned `.glb`
/// scenes.
pub struct GltfModelsPlugin;

impl Plugin for GltfModelsPlugin {
    fn build(&self, app: &mut App) {
        app.add_observer(apply_team_color_on_ready);
    }
}

/// Whether `relative_path` (forward-slash path under `assets/`) exists either in the embedded
/// release asset table or on disk, in the same `assets/` folder Bevy loads from: next to
/// `Cargo.toml` with `cargo run`, or in `BEVY_ASSET_ROOT`, which `tools/dev.sh` sets.
pub fn asset_exists(relative_path: &str) -> bool {
    #[cfg(not(feature = "dev"))]
    if crate::embedded_assets::get(relative_path).is_some() {
        return true;
    }
    FileAssetReader::get_base_path()
        .join("assets")
        .join(relative_path)
        .is_file()
}

/// Load scene 0 of a `.glb` at `relative_path` under `assets/`, returning `None` if the file
/// does not exist so callers can fall back to procedural meshes.
pub fn load_glb_scene(assets: &AssetServer, relative_path: &str) -> Option<Handle<WorldAsset>> {
    if !asset_exists(relative_path) {
        return None;
    }
    Some(assets.load(GltfAssetLabel::Scene(0).from_asset(relative_path.to_owned())))
}

/// Whether a glTF material name should be tinted with the owning player or team colour.
pub fn is_team_color_material(name: &str) -> bool {
    name.eq_ignore_ascii_case("TeamColor")
        || name
            .get(..10)
            .is_some_and(|prefix| prefix.eq_ignore_ascii_case("teamcolor."))
}

/// Swap `entity` to a `.glb` scene if one exists at `glb_path`, or fall back to `fallback_mesh`
/// with `fallback_material`. Clears stale components and scene children from the opposite mode.
#[allow(clippy::too_many_arguments)]
pub fn attach_glb_or_mesh(
    commands: &mut Commands,
    assets: &AssetServer,
    entity: Entity,
    glb_path: &str,
    tint: TeamColorTint,
    fallback_mesh: impl FnOnce() -> Handle<Mesh>,
    fallback_material: Handle<StandardMaterial>,
) {
    let mut cmd = commands.entity(entity);
    cmd.despawn_children();
    if let Some(scene) = load_glb_scene(assets, glb_path) {
        cmd.remove::<(Mesh3d, MeshMaterial3d<StandardMaterial>)>();
        cmd.insert((WorldAssetRoot(scene), tint));
    } else {
        cmd.remove::<(WorldAssetRoot, TeamColorTint)>();
        cmd.insert((Mesh3d(fallback_mesh()), MeshMaterial3d(fallback_material)));
    }
}

/// Remove any `.glb` scene or procedural mesh attached to `entity` (and despawn scene children).
pub fn clear_model(commands: &mut Commands, entity: Entity) {
    let mut cmd = commands.entity(entity);
    cmd.despawn_children();
    cmd.remove::<(
        WorldAssetRoot,
        TeamColorTint,
        Mesh3d,
        MeshMaterial3d<StandardMaterial>,
    )>();
}

type TintMeshQuery<'w, 's> = Query<
    'w,
    's,
    (
        Option<&'static GltfMaterialName>,
        Option<&'static MeshMaterial3d<StandardMaterial>>,
    ),
    With<Mesh3d>,
>;

fn apply_team_color_on_ready(
    trigger: On<WorldInstanceReady>,
    tints: Query<&TeamColorTint>,
    children: Query<&Children>,
    mesh_entities: TintMeshQuery,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut commands: Commands,
) {
    let Ok(&tint) = tints.get(trigger.entity) else {
        return;
    };
    apply_team_color(
        trigger.entity,
        tint,
        &children,
        &mesh_entities,
        &mut materials,
        &mut commands,
    );
}

fn apply_team_color(
    root: Entity,
    tint: TeamColorTint,
    children: &Query<&Children>,
    mesh_entities: &TintMeshQuery,
    materials: &mut Assets<StandardMaterial>,
    commands: &mut Commands,
) {
    let mut stack = vec![root];
    while let Some(entity) = stack.pop() {
        if let Ok((mat_name, mat_handle)) = mesh_entities.get(entity) {
            if tint.no_shadow {
                commands.entity(entity).insert(NotShadowCaster);
            }
            let should_tint = mat_name.is_some_and(|name| is_team_color_material(&name.0));
            let needs_bias = tint.depth_bias != 0.0;
            let needs_finish = match tint.finish {
                MaterialFinish::Default => false,
                MaterialFinish::GlossyPaint | MaterialFinish::Satin => should_tint,
                MaterialFinish::PolishedMetal => true,
            };
            if (should_tint || needs_bias || needs_finish) && mat_handle.is_some() {
                let mut mat = mat_handle
                    .and_then(|h| materials.get(&h.0))
                    .cloned()
                    .unwrap_or_default();
                let mut changed = should_tint || needs_bias;
                if should_tint {
                    mat.base_color = tint.color;
                }
                if needs_bias {
                    mat.depth_bias = tint.depth_bias;
                }
                match tint.finish {
                    MaterialFinish::GlossyPaint if should_tint => {
                        mat.clearcoat = 0.75;
                        mat.clearcoat_perceptual_roughness = 0.14;
                        mat.perceptual_roughness = mat.perceptual_roughness.min(0.34);
                        changed = true;
                    }
                    MaterialFinish::Satin if should_tint => {
                        mat.clearcoat = 0.32;
                        mat.clearcoat_perceptual_roughness = 0.26;
                        changed = true;
                    }
                    MaterialFinish::PolishedMetal
                        if !mat.unlit && (should_tint || mat.metallic >= 0.2) =>
                    {
                        mat.metallic = mat.metallic.max(0.65);
                        mat.perceptual_roughness = mat.perceptual_roughness.min(0.32);
                        mat.clearcoat = mat.clearcoat.max(0.25);
                        changed = true;
                    }
                    _ => {}
                }
                if changed {
                    let tinted = materials.add(mat);
                    commands.entity(entity).insert(MeshMaterial3d(tinted));
                }
            }
        }
        if let Ok(kids) = children.get(entity) {
            stack.extend(kids.iter());
        }
    }
}

#[cfg(test)]
mod tests {
    use bevy::ecs::system::RunSystemOnce;
    use bevy::gltf::GltfMaterialName;
    use bevy::light::NotShadowCaster;
    use bevy::prelude::*;

    use super::{
        MaterialFinish, TeamColorTint, TintMeshQuery, apply_team_color, asset_exists,
        is_team_color_material,
    };

    #[test]
    fn asset_exists_finds_real_assets_and_rejects_missing_glbs() {
        assert!(asset_exists("menu/background.png"));
        assert!(!asset_exists("minigames/melee/does_not_exist.glb"));
    }

    #[test]
    fn is_team_color_material_matches_base_and_blender_suffixes() {
        assert!(is_team_color_material("TeamColor"));
        assert!(is_team_color_material("teamcolor"));
        assert!(is_team_color_material("TeamColor.001"));
        assert!(is_team_color_material("teamcolor.cloth"));
        assert!(!is_team_color_material("Steel"));
        assert!(!is_team_color_material("TeamColorTrim"));
    }

    #[test]
    fn apply_team_color_tints_only_team_color_meshes_and_sets_no_shadow() {
        let mut world = World::new();
        let mut materials = Assets::<StandardMaterial>::default();
        let team_mat = materials.add(StandardMaterial::from_color(Color::WHITE));
        let steel_mat = materials.add(StandardMaterial::from_color(Color::srgb(0.7, 0.7, 0.75)));
        world.insert_resource(materials);

        let team_color = Color::srgb(0.2, 0.5, 1.0);
        let root = world
            .spawn(TeamColorTint {
                color: team_color,
                no_shadow: true,
                depth_bias: 123.0,
                finish: MaterialFinish::GlossyPaint,
            })
            .id();
        let team_child = world
            .spawn((
                Mesh3d::default(),
                GltfMaterialName("TeamColor".into()),
                MeshMaterial3d(team_mat.clone()),
            ))
            .id();
        let steel_child = world
            .spawn((
                Mesh3d::default(),
                GltfMaterialName("Steel".into()),
                MeshMaterial3d(steel_mat),
            ))
            .id();
        world
            .entity_mut(root)
            .add_children(&[team_child, steel_child]);

        let tint = *world.get::<TeamColorTint>(root).unwrap();
        world
            .run_system_once(
                move |children: Query<&Children>,
                      mesh_entities: TintMeshQuery,
                      mut materials: ResMut<Assets<StandardMaterial>>,
                      mut commands: Commands| {
                    apply_team_color(
                        root,
                        tint,
                        &children,
                        &mesh_entities,
                        &mut materials,
                        &mut commands,
                    );
                },
            )
            .unwrap();

        assert!(world.get::<NotShadowCaster>(team_child).is_some());
        assert!(world.get::<NotShadowCaster>(steel_child).is_some());

        let new_team_handle = &world
            .get::<MeshMaterial3d<StandardMaterial>>(team_child)
            .unwrap()
            .0;
        let mats = world.resource::<Assets<StandardMaterial>>();
        let new_team_mat = mats.get(new_team_handle).unwrap();
        assert_eq!(new_team_mat.base_color, team_color);
        assert_eq!(new_team_mat.depth_bias, 123.0);
        assert!(new_team_mat.clearcoat >= 0.70);
        assert!(new_team_mat.perceptual_roughness <= 0.35);
        assert_ne!(new_team_handle, &team_mat);

        // Steel child keeps its original colour and receives depth_bias, without GlossyPaint.
        let steel_handle = &world
            .get::<MeshMaterial3d<StandardMaterial>>(steel_child)
            .unwrap()
            .0;
        let new_steel_mat = mats.get(steel_handle).unwrap();
        assert_eq!(new_steel_mat.base_color, Color::srgb(0.7, 0.7, 0.75));
        assert_eq!(new_steel_mat.depth_bias, 123.0);
        assert!(new_steel_mat.clearcoat < 0.01);

        let plain = TeamColorTint::new(team_color);
        assert!(!plain.no_shadow);
        assert_eq!(plain.depth_bias, 0.0);
        assert_eq!(plain.finish, MaterialFinish::Default);
    }

    #[test]
    fn every_glb_asset_exists_and_is_referenced() {
        use std::collections::BTreeSet;
        use std::fs;
        use std::path::{Path, PathBuf};

        fn collect_rs_files(dir: &Path, out: &mut Vec<PathBuf>) {
            for entry in fs::read_dir(dir).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    collect_rs_files(&path, out);
                } else if path.extension().is_some_and(|e| e == "rs") {
                    out.push(path);
                }
            }
        }

        fn collect_glb_files(dir: &Path, root: &Path, out: &mut BTreeSet<String>) {
            for entry in fs::read_dir(dir).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    collect_glb_files(&path, root, out);
                } else if path.extension().is_some_and(|e| e == "glb") {
                    let rel = path
                        .strip_prefix(root)
                        .unwrap()
                        .to_string_lossy()
                        .replace('\\', "/");
                    out.insert(rel);
                }
            }
        }

        let manifest = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        let assets_root = manifest.join("assets");

        let mut rs_files = Vec::new();
        collect_rs_files(&manifest.join("src"), &mut rs_files);
        let mut referenced = BTreeSet::new();
        for file in rs_files {
            let text = fs::read_to_string(&file).unwrap();
            let mut rest = text.as_str();
            while let Some(start) = rest.find("\"minigames/") {
                let after = &rest[start + 1..];
                if let Some(end) = after.find('"') {
                    let lit = &after[..end];
                    if Path::new(lit)
                        .extension()
                        .is_some_and(|ext| ext.eq_ignore_ascii_case("glb"))
                        && lit != "minigames/melee/does_not_exist.glb"
                    {
                        referenced.insert(lit.to_owned());
                    }
                    rest = &after[end + 1..];
                } else {
                    break;
                }
            }
        }

        let mut on_disk = BTreeSet::new();
        collect_glb_files(&assets_root.join("minigames"), &assets_root, &mut on_disk);

        assert!(!referenced.is_empty(), "expected referenced .glb assets");
        assert!(!on_disk.is_empty(), "expected .glb files on disk");

        for rel in &referenced {
            let full = assets_root.join(rel);
            assert!(
                full.is_file(),
                "referenced .glb missing from assets/: {rel}"
            );
            let bytes = fs::read(&full).unwrap();
            assert!(
                bytes.len() >= 4 && &bytes[..4] == b"glTF",
                "invalid glTF binary header in {rel}"
            );
        }

        let orphaned: Vec<_> = on_disk.difference(&referenced).cloned().collect();
        assert!(
            orphaned.is_empty(),
            "orphaned .glb files under assets/minigames/: {orphaned:?}"
        );
    }
}
