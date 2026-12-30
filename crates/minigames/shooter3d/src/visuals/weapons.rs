//! The weapons players fight over: the pads they turn up on, each with its weapon floating in a
//! beam of light that shows over cover, and which weapon everyone has in hand.
//!
//! What a weapon looks like on a gun is in [`gun`](super::gun).

use bevy::ecs::system::SystemParam;
use bevy::light::NotShadowCaster;
use bevy::mesh::VertexAttributeValues;
use bevy::prelude::*;
use bevy::world_serialization::WorldAssetRoot;
use lightyear::prelude::{DisableReplicateHierarchy, LocalTimeline, PeerId, Tick};

use super::characters::{CharacterLook, prepare_characters};
use crate::PHASE;
use crate::body::Shooter;
use crate::config::WEAPON_PAD_RADIUS;
use crate::pickups::{HeldWeapon, Stock, WeaponPad};
use crate::spectate::Viewpoint;
use smocka_shared::minigames::gltf_models::{TeamColorTint, load_glb_scene};
use smocka_shared::minigames::lighting::brighter;
use smocka_shared::minigames::model::Model;
use smocka_shootout::pickups::BuffKind;

/// How bright weapons are, as a multiple of their colour. Enough to glow.
const WEAPON_GLOW: f32 = 3.8;

/// Optional Blender `.glb` override for the pads weapons float over.
const WEAPON_PAD_GLB: &str = "minigames/shooter3d/weapon_pad.glb";

const PAD_METAL: Color = Color::srgb(0.16, 0.18, 0.23);
const PAD_RIM: Color = Color::srgb(0.45, 0.49, 0.56);
/// How thick a pad is (metres): thin enough to look right under the feet standing on it.
const PAD_HEIGHT: f32 = 0.05;
/// The ring around a pad with a weapon, and the disc inside it that grows until the next one comes
/// (metres).
const RING: (f32, f32) = (0.50, 0.60);
const FILLING_RADIUS: f32 = 0.46;
/// The disc's colour. Which weapon comes next isn't known yet.
const FILLING: Color = Color::srgba(1.0, 1.0, 1.0, 0.55);

/// The light over a pad with a weapon: how wide and high (metres), and how strong at the bottom. It
/// fades out towards the top.
const BEAM_RADIUS: f32 = 0.48;
const BEAM_HEIGHT: f32 = 4.0;
/// Kept thin enough that nobody can hide behind the beam.
const BEAM_STRENGTH: f32 = 0.22;

/// Weapons on pads: how high (metres), how big compared to the one in front of the camera, how fast
/// they turn (radians per second), and how far and fast they bob.
const FLOAT_HEIGHT: f32 = 1.0;
const FLOAT_SCALE: f32 = 1.7;
const TURN_SPEED: f32 = 1.4;
const BOB: f32 = 0.06;
const BOB_SPEED: f32 = 2.4;

/// The colour that stands for `weapon`, on pads, guns and in the HUD. Neither is the light blue of
/// spawn shields.
pub(super) const fn weapon_color(weapon: BuffKind) -> Color {
    match weapon {
        BuffKind::Spread => Color::srgb(1.0, 0.66, 0.15),
        BuffKind::RapidFire => Color::srgb(1.0, 0.30, 0.85),
    }
}

/// [`weapon_color`], bright enough to glow.
pub(super) fn glowing_weapon(weapon: BuffKind) -> Color {
    brighter(weapon_color(weapon), WEAPON_GLOW)
}

/// Which weapon each player has in hand.
#[derive(SystemParam)]
pub(super) struct WeaponsInHand<'w, 's> {
    timeline: Res<'w, LocalTimeline>,
    viewpoint: Viewpoint<'w, 's>,
    players: Query<'w, 's, (&'static Shooter, &'static HeldWeapon)>,
}

impl WeaponsInHand<'_, '_> {
    /// The weapon from a pad that `player` has, and until which tick. `None` for `player` means the
    /// one whose eyes this peer sees through.
    pub(super) fn of(&self, player: Option<PeerId>) -> Option<(BuffKind, Tick)> {
        let player = player.or_else(|| self.viewpoint.player())?;
        let (_, held) = self
            .players
            .iter()
            .find(|(shooter, _)| shooter.owner == player)?;
        let weapon = held.0?;
        let kind = weapon.on(self.timeline.tick())?;
        Some((kind, weapon.until))
    }
}

/// Draws weapon pads.
pub(super) struct WeaponPadsPlugin;

impl Plugin for WeaponPadsPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(OnEnter(PHASE), prepare_pads.after(prepare_characters));
        app.add_systems(OnExit(PHASE), |mut commands: Commands| {
            commands.remove_resource::<PadLook>();
        });
        app.add_systems(
            Update,
            (attach_pads, show_stock, float_weapons)
                .chain()
                .run_if(in_state(PHASE)),
        );
    }
}

/// What pads are made of. Only there during a round.
#[derive(Resource)]
struct PadLook {
    pad: Handle<Mesh>,
    ring: Handle<Mesh>,
    filling: Handle<Mesh>,
    beam: Handle<Mesh>,
    filling_material: Handle<StandardMaterial>,
    /// In the order of [`BuffKind::ALL`].
    ring_materials: [Handle<StandardMaterial>; BuffKind::ALL.len()],
    beam_materials: [Handle<StandardMaterial>; BuffKind::ALL.len()],
}

fn prepare_pads(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
) {
    let mut pad = Model::default();
    let disc = |radius: f32, height: f32| Cylinder::new(radius, height).mesh().resolution(48);
    let on_ground = |height: f32| Transform::from_xyz(0.0, height / 2.0, 0.0);
    let rim = PAD_HEIGHT * 0.6;
    pad.add(disc(WEAPON_PAD_RADIUS, rim), PAD_RIM, on_ground(rim));
    pad.add(
        disc(WEAPON_PAD_RADIUS - 0.05, PAD_HEIGHT),
        PAD_METAL,
        on_ground(PAD_HEIGHT),
    );
    let unlit = |color: Color, alpha_mode: AlphaMode| StandardMaterial {
        base_color: color,
        unlit: true,
        alpha_mode,
        cull_mode: None,
        ..default()
    };
    commands.insert_resource(PadLook {
        pad: meshes.add(pad.build()),
        ring: meshes.add(Annulus::new(RING.0, RING.1).mesh().resolution(48)),
        filling: meshes.add(Circle::new(FILLING_RADIUS).mesh().resolution(48)),
        beam: meshes.add(beam_mesh()),
        filling_material: materials.add(unlit(FILLING, AlphaMode::Blend)),
        ring_materials: BuffKind::ALL
            .map(|weapon| materials.add(unlit(glowing_weapon(weapon), AlphaMode::Opaque))),
        beam_materials: BuffKind::ALL
            .map(|weapon| materials.add(unlit(weapon_color(weapon), AlphaMode::Add))),
    });
}

/// A tube of light standing on the ground, fading out towards the top.
fn beam_mesh() -> Mesh {
    let mut beam = Cylinder::new(BEAM_RADIUS, BEAM_HEIGHT)
        .mesh()
        .resolution(48)
        .without_caps()
        .build()
        .translated_by(Vec3::Y * (BEAM_HEIGHT / 2.0));
    let fading = beam
        .attribute(Mesh::ATTRIBUTE_POSITION)
        .and_then(VertexAttributeValues::as_float3)
        .map(|corners| {
            corners
                .iter()
                .map(|corner| {
                    let left = 1.0 - corner[1] / BEAM_HEIGHT;
                    [1.0, 1.0, 1.0, BEAM_STRENGTH * left.clamp(0.0, 1.0)]
                })
                .collect::<Vec<[f32; 4]>>()
        });
    if let Some(fading) = fading {
        beam.insert_attribute(Mesh::ATTRIBUTE_COLOR, fading);
    }
    beam
}

/// A part of a pad that's only there some of the time.
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
enum PadPart {
    /// Everything there is while it has this weapon.
    Weapon(BuffKind),
    /// The disc that grows until the next weapon comes.
    Filling,
}

/// A weapon floating over a pad.
#[derive(Component)]
struct FloatingWeapon;

/// A [`WeaponPad`] that has been given its looks.
#[derive(Component)]
struct PadVisual;

/// Give every new [`WeaponPad`] its looks. Nothing on it is replicated: every peer has its own.
fn attach_pads(
    mut commands: Commands,
    assets: Option<Res<AssetServer>>,
    look: Res<PadLook>,
    character_look: Res<CharacterLook>,
    pads: Query<(Entity, &WeaponPad), Without<PadVisual>>,
) {
    let model = assets
        .as_deref()
        .and_then(|assets| load_glb_scene(assets, WEAPON_PAD_GLB));
    let flat = Quat::from_rotation_x(-std::f32::consts::FRAC_PI_2);
    // Just off the pad, to not flicker.
    let on_top = Transform::from_xyz(0.0, PAD_HEIGHT + 0.005, 0.0).with_rotation(flat);
    for (entity, pad) in &pads {
        commands
            .entity(entity)
            .insert((
                PadVisual,
                Transform::from_translation(pad.position),
                Visibility::default(),
            ))
            .with_children(|parts| {
                let mut pad = parts.spawn((Transform::default(), DisableReplicateHierarchy));
                match &model {
                    Some(scene) => pad.insert((
                        WorldAssetRoot(scene.clone()),
                        TeamColorTint::NONE.without_shadow(),
                    )),
                    None => pad.insert((
                        Mesh3d(look.pad.clone()),
                        MeshMaterial3d(character_look.skin.clone()),
                    )),
                };
                parts.spawn((
                    PadPart::Filling,
                    Mesh3d(look.filling.clone()),
                    MeshMaterial3d(look.filling_material.clone()),
                    on_top,
                    Visibility::Hidden,
                    NotShadowCaster,
                    DisableReplicateHierarchy,
                ));
                for weapon in BuffKind::ALL {
                    parts
                        .spawn((
                            PadPart::Weapon(weapon),
                            Transform::default(),
                            Visibility::Hidden,
                            DisableReplicateHierarchy,
                        ))
                        .with_children(|stock| {
                            spawn_stock(stock, weapon, &look, &character_look, on_top);
                        });
                }
            });
    }
}

/// Everything on a pad with `weapon`: a ring lit up `on_top` of it, the light over it, and the
/// weapon itself, with an outline as bright as the ring.
fn spawn_stock(
    stock: &mut ChildSpawnerCommands,
    weapon: BuffKind,
    look: &PadLook,
    character_look: &CharacterLook,
    on_top: Transform,
) {
    let line = character_look.weapon_line(weapon);
    stock.spawn((
        Mesh3d(look.ring.clone()),
        MeshMaterial3d(look.ring_materials[weapon as usize].clone()),
        on_top,
        NotShadowCaster,
    ));
    stock.spawn((
        Mesh3d(look.beam.clone()),
        MeshMaterial3d(look.beam_materials[weapon as usize].clone()),
        NotShadowCaster,
    ));
    stock
        .spawn((FloatingWeapon, floating(0.0), Visibility::default()))
        .with_children(|gun| {
            for part in [&character_look.pad_gun, character_look.weapon_parts(weapon)] {
                gun.spawn((
                    Mesh3d(part.mesh.clone()),
                    MeshMaterial3d(character_look.skin.clone()),
                ));
                gun.spawn((
                    Mesh3d(part.outline.clone()),
                    MeshMaterial3d(line.clone()),
                    NotShadowCaster,
                ));
            }
        });
}

/// Show the weapon on each pad, or how far along the next one is.
fn show_stock(
    timeline: Res<LocalTimeline>,
    pads: Query<(&WeaponPad, &Children), With<PadVisual>>,
    mut parts: Query<(&PadPart, &mut Transform, &mut Visibility)>,
) {
    let tick = timeline.tick();
    for (pad, children) in &pads {
        let progress = pad.stock.progress(tick);
        for child in children.iter() {
            let Ok((part, mut transform, mut visibility)) = parts.get_mut(child) else {
                continue;
            };
            let shown = match (*part, pad.stock) {
                (PadPart::Weapon(weapon), Stock::Ready(stocked)) => weapon == stocked,
                (PadPart::Filling, Stock::Empty { .. }) => {
                    transform.scale = Vec3::new(progress, progress, 1.0);
                    // At no size at all it couldn't be drawn.
                    progress > 0.01
                }
                _ => false,
            };
            visibility.set_if_neq(if shown {
                Visibility::Inherited
            } else {
                Visibility::Hidden
            });
        }
    }
}

/// Where a weapon on a pad is after `time` seconds.
fn floating(time: f32) -> Transform {
    Transform {
        translation: Vec3::Y * (FLOAT_HEIGHT + BOB * (time * BOB_SPEED).sin()),
        rotation: Quat::from_rotation_y(time * TURN_SPEED),
        scale: Vec3::splat(FLOAT_SCALE),
    }
}

fn float_weapons(time: Res<Time>, mut weapons: Query<&mut Transform, With<FloatingWeapon>>) {
    for mut transform in &mut weapons {
        *transform = floating(time.elapsed_secs());
    }
}

#[cfg(test)]
mod tests {
    use bevy::prelude::*;
    use lightyear::prelude::{LocalTimeline, Tick};

    use super::super::characters::prepare_characters;
    use super::{PadPart, attach_pads, prepare_pads, show_stock};
    use crate::pickups::{Stock, WeaponPad};
    use smocka_shared::minigames::effect_materials::EffectMaterials;
    use smocka_shootout::pickups::BuffKind;

    #[test]
    fn a_pad_shows_its_weapon_or_how_far_along_the_next_one_is() {
        let mut world = World::new();
        world.init_resource::<Assets<Mesh>>();
        world.init_resource::<Assets<StandardMaterial>>();
        world.init_resource::<EffectMaterials>();
        world.init_resource::<LocalTimeline>();
        world.run_system_cached(prepare_characters).unwrap();
        world.run_system_cached(prepare_pads).unwrap();
        let empty = Stock::Empty {
            since: Tick(0),
            until: Tick(100),
        };
        let position = Vec3::new(1.0, 2.0, 3.0);
        let pad = world
            .spawn(WeaponPad {
                position,
                stock: empty,
            })
            .id();
        for _frame in 0..2 {
            world.run_system_cached(attach_pads).unwrap();
        }
        assert_eq!(world.get::<Transform>(pad).unwrap().translation, position);

        let shown = |world: &mut World, stock: Stock| {
            world.get_mut::<WeaponPad>(pad).unwrap().stock = stock;
            world.run_system_cached(show_stock).unwrap();
            world
                .query::<(&PadPart, &Transform, &Visibility)>()
                .iter(world)
                .filter(|(_, _, visibility)| **visibility != Visibility::Hidden)
                .map(|(part, transform, _)| (*part, transform.scale.x))
                .collect::<Vec<_>>()
        };
        for weapon in BuffKind::ALL {
            let parts = shown(&mut world, Stock::Ready(weapon));
            assert_eq!(parts, [(PadPart::Weapon(weapon), 1.0)]);
        }
        assert!(shown(&mut world, empty).is_empty(), "nothing yet");
        world.resource_mut::<LocalTimeline>().apply_delta(50);
        assert_eq!(shown(&mut world, empty), [(PadPart::Filling, 0.5)]);
    }
}
