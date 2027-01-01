//! The Blender models on the slope: pines, rocks, the flags of gates, and the cabins at the finish.
//!
//! There are thousands of them, so they aren't spawned one by one as other `.glb` models are (see
//! [`gltf_models`](smocka_shared::minigames::gltf_models)): each is read once into a [`Prop`],
//! which the mountain adds to its own [`Model`]s. Those have one material and colours at their
//! corners, so of a prop's materials only the names and base colours count, darkened by the shade
//! baked into its corners. Any that are missing are built in code.

use std::collections::HashMap;

use bevy::asset::RecursiveDependencyLoadState;
use bevy::ecs::system::SystemParam;
use bevy::gltf::{Gltf, GltfMaterial, GltfMesh, GltfNode};
use bevy::prelude::*;

use smocka_shared::minigames::gltf_models::{asset_exists, is_team_color_material};
use smocka_shared::minigames::model::Model;

const PINE_GLB: &str = "minigames/skiing/pine.glb";
const ROCK_GLB: &str = "minigames/skiing/rock.glb";
const GATE_FLAG_GLB: &str = "minigames/skiing/gate_flag.glb";
const CABIN_GLB: &str = "minigames/skiing/cabin.glb";

/// How tall `pine.glb` is, and how far its lowest branches reach.
const PINE_HEIGHT: f32 = 6.2;
const PINE_RADIUS: f32 = 1.25;

/// The models on their way, from when skiing starts until the mountain is built.
#[derive(Resource)]
pub(super) struct LoadingProps {
    pine: Option<Handle<Gltf>>,
    rock: Option<Handle<Gltf>>,
    gate_flag: Option<Handle<Gltf>>,
    cabin: Option<Handle<Gltf>>,
}

/// Start loading the models, for [`PropAssets::props`] to read.
pub(super) fn load_props(assets: Res<AssetServer>, mut commands: Commands) {
    let load = |path: &'static str| asset_exists(path).then(|| assets.load::<Gltf>(path));
    commands.insert_resource(LoadingProps {
        pine: load(PINE_GLB),
        rock: load(ROCK_GLB),
        gate_flag: load(GATE_FLAG_GLB),
        cabin: load(CABIN_GLB),
    });
}

/// What's needed to read the models.
#[derive(SystemParam)]
pub(super) struct PropAssets<'w> {
    loading: Option<Res<'w, LoadingProps>>,
    server: Res<'w, AssetServer>,
    gltfs: Res<'w, Assets<Gltf>>,
    nodes: Res<'w, Assets<GltfNode>>,
    gltf_meshes: Res<'w, Assets<GltfMesh>>,
    gltf_materials: Res<'w, Assets<GltfMaterial>>,
}

impl PropAssets<'_> {
    /// The models, or `None` while any is still loading.
    pub(super) fn props(&self, meshes: &Assets<Mesh>) -> Option<Props> {
        let loading = self.loading.as_deref()?;
        let all = [
            &loading.pine,
            &loading.rock,
            &loading.gate_flag,
            &loading.cabin,
        ];
        let still_loading = |handle: &Handle<Gltf>| {
            !matches!(
                self.server.recursive_dependency_load_state(handle),
                RecursiveDependencyLoadState::Loaded | RecursiveDependencyLoadState::Failed(_)
            )
        };
        if all.into_iter().flatten().any(still_loading) {
            return None;
        }
        let read = |handle: &Option<Handle<Gltf>>| self.read(handle.as_ref()?, meshes);
        Some(Props {
            pine: read(&loading.pine),
            rock: read(&loading.rock),
            gate_flag: read(&loading.gate_flag),
            cabin: read(&loading.cabin),
        })
    }

    /// Everything in a `.glb`, or `None` if it couldn't be loaded or has nothing in it.
    fn read(&self, handle: &Handle<Gltf>, meshes: &Assets<Mesh>) -> Option<Prop> {
        let Some(gltf) = self.gltfs.get(handle) else {
            warn!(
                "Couldn't load {:?}: drawing it without its model",
                handle.path()
            );
            return None;
        };
        let names: HashMap<AssetId<GltfMaterial>, &str> = gltf
            .named_materials
            .iter()
            .map(|(name, material)| (material.id(), &**name))
            .collect();
        let children: Vec<AssetId<GltfNode>> = gltf
            .nodes
            .iter()
            .filter_map(|node| self.nodes.get(node))
            .flat_map(|node| node.children.iter().map(Handle::id))
            .collect();
        let mut to_read: Vec<(&Handle<GltfNode>, Transform)> = gltf
            .nodes
            .iter()
            .filter(|node| !children.contains(&node.id()))
            .map(|node| (node, Transform::IDENTITY))
            .collect();
        let mut prop = Prop::default();
        while let Some((node, parent)) = to_read.pop() {
            let Some(node) = self.nodes.get(node) else {
                continue;
            };
            let at = parent * node.transform;
            to_read.extend(node.children.iter().map(|child| (child, at)));
            let mesh = node.mesh.as_ref().and_then(|m| self.gltf_meshes.get(m));
            for primitive in mesh.iter().flat_map(|mesh| &mesh.primitives) {
                let Some(mesh) = meshes.get(&primitive.mesh) else {
                    continue;
                };
                let material = primitive.material.as_ref();
                let color = material
                    .and_then(|material| self.gltf_materials.get(material))
                    .map_or(LinearRgba::WHITE, |material| material.base_color.into());
                let name = material.and_then(|material| names.get(&material.id()));
                prop.part(name.copied().unwrap_or_default(), color).add(
                    mesh.clone(),
                    LinearRgba::WHITE,
                    at,
                );
            }
        }
        (!prop.parts.is_empty()).then_some(prop)
    }
}

/// The models that could be loaded. What's missing is built in code instead.
#[derive(Default)]
pub(super) struct Props {
    pub(super) pine: Option<Prop>,
    pub(super) rock: Option<Prop>,
    pub(super) gate_flag: Option<Prop>,
    pub(super) cabin: Option<Prop>,
}

/// A Blender model, to add to any number of [`Model`]s.
#[derive(Default)]
pub(super) struct Prop {
    parts: Vec<Part>,
}

/// Everything in a [`Prop`] with the same material. The shape is white, apart from its shade.
struct Part {
    material: String,
    color: LinearRgba,
    shape: Model,
}

impl Prop {
    /// The shapes with the material called `name`, to add more to.
    fn part(&mut self, name: &str, color: LinearRgba) -> &mut Model {
        let index = self.parts.iter().position(|part| part.material == name);
        let index = index.unwrap_or_else(|| {
            self.parts.push(Part {
                material: name.to_owned(),
                color,
                shape: Model::default(),
            });
            self.parts.len() - 1
        });
        &mut self.parts[index].shape
    }

    /// Add it to `model`, moved to `at`, each part in the colour `paint` gives for the name and
    /// colour of its material. Without one, that part is left out.
    pub(super) fn add_to(
        &self,
        model: &mut Model,
        at: Transform,
        paint: impl Fn(&str, LinearRgba) -> Option<LinearRgba>,
    ) {
        for part in &self.parts {
            if let Some(color) = paint(&part.material, part.color) {
                model.add_model(&part.shape, color, at);
            }
        }
    }
}

/// Whether a material is a lamp or a lit window, which glows.
pub(super) fn is_lamplight(material: &str) -> bool {
    material == "Lamplight"
}

/// Paints a prop's `TeamColor` parts in `color`, and leaves the others as they are.
pub(super) fn in_color(color: Color) -> impl Fn(&str, LinearRgba) -> Option<LinearRgba> {
    move |material, own| {
        Some(if is_team_color_material(material) {
            color.into()
        } else {
            own
        })
    }
}

/// Where to put `pine.glb` for a tree this tall and wide.
pub(super) fn pine_at(place: Vec3, turned: Quat, height: f32, width: f32) -> Transform {
    let across = width / PINE_RADIUS;
    Transform {
        translation: place,
        rotation: turned,
        scale: Vec3::new(across, height / PINE_HEIGHT, across),
    }
}

#[cfg(test)]
pub(super) mod tests {
    use std::time::{Duration, Instant};

    use bevy::asset::AssetPlugin;
    use bevy::ecs::system::RunSystemOnce;
    use bevy::gltf::GltfPlugin;
    use bevy::image::ImagePlugin;
    use bevy::mesh::{MeshPlugin, VertexAttributeValues};
    use bevy::prelude::*;
    use bevy::world_serialization::WorldSerializationPlugin;

    use super::{PINE_HEIGHT, PINE_RADIUS, Prop, PropAssets, Props, load_props};
    use smocka_shared::minigames::model::Model;

    /// The models in `assets/`, loaded as the game does.
    pub(in super::super) fn load_real_props() -> Props {
        let mut app = App::new();
        app.add_plugins((
            MinimalPlugins,
            AssetPlugin::default(),
            ImagePlugin::default(),
            MeshPlugin,
            WorldSerializationPlugin,
            GltfPlugin::default(),
        ));
        app.finish();
        app.cleanup();
        app.world_mut().run_system_once(load_props).unwrap();
        let deadline = Instant::now() + Duration::from_secs(20);
        loop {
            app.update();
            let props = app
                .world_mut()
                .run_system_once(|assets: PropAssets, meshes: Res<Assets<Mesh>>| {
                    assets.props(&meshes)
                })
                .unwrap();
            if let Some(props) = props {
                return props;
            }
            assert!(Instant::now() < deadline, "the props never loaded");
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    /// The corners of `prop` as made in Blender: the lowest and the highest on each axis.
    fn size(prop: &Prop) -> (Vec3, Vec3) {
        let mut model = Model::default();
        prop.add_to(&mut model, Transform::IDENTITY, |_, color| Some(color));
        let start = (Vec3::MAX, Vec3::MIN);
        model.positions.iter().fold(start, |(low, high), corner| {
            (low.min(*corner), high.max(*corner))
        })
    }

    #[test]
    fn the_models_are_as_big_as_what_they_stand_for() {
        let props = load_real_props();
        let (low, high) = size(props.pine.as_ref().expect("pine.glb"));
        assert!((high.y - PINE_HEIGHT).abs() < 0.1, "{high}");
        assert!(low.y < 0.0, "its trunk goes into the snow");
        assert!((high.x - PINE_RADIUS).abs() < 0.15, "{high}");

        // Stretched by an obstacle's radius and height, which skiers hit.
        let (low, high) = size(props.rock.as_ref().expect("rock.glb"));
        assert!((0.9..1.15).contains(&high.y), "{high}");
        for reach in [-low.x, high.x, -low.z, high.z] {
            assert!((0.8..1.3).contains(&reach), "{low} {high}");
        }

        let (low, high) = size(props.gate_flag.as_ref().expect("gate_flag.glb"));
        assert!((high.x + low.x).abs() < 0.05 && high.x < 0.75);
        assert!(low.y < -0.3, "its poles go into the snow");

        // The door is on the right.
        let (low, high) = size(props.cabin.as_ref().expect("cabin.glb"));
        assert!(high.x > -low.x, "{low} {high}");
    }

    #[test]
    fn the_shade_baked_into_the_models_is_kept() {
        let props = load_real_props();
        let mut model = Model::default();
        let red = LinearRgba::rgb(0.8, 0.0, 0.0);
        let pine = props.pine.as_ref().unwrap();
        pine.add_to(&mut model, Transform::IDENTITY, |_, _| Some(red));
        let mesh = model.build();
        let Some(VertexAttributeValues::Float32x4(colors)) = mesh.attribute(Mesh::ATTRIBUTE_COLOR)
        else {
            panic!("the model has no colours");
        };
        let reds = colors.iter().map(|color| color[0]);
        let (darkest, lightest) = reds.fold((f32::MAX, f32::MIN), |(low, high), red| {
            (low.min(red), high.max(red))
        });
        assert!(
            darkest < 0.6 && lightest > 0.75,
            "from {darkest} to {lightest}"
        );
        assert!(colors.iter().all(|color| color[1] == 0.0));
    }

    #[test]
    fn the_materials_that_are_recoloured_are_there() {
        let props = load_real_props();
        let has = |prop: &Option<Prop>, name: &str| {
            let parts = &prop.as_ref().unwrap().parts;
            assert!(parts.iter().any(|part| part.material == name), "{name}");
        };
        has(&props.pine, "Foliage");
        has(&props.rock, "Rock");
        has(&props.gate_flag, "TeamColor");
        has(&props.cabin, "Lamplight");
    }
}
