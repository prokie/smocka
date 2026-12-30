//! Pure, unit-testable pose solver for animated medieval knights (legs, torso coil, 3-phase
//! weapon swings, shield/blade guard, hit flinch, stagger, and 2-bone arm IK).

use std::f32::consts::PI;

use bevy::prelude::*;

use super::{
    FOREARM_LEN, LEFT_SHOULDER, RIGHT_SHOULDER, SHIELD_BLOCK_POS, SHIELD_REST_POS, UPPER_ARM_LEN,
    WEAPON_REST_POS, WEAPON_REST_ROT, solve_two_bone_ik,
};
use crate::body::SwingPhase;
use crate::combat::{HitKind, active_sweep_curve};
use crate::loadout::WeaponKind;

/// Snapshot of kinematic and combat animation parameters for one knight frame.
#[derive(Debug, Clone, Copy)]
pub(super) struct KnightPoseInput {
    pub pace: f32,
    pub forward_share: f32,
    pub strafe_share: f32,
    pub move_share: f32,
    pub block_blend: f32,
    pub flinch_curve: f32,
    pub flinch_side: f32,
    pub flinch_kind: HitKind,
    pub recoil_curve: f32,
    pub staggered: bool,
    pub swing_phase: Option<SwingPhase>,
    pub swing_side: i8,
    pub active_weapon: WeaponKind,
    pub equipped_weapon: WeaponKind,
    pub has_shield: bool,
    pub parry_active: bool,
}

/// Solved local-space transforms and 2-bone IK arm joints `(shoulder, elbow, hand)` for one
/// knight frame.
#[derive(Debug, Clone, Copy)]
pub(super) struct KnightPose {
    pub left_leg_rot: Quat,
    pub right_leg_rot: Quat,
    pub torso: Transform,
    pub weapon: Transform,
    pub shield: Transform,
    pub right_arm: (Vec3, Vec3, Vec3),
    pub left_arm: (Vec3, Vec3, Vec3),
}

/// Compute every articulated part pose for a knight from pure animation state.
pub(super) fn compute_knight_pose(input: &KnightPoseInput) -> KnightPose {
    let stride_dir = if input.forward_share < -0.15 {
        -1.0
    } else {
        1.0
    };
    let stride = input.pace.sin() * 0.55 * input.move_share * stride_dir;
    let strafe_leg = input.pace.sin() * 0.22 * input.strafe_share.abs();
    let bob = (input.pace * 2.0).sin().abs() * 0.045 * input.move_share;

    let lunge_stance = match input.swing_phase {
        Some(SwingPhase::Active(t)) => (t * PI).sin() * 0.34,
        _ => 0.0,
    };
    let left_leg_rot = Quat::from_euler(
        EulerRot::XYZ,
        stride + lunge_stance,
        0.0,
        strafe_leg * input.strafe_share.signum(),
    );
    let right_leg_rot = Quat::from_euler(
        EulerRot::XYZ,
        -stride - lunge_stance,
        0.0,
        -strafe_leg * input.strafe_share.signum(),
    );

    let side = if input.swing_side >= 0 { 1.0 } else { -1.0 };
    let two_handed = input.equipped_weapon.is_two_handed();
    const BASELINE_SLASH_HALF_DEG: f32 = WeaponKind::Longsword.stats().cone_half_angle_deg;
    let arc_scale = input.active_weapon.stats().cone_half_angle_deg / BASELINE_SLASH_HALF_DEG;
    let is_mace = input.active_weapon == WeaponKind::Mace;
    let is_spear = input.active_weapon == WeaponKind::Spear;

    let torso = compute_torso_pose(input, side, arc_scale, is_spear, bob);
    let weapon = compute_weapon_pose(input, side, arc_scale, is_mace, is_spear, bob);
    let shield = compute_shield_pose(input, bob);

    let r_shoulder = torso.transform_point(RIGHT_SHOULDER);
    let l_shoulder = torso.transform_point(LEFT_SHOULDER);
    let r_hand_target = weapon.transform_point(Vec3::new(0.0, 0.04, 0.0));
    let l_hand_target = if input.has_shield {
        shield.transform_point(Vec3::new(0.0, 0.0, 0.06))
    } else if two_handed && !input.staggered {
        let grip_y = if input.equipped_weapon == WeaponKind::Greatsword {
            -0.10
        } else {
            -0.06
        };
        weapon.transform_point(Vec3::new(0.0, grip_y, 0.0))
    } else if input.staggered {
        l_shoulder + Vec3::new(-0.24, -0.10, -0.14)
    } else {
        let flinch_out = if input.flinch_kind == HitKind::Blocked {
            0.0
        } else {
            -0.08 * input.flinch_curve
        };
        Vec3::new(-0.36 + flinch_out, 0.02 + bob * 0.4, -0.14 + stride * 0.16)
    };

    let (r_elbow, r_hand) = solve_two_bone_ik(
        r_shoulder,
        r_hand_target,
        Vec3::new(0.85, -0.45, 0.35),
        UPPER_ARM_LEN,
        FOREARM_LEN,
    );
    let (l_elbow, l_hand) = solve_two_bone_ik(
        l_shoulder,
        l_hand_target,
        Vec3::new(-0.85, -0.45, 0.35),
        UPPER_ARM_LEN,
        FOREARM_LEN,
    );

    KnightPose {
        left_leg_rot,
        right_leg_rot,
        torso,
        weapon,
        shield,
        right_arm: (r_shoulder, r_elbow, r_hand),
        left_arm: (l_shoulder, l_elbow, l_hand),
    }
}

fn compute_torso_pose(
    input: &KnightPoseInput,
    side: f32,
    arc_scale: f32,
    is_spear: bool,
    bob: f32,
) -> Transform {
    if input.staggered {
        return Transform {
            translation: Vec3::new(0.0, bob * 0.5, 0.08),
            rotation: Quat::from_euler(EulerRot::YXZ, 0.15 * input.recoil_curve, 0.28, 0.0),
            scale: Vec3::ONE,
        };
    }

    let torso_arc = arc_scale.clamp(0.75, 1.25);
    let (mut twist, mut lean) = match (input.swing_phase, is_spear) {
        (Some(SwingPhase::Windup(t)), true) => {
            let w = 1.0 - (1.0 - t).powi(2);
            (-0.28 * w, 0.06 * w)
        }
        (Some(SwingPhase::Active(t)), true) => {
            let s = active_sweep_curve(t);
            let arc = (s * PI).sin();
            (-0.28 + 0.44 * s, -0.18 * arc)
        }
        (Some(SwingPhase::Recovery(t)), true) => {
            let r = t * t * (3.0 - 2.0 * t);
            (0.16 * (1.0 - r), 0.0)
        }
        (Some(SwingPhase::Windup(t)), false) => {
            let w = 1.0 - (1.0 - t).powi(2);
            (-0.32 * side * torso_arc * w, 0.08 * w)
        }
        (Some(SwingPhase::Active(t)), false) => {
            let s = active_sweep_curve(t);
            let arc = (s * PI).sin();
            ((-0.32 + 0.70 * s) * side * torso_arc, -0.16 * arc)
        }
        (Some(SwingPhase::Recovery(t)), false) => {
            let r = t * t * (3.0 - 2.0 * t);
            (0.38 * side * torso_arc * (1.0 - r), 0.0)
        }
        (None, _) => (0.0, 0.0),
    };
    let z_push = if input.flinch_kind == HitKind::Blocked {
        lean -= 0.06 * input.flinch_curve;
        0.02 * input.flinch_curve
    } else {
        lean += 0.24 * input.flinch_curve;
        twist += 0.16 * input.flinch_side * input.flinch_curve;
        0.06 * input.flinch_curve
    };
    let bank = -input.strafe_share * 0.07;
    Transform {
        translation: Vec3::new(0.0, bob, z_push),
        rotation: Quat::from_euler(EulerRot::YXZ, twist, lean, bank),
        scale: Vec3::ONE,
    }
}

fn compute_weapon_pose(
    input: &KnightPoseInput,
    side: f32,
    arc_scale: f32,
    is_mace: bool,
    is_spear: bool,
    bob: f32,
) -> Transform {
    if input.staggered {
        return Transform {
            translation: WEAPON_REST_POS
                + Vec3::new(
                    0.16 + 0.10 * input.recoil_curve,
                    0.12 + 0.10 * input.recoil_curve,
                    0.10,
                ),
            rotation: Quat::from_euler(
                EulerRot::YXZ,
                -0.55 - 0.30 * input.recoil_curve,
                -0.15 + 0.35 * input.recoil_curve,
                -0.65,
            ),
            scale: Vec3::ONE,
        };
    }

    if let Some(phase) = input.swing_phase {
        let slash_cock_pos = if is_mace {
            WEAPON_REST_POS + Vec3::new(0.10 * side, 0.30, 0.20)
        } else {
            WEAPON_REST_POS + Vec3::new(0.14 * side, 0.22, 0.26)
        };
        let slash_cock_rot = if is_mace {
            Quat::from_euler(EulerRot::YXZ, -0.80 * side * arc_scale, 0.15, -0.45 * side)
        } else {
            Quat::from_euler(EulerRot::YXZ, -1.10 * side * arc_scale, -0.25, -0.55 * side)
        };
        let slash_follow_pos = WEAPON_REST_POS + Vec3::new(-0.42 * side, -0.06, -0.10);
        let slash_follow_rot =
            Quat::from_euler(EulerRot::YXZ, 1.30 * side * arc_scale, -1.35, 0.85 * side);

        let spear_cock_pos = WEAPON_REST_POS + Vec3::new(0.04, 0.06, 0.34);
        let spear_cock_rot = Quat::from_rotation_x(-1.30);
        let spear_extend_pos = WEAPON_REST_POS + Vec3::new(-0.10, 0.04, -0.36);
        let spear_extend_rot = Quat::from_rotation_x(-1.52);

        let (mut pos, mut rot) = if is_spear {
            match phase {
                SwingPhase::Windup(t) => {
                    let w = 1.0 - (1.0 - t).powi(2);
                    (
                        WEAPON_REST_POS.lerp(spear_cock_pos, w),
                        WEAPON_REST_ROT.slerp(spear_cock_rot, w),
                    )
                }
                SwingPhase::Active(t) => {
                    let s = active_sweep_curve(t);
                    (
                        spear_cock_pos.lerp(spear_extend_pos, s),
                        spear_cock_rot.slerp(spear_extend_rot, s),
                    )
                }
                SwingPhase::Recovery(t) => {
                    let r = t * t * (3.0 - 2.0 * t);
                    (
                        spear_extend_pos.lerp(WEAPON_REST_POS, r),
                        spear_extend_rot.slerp(WEAPON_REST_ROT, r),
                    )
                }
            }
        } else {
            match phase {
                SwingPhase::Windup(t) => {
                    let w = 1.0 - (1.0 - t).powi(2);
                    (
                        WEAPON_REST_POS.lerp(slash_cock_pos, w),
                        WEAPON_REST_ROT.slerp(slash_cock_rot, w),
                    )
                }
                SwingPhase::Active(t) => {
                    let s = active_sweep_curve(t);
                    let arc = (s * PI).sin();
                    let p = slash_cock_pos.lerp(slash_follow_pos, s)
                        + Vec3::new(0.0, 0.06 * arc, -0.20 * arc);
                    (p, slash_cock_rot.slerp(slash_follow_rot, s))
                }
                SwingPhase::Recovery(t) => {
                    let r = t * t * (3.0 - 2.0 * t);
                    (
                        slash_follow_pos.lerp(WEAPON_REST_POS, r),
                        slash_follow_rot.slerp(WEAPON_REST_ROT, r),
                    )
                }
            }
        };
        if input.recoil_curve > 0.0 {
            pos += Vec3::new(
                0.12 * side * input.recoil_curve,
                0.08 * input.recoil_curve,
                0.18 * input.recoil_curve,
            );
            rot *= Quat::from_euler(
                EulerRot::YXZ,
                -0.36 * side * input.recoil_curve,
                0.26 * input.recoil_curve,
                0.0,
            );
        }
        return Transform {
            translation: pos,
            rotation: rot,
            scale: Vec3::ONE,
        };
    }

    if input.block_blend > 0.01 && !input.has_shield {
        let b = input.block_blend;
        let parry_push = if input.parry_active { -0.06 } else { 0.0 };
        let guard_kick = if input.flinch_kind == HitKind::Blocked {
            0.10 * input.flinch_curve
        } else {
            0.06 * input.flinch_curve
        };
        let guard_pos = Vec3::new(0.10, 0.22, -0.36 + parry_push + guard_kick);
        let guard_rot = Quat::from_euler(EulerRot::YXZ, 0.35, -0.55, 0.95);
        return Transform {
            translation: WEAPON_REST_POS.lerp(guard_pos, b),
            rotation: WEAPON_REST_ROT.slerp(guard_rot, b),
            scale: Vec3::ONE,
        };
    }

    let flinch_out = if input.flinch_kind == HitKind::Blocked {
        0.0
    } else {
        0.06 * input.flinch_curve
    };
    Transform {
        translation: WEAPON_REST_POS + Vec3::new(flinch_out, bob * 0.6, 0.06 * input.flinch_curve),
        rotation: WEAPON_REST_ROT * Quat::from_rotation_x(0.15 * input.flinch_curve),
        scale: Vec3::ONE,
    }
}

fn compute_shield_pose(input: &KnightPoseInput, bob: f32) -> Transform {
    if input.staggered {
        return Transform {
            translation: SHIELD_REST_POS + Vec3::new(-0.16, -0.04, 0.12),
            rotation: Quat::from_euler(EulerRot::YXZ, 0.55, 0.15, 0.45),
            scale: Vec3::ONE,
        };
    }

    let b = input.block_blend;
    let parry_push = if input.parry_active {
        Vec3::new(0.04, 0.02, -0.06)
    } else {
        Vec3::ZERO
    };
    let block_kick = if input.flinch_kind == HitKind::Blocked {
        0.13 * input.flinch_curve
    } else {
        0.06 * input.flinch_curve
    };
    let target_rot = if input.parry_active {
        Quat::from_euler(EulerRot::YXZ, 0.34, -0.08, 0.0)
    } else {
        Quat::from_rotation_y(0.22)
    };
    Transform {
        translation: SHIELD_REST_POS.lerp(SHIELD_BLOCK_POS + parry_push, b)
            + Vec3::new(0.0, bob * 0.4, block_kick),
        rotation: Quat::IDENTITY.slerp(target_rot, b),
        scale: Vec3::ONE,
    }
}

#[cfg(test)]
mod tests {
    use super::{KnightPoseInput, compute_knight_pose};
    use crate::body::SwingPhase;
    use crate::combat::HitKind;
    use crate::loadout::WeaponKind;
    use crate::visuals::knights::{FOREARM_LEN, SHIELD_BLOCK_POS, SHIELD_REST_POS, UPPER_ARM_LEN};

    fn rest_input(weapon: WeaponKind, has_shield: bool) -> KnightPoseInput {
        KnightPoseInput {
            pace: 0.0,
            forward_share: 0.0,
            strafe_share: 0.0,
            move_share: 0.0,
            block_blend: 0.0,
            flinch_curve: 0.0,
            flinch_side: 1.0,
            flinch_kind: HitKind::Clean,
            recoil_curve: 0.0,
            staggered: false,
            swing_phase: None,
            swing_side: 1,
            active_weapon: weapon,
            equipped_weapon: weapon,
            has_shield,
            parry_active: false,
        }
    }

    #[test]
    fn blocking_raises_shield_toward_center_and_parry_pushes_further_forward() {
        let rest = compute_knight_pose(&rest_input(WeaponKind::Longsword, true));
        assert!((rest.shield.translation - SHIELD_REST_POS).length() < 1e-4);

        let mut blocking = rest_input(WeaponKind::Longsword, true);
        blocking.block_blend = 1.0;
        let blocked = compute_knight_pose(&blocking);
        assert!((blocked.shield.translation - SHIELD_BLOCK_POS).length() < 1e-4);

        blocking.parry_active = true;
        let parrying = compute_knight_pose(&blocking);
        assert!(parrying.shield.translation.z < blocked.shield.translation.z);
    }

    #[test]
    fn spear_thrust_extends_forward_and_all_arm_joints_stay_finite_and_in_reach() {
        let reach = UPPER_ARM_LEN + FOREARM_LEN + 1e-3;
        for weapon in [
            WeaponKind::Longsword,
            WeaponKind::Mace,
            WeaponKind::Greatsword,
            WeaponKind::Spear,
        ] {
            for phase in [
                None,
                Some(SwingPhase::Windup(0.5)),
                Some(SwingPhase::Active(0.5)),
                Some(SwingPhase::Recovery(0.5)),
            ] {
                let mut input = rest_input(weapon, !weapon.is_two_handed());
                input.swing_phase = phase;
                let pose = compute_knight_pose(&input);
                for (shoulder, elbow, hand) in [pose.right_arm, pose.left_arm] {
                    assert!(shoulder.is_finite() && elbow.is_finite() && hand.is_finite());
                    assert!(hand.distance(shoulder) <= reach);
                }
            }
        }

        let mut cock = rest_input(WeaponKind::Spear, false);
        cock.swing_phase = Some(SwingPhase::Windup(1.0));
        let mut thrust = rest_input(WeaponKind::Spear, false);
        thrust.swing_phase = Some(SwingPhase::Active(1.0));
        assert!(
            compute_knight_pose(&thrust).weapon.translation.z
                < compute_knight_pose(&cock).weapon.translation.z - 0.5
        );
    }
}
