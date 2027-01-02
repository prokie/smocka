//! How figures hold themselves. Turning a part around `+X` by a positive angle lifts what's in
//! front of its joint, and swings what hangs below it forward.

use std::f32::consts::{FRAC_PI_2, PI};

use bevy::prelude::*;

use super::archer::{Archer, hold_bow, stance};
use crate::config::PLAYER_HEIGHT;
use crate::foes::FoeKind;
use crate::heroes::HeroKind;

/// How each part of a figure is turned. The head and the arms move with the torso.
#[derive(Debug, Clone, Copy)]
pub(super) struct Pose {
    pub root: Transform,
    pub torso: Transform,
    pub head: Quat,
    pub head_scale: Vec3,
    pub arm_l: Quat,
    pub arm_r: Quat,
    pub leg_l: Quat,
    pub leg_r: Quat,
    /// The archer's arms and bow, which are placed without the torso.
    pub archer: Option<Archer>,
}

impl Default for Pose {
    fn default() -> Self {
        Self {
            root: Transform::IDENTITY,
            torso: Transform::IDENTITY,
            head: Quat::IDENTITY,
            head_scale: Vec3::ONE,
            arm_l: Quat::IDENTITY,
            arm_r: Quat::IDENTITY,
            leg_l: Quat::IDENTITY,
            leg_r: Quat::IDENTITY,
            archer: None,
        }
    }
}

/// What a hero is doing.
#[derive(Debug, Clone, Copy)]
pub(super) struct HeroMoves {
    pub kind: HeroKind,
    pub now: f32,
    /// Goes up by π with every step.
    pub stride: f32,
    /// How fast they go forward, and to the right, as a share of walking speed.
    pub ahead: f32,
    pub aside: f32,
    pub pace: f32,
    pub airborne: f32,
    /// How far they've taken hold of a ladder, from 0 to 1.
    pub climb: f32,
    pub pitch: f32,
    /// How long ago they started an attack, and their second attack, in seconds.
    pub attack: f32,
    pub special: f32,
    pub backhand: bool,
    /// How far the archer has raised their bow, from 0 to 1.
    pub raised: f32,
    pub fallen: f32,
    pub revival: f32,
    pub helping: f32,
    pub flinch: f32,
}

/// What a frostborn is doing.
#[derive(Debug, Clone, Copy)]
pub(super) struct FoeMoves {
    pub kind: FoeKind,
    pub now: f32,
    pub stride: f32,
    pub pace: f32,
    pub strike: f32,
    pub stunned: bool,
    pub climb: f32,
    /// How far it has curled up into a ball, from 0 to 1.
    pub curl: f32,
    pub flinch: f32,
    /// How far it has come out of the snow, and how far it has fallen apart.
    pub risen: f32,
    pub crumbled: f32,
}

pub(super) fn x(angle: f32) -> Quat {
    Quat::from_rotation_x(angle)
}

pub(super) fn y(angle: f32) -> Quat {
    Quat::from_rotation_y(angle)
}

pub(super) fn z(angle: f32) -> Quat {
    Quat::from_rotation_z(angle)
}

pub(super) fn smooth(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// A blow, `secs` after it started: raised up to 1 until `windup`, brought down to -1 within
/// `drop` seconds, and back at 0 after `rest` more.
pub(super) fn blow(secs: f32, windup: f32, drop: f32, rest: f32) -> f32 {
    if secs < windup {
        smooth(secs / windup)
    } else if secs < windup + drop {
        1.0 - 2.0 * smooth((secs - windup) / drop)
    } else {
        -1.0 + smooth((secs - windup - drop) / rest)
    }
}

/// Up to 1 within `rise` seconds, there until `hold` later, and down again within `fall`.
pub(super) fn plateau(secs: f32, rise: f32, hold: f32, fall: f32) -> f32 {
    smooth(secs / rise) * (1.0 - smooth((secs - rise - hold) / fall))
}

pub(super) fn hero_pose(moves: &HeroMoves) -> Pose {
    let mut pose = Pose::default();
    let HeroMoves {
        now, stride, pace, ..
    } = *moves;
    let stats = moves.kind.stats();
    let step = stride.sin();

    // Walking: legs swing along the way they go, and the body bobs with every step.
    let going = pace.min(1.0);
    let reach = 0.68 * going;
    let (forward, sideways) = (moves.ahead.clamp(-1.0, 1.0), moves.aside.clamp(-1.0, 1.0));
    let swing = |phase: f32| x(phase * reach * forward) * z(phase * reach * 0.62 * sideways);
    pose.leg_l = swing(step);
    pose.leg_r = swing(-step);
    let bob = (stride * 2.0).cos() * 0.022 * going;
    let breath = (now * 1.9).sin() * 0.008 * (1.0 - going);
    let mut lean = x(-0.10 * forward * going) * z(-0.07 * sideways * going);
    lean *= y(step * 0.07 * going);
    pose.torso.translation.y = bob + breath;
    pose.arm_l = x(-step * 0.20 * going * forward + breath * 2.0);
    pose.arm_r = x(step * 0.20 * going * forward - breath * 2.0);
    pose.head = x(moves.pitch * 0.55);

    // In the air: knees up.
    let air = smooth(moves.airborne / 0.12);
    pose.leg_l = pose.leg_l.slerp(x(0.75), air);
    pose.leg_r = pose.leg_r.slerp(x(-0.35), air);
    pose.arm_l = pose.arm_l.slerp(x(0.35) * z(-0.25), air * 0.6);

    // Up a ladder: hand over hand, and each foot with the other side's hand.
    let climb = smooth(moves.climb);
    pose.leg_l = pose.leg_l.slerp(x(0.55 + 0.45 * step), climb);
    pose.leg_r = pose.leg_r.slerp(x(0.55 - 0.45 * step), climb);
    pose.arm_l = pose.arm_l.slerp(x(1.15 - 0.40 * step), climb);
    pose.arm_r = pose.arm_r.slerp(x(1.15 + 0.40 * step), climb);

    let aim = moves.pitch * 0.85;
    match moves.kind {
        HeroKind::Kestrel => {
            lean *= stance(moves);
            // One foot ahead of the other, to stand firmly.
            let braced = smooth(moves.raised) * (1.0 - going) * (1.0 - air);
            pose.leg_l *= x(0.30 * braced);
            pose.leg_r *= y(-0.45 * braced) * x(-0.26 * braced);
        }
        HeroKind::Tempest => {
            let cast = blow(moves.attack, stats.windup_secs, 0.09, 0.34);
            pose.arm_r *= x(aim * 0.6 + 0.35 * cast.max(0.0) - 0.55 * (-cast).max(0.0));
            pose.arm_l *= x(0.18 + aim * 0.5 + 0.5 * (-cast).max(0.0));
            // The rod goes up to call the lightning, and down as it comes.
            let call = blow(moves.special, 0.16, 0.12, 0.55);
            pose.arm_r *= x(1.35 * call.max(0.0) - 0.45 * (-call).max(0.0));
            pose.arm_l *= x(1.1 * call.max(0.0)) * z(-0.5 * call.max(0.0));
            lean *= x(0.16 * call);
        }
        HeroKind::Warden => {
            let cut = blow(moves.attack, stats.windup_secs, 0.10, 0.24);
            let side = if moves.backhand { -1.0 } else { 1.0 };
            let raised = cut.max(0.0);
            let through = (-cut).max(0.0);
            pose.arm_r *= y(side * (-0.85 * raised + 1.15 * through))
                * x(0.95 * raised - 0.35 * through + aim * 0.4);
            lean *= y(side * (-0.30 * raised + 0.42 * through));
            pose.arm_l *= x(0.10 * raised) * y(-0.25 * through);
            // Sword to the sky, and the shield out for everyone to see.
            let rally = plateau(moves.special, 0.12, 0.60, 0.35);
            pose.arm_r = pose.arm_r.slerp(x(1.55) * z(-0.12), rally);
            pose.arm_l = pose.arm_l.slerp(x(0.55) * y(0.45), rally);
            lean *= x(0.14 * rally);
        }
        HeroKind::Bellringer => {
            let slam = blow(moves.attack, stats.windup_secs, 0.13, 0.42);
            let toll = blow(moves.special, 0.18, 0.12, 0.75);
            let swing = if moves.special < moves.attack {
                toll
            } else {
                slam
            };
            let (raised, through) = (swing.max(0.0), (-swing).max(0.0));
            pose.arm_r *= x(1.75 * raised - 0.42 * through + aim * 0.3);
            // The other hand helps with the weight.
            pose.arm_l *= x(1.35 * raised - 0.20 * through) * y(-0.35 * raised);
            lean *= x(0.26 * raised - 0.34 * through);
            pose.root.translation.y += 0.16 * plateau(moves.special, 0.14, 0.02, 0.10);
        }
    }

    // Bent over their work, hammering or hauling.
    let work = moves.helping;
    if work > 0.0 {
        let beat = (now * 8.5).sin();
        lean = lean.slerp(x(-0.34), work);
        pose.arm_r = pose.arm_r.slerp(x(0.10 + 0.55 * beat), work);
        pose.arm_l = pose.arm_l.slerp(x(-0.15), work);
        pose.leg_l = pose.leg_l.slerp(x(0.25), work);
        pose.leg_r = pose.leg_r.slerp(x(-0.25), work);
    }

    lean *= x(0.24 * moves.flinch) * z(0.10 * moves.flinch);
    pose.torso.rotation = lean;
    if moves.kind == HeroKind::Kestrel {
        // However they stand, they look where they aim.
        pose.head = lean.inverse() * x(moves.pitch * 0.75) * z(-0.10 * smooth(moves.raised));
    }

    // Knocked out: flat on their back, with an arm that comes up as help gets to them.
    let fallen = smooth(moves.fallen);
    if fallen > 0.001 {
        let up = moves.revival * 0.55;
        let lying = FRAC_PI_2 * (1.0 - up);
        // Turned around their middle, so that they come down on the ground.
        pose.root.rotation = x(lying * fallen);
        pose.root.translation.y -= (PLAYER_HEIGHT / 2.0 - 0.24) * fallen * (1.0 - up * 0.8);
        pose.leg_l = pose.leg_l.slerp(z(-0.16) * x(0.10), fallen);
        pose.leg_r = pose.leg_r.slerp(z(0.20) * x(0.34), fallen);
        pose.arm_l = pose.arm_l.slerp(x(-0.9) * z(-0.5), fallen);
        let plea = 0.35 * (now * 2.2).sin();
        pose.arm_r = pose.arm_r.slerp(x(0.2 + plea), fallen);
        pose.torso.translation *= 1.0 - fallen;
        pose.torso.rotation = pose.torso.rotation.slerp(Quat::IDENTITY, fallen);
        pose.head = pose.head.slerp(z(0.25), fallen);
    }
    if moves.kind == HeroKind::Kestrel {
        pose.archer = Some(hold_bow(moves, pose.torso));
    }
    pose
}

pub(super) fn foe_pose(moves: &FoeMoves) -> Pose {
    let mut pose = Pose::default();
    let FoeMoves {
        now, stride, pace, ..
    } = *moves;
    let stats = moves.kind.stats();
    let step = stride.sin();
    let going = pace.min(1.0);
    let strike = |drop: f32, rest: f32| blow(moves.strike, stats.windup_secs, drop, rest);
    match moves.kind {
        FoeKind::Nibbler => {
            let busy = going.max(moves.climb);
            // Its legs go by threes.
            pose.leg_l = y(0.42 * step * busy) * z(0.16 * (stride.cos()).max(0.0) * busy);
            pose.leg_r = y(0.42 * step * busy) * z(-0.16 * (-stride.cos()).max(0.0) * busy);
            pose.torso.translation.y =
                0.035 * (stride * 2.0).sin() * busy + 0.016 * (now * 3.1).sin() * (1.0 - busy);
            pose.torso.rotation = z(0.07 * step * busy);
            let bite = strike(0.08, 0.30);
            let (raised, through) = (bite.max(0.0), (-bite).max(0.0));
            pose.head = x(0.55 * raised - 0.40 * through) * y(0.10 * (now * 5.3).sin());
            // It jumps at what it bites.
            pose.root.translation += Vec3::new(0.0, 0.20 * raised, 0.22 * raised - 0.45 * through);
        }
        FoeKind::Spitter => {
            let hop = step.abs() * going;
            pose.root.translation.y = 0.34 * hop;
            pose.root.rotation = x(0.16 * stride.cos() * step.signum() * going);
            pose.leg_l = x(-0.65 * hop);
            pose.leg_r = x(-0.65 * hop);
            let spit = strike(0.10, 0.45);
            let (raised, through) = (spit.max(0.0), (-spit).max(0.0));
            let throat = 1.0 + 0.035 * (now * 4.2).sin();
            pose.head = x(0.34 * raised - 0.30 * through);
            pose.head_scale = Vec3::new(
                1.0 + 0.22 * raised,
                1.0 + 0.16 * raised,
                1.0 + 0.10 * raised,
            ) * throat;
            pose.torso.rotation = x(0.14 * raised - 0.10 * through);
        }
        FoeKind::Brute | FoeKind::Colossus => {
            let huge = moves.kind == FoeKind::Colossus;
            let sway = if huge { 0.055 } else { 0.10 };
            pose.leg_l = x(0.46 * step * going);
            pose.leg_r = x(-0.46 * step * going);
            pose.arm_l = x(-0.34 * step * going) * z(-0.04 * (now * 1.3).sin());
            pose.arm_r = x(0.34 * step * going) * z(0.04 * (now * 1.3).sin());
            pose.torso.rotation = z(-sway * step * going) * x(0.02 * (now * 1.6).sin());
            pose.torso.translation.y = stats.height * 0.012 * (stride * 2.0).cos() * going;
            pose.head = y(0.12 * (now * 0.9).sin());
            // Both fists up, and down.
            let slam = strike(if huge { 0.18 } else { 0.12 }, 0.55);
            let (raised, through) = (slam.max(0.0), (-slam).max(0.0));
            pose.arm_l *= x(2.15 * raised - 0.42 * through) * z(0.18 * raised);
            pose.arm_r *= x(2.15 * raised - 0.42 * through) * z(-0.18 * raised);
            pose.torso.rotation *= x(0.20 * raised - 0.34 * through);
            pose.head *= x(0.15 * raised - 0.20 * through);
        }
        FoeKind::Rimewing => {
            // Rearing up with its wings high, and then down with them folded back.
            let dive = strike(0.12, 0.75);
            let (raised, through) = (dive.max(0.0), (-dive).max(0.0));
            let beat = stride.sin();
            // The tips come after.
            let flap = 0.62 * beat + 0.12 * (stride * 2.0).cos();
            let wing = |side: f32| {
                let up = flap * (1.0 - 0.9 * through) + 0.75 * raised - 0.10 * through;
                z(side * up) * y(side * (-0.95 * through + 0.12 * stride.cos()))
            };
            pose.arm_l = wing(-1.0);
            pose.arm_r = wing(1.0);
            pose.torso.translation.y = -0.09 * beat * (1.0 - through);
            pose.torso.rotation = x(0.55 * raised - 0.70 * through - 0.12 * going);
            pose.head = x(-0.25 * raised + 0.45 * through) * y(0.16 * (now * 2.3).sin());
            pose.leg_l = x(-0.35 + 0.95 * raised + 0.55 * through);
            pose.leg_r = pose.leg_l;
        }
        FoeKind::Chanter => {
            // It glides rather than walks.
            pose.leg_l = x(0.16 * step * going);
            pose.leg_r = x(-0.16 * step * going);
            pose.torso.translation.y = 0.05 * (now * 1.7).sin();
            pose.torso.rotation = z(0.05 * (now * 1.1).sin()) * x(-0.06 * going);
            // The staff and the other hand go up for as long as the note is held.
            let song = plateau(moves.strike, 0.5, 1.1, 0.8);
            pose.arm_r = x(0.10 * (now * 1.4).sin() + 0.75 * song) * z(-0.15 * song);
            pose.arm_l = x(0.25 + 1.75 * song) * z(0.45 * song + 0.05 * (now * 1.9).sin());
            pose.head = x(0.42 * song) * z(0.10 * (now * 9.0).sin() * song);
            pose.torso.rotation *= x(0.12 * song);
        }
        FoeKind::Rumbler => {
            let up = 1.0 - moves.curl;
            pose.leg_l = x(0.55 * step * going * up + 1.1 * moves.curl);
            pose.leg_r = x(-0.55 * step * going * up + 1.1 * moves.curl);
            pose.head = x(-1.15 * moves.curl + 0.08 * (now * 2.7).sin() * up);
            pose.torso.rotation = z(0.10 * step * going * up);
            pose.torso.translation.y = 0.05 * (stride * 2.0).cos() * going * up;
            // Head over heels around its middle.
            let middle = Vec3::Y * stats.radius;
            let turn = x(-stride * moves.curl);
            pose.root.rotation = turn;
            pose.root.translation += middle - turn * middle;
        }
    }

    pose.torso.rotation *= x(0.20 * moves.flinch) * z(0.09 * moves.flinch * (now * 40.0).sin());
    if moves.stunned {
        let reel = (now * 3.4).sin();
        pose.root.rotation *= z(0.10 * reel) * x(0.05 * (now * 2.3).cos());
        pose.head *= z(0.22 * reel) * x(-0.25);
    }
    // Belly to the wall, looking up.
    if moves.climb > 0.001 {
        let climb = smooth(moves.climb);
        pose.root.rotation = x(FRAC_PI_2 * climb) * pose.root.rotation;
        pose.root.translation.y += stats.height * 0.4 * climb;
    }
    // Out of the snow, a little too far at first.
    let risen = moves.risen;
    if risen < 1.0 && moves.kind != FoeKind::Rimewing {
        let up = (risen * FRAC_PI_2).sin() * (1.0 + 0.35 * (risen * PI).sin() * (1.0 - risen));
        pose.root.translation.y -= stats.height * 1.05 * (1.0 - up);
        pose.root.rotation *= y((1.0 - risen) * 1.4);
    }
    // To pieces: it slumps, tips over and is gone.
    let crumbled = moves.crumbled;
    if crumbled > 0.0 {
        let down = crumbled * crumbled;
        pose.root.rotation *= x(0.75 * down) * z(0.25 * down);
        pose.root.translation.y -= stats.height * 0.55 * down;
        let left = 1.0 - smooth((crumbled - 0.35) / 0.65);
        pose.root.scale = Vec3::new(
            1.0 + 0.12 * crumbled,
            1.0 - 0.45 * crumbled,
            1.0 + 0.12 * crumbled,
        ) * left.max(0.01);
        pose.arm_l *= x(-0.9 * crumbled) * z(-0.6 * crumbled);
        pose.arm_r *= x(-0.7 * crumbled) * z(0.7 * crumbled);
        pose.head *= x(-0.8 * crumbled);
    }
    pose
}

#[cfg(test)]
mod tests {
    use super::*;

    const STANDING: HeroMoves = HeroMoves {
        kind: HeroKind::Warden,
        now: 0.0,
        stride: 0.0,
        ahead: 0.0,
        aside: 0.0,
        pace: 0.0,
        airborne: 0.0,
        climb: 0.0,
        pitch: 0.0,
        attack: f32::INFINITY,
        special: f32::INFINITY,
        backhand: false,
        raised: 0.0,
        fallen: 0.0,
        revival: 0.0,
        helping: 0.0,
        flinch: 0.0,
    };

    const WAITING: FoeMoves = FoeMoves {
        kind: FoeKind::Brute,
        now: 0.0,
        stride: 0.0,
        pace: 0.0,
        strike: f32::INFINITY,
        stunned: false,
        climb: 0.0,
        curl: 0.0,
        flinch: 0.0,
        risen: 1.0,
        crumbled: 0.0,
    };

    fn is_finite(pose: &Pose) -> bool {
        [pose.root, pose.torso].iter().all(|at| at.is_finite())
            && [pose.head, pose.arm_l, pose.arm_r, pose.leg_l, pose.leg_r]
                .iter()
                .all(|turn| turn.is_finite() && (turn.length() - 1.0).abs() < 1e-3)
    }

    #[test]
    fn a_blow_goes_up_comes_down_and_ends_where_it_began() {
        assert!(blow(0.0, 0.2, 0.1, 0.3).abs() < 1e-6);
        assert!((blow(0.2, 0.2, 0.1, 0.3) - 1.0).abs() < 1e-5);
        assert!((blow(0.3, 0.2, 0.1, 0.3) + 1.0).abs() < 1e-4);
        assert!(blow(0.6, 0.2, 0.1, 0.3).abs() < 1e-5);
        assert!(blow(f32::INFINITY, 0.2, 0.1, 0.3).abs() < 1e-6);
    }

    #[test]
    fn every_pose_holds_together() {
        let times = [0.0, 0.05, 0.2, 0.4, 1.0, f32::INFINITY];
        for kind in HeroKind::ALL {
            for secs in times {
                let moves = HeroMoves {
                    kind,
                    now: 3.7,
                    stride: 2.0,
                    ahead: 0.8,
                    aside: -0.4,
                    pace: 0.9,
                    airborne: 0.1,
                    climb: 0.6,
                    pitch: 0.4,
                    attack: secs,
                    special: secs + 0.1,
                    raised: 0.5,
                    fallen: 0.5,
                    revival: 0.4,
                    helping: 0.5,
                    flinch: 1.0,
                    ..STANDING
                };
                assert!(is_finite(&hero_pose(&moves)), "{kind:?} after {secs}");
            }
        }
        for kind in FoeKind::ALL {
            for secs in times {
                let moves = FoeMoves {
                    kind,
                    now: 2.2,
                    stride: 4.0,
                    pace: 1.0,
                    strike: secs,
                    stunned: true,
                    climb: 0.5,
                    curl: 0.7,
                    flinch: 1.0,
                    risen: 0.5,
                    crumbled: 0.5,
                };
                assert!(is_finite(&foe_pose(&moves)), "{kind:?} after {secs}");
            }
        }
    }

    #[test]
    fn whoever_is_knocked_out_lies_on_the_ground() {
        let pose = hero_pose(&HeroMoves {
            fallen: 1.0,
            ..STANDING
        });
        // The head, seen from their middle, which is half their height over the ground.
        let head = pose.root.transform_point(Vec3::Y * 0.8);
        let over_ground = head.y + PLAYER_HEIGHT / 2.0;
        assert!((0.1..0.5).contains(&over_ground), "{over_ground}");
    }

    #[test]
    fn climbers_look_up_with_their_belly_to_the_wall() {
        let pose = foe_pose(&FoeMoves {
            kind: FoeKind::Nibbler,
            climb: 1.0,
            ..WAITING
        });
        assert!((pose.root.rotation * Vec3::NEG_Z).y > 0.95);
        assert!((pose.root.rotation * Vec3::NEG_Y).z < -0.95);
    }

    #[test]
    fn a_rolling_rumbler_turns_around_its_middle_and_goes_forward() {
        let radius = FoeKind::Rumbler.stats().radius;
        for turn in [0.0, 1.0, 2.5, 4.0] {
            let pose = foe_pose(&FoeMoves {
                kind: FoeKind::Rumbler,
                stride: turn,
                curl: 1.0,
                ..WAITING
            });
            let middle = pose.root.transform_point(Vec3::Y * radius);
            assert!(middle.distance(Vec3::Y * radius) < 1e-4, "{middle}");
        }
        // What's on top goes the way it looks.
        let pose = foe_pose(&FoeMoves {
            kind: FoeKind::Rumbler,
            stride: 0.3,
            curl: 1.0,
            ..WAITING
        });
        assert!(pose.root.transform_point(Vec3::Y * radius * 2.0).z < -0.1);
    }

    #[test]
    fn frostborn_start_under_the_snow() {
        let pose = foe_pose(&FoeMoves {
            risen: 0.0,
            ..WAITING
        });
        assert!(pose.root.translation.y < -FoeKind::Brute.stats().height);
    }
}
