//! Procedural 3D medieval weapon and shield [`Model`] builders shared by third-person knights and
//! arena weapon racks, plus optional Blender `.glb` asset paths.
//!
//! Dropping a `.glb` at any of the paths below automatically overrides the procedural fallback
//! (hot-reloaded in dev builds, embedded in release builds by `build.rs`):
//! - Weapons (`+Y` up, handle origin at `(0, 0, 0)`, blade/head pointing `+Y`):
//!   - `assets/minigames/melee/longsword.glb`
//!   - `assets/minigames/melee/battle_axe.glb`
//!   - `assets/minigames/melee/spear.glb`
//!   - `assets/minigames/melee/mace.glb`
//!   - `assets/minigames/melee/greatsword.glb`
//!   - `assets/minigames/melee/halberd.glb`
//! - Shields (`+Y` up, centre origin, front facing `-Z`):
//!   - `assets/minigames/melee/buckler.glb`
//!   - `assets/minigames/melee/heater_shield.glb`
//!   - `assets/minigames/melee/tower_shield.glb`
//! - Knight torso/helm (`+Y` up, capsule centre at `(0, 0, 0)`, front facing `-Z`):
//!   - `assets/minigames/melee/knight.glb`
//! - Knight leg (`+Y` up, hip pivot at `(0, 0, 0)`, boot sole at `y = -0.72`, toe facing `-Z`):
//!   - `assets/minigames/melee/knight_leg.glb`
//!
//! Name any tintable material `TeamColor` (or `TeamColor.001`) in Blender to have it tinted with
//! the owning player's or team's colour on spawn.

use std::f32::consts::FRAC_PI_2;

use bevy::prelude::*;

use crate::minigames::melee::loadout::{ShieldKind, WeaponKind};
use crate::minigames::model::{Model, Rounded};

/// Optional `.glb` override for third-person knight bodies.
pub(super) const KNIGHT_GLB_PATH: &str = "minigames/melee/knight.glb";

/// Optional `.glb` override for third-person knight legs (hip pivot at origin).
pub(super) const KNIGHT_LEG_GLB_PATH: &str = "minigames/melee/knight_leg.glb";

/// Optional `.glb` override path under `assets/` for `weapon`.
pub(super) const fn weapon_glb_path(weapon: WeaponKind) -> &'static str {
    match weapon {
        WeaponKind::Longsword => "minigames/melee/longsword.glb",
        WeaponKind::BattleAxe => "minigames/melee/battle_axe.glb",
        WeaponKind::Spear => "minigames/melee/spear.glb",
        WeaponKind::Mace => "minigames/melee/mace.glb",
        WeaponKind::Greatsword => "minigames/melee/greatsword.glb",
        WeaponKind::Halberd => "minigames/melee/halberd.glb",
    }
}

/// Optional `.glb` override path under `assets/` for `shield`.
pub(super) const fn shield_glb_path(shield: ShieldKind) -> &'static str {
    match shield {
        ShieldKind::Buckler => "minigames/melee/buckler.glb",
        ShieldKind::Heater => "minigames/melee/heater_shield.glb",
        ShieldKind::Tower => "minigames/melee/tower_shield.glb",
    }
}

const STEEL: Color = Color::srgb(0.70, 0.74, 0.80);
const DARK_STEEL: Color = Color::srgb(0.28, 0.30, 0.35);
const GOLD: Color = Color::srgb(0.86, 0.68, 0.24);
const WOOD: Color = Color::srgb(0.42, 0.26, 0.14);
const LEATHER: Color = Color::srgb(0.28, 0.17, 0.10);

/// Build a procedural model for `weapon`, handle centred near origin and pointing toward `+Y`.
pub(super) fn weapon_model(weapon: WeaponKind) -> Model {
    let mut m = Model::default();
    let boxy = |x: f32, y: f32, z: f32| Rounded::new(Vec3::new(x, y, z), 0.25, 0.25);

    match weapon {
        WeaponKind::Longsword => {
            m.add(
                Cylinder::new(0.022, 0.22).mesh().resolution(10),
                LEATHER,
                Transform::from_xyz(0.0, 0.05, 0.0),
            );
            m.add(
                Sphere::new(0.036).mesh().ico(1).unwrap(),
                GOLD,
                Transform::from_xyz(0.0, -0.07, 0.0),
            );
            m.add(
                boxy(0.14, 0.018, 0.022),
                GOLD,
                Transform::from_xyz(0.0, 0.16, 0.0),
            );
            m.add(
                boxy(0.038, 0.44, 0.012),
                STEEL,
                Transform::from_xyz(0.0, 0.60, 0.0),
            );
            m.add(
                Cone::new(0.038, 0.14).mesh().resolution(4),
                STEEL,
                Transform::from_xyz(0.0, 1.11, 0.0),
            );
        }
        WeaponKind::Greatsword => {
            m.add(
                Cylinder::new(0.026, 0.34).mesh().resolution(10),
                LEATHER,
                Transform::from_xyz(0.0, 0.04, 0.0),
            );
            m.add(
                Sphere::new(0.044).mesh().ico(1).unwrap(),
                GOLD,
                Transform::from_xyz(0.0, -0.14, 0.0),
            );
            m.add(
                boxy(0.22, 0.024, 0.028),
                GOLD,
                Transform::from_xyz(0.0, 0.21, 0.0),
            );
            m.add(
                boxy(0.056, 0.62, 0.015),
                STEEL,
                Transform::from_xyz(0.0, 0.84, 0.0),
            );
            m.add(
                Cone::new(0.056, 0.20).mesh().resolution(4),
                STEEL,
                Transform::from_xyz(0.0, 1.56, 0.0),
            );
        }
        WeaponKind::BattleAxe => {
            m.add(
                Cylinder::new(0.025, 1.18).mesh().resolution(10),
                WOOD,
                Transform::from_xyz(0.0, 0.45, 0.0),
            );
            m.add(
                boxy(0.05, 0.10, 0.045),
                DARK_STEEL,
                Transform::from_xyz(0.0, 0.88, 0.0),
            );
            for side in [-1.0, 1.0] {
                m.add(
                    boxy(0.14, 0.18, 0.014),
                    STEEL,
                    Transform::from_xyz(side * 0.15, 0.88, 0.0),
                );
            }
            m.add(
                Cone::new(0.032, 0.14).mesh().resolution(6),
                STEEL,
                Transform::from_xyz(0.0, 1.10, 0.0),
            );
        }
        WeaponKind::Spear => {
            m.add(
                Cylinder::new(0.020, 1.85).mesh().resolution(10),
                WOOD,
                Transform::from_xyz(0.0, 0.72, 0.0),
            );
            m.add(
                Cylinder::new(0.028, 0.10).mesh().resolution(10),
                DARK_STEEL,
                Transform::from_xyz(0.0, 1.62, 0.0),
            );
            m.add(
                Cone::new(0.042, 0.28).mesh().resolution(4),
                STEEL,
                Transform::from_xyz(0.0, 1.81, 0.0),
            );
        }
        WeaponKind::Mace => {
            m.add(
                Cylinder::new(0.022, 0.78).mesh().resolution(10),
                WOOD,
                Transform::from_xyz(0.0, 0.30, 0.0),
            );
            m.add(
                Sphere::new(0.095).mesh().ico(1).unwrap(),
                DARK_STEEL,
                Transform::from_xyz(0.0, 0.74, 0.0),
            );
            for i in 0..6 {
                let angle = i as f32 * std::f32::consts::TAU / 6.0;
                m.add(
                    boxy(0.022, 0.085, 0.055),
                    STEEL,
                    Transform::from_xyz(angle.cos() * 0.075, 0.74, angle.sin() * 0.075)
                        .with_rotation(Quat::from_rotation_y(-angle)),
                );
            }
        }
        WeaponKind::Halberd => {
            m.add(
                Cylinder::new(0.024, 2.0).mesh().resolution(10),
                WOOD,
                Transform::from_xyz(0.0, 0.80, 0.0),
            );
            m.add(
                boxy(0.16, 0.18, 0.015),
                STEEL,
                Transform::from_xyz(0.14, 1.56, 0.0),
            );
            m.add(
                Cone::new(0.032, 0.18).mesh().resolution(4),
                STEEL,
                Transform::from_xyz(-0.12, 1.56, 0.0)
                    .with_rotation(Quat::from_rotation_z(FRAC_PI_2)),
            );
            m.add(
                Cone::new(0.04, 0.34).mesh().resolution(4),
                STEEL,
                Transform::from_xyz(0.0, 1.94, 0.0),
            );
        }
    }
    m.shade(-0.2, 1.6);
    m
}

/// Build a procedural model for `shield` tinted with `color`, facing `-Z`.
pub(super) fn shield_model(shield: ShieldKind, color: Color) -> Model {
    let mut m = Model::default();
    let boxy = |x: f32, y: f32, z: f32| Rounded::new(Vec3::new(x, y, z), 0.35, 0.35);

    match shield {
        ShieldKind::Buckler => {
            let disc = Cylinder::new(0.22, 0.035).mesh().resolution(16);
            m.add(
                disc,
                color,
                Transform::IDENTITY.with_rotation(Quat::from_rotation_x(FRAC_PI_2)),
            );
            m.add(
                Cylinder::new(0.235, 0.024).mesh().resolution(16),
                STEEL,
                Transform::from_xyz(0.0, 0.0, 0.008)
                    .with_rotation(Quat::from_rotation_x(FRAC_PI_2)),
            );
            m.add(
                Sphere::new(0.065).mesh().ico(1).unwrap(),
                GOLD,
                Transform::from_xyz(0.0, 0.0, -0.025),
            );
        }
        ShieldKind::Heater => {
            m.add(boxy(0.28, 0.34, 0.028), STEEL, Transform::IDENTITY);
            m.add(
                boxy(0.24, 0.30, 0.032),
                color,
                Transform::from_xyz(0.0, 0.0, -0.004),
            );
            m.add(
                boxy(0.04, 0.26, 0.038),
                GOLD,
                Transform::from_xyz(0.0, 0.0, -0.008),
            );
            m.add(
                boxy(0.20, 0.04, 0.038),
                GOLD,
                Transform::from_xyz(0.0, 0.04, -0.008),
            );
        }
        ShieldKind::Tower => {
            m.add(boxy(0.36, 0.56, 0.036), STEEL, Transform::IDENTITY);
            m.add(
                boxy(0.31, 0.50, 0.040),
                color,
                Transform::from_xyz(0.0, 0.0, -0.005),
            );
            m.add(
                Sphere::new(0.07).mesh().ico(1).unwrap(),
                GOLD,
                Transform::from_xyz(0.0, 0.06, -0.035),
            );
        }
    }
    m.shade(-0.6, 0.6);
    m
}
