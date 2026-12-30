//! Floating Fallen Wizard avatars (with 2-bone IK arms, staff crystal, spellbook, and rune halo),
//! local targeting reticle, and slowed-fighter frost rings.

use std::f32::consts::PI;

use avian3d::prelude::SpatialQuery;
use bevy::light::NotShadowCaster;
use bevy::prelude::*;
use lightyear::prelude::input::native::InputMarker;
use lightyear::prelude::{LocalTimeline, Tick};

use super::spells::{spawn_debris_burst, spawn_wave};
use super::{FROST_COLOR, VORTEX_COLOR, WizardVfxMeshes, spell_color};
use crate::PHASE;
use crate::body::{CombatState, Fighter, FighterState, Health};
use crate::melee_input::{LookAngles, MeleeInput};
use crate::visuals::knights::{FOREARM_LEN, UPPER_ARM_LEN, place_limb, solve_two_bone_ik};
use crate::wizard::{WizardState, resolve_spell_target};
use smocka_shared::minigames::bursts::spawn_flash_light;
use smocka_shared::minigames::effect_materials::EffectMaterials;
use smocka_shared::minigames::gltf_models::{TeamColorTint, attach_glb_or_mesh};
use smocka_shared::minigames::lighting::brighter;
use smocka_shared::minigames::model::Model;
use smocka_shared::players::player_color;

const CAST_ANIM_SECS: f32 = 0.35;

// These match the models: see `tools/make_wizard_models.py`.
/// The right shoulder. The left one is its mirror image.
const WIZARD_SHOULDER: Vec3 = Vec3::new(0.25, 0.24, -0.02);
/// How far up the staff its crystal is.
const ORB_HEIGHT: f32 = 0.90;
const ORB_SIZE: Vec3 = Vec3::new(0.105, 0.135, 0.105);
const ORB_COLOR: Color = Color::srgb(0.78, 0.48, 1.0);
/// Just below the boots.
const HALO_Y: f32 = -0.95;

/// The models a wizard is put together from.
#[derive(Clone, Copy)]
enum WizardPart {
    /// Everything that doesn't move by itself, from the hat to the boots.
    Body,
    /// From the shoulder along `-Z` to the elbow, for either side.
    UpperArm,
    /// From the elbow along `-Z` to a fist round something upright, for either side.
    Forearm,
    /// Along `+Y`, held at its origin.
    Staff,
    /// Open, with its pages up and its reader towards `+Z`.
    Tome,
    /// The rune circle below its feet.
    Halo,
}

impl WizardPart {
    const fn glb_path(self) -> &'static str {
        match self {
            Self::Body => "minigames/melee/wizard.glb",
            Self::UpperArm => "minigames/melee/wizard_upper_arm.glb",
            Self::Forearm => "minigames/melee/wizard_forearm.glb",
            Self::Staff => "minigames/melee/wizard_staff.glb",
            Self::Tome => "minigames/melee/wizard_tome.glb",
            Self::Halo => "minigames/melee/wizard_halo.glb",
        }
    }

    /// A plain version in simple shapes, for when the `.glb` is missing.
    fn fallback(self, color: Color) -> Model {
        const DARK: Color = Color::srgb(0.17, 0.14, 0.33);
        const GOLD: Color = Color::srgb(0.86, 0.68, 0.24);
        const WOOD: Color = Color::srgb(0.36, 0.22, 0.12);
        const PAPER: Color = Color::srgb(0.93, 0.86, 0.69);
        let mut m = Model::default();
        match self {
            Self::Body => {
                m.add(
                    Cone::new(0.44, 1.32),
                    color,
                    Transform::from_xyz(0.0, -0.10, 0.0),
                );
                m.add(Sphere::new(0.24), DARK, Transform::from_xyz(0.0, 0.52, 0.0));
                m.add(
                    Cylinder::new(0.45, 0.05),
                    color,
                    Transform::from_xyz(0.0, 0.70, 0.0),
                );
                m.add(
                    Cone::new(0.27, 0.68),
                    color,
                    Transform::from_xyz(0.0, 1.04, 0.0),
                );
            }
            Self::UpperArm => m.add_stick(Vec3::ZERO, Vec3::NEG_Z * UPPER_ARM_LEN, 0.07, color),
            Self::Forearm => m.add_stick(Vec3::ZERO, Vec3::NEG_Z * FOREARM_LEN, 0.06, color),
            Self::Staff => m.add_stick(Vec3::NEG_Y * 0.8, Vec3::Y * 0.8, 0.03, WOOD),
            Self::Tome => m.add(Cuboid::new(0.34, 0.04, 0.24), PAPER, Transform::IDENTITY),
            Self::Halo => m.add(Torus::new(0.71, 0.75), GOLD, Transform::IDENTITY),
        }
        m
    }
}

/// Floating 3D wizard avatar synced to an eliminated [`Fighter`]'s [`WizardState`].
#[derive(Component)]
pub(super) struct WizardAvatar {
    target: Entity,
    halo: Entity,
    staff: Entity,
    tome: Entity,
    /// The right one, then the left.
    arms: [WizardArm; 2],
    orb: Entity,
    orb_mat: Handle<StandardMaterial>,
    last_cast: Option<Tick>,
    cast_flash: f32,
    cast_color: Color,
    ascended: bool,
}

/// A sleeve in two halves, the lower one with the hand.
struct WizardArm {
    /// `1.0` for the right one, `-1.0` for the left.
    side: f32,
    upper: Entity,
    forearm: Entity,
}

/// Arcane ground targeting ring shown only to the local player while in wizard form.
#[derive(Component)]
pub(super) struct WizardReticle {
    inner_ring: Entity,
}

/// Glowing frost aura ring around a living fighter currently slowed by a wizard spell.
#[derive(Component)]
pub(super) struct SlowAura(Entity);

pub(super) fn spawn_reticle(
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut commands: Commands,
) {
    let outer_mat = materials.add(StandardMaterial {
        base_color: brighter(Color::srgba(0.84, 0.56, 1.0, 0.85), 4.5),
        unlit: true,
        alpha_mode: AlphaMode::Blend,
        ..default()
    });
    let inner_mat = materials.add(StandardMaterial {
        base_color: brighter(Color::srgba(1.0, 0.88, 0.42, 0.90), 5.5),
        unlit: true,
        alpha_mode: AlphaMode::Blend,
        ..default()
    });
    let outer_mesh = meshes.add(
        Torus::new(1.36, 1.45)
            .mesh()
            .minor_resolution(8)
            .major_resolution(32),
    );
    let inner_mesh = meshes.add(
        Torus::new(0.48, 0.55)
            .mesh()
            .minor_resolution(8)
            .major_resolution(24),
    );

    let inner = commands
        .spawn((
            Mesh3d(inner_mesh),
            MeshMaterial3d(inner_mat),
            NotShadowCaster,
            Transform::from_xyz(0.0, 0.06, 0.0),
        ))
        .id();

    commands
        .spawn((
            WizardReticle { inner_ring: inner },
            Mesh3d(outer_mesh),
            MeshMaterial3d(outer_mat),
            NotShadowCaster,
            Transform::from_xyz(0.0, 0.12, 0.0),
            Visibility::Hidden,
            DespawnOnExit(PHASE),
        ))
        .add_child(inner);
}

pub(super) fn spawn_missing_wizard_avatars(
    assets: Res<AssetServer>,
    fighters: Query<(Entity, &Fighter)>,
    existing: Query<&WizardAvatar>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut commands: Commands,
) {
    for (entity, fighter) in &fighters {
        if existing.iter().any(|a| a.target == entity) {
            continue;
        }
        let color = player_color(fighter.color);
        let tint = TeamColorTint::new(color);
        let fallback_mat = materials.add(StandardMaterial {
            perceptual_roughness: 0.6,
            ..default()
        });
        let orb_mat = materials.add(StandardMaterial {
            base_color: brighter(ORB_COLOR, 7.0),
            unlit: true,
            ..default()
        });

        let root = commands
            .spawn((
                Transform::default(),
                Visibility::Hidden,
                DespawnOnExit(PHASE),
            ))
            .id();
        let mut attach = |part: WizardPart, tint: TeamColorTint, at: Transform| {
            let model = commands
                .spawn((at, Visibility::Inherited, ChildOf(root)))
                .id();
            attach_glb_or_mesh(
                &mut commands,
                &assets,
                model,
                part.glb_path(),
                tint,
                || meshes.add(part.fallback(color).build()),
                fallback_mat.clone(),
            );
            model
        };

        attach(WizardPart::Body, tint, Transform::IDENTITY);
        let halo = attach(
            WizardPart::Halo,
            tint.without_shadow(),
            Transform::from_xyz(0.0, HALO_Y, 0.0),
        );
        let (staff_pose, tome_pose) = held_items(0.0, 0.0);
        let staff = attach(WizardPart::Staff, tint, staff_pose);
        let tome = attach(WizardPart::Tome, tint, tome_pose);
        let arms = [1.0, -1.0].map(|side| WizardArm {
            side,
            upper: attach(WizardPart::UpperArm, tint, Transform::IDENTITY),
            forearm: attach(WizardPart::Forearm, tint, Transform::IDENTITY),
        });

        // The crystal between the staff's claws isn't part of its model, as it lights up in the
        // colour of each spell.
        let orb = commands
            .spawn((
                Mesh3d(meshes.add(Sphere::new(1.0).mesh().ico(0).unwrap())),
                MeshMaterial3d(orb_mat.clone()),
                NotShadowCaster,
                orb_pose(staff_pose, 0.0, 0.0),
                ChildOf(root),
            ))
            .id();

        commands.entity(root).insert(WizardAvatar {
            target: entity,
            halo,
            staff,
            tome,
            arms,
            orb,
            orb_mat,
            last_cast: None,
            cast_flash: 0.0,
            cast_color: VORTEX_COLOR,
            ascended: false,
        });
    }
}

/// Where the wizard holds its staff and has its spellbook, at rest (`cast` is 0) up to the middle of
/// casting a spell (1).
fn held_items(cast: f32, elapsed: f32) -> (Transform, Transform) {
    let staff = Transform::from_xyz(0.46 - cast * 0.08, 0.10 + cast * 0.16, -0.26 - cast * 0.18)
        .with_rotation(Quat::from_rotation_x(-0.35 - cast * 0.85));
    let hover = (elapsed * 1.9).sin() * 0.02;
    let tome = Transform::from_xyz(-0.34, 0.07 + hover + cast * 0.12, -0.36)
        .with_rotation(Quat::from_rotation_x(0.50));
    (staff, tome)
}

/// Where the right hand grips `staff`, and the left one is under `tome`.
fn hand_targets(staff: Transform, tome: Transform) -> [Vec3; 2] {
    [
        staff.transform_point(Vec3::Y * 0.04),
        tome.transform_point(Vec3::NEG_Y * 0.06),
    ]
}

/// The crystal, slowly turning at the top of `staff`. It swells during a cast, within the claws.
fn orb_pose(staff: Transform, cast: f32, elapsed: f32) -> Transform {
    Transform {
        translation: staff.transform_point(Vec3::Y * ORB_HEIGHT),
        rotation: staff.rotation * Quat::from_rotation_y(elapsed * 1.5),
        scale: ORB_SIZE * (1.0 + cast * 0.45 + 0.06 * (elapsed * 6.0).sin()),
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn sync_wizard_avatars(
    time: Res<Time>,
    look: Res<LookAngles>,
    fighters: Query<(
        &Health,
        &FighterState,
        &WizardState,
        Has<InputMarker<MeleeInput>>,
    )>,
    mut avatars: Query<(&mut WizardAvatar, &mut Transform, &mut Visibility)>,
    mut parts: Query<&mut Transform, Without<WizardAvatar>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    vfx_meshes: Option<Res<WizardVfxMeshes>>,
    mut effect_mats: ResMut<EffectMaterials>,
    mut commands: Commands,
) {
    let dt = time.delta_secs();
    let elapsed = time.elapsed_secs();

    for (mut avatar, mut tf, mut vis) in &mut avatars {
        let Ok((health, state, wizard, own)) = fighters.get(avatar.target) else {
            *vis = Visibility::Hidden;
            continue;
        };
        if health.is_alive() || !wizard.active {
            *vis = Visibility::Hidden;
            avatar.ascended = false;
            continue;
        }
        *vis = Visibility::Visible;

        if !avatar.ascended {
            avatar.ascended = true;
            if let Some(vfx_meshes) = vfx_meshes.as_deref() {
                spawn_wave(
                    &mut commands,
                    vfx_meshes,
                    &mut materials,
                    wizard.position,
                    Vec3::splat(0.4),
                    Vec3::new(3.2, 0.6, 3.2),
                    VORTEX_COLOR,
                    0.65,
                    4.0,
                    true,
                );
            }
            spawn_flash_light(
                &mut commands,
                PHASE,
                wizard.position,
                VORTEX_COLOR,
                25_000.0,
                14.0,
                0.35,
            );
        }

        if wizard.last_cast_tick != avatar.last_cast && wizard.last_cast_tick.is_some() {
            avatar.last_cast = wizard.last_cast_tick;
            avatar.cast_flash = CAST_ANIM_SECS;
            avatar.cast_color = spell_color(wizard.last_cast_spell);
            if let Some(vfx_meshes) = vfx_meshes.as_deref() {
                spawn_debris_burst(
                    &mut commands,
                    vfx_meshes,
                    &mut materials,
                    &mut effect_mats,
                    wizard.position + Vec3::Y * 0.4,
                    10,
                    5.5,
                    0.10,
                    avatar.cast_color,
                    true,
                    0.45,
                    4.0,
                );
            }
        }
        avatar.cast_flash = (avatar.cast_flash - dt).max(0.0);

        let bob = (elapsed * 2.8).sin() * 0.16;
        let yaw = if own && look.initialized {
            look.yaw
        } else {
            state.yaw
        };
        tf.translation = wizard.position + Vec3::Y * bob;
        tf.rotation = Quat::from_rotation_y(yaw);

        if let Ok(mut halo_tf) = parts.get_mut(avatar.halo) {
            halo_tf.rotation = Quat::from_rotation_y(elapsed * 2.6);
            halo_tf.scale = Vec3::splat(1.0 + 0.08 * (elapsed * 4.0).sin());
        }

        let cast_t = if avatar.cast_flash > 0.0 {
            ((avatar.cast_flash / CAST_ANIM_SECS) * PI).sin()
        } else {
            0.0
        };
        let (staff_pose, tome_pose) = held_items(cast_t, elapsed);
        for (part, pose) in [
            (avatar.staff, staff_pose),
            (avatar.tome, tome_pose),
            (avatar.orb, orb_pose(staff_pose, cast_t, elapsed)),
        ] {
            if let Ok(mut part_tf) = parts.get_mut(part) {
                *part_tf = pose;
            }
        }
        for (arm, target) in avatar.arms.iter().zip(hand_targets(staff_pose, tome_pose)) {
            let mirror = Vec3::new(arm.side, 1.0, 1.0);
            let shoulder = WIZARD_SHOULDER * mirror;
            let (elbow, hand) = solve_two_bone_ik(
                shoulder,
                target,
                Vec3::new(0.85, -0.45, 0.35) * mirror,
                UPPER_ARM_LEN,
                FOREARM_LEN,
            );
            if let Ok(mut upper_tf) = parts.get_mut(arm.upper) {
                place_limb(&mut upper_tf, shoulder, elbow, Vec3::Y);
            }
            if let Ok(mut forearm_tf) = parts.get_mut(arm.forearm) {
                place_limb(&mut forearm_tf, elbow, hand, Vec3::Y);
            }
        }
        if let Some(mut mat) = materials.get_mut(&avatar.orb_mat) {
            let color = if cast_t > 0.05 {
                avatar.cast_color
            } else {
                ORB_COLOR
            };
            mat.base_color = brighter(color, 7.0 + cast_t * 6.0);
        }
    }
}

pub(super) fn sync_reticle(
    time: Res<Time>,
    look: Res<LookAngles>,
    spatial_query: SpatialQuery,
    own_wizard: Query<(&Health, &FighterState, &WizardState), With<InputMarker<MeleeInput>>>,
    mut reticle: Query<(&WizardReticle, &mut Transform, &mut Visibility)>,
    mut children_tf: Query<&mut Transform, Without<WizardReticle>>,
) {
    let elapsed = time.elapsed_secs();
    let active = own_wizard
        .iter()
        .find(|(h, _, w)| !h.is_alive() && w.active);

    for (ret, mut tf, mut vis) in &mut reticle {
        let Some((_, state, wizard)) = active else {
            *vis = Visibility::Hidden;
            continue;
        };
        let (yaw, pitch) = if look.initialized {
            (look.yaw, look.pitch)
        } else {
            (state.yaw, state.pitch)
        };
        let target = resolve_spell_target(wizard.position, yaw, pitch, &spatial_query);
        *vis = Visibility::Visible;
        tf.translation = target + Vec3::Y * 0.10;
        tf.rotation = Quat::from_rotation_y(elapsed * 1.4);
        tf.scale = Vec3::splat(1.0 + 0.07 * (elapsed * 5.0).sin());
        if let Ok(mut inner_tf) = children_tf.get_mut(ret.inner_ring) {
            inner_tf.rotation = Quat::from_rotation_y(-elapsed * 3.0);
        }
    }
}

pub(super) fn sync_slow_auras(
    time: Res<Time>,
    timeline: Res<LocalTimeline>,
    fighters: Query<(Entity, &Health, &CombatState, &Transform), With<Fighter>>,
    mut auras: Query<(Entity, &SlowAura, &mut Transform, &mut Visibility), Without<Fighter>>,
    vfx_meshes: Option<Res<WizardVfxMeshes>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut commands: Commands,
) {
    let Some(vfx_meshes) = vfx_meshes else {
        return;
    };
    let tick = timeline.tick();
    let elapsed = time.elapsed_secs();

    for (entity, health, combat, tf) in &fighters {
        let slowed = health.is_alive() && combat.is_slowed(tick);
        let existing = auras.iter_mut().find(|(_, aura, ..)| aura.0 == entity);
        if slowed {
            if let Some((_, _, mut aura_tf, mut vis)) = existing {
                *vis = Visibility::Visible;
                aura_tf.translation = tf.translation - Vec3::Y * 0.78;
                aura_tf.rotation = Quat::from_rotation_y(elapsed * 3.2);
                aura_tf.scale = Vec3::splat(1.0 + 0.08 * (elapsed * 6.0).sin());
            } else {
                let mat = materials.add(StandardMaterial {
                    base_color: brighter(FROST_COLOR, 4.5),
                    unlit: true,
                    alpha_mode: AlphaMode::Blend,
                    ..default()
                });
                commands.spawn((
                    SlowAura(entity),
                    Mesh3d(vfx_meshes.slow_aura.clone()),
                    MeshMaterial3d(mat),
                    NotShadowCaster,
                    Transform::from_translation(tf.translation - Vec3::Y * 0.78),
                    DespawnOnExit(PHASE),
                ));
            }
        } else if let Some((_, _, _, mut vis)) = existing {
            *vis = Visibility::Hidden;
        }
    }
}

#[cfg(test)]
mod tests {
    use bevy::math::Vec3;

    use super::{WIZARD_SHOULDER, hand_targets, held_items};
    use crate::visuals::knights::{FOREARM_LEN, UPPER_ARM_LEN};

    #[test]
    fn wizards_hands_reach_what_they_hold() {
        let reach = UPPER_ARM_LEN + FOREARM_LEN - 0.005;
        for step in 0..=20 {
            let cast = step as f32 / 20.0;
            for elapsed in [0.0, 0.8, 2.5] {
                let (staff, tome) = held_items(cast, elapsed);
                let [right, left] = hand_targets(staff, tome);
                let left_shoulder = WIZARD_SHOULDER * Vec3::new(-1.0, 1.0, 1.0);
                assert!(right.distance(WIZARD_SHOULDER) < reach, "staff at {cast}");
                assert!(left.distance(left_shoulder) < reach, "book at {cast}");
            }
        }
    }
}
