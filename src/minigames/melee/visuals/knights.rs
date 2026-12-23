//! Third-person medieval knight meshes for other fighters: greathelm with plume, plate cuirass,
//! coloured surcoat, pauldrons, articulated weapon & shield, and floating name tags.

use bevy::prelude::*;
use lightyear::prelude::LocalTimeline;
use lightyear::prelude::input::native::InputMarker;
use lightyear::prelude::{Client, Connected, LocalId};

use super::weapons::{
    KNIGHT_GLB_PATH, shield_glb_path, shield_model, weapon_glb_path, weapon_model,
};
use crate::minigames::gltf_models::{TeamColorTint, attach_glb_or_mesh, clear_model};
use crate::minigames::impact::unfrozen;
use crate::minigames::melee::body::{CombatState, Fighter, Gear, Health};
use crate::minigames::melee::config::PLAYER_HEIGHT;
use crate::minigames::melee::loadout::{ShieldKind, WeaponKind};
use crate::minigames::melee::spectate::Watched;
use crate::minigames::melee::{MeleeInput, PHASE};
use crate::minigames::model::{Model, Rounded};
use crate::players::{local_peer_id, player_color};

const STEEL: Color = Color::srgb(0.68, 0.72, 0.78);
const DARK_STEEL: Color = Color::srgb(0.22, 0.24, 0.28);

#[derive(Component)]
struct KnightBody {
    target: Entity,
    weapon_arm: Entity,
    shield_arm: Entity,
    shown_weapon: WeaponKind,
    shown_shield: Option<ShieldKind>,
}

#[derive(Component)]
struct KnightNameTag(Entity);

pub(super) struct KnightsPlugin;

impl Plugin for KnightsPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (spawn_missing_knights, sync_knights.run_if(unfrozen)).run_if(in_state(PHASE)),
        );
    }
}

fn knight_torso_model(color: Color) -> Model {
    let mut m = Model::default();
    let boxy = |x: f32, y: f32, z: f32| Rounded::new(Vec3::new(x, y, z), 0.35, 0.45);
    // Legs.
    for side in [-1.0, 1.0] {
        m.add(
            Cylinder::new(0.11, 0.72).mesh().resolution(10),
            DARK_STEEL,
            Transform::from_xyz(side * 0.14, -0.52, 0.0),
        );
    }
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
    m.shade(-0.9, 0.9);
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
    let mat = materials.add(StandardMaterial {
        base_color: Color::WHITE,
        perceptual_roughness: 0.48,
        metallic: 0.28,
        ..default()
    });
    for (fighter_entity, fighter, gear) in &fighters {
        if existing.iter().any(|k| k.target == fighter_entity) {
            continue;
        }
        let color = player_color(fighter.color);
        let tint = TeamColorTint {
            color,
            no_shadow: false,
        };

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

        let weapon_arm = commands
            .spawn(
                Transform::from_xyz(0.42, 0.15, -0.25).with_rotation(Quat::from_rotation_x(-0.65)),
            )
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

        let shield_arm = commands.spawn(Transform::from_xyz(-0.42, 0.10, -0.22)).id();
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
                    weapon_arm,
                    shield_arm,
                    shown_weapon: gear.weapon,
                    shown_shield: gear.shield,
                },
                Transform::default(),
                Visibility::default(),
                DespawnOnExit(PHASE),
            ))
            .id();
        commands
            .entity(body)
            .add_children(&[torso, weapon_arm, shield_arm]);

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
    Has<InputMarker<MeleeInput>>,
);

#[allow(clippy::too_many_arguments)]
fn sync_knights(
    assets: Res<AssetServer>,
    fixed: Res<Time<Fixed>>,
    timeline: Res<LocalTimeline>,
    watched: Res<Watched>,
    local_client: Query<&LocalId, (With<Client>, With<Connected>)>,
    fighters: Query<KnightFighterRow>,
    cameras: Query<(&Camera, &GlobalTransform), With<Camera3d>>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut bodies: Query<(&mut KnightBody, &mut Transform, &mut Visibility), Without<Fighter>>,
    mut arms: Query<&mut Transform, (Without<KnightBody>, Without<Fighter>)>,
    mut tags: Query<(&KnightNameTag, &mut Node, &mut Visibility), Without<KnightBody>>,
    mut commands: Commands,
) {
    let you = local_peer_id(&local_client);
    let own_alive = you.is_some_and(|you| {
        fighters
            .iter()
            .any(|(_, f, _, h, _, _, _)| f.owner == you && h.is_alive())
    });
    let tick = timeline.tick();
    let fixed_dt = fixed.timestep().as_secs_f32();
    let cam = cameras.iter().next();

    let mat = materials.add(StandardMaterial {
        base_color: Color::WHITE,
        perceptual_roughness: 0.45,
        metallic: 0.32,
        ..default()
    });

    for (mut body, mut tf, mut vis) in &mut bodies {
        let Ok((_, fighter, gear, health, combat, f_tf, own)) = fighters.get(body.target) else {
            *vis = Visibility::Hidden;
            continue;
        };
        let hidden = !health.is_alive() || watched.sees_through(fighter, own, own_alive);
        *vis = if hidden {
            Visibility::Hidden
        } else {
            Visibility::Visible
        };
        if hidden {
            continue;
        }
        tf.translation = f_tf.translation;
        tf.rotation = f_tf.rotation;

        let tint = TeamColorTint {
            color: player_color(fighter.color),
            no_shadow: false,
        };
        if body.shown_weapon != gear.weapon {
            body.shown_weapon = gear.weapon;
            attach_glb_or_mesh(
                &mut commands,
                &assets,
                body.weapon_arm,
                weapon_glb_path(gear.weapon),
                tint,
                || meshes.add(weapon_model(gear.weapon).build()),
                mat.clone(),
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
                    mat.clone(),
                );
            } else {
                clear_model(&mut commands, body.shield_arm);
            }
        }

        if let Ok(mut arm) = arms.get_mut(body.weapon_arm) {
            let swing = combat
                .swing_progress(tick, fixed_dt)
                .map_or(0.0, |p| (p * std::f32::consts::PI).sin());
            arm.rotation = Quat::from_rotation_x(-0.65 - swing * 1.15);
        }
        if let Ok(mut shield) = arms.get_mut(body.shield_arm) {
            shield.translation = if combat.blocking {
                Vec3::new(-0.18, 0.16, -0.34)
            } else {
                Vec3::new(-0.42, 0.10, -0.22)
            };
        }
    }

    for (tag, mut node, mut vis) in &mut tags {
        let Some((cam, cam_tf)) = cam else {
            *vis = Visibility::Hidden;
            continue;
        };
        let Ok((_, fighter, _, health, _, f_tf, own)) = fighters.get(tag.0) else {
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
