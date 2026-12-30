//! The paint gun: what it looks like, in opponents' hands and in front of the camera, what the
//! weapons from pads add to it, and how the one in front of the camera moves.

use avian3d::prelude::LinearVelocity;
use bevy::light::NotShadowCaster;
use bevy::prelude::*;
use bevy::world_serialization::WorldAssetRoot;
use lightyear::prelude::PeerId;
use lightyear::prelude::input::native::InputMarker;

use super::characters::CharacterLook;
use super::feel::Feel;
use super::knockout::Down;
use super::paint::flash_size;
use super::weapons::{WeaponsInHand, glowing_weapon};
use crate::body::{Shooter, ShooterState};
use crate::config::WALK_SPEED;
use crate::spectate::Watched;
use crate::{PHASE, ShooterInput};
use smocka_shared::minigames::gltf_models::{MaterialFinish, TeamColorTint, load_glb_scene};
use smocka_shared::minigames::impact::unfrozen;
use smocka_shared::minigames::model::{Model, Rounded};
use smocka_shared::players::PLAYER_COLORS;
use smocka_shootout::pickups::BuffKind;

/// Optional Blender `.glb` override for the paint gun.
pub(super) const PAINT_GUN_GLB_PATH: &str = "minigames/shooter3d/paint_gun.glb";

/// The end of the barrel. The gun points towards `-Z`, with the middle of its body at the origin.
const MUZZLE: Vec3 = Vec3::new(0.0, 0.02, -0.47);

const METAL: Color = Color::srgb(0.20, 0.22, 0.27);
const DARK_METAL: Color = Color::srgb(0.11, 0.12, 0.15);
const LIGHT_METAL: Color = Color::srgb(0.62, 0.66, 0.72);

/// Where the gun rests in front of the camera, how it's turned (its shots go to the middle of the
/// screen, so it points in a little), and its size: a little smaller than real, to see past it.
const VIEW_REST: Vec3 = Vec3::new(0.215, -0.18, -0.42);
const VIEW_YAW: f32 = 4.0_f32.to_radians();
const VIEW_PITCH: f32 = 3.0_f32.to_radians();
const VIEW_SCALE: f32 = 0.62;
/// How far back a shot kicks the gun (metres), and up (radians).
const KICK_BACK: f32 = 0.08;
const KICK_UP: f32 = 5.0_f32.to_radians();
/// How far the gun swings while walking (metres), and how fast (radians per second).
const SWAY: Vec2 = Vec2::new(0.014, 0.010);
const SWAY_SPEED: f32 = 9.0;
/// How quickly it starts and stops swinging (per second).
const SWAY_EASE: f32 = 8.0;
/// How far the gun drops when its player is knocked out (metres), and how far over it tips
/// (radians): well below the screen.
const DROP: f32 = 0.60;
const DROP_TILT: f32 = 50.0_f32.to_radians();
/// Draws the gun over walls it's really inside of when standing up against one. It's how many of
/// the smallest steps in depth it's moved closer by: just less than it takes to double it, so that
/// its own parts stay in order.
const OVER_WALLS: f32 = 7_900_000.0;

/// The end of a gun's barrel, and the flash there: whose it is, or `None` for the gun in front of
/// the camera.
#[derive(Component)]
pub(super) struct Muzzle(pub(super) Option<PeerId>);

/// The gun in front of the camera, a child of it.
#[derive(Component, Default)]
struct ViewGun {
    /// The player colour it's in. `None` until there's a player to see through.
    color: Option<u8>,
    /// How much it swings, from 0 when standing to 1 when walking.
    pace: f32,
}

/// Holds up the gun of the player whose eyes this peer sees through.
pub(super) struct ViewGunPlugin;

impl Plugin for ViewGunPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (
                color_view_gun,
                show_weapon_parts,
                (move_view_gun, flash_view_gun).run_if(unfrozen),
            )
                .run_if(in_state(PHASE)),
        );
    }
}

/// A paint gun, with the hands holding it, in a player's `color`.
pub(super) fn held_gun_model(color: Color) -> Model {
    let mut gun = gun_model(color);
    for (y, z) in [(-0.095, 0.10), (-0.082, -0.115)] {
        gun.add(
            Rounded::new(Vec3::new(0.040, 0.044, 0.048), 0.8, 0.8),
            color,
            Transform::from_xyz(0.0, y, z),
        );
    }
    gun
}

/// A paint gun with its stripes and paint in `color`.
pub(super) fn gun_model(color: Color) -> Model {
    let mut gun = Model::default();
    let boxy = |x: f32, y: f32, z: f32| Rounded::new(Vec3::new(x, y, z), 0.35, 0.35);
    let along = Quat::from_rotation_x(std::f32::consts::FRAC_PI_2);
    let tube = |radius: f32, length: f32| Cylinder::new(radius, length).mesh().resolution(20);
    let lying = |y: f32, z: f32| Transform::from_xyz(0.0, y, z).with_rotation(along);

    // The body, with a stripe down each side and a rail on top.
    gun.add(boxy(0.036, 0.050, 0.17), METAL, Transform::IDENTITY);
    for side in [-1.0, 1.0] {
        gun.add(
            boxy(0.004, 0.011, 0.115),
            color,
            Transform::from_xyz(side * 0.038, 0.012, -0.02),
        );
    }
    gun.add(
        boxy(0.012, 0.010, 0.06),
        DARK_METAL,
        Transform::from_xyz(0.0, 0.056, -0.10),
    );
    // The barrel, with a band around its end.
    gun.add(tube(0.021, 0.30), DARK_METAL, lying(MUZZLE.y, -0.31));
    gun.add(tube(0.028, 0.10), METAL, lying(MUZZLE.y, -0.20));
    gun.add(tube(0.030, 0.045), color, lying(MUZZLE.y, -0.435));
    // The paint, in a tub on top with a lid.
    gun.add_stick(
        Vec3::new(0.0, 0.03, -0.01),
        Vec3::new(0.0, 0.09, -0.01),
        0.022,
        DARK_METAL,
    );
    gun.add(
        Rounded::new(Vec3::new(0.045, 0.040, 0.088), 0.8, 0.9),
        color,
        Transform::from_xyz(0.0, 0.112, 0.0),
    );
    gun.add(
        Rounded::new(Vec3::new(0.030, 0.010, 0.040), 0.5, 0.9),
        DARK_METAL,
        Transform::from_xyz(0.0, 0.148, 0.025),
    );
    // The handle, the trigger's guard, the grip at the front, and the air tank at the back.
    let tilted = Quat::from_rotation_x(-0.3);
    gun.add(
        boxy(0.021, 0.065, 0.030),
        DARK_METAL,
        Transform::from_xyz(0.0, -0.090, 0.095).with_rotation(tilted),
    );
    gun.add(
        Torus {
            minor_radius: 0.006,
            major_radius: 0.026,
        },
        DARK_METAL,
        Transform::from_xyz(0.0, -0.062, 0.035)
            .with_rotation(Quat::from_rotation_z(std::f32::consts::FRAC_PI_2)),
    );
    gun.add(
        boxy(0.020, 0.050, 0.026),
        DARK_METAL,
        Transform::from_xyz(0.0, -0.075, -0.115),
    );
    gun.add(
        Capsule3d::new(0.038, 0.12),
        LIGHT_METAL,
        lying(-0.012, 0.24),
    );
    gun.add(tube(0.040, 0.02), color, lying(-0.012, 0.23));
    gun
}

/// What `weapon` adds to a paint gun: a barrel on either side for three balls at once, or rings
/// around the one there is for firing fast.
pub(super) fn weapon_parts_model(weapon: BuffKind) -> Model {
    let mut parts = Model::default();
    let glowing = glowing_weapon(weapon);
    match weapon {
        BuffKind::Spread => {
            for side in [-1.0, 1.0] {
                let root = Vec3::new(side * 0.030, MUZZLE.y, -0.13);
                let end = Vec3::new(side * 0.092, MUZZLE.y, -0.45);
                parts.add_stick(root, end, 0.018, DARK_METAL);
                parts.add_stick(root.lerp(end, 0.82), end.lerp(root, 0.02), 0.027, glowing);
            }
        }
        BuffKind::RapidFire => {
            let across = Quat::from_rotation_x(std::f32::consts::FRAC_PI_2);
            for ring in 0..4 {
                parts.add(
                    Torus {
                        minor_radius: 0.010,
                        major_radius: 0.036,
                    },
                    glowing,
                    Transform::from_xyz(0.0, MUZZLE.y, -0.17 - 0.065 * ring as f32)
                        .with_rotation(across),
                );
            }
        }
    }
    parts
}

/// What a weapon from a pad adds to a gun, hidden until its player has that `weapon`.
#[derive(Component)]
pub(super) struct WeaponParts {
    /// Whose gun it's on, or `None` for the gun in front of the camera.
    pub(super) owner: Option<PeerId>,
    pub(super) weapon: BuffKind,
}

/// The flash at the end of a gun, hidden until it fires. Goes inside the gun.
pub(super) fn muzzle(owner: Option<PeerId>, look: &CharacterLook, color: u8) -> impl Bundle {
    (
        Muzzle(owner),
        Mesh3d(look.flash.clone()),
        MeshMaterial3d(look.flash_materials[usize::from(color) % PLAYER_COLORS.len()].clone()),
        Transform::from_translation(MUZZLE),
        Visibility::Hidden,
        NotShadowCaster,
    )
}

/// The gun in front of the camera, to put inside it. Drawn once there's a player to see through.
pub(super) fn view_gun() -> impl Bundle {
    (
        ViewGun::default(),
        view_pose(0.0, Vec2::ZERO),
        Visibility::default(),
        NotShadowCaster,
    )
}

/// The white material the gun in front of the camera is drawn with.
pub(super) fn view_gun_material() -> StandardMaterial {
    StandardMaterial {
        perceptual_roughness: 0.30,
        metallic: 0.22,
        clearcoat: 0.65,
        clearcoat_perceptual_roughness: 0.18,
        depth_bias: OVER_WALLS,
        ..default()
    }
}

/// Where the gun in front of the camera is, `kick` of the way back (0 to 1) and swung by `sway`.
fn view_pose(kick: f32, sway: Vec2) -> Transform {
    Transform {
        translation: VIEW_REST + sway.extend(kick * KICK_BACK),
        rotation: Quat::from_euler(EulerRot::YXZ, VIEW_YAW, VIEW_PITCH + kick * KICK_UP, 0.0),
        scale: Vec3::splat(VIEW_SCALE),
    }
}

/// Give the gun the colour of the player whose eyes this peer sees through.
fn color_view_gun(
    asset_server: Option<Res<AssetServer>>,
    look: Res<CharacterLook>,
    watched: Res<Watched>,
    players: Query<(&Shooter, Has<InputMarker<ShooterInput>>)>,
    mut guns: Query<(Entity, &mut ViewGun)>,
    mut commands: Commands,
) {
    let viewed = players
        .iter()
        .find(|(shooter, own)| watched.sees_through(shooter, *own))
        .map(|(shooter, _)| shooter.color);
    let gun_glb = asset_server
        .as_deref()
        .and_then(|server| load_glb_scene(server, PAINT_GUN_GLB_PATH));
    for (entity, mut gun) in &mut guns {
        let (Some(color), true) = (viewed, gun.color != viewed) else {
            continue;
        };
        gun.color = viewed;
        let idx = usize::from(color) % PLAYER_COLORS.len();
        let mut cmd = commands.entity(entity);
        cmd.despawn_children();
        if let Some(scene) = &gun_glb {
            cmd.remove::<(Mesh3d, MeshMaterial3d<StandardMaterial>)>();
            cmd.with_child((
                WorldAssetRoot(scene.clone()),
                TeamColorTint {
                    color: PLAYER_COLORS[idx],
                    no_shadow: true,
                    depth_bias: OVER_WALLS,
                    finish: MaterialFinish::GlossyPaint,
                },
                Transform::IDENTITY,
            ));
        } else {
            cmd.insert((
                Mesh3d(look.guns[idx % look.guns.len()].clone()),
                MeshMaterial3d(look.view_gun.clone()),
            ));
        }
        cmd.with_child(muzzle(None, &look, color));
        for weapon in BuffKind::ALL {
            cmd.with_child((
                WeaponParts {
                    owner: None,
                    weapon,
                },
                Mesh3d(look.weapon_parts(weapon).mesh.clone()),
                MeshMaterial3d(look.view_gun.clone()),
                Visibility::Hidden,
                NotShadowCaster,
            ));
        }
    }
}

/// Show what each player's weapon adds to their gun for as long as they have it.
fn show_weapon_parts(weapons: WeaponsInHand, mut parts: Query<(&WeaponParts, &mut Visibility)>) {
    for (part, mut visibility) in &mut parts {
        let held = weapons.of(part.owner).map(|(weapon, _)| weapon);
        visibility.set_if_neq(if held == Some(part.weapon) {
            Visibility::Inherited
        } else {
            Visibility::Hidden
        });
    }
}

/// Swing the gun while walking, kick it back when firing, and drop it when knocked out.
fn move_view_gun(
    time: Res<Time>,
    feel: Res<Feel>,
    down: Res<Down>,
    watched: Res<Watched>,
    players: Query<(
        &Shooter,
        &ShooterState,
        &LinearVelocity,
        Has<InputMarker<ShooterInput>>,
    )>,
    mut guns: Query<(&mut ViewGun, &mut Transform, &mut Visibility)>,
) {
    let speed = players
        .iter()
        .find(|(shooter, _, _, own)| watched.sees_through(shooter, *own))
        .filter(|(_, state, ..)| state.grounded)
        .map_or(0.0, |(_, _, velocity, _)| velocity.xz().length());
    let step = time.elapsed_secs_wrapped() * SWAY_SPEED;
    let dropped = down.gun_dropped();
    for (mut gun, mut transform, mut visibility) in &mut guns {
        let pace = (speed / WALK_SPEED).min(1.0);
        gun.pace.smooth_nudge(&pace, SWAY_EASE, time.delta_secs());
        // Sideways once for every two steps: a flat figure of eight.
        let sway = SWAY * Vec2::new(step.sin(), (step * 2.0).sin()) * gun.pace;
        *transform = view_pose(feel.kick(), sway);
        transform.translation.y -= dropped * DROP;
        transform.rotate_local_x(-dropped * DROP_TILT);
        visibility.set_if_neq(if dropped >= 1.0 {
            Visibility::Hidden
        } else {
            Visibility::Inherited
        });
    }
}

fn flash_view_gun(feel: Res<Feel>, mut muzzles: Query<(&Muzzle, &mut Transform, &mut Visibility)>) {
    for (muzzle, mut transform, mut visibility) in &mut muzzles {
        if muzzle.0.is_none() {
            flash_size(feel.kick(), &mut transform, &mut visibility);
        }
    }
}

#[cfg(test)]
mod tests {
    use bevy::prelude::*;
    use lightyear::prelude::PeerId;

    use super::super::characters::{CharacterLook, prepare_characters};
    use super::{Muzzle, color_view_gun, view_gun};
    use crate::body::Shooter;
    use crate::spectate::Watched;
    use smocka_shared::minigames::effect_materials::EffectMaterials;

    #[test]
    fn your_gun_has_the_colour_of_the_player_you_see_through() {
        let mut world = World::new();
        world.init_resource::<EffectMaterials>();
        world.init_resource::<Assets<Mesh>>();
        world.init_resource::<Assets<StandardMaterial>>();
        world.init_resource::<Watched>();
        world.run_system_cached(prepare_characters).unwrap();
        let gun = world.spawn(view_gun()).id();
        for color in [1, 6] {
            world.spawn(Shooter {
                owner: PeerId::Netcode(u64::from(color)),
                name: String::new(),
                color,
                team: None,
            });
        }

        world.run_system_cached(color_view_gun).unwrap();
        assert!(world.get::<Mesh3d>(gun).is_none(), "nobody to see through");

        for color in [6, 1] {
            world.resource_mut::<Watched>().0 = Some(PeerId::Netcode(color));
            world.run_system_cached(color_view_gun).unwrap();
            let expected = world.resource::<CharacterLook>().guns[color as usize].clone();
            assert_eq!(world.get::<Mesh3d>(gun).unwrap().0, expected);
            assert_eq!(world.query::<&Muzzle>().iter(&world).count(), 1);
        }
    }
}
