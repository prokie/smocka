//! Third-person medieval knight meshes for every fighter: greathelm with plume, plate cuirass,
//! coloured surcoat, pauldrons, animated legs, articulated weapon & shield arms, and floating
//! name tags for other players. In `knockouts`, what becomes of them when they're knocked out.

mod pose;

use std::f32::consts::{FRAC_PI_2, PI};

use avian3d::physics_transform::PhysicsTransformSystems;
use avian3d::prelude::LinearVelocity;
use bevy::prelude::*;
use lightyear::prelude::input::native::InputMarker;
use lightyear::prelude::{Client, Connected, LocalId, LocalTimeline, PeerId};

use super::weapons::{
    KNIGHT_GLB_PATH, KNIGHT_LEG_GLB_PATH, shield_glb_path, shield_model, weapon_glb_path,
    weapon_model,
};
use crate::body::{CombatState, Fighter, Gear, Health};
use crate::combat::{HitKind, MeleeCombatFeedback};
use crate::config::{BLADE_PARRY_WINDOW_SECS, PLAYER_HEIGHT, WALK_SPEED};
use crate::loadout::{ShieldKind, Team, WeaponKind};
use crate::spectate::Watched;
use crate::wizard::WizardState;
use crate::{LookAngles, MeleeInput, PHASE};
use pose::{KnightPoseInput, compute_knight_pose};
use smocka_shared::camera::GameplayCamera;
use smocka_shared::emotes::EmoteAnchor;
use smocka_shared::minigames::gltf_models::{
    MaterialFinish, TeamColorTint, attach_glb_or_mesh, clear_model,
};
use smocka_shared::minigames::impact::unfrozen;
use smocka_shared::minigames::model::{Model, Rounded};
use smocka_shared::minigames::outline::OcclusionSilhouette;
use smocka_shared::minigames::world_bar::{
    WorldBar, WorldBarMaterial, WorldBarMesh, health_bar_color, spawn_world_bar,
};
use smocka_shared::players::{local_peer_id, player_color};
use smocka_shared::ui::scale::{WorldLabelPlacement, place_world_label};
use smocka_shared::ui::waypoints::{OffscreenWaypoint, ProjectWaypoints, spawn_waypoint};

const STEEL: Color = Color::srgb(0.68, 0.72, 0.78);
const DARK_STEEL: Color = Color::srgb(0.22, 0.24, 0.28);
const GOLD: Color = Color::srgb(0.86, 0.68, 0.24);
const HIP_Y: f32 = -0.18;
const LEG_LENGTH: f32 = 0.72;
pub(super) const UPPER_ARM_LEN: f32 = 0.26;
pub(super) const FOREARM_LEN: f32 = 0.28;
const RIGHT_SHOULDER: Vec3 = Vec3::new(0.34, 0.26, -0.02);
const LEFT_SHOULDER: Vec3 = Vec3::new(-0.34, 0.26, -0.02);
const WEAPON_REST_POS: Vec3 = Vec3::new(0.40, 0.10, -0.26);
const WEAPON_REST_ROT: Quat = Quat::from_xyzw(-0.319_308_94, 0.0, 0.0, 0.947_650_6); // -0.65 rad X
const SHIELD_REST_POS: Vec3 = Vec3::new(-0.40, 0.08, -0.24);
const SHIELD_BLOCK_POS: Vec3 = Vec3::new(-0.18, 0.16, -0.38);

/// How long a knight stands there with no health left, in seconds, for the news of the knockout
/// that throws it to arrive. Joiners get the two separately.
const AWAIT_KNOCKOUT_SECS: f32 = 0.25;

#[derive(Component)]
pub(super) struct KnightBody {
    target: Entity,
    pub(super) owner: PeerId,
    torso: Entity,
    left_leg: Entity,
    right_leg: Entity,
    right_upper_arm: Entity,
    right_forearm: Entity,
    left_upper_arm: Entity,
    left_forearm: Entity,
    weapon_arm: Entity,
    shield_arm: Entity,
    shown_weapon: WeaponKind,
    shown_shield: Option<ShieldKind>,
    pace: f32,
    block_blend: f32,
    flinch_timer: f32,
    flinch_duration: f32,
    flinch_strength: f32,
    flinch_side: f32,
    flinch_kind: HitKind,
    recoil_timer: f32,
    /// How long it has had no health left, in seconds.
    dead_for: f32,
    fallback_mat: Handle<StandardMaterial>,
}

impl KnightBody {
    /// The parts of each arm and leg, the one it hangs from first.
    pub(super) fn limbs(&self) -> [Vec<Entity>; 4] {
        [
            vec![self.left_leg],
            vec![self.right_leg],
            vec![self.right_upper_arm, self.right_forearm, self.weapon_arm],
            vec![self.left_upper_arm, self.left_forearm, self.shield_arm],
        ]
    }
}

#[derive(Component)]
struct KnightNameTag(Entity);

#[derive(Component)]
struct KnightRivalWaypoint(Entity);

#[derive(Component, Clone, Copy)]
enum KnightWorldBar {
    Health(Entity),
    Shield(Entity),
}

pub(super) struct KnightsPlugin;

impl Plugin for KnightsPlugin {
    fn build(&self, app: &mut App) {
        app.add_observer(on_combat_feedback_anim);
        app.add_systems(
            Update,
            (spawn_missing_knights, sync_fighter_emote_anchors).run_if(in_state(PHASE)),
        );
        app.add_systems(
            PostUpdate,
            (
                sync_knight_bodies
                    .after(PhysicsTransformSystems::PositionToTransform)
                    .before(TransformSystems::Propagate)
                    .run_if(unfrozen),
                sync_knight_bars
                    .after(PhysicsTransformSystems::PositionToTransform)
                    .before(TransformSystems::Propagate),
                sync_rival_waypoints
                    .after(PhysicsTransformSystems::PositionToTransform)
                    .before(ProjectWaypoints),
                sync_name_tags.after(TransformSystems::Propagate),
            )
                .run_if(in_state(PHASE)),
        );
    }
}

fn sync_fighter_emote_anchors(
    mut fighters: Query<(Entity, &Fighter, &Health, Option<&mut EmoteAnchor>)>,
    mut commands: Commands,
) {
    let height = PLAYER_HEIGHT + 0.55;
    for (entity, fighter, health, anchor) in &mut fighters {
        let alive = health.is_alive();
        match anchor {
            Some(mut anchor) => {
                if anchor.active != alive {
                    anchor.active = alive;
                }
            }
            None => {
                let mut anchor = EmoteAnchor::head_3d(fighter.owner, height);
                anchor.active = alive;
                commands.entity(entity).insert(anchor);
            }
        }
    }
}

fn on_combat_feedback_anim(trigger: On<MeleeCombatFeedback>, mut bodies: Query<&mut KnightBody>) {
    let event = trigger.event().0;
    for mut body in &mut bodies {
        if body.owner == event.defender {
            match event.kind {
                HitKind::Clean => {
                    body.flinch_timer = 0.18;
                    body.flinch_duration = 0.18;
                    body.flinch_strength = 1.0;
                    body.flinch_side = -body.flinch_side;
                    body.flinch_kind = HitKind::Clean;
                }
                HitKind::ShieldBroken => {
                    body.flinch_timer = 0.24;
                    body.flinch_duration = 0.24;
                    body.flinch_strength = 1.25;
                    body.flinch_side = -body.flinch_side;
                    body.flinch_kind = HitKind::ShieldBroken;
                }
                HitKind::Blocked => {
                    body.flinch_timer = 0.12;
                    body.flinch_duration = 0.12;
                    body.flinch_strength = 0.55;
                    body.flinch_side = -body.flinch_side;
                    body.flinch_kind = HitKind::Blocked;
                }
                HitKind::Parried | HitKind::KnockedOut => {}
            }
        }
        if body.owner == event.attacker {
            match event.kind {
                HitKind::Blocked => body.recoil_timer = 0.16,
                HitKind::Parried => body.recoil_timer = 0.24,
                _ => {}
            }
        }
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

/// Armoured upper arm (mail sleeve + steel rerebrace + elbow couter) pivoted at the shoulder
/// `(0, 0, 0)` and extending along `-Z` to `z = -UPPER_ARM_LEN`.
fn upper_arm_model() -> Model {
    let mut m = Model::default();
    let boxy = |x: f32, y: f32, z: f32| Rounded::new(Vec3::new(x, y, z), 0.35, 0.35);
    m.add(
        Cylinder::new(0.056, UPPER_ARM_LEN).mesh().resolution(10),
        DARK_STEEL,
        Transform::from_xyz(0.0, 0.0, -UPPER_ARM_LEN * 0.5)
            .with_rotation(Quat::from_rotation_x(FRAC_PI_2)),
    );
    m.add(
        boxy(0.064, 0.066, UPPER_ARM_LEN * 0.38),
        STEEL,
        Transform::from_xyz(0.0, 0.008, -UPPER_ARM_LEN * 0.50),
    );
    m.add(
        Sphere::new(0.068).mesh().ico(1).unwrap(),
        STEEL,
        Transform::from_xyz(0.0, 0.0, -UPPER_ARM_LEN),
    );
    m.add(
        Cylinder::new(0.064, 0.022).mesh().resolution(10),
        GOLD,
        Transform::from_xyz(0.0, 0.0, -UPPER_ARM_LEN + 0.024)
            .with_rotation(Quat::from_rotation_x(FRAC_PI_2)),
    );
    m.shade(-0.1, 0.1);
    m
}

/// Armoured forearm (steel vambrace + brass cuff + gauntlet fist) pivoted at the elbow `(0, 0, 0)`
/// and extending along `-Z` to `z = -FOREARM_LEN`.
fn forearm_model() -> Model {
    let mut m = Model::default();
    let boxy = |x: f32, y: f32, z: f32| Rounded::new(Vec3::new(x, y, z), 0.35, 0.35);
    m.add(
        Cylinder::new(0.052, FOREARM_LEN * 0.78)
            .mesh()
            .resolution(10),
        STEEL,
        Transform::from_xyz(0.0, 0.0, -FOREARM_LEN * 0.40)
            .with_rotation(Quat::from_rotation_x(FRAC_PI_2)),
    );
    m.add(
        Cylinder::new(0.058, 0.024).mesh().resolution(10),
        GOLD,
        Transform::from_xyz(0.0, 0.0, -FOREARM_LEN * 0.76)
            .with_rotation(Quat::from_rotation_x(FRAC_PI_2)),
    );
    m.add(
        boxy(0.058, 0.060, 0.058),
        DARK_STEEL,
        Transform::from_xyz(0.0, 0.0, -FOREARM_LEN + 0.02),
    );
    m.add(
        boxy(0.062, 0.028, 0.048),
        STEEL,
        Transform::from_xyz(0.0, 0.026, -FOREARM_LEN + 0.02),
    );
    m.shade(-0.1, 0.1);
    m
}

/// Analytic 2-bone IK solver returning `(elbow, clamped_hand)` for a limb anchored at `shoulder`
/// reaching toward `target`, bending toward `pole`.
pub(super) fn solve_two_bone_ik(
    shoulder: Vec3,
    target: Vec3,
    pole: Vec3,
    upper_len: f32,
    lower_len: f32,
) -> (Vec3, Vec3) {
    let to_target = target - shoulder;
    let min_dist = (upper_len - lower_len).abs() + 0.02;
    let max_dist = (upper_len + lower_len - 0.005).max(min_dist);
    let raw_len = to_target.length();
    let dir = if raw_len > 1e-4 {
        to_target / raw_len
    } else {
        Vec3::NEG_Z
    };
    let dist = raw_len.clamp(min_dist, max_dist);
    let cos_a = ((upper_len * upper_len + dist * dist - lower_len * lower_len)
        / (2.0 * upper_len * dist))
        .clamp(-1.0, 1.0);
    let along = upper_len * cos_a;
    let perp = (upper_len * upper_len - along * along).max(0.0).sqrt();

    let mut bend = pole - dir * pole.dot(dir);
    if bend.length_squared() < 1e-6 {
        let fallback = if dir.y.abs() < 0.9 { Vec3::Y } else { Vec3::X };
        bend = dir.cross(fallback);
    }
    let bend_dir = bend.normalize_or(Vec3::Y);
    let elbow = shoulder + dir * along + bend_dir * perp;
    let clamped_hand = shoulder + dir * dist;
    (elbow, clamped_hand)
}

/// Position a `-Z`-aligned limb segment from `start` pointing to `end`.
pub(super) fn place_limb(tf: &mut Transform, start: Vec3, end: Vec3, up_hint: Vec3) {
    tf.translation = start;
    let diff = end - start;
    if diff.length_squared() < 1e-6 {
        return;
    }
    let dir = diff.normalize();
    let up = if dir.dot(up_hint.normalize_or(Vec3::Y)).abs() > 0.98 {
        if dir.x.abs() < 0.9 { Vec3::X } else { Vec3::Z }
    } else {
        up_hint
    };
    tf.look_at(end, up);
}

#[allow(clippy::too_many_arguments)]
fn spawn_missing_knights(
    assets: Res<AssetServer>,
    fighters: Query<(Entity, &Fighter, &Gear)>,
    // Not their bodies: those are gone once they're knocked out.
    existing: Query<&KnightNameTag>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    bar_mesh: Option<Res<WorldBarMesh>>,
    mut bar_materials: Option<ResMut<Assets<WorldBarMaterial>>>,
    mut commands: Commands,
) {
    let mut mat: Option<Handle<StandardMaterial>> = None;
    let mut upper_arm_mesh: Option<Handle<Mesh>> = None;
    let mut forearm_mesh: Option<Handle<Mesh>> = None;
    for (fighter_entity, fighter, gear) in &fighters {
        if existing.iter().any(|tag| tag.0 == fighter_entity) {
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

        let upper_mesh = upper_arm_mesh
            .get_or_insert_with(|| meshes.add(upper_arm_model().build()))
            .clone();
        let lower_mesh = forearm_mesh
            .get_or_insert_with(|| meshes.add(forearm_model().build()))
            .clone();
        let right_upper_arm = commands
            .spawn((
                Mesh3d(upper_mesh.clone()),
                MeshMaterial3d(mat.clone()),
                Transform::IDENTITY,
            ))
            .id();
        let right_forearm = commands
            .spawn((
                Mesh3d(lower_mesh.clone()),
                MeshMaterial3d(mat.clone()),
                Transform::IDENTITY,
            ))
            .id();
        let left_upper_arm = commands
            .spawn((
                Mesh3d(upper_mesh),
                MeshMaterial3d(mat.clone()),
                Transform::IDENTITY,
            ))
            .id();
        let left_forearm = commands
            .spawn((
                Mesh3d(lower_mesh),
                MeshMaterial3d(mat.clone()),
                Transform::IDENTITY,
            ))
            .id();

        let body = commands
            .spawn((
                KnightBody {
                    target: fighter_entity,
                    owner: fighter.owner,
                    torso,
                    left_leg,
                    right_leg,
                    right_upper_arm,
                    right_forearm,
                    left_upper_arm,
                    left_forearm,
                    weapon_arm,
                    shield_arm,
                    shown_weapon: gear.weapon,
                    shown_shield: gear.shield,
                    pace: 0.0,
                    block_blend: 0.0,
                    flinch_timer: 0.0,
                    flinch_duration: 0.18,
                    flinch_strength: 0.0,
                    flinch_side: 1.0,
                    flinch_kind: HitKind::Clean,
                    recoil_timer: 0.0,
                    // Until it's seen alive: whoever joins late doesn't see those already out.
                    dead_for: f32::INFINITY,
                    fallback_mat: mat,
                },
                Transform::default(),
                Visibility::default(),
                OcclusionSilhouette::new(color.with_alpha(0.58)).with_enabled(false),
                DespawnOnExit(PHASE),
            ))
            .id();
        commands.entity(body).add_children(&[
            torso,
            left_leg,
            right_leg,
            right_upper_arm,
            right_forearm,
            left_upper_arm,
            left_forearm,
            weapon_arm,
            shield_arm,
        ]);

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
        let wp = spawn_waypoint(
            &mut commands,
            PHASE,
            OffscreenWaypoint::new(fighter.name.clone(), color).with_distance(),
        );
        commands
            .entity(wp)
            .insert(KnightRivalWaypoint(fighter_entity));

        if let (Some(bar_mesh), Some(bar_materials)) =
            (bar_mesh.as_deref(), bar_materials.as_deref_mut())
        {
            let hp_bar = spawn_world_bar(
                &mut commands,
                bar_mesh,
                bar_materials,
                WorldBar::new(Vec2::new(0.86, 0.11), health_bar_color(1.0)),
                Vec3::ZERO,
                PHASE,
            );
            commands
                .entity(hp_bar)
                .insert(KnightWorldBar::Health(fighter_entity));

            let shield_bar = spawn_world_bar(
                &mut commands,
                bar_mesh,
                bar_materials,
                WorldBar::new(Vec2::new(0.76, 0.065), Color::srgb(0.30, 0.78, 1.0)),
                Vec3::ZERO,
                PHASE,
            );
            commands
                .entity(shield_bar)
                .insert(KnightWorldBar::Shield(fighter_entity));
        }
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
    mut bodies: Query<
        (
            &mut KnightBody,
            &mut Transform,
            &mut Visibility,
            &mut OcclusionSilhouette,
        ),
        Without<Fighter>,
    >,
    mut parts: Query<&mut Transform, (Without<KnightBody>, Without<Fighter>)>,
    mut commands: Commands,
) {
    let you = local_peer_id(&local_client);
    let my_team = you
        .and_then(|me| fighters.iter().find(|(_, f, ..)| f.owner == me))
        .and_then(|(_, f, ..)| f.team);
    let own_alive = you.is_some_and(|you| {
        fighters
            .iter()
            .any(|(_, f, _, h, _, _, _, _)| f.owner == you && h.is_alive())
    });
    let dt = time.delta_secs();
    let tick = timeline.tick();
    let fixed_dt = fixed.timestep().as_secs_f32();

    for (mut body, mut tf, mut vis, mut silhouette) in &mut bodies {
        let Ok((_, fighter, gear, health, combat, f_tf, vel, own)) = fighters.get(body.target)
        else {
            *vis = Visibility::Hidden;
            if silhouette.enabled {
                silhouette.enabled = false;
            }
            continue;
        };
        if !health.is_alive() {
            body.dead_for += dt;
            if body.dead_for > AWAIT_KNOCKOUT_SECS {
                *vis = Visibility::Hidden;
            }
            if silhouette.enabled {
                silhouette.enabled = false;
            }
            continue;
        }
        body.dead_for = 0.0;
        let show_sil = my_team.is_some() && fighter.team == my_team && Some(fighter.owner) != you;
        if silhouette.enabled != show_sil {
            silhouette.enabled = show_sil;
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

        // Directional walk stride, strafe lean, and combat lunge stance.
        let world_vel = vel.map_or(Vec3::ZERO, |v| Vec3::new(v.x, 0.0, v.z));
        let local_vel = tf.rotation.inverse() * world_vel;
        let forward_share = (-local_vel.z / WALK_SPEED).clamp(-1.0, 1.0);
        let strafe_share = (local_vel.x / WALK_SPEED).clamp(-1.0, 1.0);
        let horiz_speed = world_vel.length();
        let move_share = (horiz_speed / WALK_SPEED).clamp(0.0, 1.0);
        if move_share > 0.05 {
            body.pace += dt * (4.0 + move_share * 8.0);
        } else {
            body.pace = 0.0;
        }
        let target_block = if combat.blocking { 1.0 } else { 0.0 };
        body.block_blend += (target_block - body.block_blend) * (dt * 14.0).min(1.0);
        body.flinch_timer = (body.flinch_timer - dt).max(0.0);
        body.recoil_timer = (body.recoil_timer - dt).max(0.0);
        let flinch_curve = if body.flinch_timer > 0.0 && body.flinch_duration > 1e-4 {
            ((body.flinch_timer / body.flinch_duration) * PI).sin() * body.flinch_strength
        } else {
            0.0
        };
        let recoil_curve = if body.recoil_timer > 0.0 {
            ((body.recoil_timer / 0.16).min(1.0) * PI).sin()
        } else {
            0.0
        };

        let staggered = combat.is_staggered(tick);
        let swing_phase = combat.swing_start.and_then(|start| {
            let elapsed = ((tick - start).max(0) as f32 + fixed.overstep_fraction()) * fixed_dt;
            combat.swing_phase_at(elapsed)
        });
        let active_weapon = if swing_phase.is_some() {
            combat.swing_weapon
        } else {
            gear.weapon
        };
        let parry_active = combat.blocking
            && combat.block_start.is_some_and(|start| {
                let age = (tick - start).max(0) as f32 * fixed_dt;
                let window = gear
                    .shield
                    .map_or(BLADE_PARRY_WINDOW_SECS, |s| s.parry_window_secs());
                age <= window
            });

        let pose = compute_knight_pose(&KnightPoseInput {
            pace: body.pace,
            forward_share,
            strafe_share,
            move_share,
            block_blend: body.block_blend,
            flinch_curve,
            flinch_side: body.flinch_side,
            flinch_kind: body.flinch_kind,
            recoil_curve,
            staggered,
            swing_phase,
            swing_side: combat.swing_side,
            active_weapon,
            equipped_weapon: gear.weapon,
            has_shield: gear.shield.is_some(),
            parry_active,
        });

        if let Ok(mut leg_tf) = parts.get_mut(body.left_leg) {
            leg_tf.rotation = pose.left_leg_rot;
        }
        if let Ok(mut leg_tf) = parts.get_mut(body.right_leg) {
            leg_tf.rotation = pose.right_leg_rot;
        }
        if let Ok(mut torso_tf) = parts.get_mut(body.torso) {
            *torso_tf = pose.torso;
        }
        if let Ok(mut arm_tf) = parts.get_mut(body.weapon_arm) {
            *arm_tf = pose.weapon;
        }
        if let Ok(mut shield_tf) = parts.get_mut(body.shield_arm) {
            *shield_tf = pose.shield;
        }
        let (r_shoulder, r_elbow, r_hand) = pose.right_arm;
        let (l_shoulder, l_elbow, l_hand) = pose.left_arm;
        if let Ok(mut tf_part) = parts.get_mut(body.right_upper_arm) {
            place_limb(&mut tf_part, r_shoulder, r_elbow, Vec3::Y);
        }
        if let Ok(mut tf_part) = parts.get_mut(body.right_forearm) {
            place_limb(&mut tf_part, r_elbow, r_hand, Vec3::Y);
        }
        if let Ok(mut tf_part) = parts.get_mut(body.left_upper_arm) {
            place_limb(&mut tf_part, l_shoulder, l_elbow, Vec3::Y);
        }
        if let Ok(mut tf_part) = parts.get_mut(body.left_forearm) {
            place_limb(&mut tf_part, l_elbow, l_hand, Vec3::Y);
        }
    }
}

type KnightBarFighter<'w> = (
    &'w Fighter,
    &'w Health,
    &'w Gear,
    &'w WizardState,
    &'w Transform,
    Has<InputMarker<MeleeInput>>,
);

fn sync_knight_bars(
    watched: Res<Watched>,
    local_client: Query<&LocalId, (With<Client>, With<Connected>)>,
    fighters: Query<KnightBarFighter>,
    mut bars: Query<
        (
            &KnightWorldBar,
            &mut WorldBar,
            &mut Transform,
            &mut Visibility,
        ),
        Without<Fighter>,
    >,
) {
    let you = local_peer_id(&local_client);
    let own_alive = you.is_some_and(|you| {
        fighters
            .iter()
            .any(|(f, h, ..)| f.owner == you && h.is_alive())
    });
    let own_wizard = you.is_some_and(|you| {
        fighters
            .iter()
            .any(|(f, h, _, w, ..)| f.owner == you && !h.is_alive() && w.active)
    });

    for (&kind, mut bar, mut tf, mut vis) in &mut bars {
        let target = match kind {
            KnightWorldBar::Health(e) | KnightWorldBar::Shield(e) => e,
        };
        let Ok((fighter, health, gear, _, f_tf, own)) = fighters.get(target) else {
            vis.set_if_neq(Visibility::Hidden);
            continue;
        };
        if !health.is_alive() || (!own_wizard && watched.sees_through(fighter, own, own_alive)) {
            vis.set_if_neq(Visibility::Hidden);
            continue;
        }
        match kind {
            KnightWorldBar::Health(_) => {
                let frac = health.remaining as f32 / health.max.max(1) as f32;
                bar.set_fill(frac);
                bar.fill_color = health_bar_color(frac);
                tf.translation = f_tf.translation + Vec3::Y * (PLAYER_HEIGHT * 0.5 + 0.28);
                vis.set_if_neq(Visibility::Inherited);
            }
            KnightWorldBar::Shield(_) => {
                if gear.shield.is_some() && gear.shield_max_hp > 0 {
                    let frac = gear.shield_hp as f32 / gear.shield_max_hp as f32;
                    bar.set_fill(frac);
                    tf.translation = f_tf.translation + Vec3::Y * (PLAYER_HEIGHT * 0.5 + 0.16);
                    vis.set_if_neq(Visibility::Inherited);
                } else {
                    vis.set_if_neq(Visibility::Hidden);
                }
            }
        }
    }
}

type NameTagFighter<'w> = (
    &'w Fighter,
    &'w Health,
    &'w WizardState,
    &'w Transform,
    Has<InputMarker<MeleeInput>>,
);

fn sync_rival_waypoints(
    watched: Res<Watched>,
    local_client: Query<&LocalId, (With<Client>, With<Connected>)>,
    fighters: Query<NameTagFighter>,
    all_fighters: Query<(), With<Fighter>>,
    mut waypoints: Query<(Entity, &KnightRivalWaypoint, &mut OffscreenWaypoint)>,
    mut commands: Commands,
) {
    let you = local_peer_id(&local_client);
    let own_alive = you.is_some_and(|you| {
        fighters
            .iter()
            .any(|(f, h, ..)| f.owner == you && h.is_alive())
    });
    let own_team = you.and_then(|you| {
        fighters
            .iter()
            .find(|(f, h, ..)| f.owner == you && h.is_alive())
            .and_then(|(f, ..)| f.team)
    });

    for (entity, KnightRivalWaypoint(target), mut wp) in &mut waypoints {
        let Ok((fighter, health, _, f_tf, own)) = fighters.get(*target) else {
            if all_fighters.contains(*target) {
                wp.enabled = false;
            } else {
                commands.entity(entity).despawn();
            }
            continue;
        };
        let is_teammate = own_alive && own_team.is_some() && fighter.team == own_team;
        let show =
            health.is_alive() && !watched.sees_through(fighter, own, own_alive) && !is_teammate;
        wp.enabled = show;
        if show {
            wp.world_pos = f_tf.translation + Vec3::Y * (PLAYER_HEIGHT * 0.55);
            if wp.label != fighter.name {
                wp.label.clone_from(&fighter.name);
            }
            wp.color = fighter
                .team
                .map_or_else(|| player_color(fighter.color), Team::color);
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn sync_name_tags(
    watched: Res<Watched>,
    local_client: Query<&LocalId, (With<Client>, With<Connected>)>,
    fighters: Query<NameTagFighter>,
    all_fighters: Query<(), With<Fighter>>,
    cameras: Query<(&Camera, &GlobalTransform), With<GameplayCamera>>,
    ui_scale: Res<UiScale>,
    mut tags: Query<(
        Entity,
        &KnightNameTag,
        &mut Text,
        &mut Node,
        &mut Visibility,
    )>,
    mut commands: Commands,
) {
    let you = local_peer_id(&local_client);
    let own_alive = you.is_some_and(|you| {
        fighters
            .iter()
            .any(|(f, h, ..)| f.owner == you && h.is_alive())
    });
    let own_wizard = you.is_some_and(|you| {
        fighters
            .iter()
            .any(|(f, h, w, ..)| f.owner == you && !h.is_alive() && w.active)
    });
    let cam = cameras.iter().next();

    for (tag_entity, tag, mut text, mut node, mut vis) in &mut tags {
        let Ok((fighter, health, wizard, f_tf, own)) = fighters.get(tag.0) else {
            if all_fighters.contains(tag.0) {
                *vis = Visibility::Hidden;
            } else {
                commands.entity(tag_entity).despawn();
            }
            continue;
        };
        let Some((cam, cam_tf)) = cam else {
            *vis = Visibility::Hidden;
            continue;
        };
        let (anchor, label) = if health.is_alive() {
            if !own_wizard && watched.sees_through(fighter, own, own_alive) {
                *vis = Visibility::Hidden;
                continue;
            }
            (
                f_tf.translation + Vec3::Y * (PLAYER_HEIGHT * 0.5 + 0.45),
                fighter.name.clone(),
            )
        } else if wizard.active && !own {
            (
                wizard.position + Vec3::Y * 1.75,
                format!("Wizard {}", fighter.name),
            )
        } else {
            *vis = Visibility::Hidden;
            continue;
        };
        if text.0 != label {
            text.0 = label;
        }
        place_world_label(
            cam,
            cam_tf,
            &ui_scale,
            WorldLabelPlacement {
                world_pos: anchor,
                offset: Vec2::new(-24.0, -10.0),
                max_distance: None,
            },
            &mut node,
            &mut vis,
            None,
        );
    }
}

#[cfg(test)]
mod tests {
    use bevy::prelude::*;
    use lightyear::prelude::PeerId;

    use super::{
        FOREARM_LEN, KnightBody, KnightNameTag, KnightRivalWaypoint, UPPER_ARM_LEN,
        solve_two_bone_ik, spawn_missing_knights, sync_name_tags, sync_rival_waypoints,
    };
    use crate::body::{Fighter, Gear, Health};
    use crate::loadout::Loadout;
    use crate::spectate::Watched;
    use crate::wizard::WizardState;
    use smocka_shared::ui::waypoints::OffscreenWaypoint;

    #[test]
    fn joiner_fighter_missing_transform_and_wizard_state_does_not_duplicate_knights_or_drop_waypoint()
     {
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, AssetPlugin::default()));
        app.init_asset::<Mesh>();
        app.init_asset::<StandardMaterial>();
        app.init_asset::<bevy::world_serialization::WorldAsset>();
        app.init_resource::<Watched>();
        app.init_resource::<UiScale>();
        app.add_systems(
            Update,
            (spawn_missing_knights, sync_rival_waypoints, sync_name_tags).chain(),
        );

        // Simulate a joiner frame where Fighter + Gear arrived before Transform/WizardState/Health.
        let rival = app
            .world_mut()
            .spawn((
                Fighter {
                    owner: PeerId::Netcode(2),
                    name: "Bo".into(),
                    color: 1,
                    team: None,
                },
                Gear::from_loadout(Loadout::Knight),
            ))
            .id();

        for _ in 0..5 {
            app.update();
        }
        assert_eq!(
            app.world_mut()
                .query::<&KnightBody>()
                .iter(app.world())
                .count(),
            1,
            "missing Transform/WizardState must never trigger duplicate knight spawns"
        );
        assert_eq!(
            app.world_mut()
                .query::<&KnightNameTag>()
                .iter(app.world())
                .count(),
            1
        );
        assert_eq!(
            app.world_mut()
                .query::<&KnightRivalWaypoint>()
                .iter(app.world())
                .count(),
            1,
            "rival waypoint must stay alive until the fighter entity is actually despawned"
        );

        // Once the remaining replicated components arrive, the existing knight/waypoint activate.
        app.world_mut().entity_mut(rival).insert((
            Health::full(100),
            WizardState::default(),
            Transform::from_xyz(3.0, 0.9, 0.0),
        ));
        app.update();
        assert_eq!(
            app.world_mut()
                .query::<&KnightBody>()
                .iter(app.world())
                .count(),
            1
        );
        let wp = app
            .world_mut()
            .query_filtered::<&OffscreenWaypoint, With<KnightRivalWaypoint>>()
            .single(app.world())
            .unwrap();
        assert!(wp.enabled);

        // Once the fighter entity itself despawns, both tag and waypoint are cleaned up.
        app.world_mut().despawn(rival);
        app.update();
        assert_eq!(
            app.world_mut()
                .query::<&KnightNameTag>()
                .iter(app.world())
                .count(),
            0
        );
        assert_eq!(
            app.world_mut()
                .query::<&KnightRivalWaypoint>()
                .iter(app.world())
                .count(),
            0
        );
    }

    #[test]
    fn two_bone_ik_preserves_segment_lengths_and_bends_toward_pole() {
        let shoulder = Vec3::new(0.34, 0.26, -0.02);
        let target = Vec3::new(0.40, 0.10, -0.32);
        let pole = Vec3::new(0.85, -0.45, 0.35);
        let (elbow, hand) = solve_two_bone_ik(shoulder, target, pole, UPPER_ARM_LEN, FOREARM_LEN);

        assert!((hand - target).length() < 1e-4);
        assert!(((elbow - shoulder).length() - UPPER_ARM_LEN).abs() < 1e-4);
        assert!(((hand - elbow).length() - FOREARM_LEN).abs() < 1e-4);
        // Elbow bends outward (+X) in the direction of the pole hint.
        assert!(elbow.x > shoulder.x);
    }

    #[test]
    fn two_bone_ik_clamps_unreachable_and_collapsed_targets_without_nan() {
        let shoulder = Vec3::new(0.34, 0.26, 0.0);
        let pole = Vec3::new(0.85, -0.45, 0.35);

        let (far_elbow, far_hand) = solve_two_bone_ik(
            shoulder,
            shoulder + Vec3::NEG_Z * 5.0,
            pole,
            UPPER_ARM_LEN,
            FOREARM_LEN,
        );
        assert!(far_elbow.is_finite() && far_hand.is_finite());
        assert!((far_hand - shoulder).length() <= UPPER_ARM_LEN + FOREARM_LEN);
        assert!(((far_elbow - shoulder).length() - UPPER_ARM_LEN).abs() < 1e-3);

        let (near_elbow, near_hand) =
            solve_two_bone_ik(shoulder, shoulder, pole, UPPER_ARM_LEN, FOREARM_LEN);
        assert!(near_elbow.is_finite() && near_hand.is_finite());
        assert!(((near_elbow - shoulder).length() - UPPER_ARM_LEN).abs() < 1e-3);
    }
}
