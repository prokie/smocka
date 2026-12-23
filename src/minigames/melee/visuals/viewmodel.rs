//! First-person weapon and shield rig attached to the camera, swapping meshes when gear changes
//! and animating walk sway, directional slashes, spear thrusts, shield raises and stagger recoil.

use avian3d::prelude::LinearVelocity;
use bevy::light::NotShadowCaster;
use bevy::prelude::*;
use lightyear::prelude::LocalTimeline;
use lightyear::prelude::input::native::InputMarker;

use super::weapons::{shield_glb_path, shield_model, weapon_glb_path, weapon_model};
use crate::minigames::gltf_models::{TeamColorTint, attach_glb_or_mesh, clear_model};
use crate::minigames::impact::unfrozen;
use crate::minigames::melee::body::{CombatState, Fighter, Gear, Health};
use crate::minigames::melee::config::WALK_SPEED;
use crate::minigames::melee::loadout::{ShieldKind, WeaponKind};
use crate::minigames::melee::spectate::Watched;
use crate::minigames::melee::{MeleeInput, PHASE};
use crate::players::{local_peer_id, player_color};
use lightyear::prelude::{Client, Connected, LocalId};

const WEAPON_REST: Vec3 = Vec3::new(0.34, -0.34, -0.58);
const SHIELD_REST: Vec3 = Vec3::new(-0.34, -0.28, -0.50);
const SHIELD_BLOCK: Vec3 = Vec3::new(-0.14, -0.14, -0.44);

#[derive(Component, Default)]
pub(super) struct ViewWeapon {
    shown: Option<(WeaponKind, u8)>,
    pace: f32,
}

#[derive(Component, Default)]
pub(super) struct ViewShield {
    shown: Option<(Option<ShieldKind>, u8)>,
    block_blend: f32,
}

/// First-person viewmodel animations.
pub(super) struct ViewModelPlugin;

impl Plugin for ViewModelPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (sync_view_gear, animate_view_rig.run_if(unfrozen)).run_if(in_state(PHASE)),
        );
    }
}

pub(super) fn spawn_view_rig(commands: &mut Commands, camera: Entity) {
    let weapon = commands
        .spawn((
            ViewWeapon::default(),
            Transform::from_translation(WEAPON_REST),
            Visibility::Hidden,
            NotShadowCaster,
        ))
        .id();
    let shield = commands
        .spawn((
            ViewShield::default(),
            Transform::from_translation(SHIELD_REST),
            Visibility::Hidden,
            NotShadowCaster,
        ))
        .id();
    commands.entity(camera).add_children(&[weapon, shield]);
}

#[allow(clippy::too_many_arguments)]
fn sync_view_gear(
    assets: Res<AssetServer>,
    watched: Res<Watched>,
    local_client: Query<&LocalId, (With<Client>, With<Connected>)>,
    fighters: Query<(&Fighter, &Gear, &Health, Has<InputMarker<MeleeInput>>)>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut weapon_q: Query<(Entity, &mut ViewWeapon, &mut Visibility), Without<ViewShield>>,
    mut shield_q: Query<(Entity, &mut ViewShield, &mut Visibility), Without<ViewWeapon>>,
    mut commands: Commands,
) {
    let you = local_peer_id(&local_client);
    let own_alive = you.is_some_and(|you| {
        fighters
            .iter()
            .any(|(f, _, h, _)| f.owner == you && h.is_alive())
    });
    let active = fighters
        .iter()
        .find(|(f, _, h, own)| h.is_alive() && watched.sees_through(f, *own, own_alive));

    let mat = materials.add(StandardMaterial {
        base_color: Color::WHITE,
        perceptual_roughness: 0.45,
        metallic: 0.35,
        ..default()
    });

    for (entity, mut vw, mut vis) in &mut weapon_q {
        let Some((fighter, gear, _, _)) = active else {
            *vis = Visibility::Hidden;
            continue;
        };
        *vis = Visibility::Visible;
        let key = (gear.weapon, fighter.color);
        if vw.shown != Some(key) {
            vw.shown = Some(key);
            attach_glb_or_mesh(
                &mut commands,
                &assets,
                entity,
                weapon_glb_path(gear.weapon),
                TeamColorTint {
                    color: player_color(fighter.color),
                    no_shadow: true,
                },
                || meshes.add(weapon_model(gear.weapon).build()),
                mat.clone(),
            );
        }
    }

    for (entity, mut vs, mut vis) in &mut shield_q {
        let Some((fighter, gear, _, _)) = active else {
            *vis = Visibility::Hidden;
            continue;
        };
        let key = (gear.shield, fighter.color);
        if vs.shown != Some(key) {
            vs.shown = Some(key);
            if let Some(shield) = gear.shield {
                let color = player_color(fighter.color);
                attach_glb_or_mesh(
                    &mut commands,
                    &assets,
                    entity,
                    shield_glb_path(shield),
                    TeamColorTint {
                        color,
                        no_shadow: true,
                    },
                    || meshes.add(shield_model(shield, color).build()),
                    mat.clone(),
                );
            } else {
                clear_model(&mut commands, entity);
            }
        }
        *vis = if gear.shield.is_some() {
            Visibility::Visible
        } else {
            Visibility::Hidden
        };
    }
}

type ViewFighterRow<'w> = (
    &'w Fighter,
    &'w CombatState,
    &'w Gear,
    &'w Health,
    Option<&'w LinearVelocity>,
    Has<InputMarker<MeleeInput>>,
);

#[allow(clippy::too_many_arguments)]
fn animate_view_rig(
    time: Res<Time>,
    fixed: Res<Time<Fixed>>,
    timeline: Res<LocalTimeline>,
    watched: Res<Watched>,
    local_client: Query<&LocalId, (With<Client>, With<Connected>)>,
    fighters: Query<ViewFighterRow>,
    mut weapon_q: Query<(&mut ViewWeapon, &mut Transform), Without<ViewShield>>,
    mut shield_q: Query<(&mut ViewShield, &mut Transform), Without<ViewWeapon>>,
) {
    let you = local_peer_id(&local_client);
    let own_alive = you.is_some_and(|you| {
        fighters
            .iter()
            .any(|(f, _, _, h, _, _)| f.owner == you && h.is_alive())
    });
    let Some((_, combat, gear, _, vel, _)) = fighters
        .iter()
        .find(|(f, _, _, h, _, own)| h.is_alive() && watched.sees_through(f, *own, own_alive))
    else {
        return;
    };
    let dt = time.delta_secs();
    let t = time.elapsed_secs();
    let tick = timeline.tick();
    let fixed_dt = fixed.timestep().as_secs_f32();
    let speed_frac = vel
        .map_or(0.0, |v| v.0.with_y(0.0).length() / WALK_SPEED)
        .clamp(0.0, 1.0);

    for (mut vw, mut tf) in &mut weapon_q {
        vw.pace += (speed_frac - vw.pace) * (8.0 * dt).min(1.0);
        let sway = Vec3::new((t * 9.0).sin() * 0.015, (t * 18.0).abs() * -0.012, 0.0) * vw.pace;

        let mut pos = WEAPON_REST + sway;
        let mut rot = Quat::from_euler(EulerRot::YXZ, 0.12, -0.32, 0.08);

        if combat.is_staggered(tick) {
            pos += Vec3::new(0.18, -0.22, 0.10);
            rot *= Quat::from_rotation_x(-0.85) * Quat::from_rotation_z(-0.55);
        } else if let Some(p) = combat.swing_progress(tick, fixed_dt) {
            let side = if combat.swing_side >= 0 { 1.0 } else { -1.0 };
            if gear.weapon == WeaponKind::Spear {
                let thrust = (p * std::f32::consts::PI).sin();
                pos += Vec3::new(-0.08 * thrust, 0.06 * thrust, -0.45 * thrust);
                rot = Quat::from_euler(EulerRot::YXZ, 0.0, -1.25, 0.0);
            } else if matches!(gear.weapon, WeaponKind::Greatsword | WeaponKind::Halberd) {
                let chop = if p < 0.35 {
                    -(p / 0.35) * 0.9
                } else {
                    let s = ((p - 0.35) / 0.65).clamp(0.0, 1.0);
                    -0.9 + s * 2.4
                };
                pos += Vec3::new(-0.12, 0.18 - chop.max(0.0) * 0.14, -0.24 * chop.max(0.0));
                rot = Quat::from_euler(EulerRot::YXZ, 0.05 * side, -0.4 - chop * 0.9, 0.08 * side);
            } else {
                let swing = if p < 0.30 {
                    -(p / 0.30) * 0.65
                } else {
                    let s = ((p - 0.30) / 0.70).clamp(0.0, 1.0);
                    -0.65 + (s * std::f32::consts::FRAC_PI_2).sin() * 2.1
                };
                pos += Vec3::new(
                    -0.28 * side * swing.max(0.0),
                    0.06 * (p * std::f32::consts::PI).sin(),
                    -0.18 * (p * std::f32::consts::PI).sin(),
                );
                rot *= Quat::from_rotation_y(swing * side * 0.95)
                    * Quat::from_rotation_x(-swing * 0.65);
            }
        } else if combat.blocking && gear.shield.is_none() {
            // Blade guard pose when holding no shield.
            pos = Vec3::new(0.02, -0.14, -0.44);
            rot = Quat::from_euler(EulerRot::YXZ, 0.0, 0.0, 1.15);
        }

        tf.translation = pos;
        tf.rotation = rot;
    }

    for (mut vs, mut tf) in &mut shield_q {
        let target = if combat.blocking && !combat.is_staggered(tick) {
            1.0
        } else {
            0.0
        };
        vs.block_blend += (target - vs.block_blend) * (14.0 * dt).min(1.0);
        let pos = SHIELD_REST.lerp(SHIELD_BLOCK, vs.block_blend);
        let rot = Quat::from_rotation_y(0.28_f32.lerp(-0.18, vs.block_blend));
        tf.translation = pos;
        tf.rotation = rot;
    }
}
