//! Third-person medieval knight meshes for every fighter: greathelm with plume, plate cuirass,
//! coloured surcoat, pauldrons, animated legs, articulated weapon & shield arms, and floating
//! name tags for other players.

use std::f32::consts::PI;

use avian3d::physics_transform::PhysicsTransformSystems;
use avian3d::prelude::LinearVelocity;
use bevy::prelude::*;
use lightyear::prelude::LocalTimeline;
use lightyear::prelude::input::native::InputMarker;
use lightyear::prelude::{Client, Connected, LocalId};

use super::weapons::{
    KNIGHT_GLB_PATH, KNIGHT_LEG_GLB_PATH, shield_glb_path, shield_model, weapon_glb_path,
    weapon_model,
};
use crate::minigames::gltf_models::{
    MaterialFinish, TeamColorTint, attach_glb_or_mesh, clear_model,
};
use crate::minigames::impact::unfrozen;
use crate::minigames::melee::body::{CombatState, Fighter, Gear, Health};
use crate::minigames::melee::config::{PLAYER_HEIGHT, WALK_SPEED};
use crate::minigames::melee::loadout::{ShieldKind, WeaponKind};
use crate::minigames::melee::spectate::Watched;
use crate::minigames::melee::{LookAngles, MeleeInput, PHASE};
use crate::minigames::model::{Model, Rounded};
use crate::players::{local_peer_id, player_color};

const STEEL: Color = Color::srgb(0.68, 0.72, 0.78);
const DARK_STEEL: Color = Color::srgb(0.22, 0.24, 0.28);
const HIP_Y: f32 = -0.18;
const LEG_LENGTH: f32 = 0.72;
const WEAPON_REST_POS: Vec3 = Vec3::new(0.42, 0.15, -0.25);
const WEAPON_REST_ROT: Quat = Quat::from_xyzw(-0.319_308_94, 0.0, 0.0, 0.947_650_6); // -0.65 rad X
const SHIELD_REST_POS: Vec3 = Vec3::new(-0.42, 0.10, -0.22);
const SHIELD_BLOCK_POS: Vec3 = Vec3::new(-0.18, 0.16, -0.36);

#[derive(Component)]
struct KnightBody {
    target: Entity,
    torso: Entity,
    left_leg: Entity,
    right_leg: Entity,
    weapon_arm: Entity,
    shield_arm: Entity,
    shown_weapon: WeaponKind,
    shown_shield: Option<ShieldKind>,
    pace: f32,
    block_blend: f32,
    fallback_mat: Handle<StandardMaterial>,
}

#[derive(Component)]
struct KnightNameTag(Entity);

pub(super) struct KnightsPlugin;

impl Plugin for KnightsPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Update, spawn_missing_knights.run_if(in_state(PHASE)));
        app.add_systems(
            PostUpdate,
            (
                sync_knight_bodies
                    .after(PhysicsTransformSystems::PositionToTransform)
                    .before(TransformSystems::Propagate)
                    .run_if(unfrozen),
                sync_name_tags.after(TransformSystems::Propagate),
            )
                .run_if(in_state(PHASE)),
        );
    }
}

fn knight_torso_model(color: Color) -> Model {
    let mut m = Model::default();
    let boxy = |x: f32, y: f32, z: f32| Rounded::new(Vec3::new(x, y, z), 0.35, 0.45);
    // Surcoat & steel cuirass.
    m.add(
        boxy(0.27, 0.36, 0.19),
        color,
        Transform::from_xyz(0.0, 0.02, 0.0),
    );
    m.add(
        boxy(0.29, 0.22, 0.20),
        STEEL,
        Transform::from_xyz(0.0, 0.18, 0.0),
    );
    // Pauldrons.
    for side in [-1.0, 1.0] {
        m.add(
            Sphere::new(0.15).mesh().ico(1).unwrap(),
            STEEL,
            Transform::from_xyz(side * 0.34, 0.32, 0.0),
        );
    }
    // Greathelm + visor slit + coloured plume.
    m.add(
        Cylinder::new(0.20, 0.34).mesh().resolution(14),
        STEEL,
        Transform::from_xyz(0.0, 0.62, 0.0),
    );
    m.add(
        boxy(0.13, 0.028, 0.04),
        DARK_STEEL,
        Transform::from_xyz(0.0, 0.62, -0.19),
    );
    m.add(
        Rounded::ball(Vec3::new(0.055, 0.14, 0.16)),
        color,
        Transform::from_xyz(0.0, 0.84, 0.03),
    );
    m.shade(-0.5, 0.9);
    m
}

fn leg_model() -> Model {
    let mut m = Model::default();
    // Pivots at the hip so rotating around X swings cleanly down to the ground (HIP_Y - LEG_LENGTH).
    m.add(
        Cylinder::new(0.11, LEG_LENGTH).mesh().resolution(10),
        DARK_STEEL,
        Transform::from_xyz(0.0, -LEG_LENGTH * 0.5, 0.0),
    );
    m.shade(-LEG_LENGTH, 0.0);
    m
}

fn spawn_missing_knights(
    assets: Res<AssetServer>,
    fighters: Query<(Entity, &Fighter, &Gear)>,
    existing: Query<&KnightBody>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut commands: Commands,
) {
    let mut mat: Option<Handle<StandardMaterial>> = None;
    for (fighter_entity, fighter, gear) in &fighters {
        if existing.iter().any(|k| k.target == fighter_entity) {
            continue;
        }
        let mat = mat
            .get_or_insert_with(|| {
                materials.add(StandardMaterial {
                    base_color: Color::WHITE,
                    perceptual_roughness: 0.30,
                    metallic: 0.65,
                    clearcoat: 0.25,
                    clearcoat_perceptual_roughness: 0.22,
                    ..default()
                })
            })
            .clone();
        let color = player_color(fighter.color);
        let tint = TeamColorTint::new(color).with_finish(MaterialFinish::PolishedMetal);

        // Dedicated child holds the torso mesh or .glb scene so swapping never touches arm children.
        let torso = commands.spawn(Transform::IDENTITY).id();
        attach_glb_or_mesh(
            &mut commands,
            &assets,
            torso,
            KNIGHT_GLB_PATH,
            tint,
            || meshes.add(knight_torso_model(color).build()),
            mat.clone(),
        );

        let mut leg_mesh: Option<Handle<Mesh>> = None;
        let left_leg = commands.spawn(Transform::from_xyz(-0.14, HIP_Y, 0.0)).id();
        attach_glb_or_mesh(
            &mut commands,
            &assets,
            left_leg,
            KNIGHT_LEG_GLB_PATH,
            tint,
            || {
                leg_mesh
                    .get_or_insert_with(|| meshes.add(leg_model().build()))
                    .clone()
            },
            mat.clone(),
        );
        let right_leg = commands.spawn(Transform::from_xyz(0.14, HIP_Y, 0.0)).id();
        attach_glb_or_mesh(
            &mut commands,
            &assets,
            right_leg,
            KNIGHT_LEG_GLB_PATH,
            tint,
            || {
                leg_mesh
                    .get_or_insert_with(|| meshes.add(leg_model().build()))
                    .clone()
            },
            mat.clone(),
        );

        let weapon_arm = commands
            .spawn(Transform::from_translation(WEAPON_REST_POS).with_rotation(WEAPON_REST_ROT))
            .id();
        attach_glb_or_mesh(
            &mut commands,
            &assets,
            weapon_arm,
            weapon_glb_path(gear.weapon),
            tint,
            || meshes.add(weapon_model(gear.weapon).build()),
            mat.clone(),
        );

        let shield_arm = commands
            .spawn(Transform::from_translation(SHIELD_REST_POS))
            .id();
        if let Some(shield) = gear.shield {
            attach_glb_or_mesh(
                &mut commands,
                &assets,
                shield_arm,
                shield_glb_path(shield),
                tint,
                || meshes.add(shield_model(shield, color).build()),
                mat.clone(),
            );
        }

        let body = commands
            .spawn((
                KnightBody {
                    target: fighter_entity,
                    torso,
                    left_leg,
                    right_leg,
                    weapon_arm,
                    shield_arm,
                    shown_weapon: gear.weapon,
                    shown_shield: gear.shield,
                    pace: 0.0,
                    block_blend: 0.0,
                    fallback_mat: mat.clone(),
                },
                Transform::default(),
                Visibility::default(),
                DespawnOnExit(PHASE),
            ))
            .id();
        commands
            .entity(body)
            .add_children(&[torso, left_leg, right_leg, weapon_arm, shield_arm]);

        commands.spawn((
            KnightNameTag(fighter_entity),
            Text::new(fighter.name.clone()),
            TextFont::from_font_size(14.0),
            TextColor(color),
            Node {
                position_type: PositionType::Absolute,
                ..default()
            },
            DespawnOnExit(PHASE),
        ));
    }
}

type KnightFighterRow<'w> = (
    Entity,
    &'w Fighter,
    &'w Gear,
    &'w Health,
    &'w CombatState,
    &'w Transform,
    Option<&'w LinearVelocity>,
    Has<InputMarker<MeleeInput>>,
);

#[allow(clippy::too_many_arguments)]
fn sync_knight_bodies(
    assets: Res<AssetServer>,
    time: Res<Time>,
    fixed: Res<Time<Fixed>>,
    timeline: Res<LocalTimeline>,
    look: Res<LookAngles>,
    local_client: Query<&LocalId, (With<Client>, With<Connected>)>,
    fighters: Query<KnightFighterRow>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut bodies: Query<(&mut KnightBody, &mut Transform, &mut Visibility), Without<Fighter>>,
    mut parts: Query<&mut Transform, (Without<KnightBody>, Without<Fighter>)>,
    mut commands: Commands,
) {
    let you = local_peer_id(&local_client);
    let own_alive = you.is_some_and(|you| {
        fighters
            .iter()
            .any(|(_, f, _, h, _, _, _, _)| f.owner == you && h.is_alive())
    });
    let dt = time.delta_secs();
    let tick = timeline.tick();
    let fixed_dt = fixed.timestep().as_secs_f32();

    for (mut body, mut tf, mut vis) in &mut bodies {
        let Ok((_, fighter, gear, health, combat, f_tf, vel, own)) = fighters.get(body.target)
        else {
            *vis = Visibility::Hidden;
            continue;
        };
        if !health.is_alive() {
            *vis = Visibility::Hidden;
            continue;
        }
        *vis = Visibility::Visible;
        tf.translation = f_tf.translation;
        tf.rotation = if own && own_alive && look.initialized {
            Quat::from_rotation_y(look.yaw)
        } else {
            f_tf.rotation
        };

        let tint = TeamColorTint::new(player_color(fighter.color))
            .with_finish(MaterialFinish::PolishedMetal);
        if body.shown_weapon != gear.weapon {
            body.shown_weapon = gear.weapon;
            attach_glb_or_mesh(
                &mut commands,
                &assets,
                body.weapon_arm,
                weapon_glb_path(gear.weapon),
                tint,
                || meshes.add(weapon_model(gear.weapon).build()),
                body.fallback_mat.clone(),
            );
        }
        if body.shown_shield != gear.shield {
            body.shown_shield = gear.shield;
            if let Some(shield) = gear.shield {
                attach_glb_or_mesh(
                    &mut commands,
                    &assets,
                    body.shield_arm,
                    shield_glb_path(shield),
                    tint,
                    || meshes.add(shield_model(shield, tint.color).build()),
                    body.fallback_mat.clone(),
                );
            } else {
                clear_model(&mut commands, body.shield_arm);
            }
        }

        // Walk stride & subtle bob from horizontal speed.
        let horiz_speed = vel.map_or(0.0, |v| Vec2::new(v.x, v.z).length());
        let move_share = (horiz_speed / WALK_SPEED).clamp(0.0, 1.0);
        if move_share > 0.05 {
            body.pace += dt * (4.0 + move_share * 8.0);
        } else {
            body.pace = 0.0;
        }
        let stride = body.pace.sin() * 0.55 * move_share;
        let bob = (body.pace * 2.0).sin().abs() * 0.045 * move_share;

        if let Ok(mut leg_tf) = parts.get_mut(body.left_leg) {
            leg_tf.rotation = Quat::from_rotation_x(stride);
        }
        if let Ok(mut leg_tf) = parts.get_mut(body.right_leg) {
            leg_tf.rotation = Quat::from_rotation_x(-stride);
        }

        // Smooth block transition.
        let target_block = if combat.blocking { 1.0 } else { 0.0 };
        body.block_blend += (target_block - body.block_blend) * (dt * 14.0).min(1.0);
        let staggered = combat.is_staggered(tick);
        let swing_p = combat.swing_progress(tick, fixed_dt);
        let swing_sin = swing_p.map_or(0.0, |p| (p * PI).sin());
        let side = if combat.swing_side >= 0 { 1.0 } else { -1.0 };
        let two_handed = gear.weapon.is_two_handed();

        // Upper-body twist into swings & recoil when staggered.
        if let Ok(mut torso_tf) = parts.get_mut(body.torso) {
            if staggered {
                torso_tf.translation = Vec3::new(0.0, bob * 0.5, 0.08);
                torso_tf.rotation = Quat::from_rotation_x(0.28);
            } else {
                let twist = match (swing_p, gear.weapon) {
                    (Some(_), WeaponKind::Spear) => -0.18 * swing_sin,
                    (Some(p), _) => (0.5 - p) * 0.55 * side,
                    (None, _) => 0.0,
                };
                torso_tf.translation = Vec3::new(0.0, bob, 0.0);
                torso_tf.rotation = Quat::from_rotation_y(twist);
            }
        }

        // Weapon arm: thrust for spear, directional sweep for slashes, guard or stagger recoil.
        if let Ok(mut arm_tf) = parts.get_mut(body.weapon_arm) {
            if staggered {
                arm_tf.translation = WEAPON_REST_POS + Vec3::new(0.18, 0.06, 0.10);
                arm_tf.rotation = Quat::from_euler(EulerRot::YXZ, -0.45, -0.25, -0.55);
            } else if let Some(p) = swing_p {
                if gear.weapon == WeaponKind::Spear {
                    let thrust = (p * PI).sin();
                    arm_tf.translation =
                        WEAPON_REST_POS + Vec3::new(-0.08 * thrust, 0.04 * thrust, -0.62 * thrust);
                    arm_tf.rotation = Quat::from_rotation_x(-1.42 * thrust - 0.55 * (1.0 - thrust));
                } else {
                    let sweep = (p - 0.5) * 2.0 * side;
                    let width = if two_handed { 1.35 } else { 1.0 };
                    arm_tf.translation = WEAPON_REST_POS
                        + Vec3::new(-0.22 * sweep, 0.12 * swing_sin, -0.26 * swing_sin);
                    arm_tf.rotation = Quat::from_euler(
                        EulerRot::YXZ,
                        sweep * 0.95 * width,
                        -0.65 - swing_sin * 1.05,
                        sweep * 0.65 * side,
                    );
                }
            } else if body.block_blend > 0.01 && gear.shield.is_none() {
                let b = body.block_blend;
                let guard_pos = Vec3::new(0.08, 0.24, -0.38);
                let guard_rot = Quat::from_euler(EulerRot::YXZ, 0.35, -0.55, 0.95);
                arm_tf.translation = WEAPON_REST_POS.lerp(guard_pos, b);
                arm_tf.rotation = WEAPON_REST_ROT.slerp(guard_rot, b);
            } else {
                arm_tf.translation = WEAPON_REST_POS + Vec3::new(0.0, bob * 0.6, 0.0);
                arm_tf.rotation = WEAPON_REST_ROT;
            }
        }

        // Shield arm: raise smoothly across chest when blocking, drop open when staggered.
        if let Ok(mut shield_tf) = parts.get_mut(body.shield_arm) {
            if staggered {
                shield_tf.translation = SHIELD_REST_POS + Vec3::new(-0.18, -0.04, 0.10);
                shield_tf.rotation = Quat::from_euler(EulerRot::YXZ, 0.55, 0.15, 0.45);
            } else {
                let b = body.block_blend;
                shield_tf.translation =
                    SHIELD_REST_POS.lerp(SHIELD_BLOCK_POS, b) + Vec3::new(0.0, bob * 0.4, 0.0);
                shield_tf.rotation = Quat::IDENTITY.slerp(Quat::from_rotation_y(0.22), b);
            }
        }
    }
}

fn sync_name_tags(
    watched: Res<Watched>,
    local_client: Query<&LocalId, (With<Client>, With<Connected>)>,
    fighters: Query<(&Fighter, &Health, &Transform, Has<InputMarker<MeleeInput>>)>,
    cameras: Query<(&Camera, &GlobalTransform), With<Camera3d>>,
    mut tags: Query<(&KnightNameTag, &mut Node, &mut Visibility)>,
) {
    let you = local_peer_id(&local_client);
    let own_alive = you.is_some_and(|you| {
        fighters
            .iter()
            .any(|(f, h, _, _)| f.owner == you && h.is_alive())
    });
    let cam = cameras.iter().next();

    for (tag, mut node, mut vis) in &mut tags {
        let Some((cam, cam_tf)) = cam else {
            *vis = Visibility::Hidden;
            continue;
        };
        let Ok((fighter, health, f_tf, own)) = fighters.get(tag.0) else {
            *vis = Visibility::Hidden;
            continue;
        };
        if !health.is_alive() || watched.sees_through(fighter, own, own_alive) {
            *vis = Visibility::Hidden;
            continue;
        }
        let anchor = f_tf.translation + Vec3::Y * (PLAYER_HEIGHT * 0.5 + 0.45);
        if let Ok(pos) = cam.world_to_viewport(cam_tf, anchor) {
            node.left = px(pos.x - 24.0);
            node.top = px(pos.y - 10.0);
            *vis = Visibility::Visible;
        } else {
            *vis = Visibility::Hidden;
        }
    }
}
