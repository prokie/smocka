//! How the archer holds their bow. The other heroes' arms are stiff, and only turn at the shoulder.
//! The archer's bend at the elbow to wherever the hands are, the bow bends as far as its string is
//! pulled, and there's an arrow on it until it's shot. Then comes another one, out of the quiver.

use std::f32::consts::FRAC_PI_2;

use bevy::prelude::*;

use super::pose::{HeroMoves, plateau, smooth, x, y, z};
use crate::visuals::shots::ARROW_LENGTH;

/// Where the archer's joints are in the model, as in `tools/make_icefall_models.py`. Left, and right.
const SHOULDERS: [Vec3; 2] = [Vec3::new(-0.245, 0.36, 0.0), Vec3::new(0.245, 0.36, 0.0)];
const ELBOWS: [Vec3; 2] = [Vec3::new(-0.27, 0.26, -0.24), Vec3::new(0.33, 0.10, 0.03)];
const HANDS: [Vec3; 2] = [Vec3::new(-0.15, 0.30, -0.50), Vec3::new(0.19, 0.145, -0.25)];

/// On the bow, seen from its grip: where its upper limb starts to bend, and the limb's tip. The
/// lower limb is the same upside down.
const BEND: Vec3 = Vec3::new(0.0, 0.17, -0.03);
const TIP: Vec3 = Vec3::new(0.0, 0.69, 0.13);
/// Where an arrow sits on the string with nobody pulling it, and where it lies on the hand.
const NOCK: Vec3 = Vec3::new(0.0, 0.05, 0.13);
const ARROW_REST: Vec3 = Vec3::new(-0.045, 0.065, 0.0);
/// How far the string is pulled, in metres, and how much of that while waiting to shoot.
const DRAW: f32 = 0.47;
const HALF_DRAWN: f32 = 0.28;

/// How far the archer turns sideways to shoot.
const SIDE_ON: f32 = -1.02;
/// How far they turn back to get to their quiver.
const OPENS_UP: f32 = 0.42;
/// Where the string hand is with the string pulled all the way, next to the cheek.
const NECK: Vec3 = Vec3::new(0.0, 0.42, 0.0);
const CHEEK: Vec3 = Vec3::new(0.15, 0.10, -0.07);
/// The ends of the arrows over the shoulder, and which way they point in the quiver.
const QUIVER: Vec3 = Vec3::new(0.25, 0.60, 0.22);
const INTO_QUIVER: Vec3 = Vec3::new(-0.43, -0.90, 0.04);

/// How long after an arrow is gone the next one is in hand, is on the string, and is pulled back a
/// little, in seconds. The archer can shoot again a moment later.
const TAKES_ARROW: f32 = 0.12;
const ON_THE_STRING: f32 = 0.25;
const WAITS_AGAIN: f32 = 0.32;
/// As good as forever.
const LONG_AGO: f32 = 30.0;

/// Where the archer's arms are and everything in their hands, seen from the middle of their body.
#[derive(Debug, Clone, Copy)]
pub(super) struct Archer {
    /// Each left, then right.
    pub upper_arms: [Transform; 2],
    pub forearms: [Transform; 2],
    pub bow: Transform,
    /// Each upper, then lower.
    pub limbs: [Transform; 2],
    pub strings: [Transform; 2],
    /// Its middle. There's none while they take one out of their quiver.
    pub arrow: Option<Transform>,
}

/// The last time they shot.
#[derive(Debug, Clone, Copy)]
struct Shot {
    /// How long they've been pulling the string for it, as a share of how long that takes.
    pulled: f32,
    /// How long ago the arrow left, in seconds. Less than nothing before it has.
    gone: f32,
    volley: bool,
}

impl Shot {
    fn last(moves: &HeroMoves) -> Self {
        let windup = moves.kind.stats().windup_secs;
        // A volley leaves at once.
        let volley = moves.special < moves.attack;
        let since = if volley {
            moves.special + windup
        } else {
            moves.attack
        }
        .min(LONG_AGO);
        Self {
            pulled: since / windup,
            gone: since - windup,
            volley,
        }
    }

    /// A jolt as the arrow leaves, from 0 to 1.
    fn jolt(self) -> f32 {
        if self.gone < 0.0 {
            return 0.0;
        }
        let strength = if self.volley { 1.0 } else { 0.55 };
        strength * smooth(self.gone / 0.03) * (-9.0 * self.gone).exp()
    }

    /// How far the hand is up at the quiver, from 0 to 1.
    fn reaching(self) -> f32 {
        plateau(self.gone.max(0.0), 0.08, 0.07, 0.10)
    }

    /// How far the string is pulled, from 0 to 1, by someone with their bow `raised`.
    fn draw(self, raised: f32) -> f32 {
        let waiting = HALF_DRAWN * raised;
        if self.gone < 0.0 {
            waiting.lerp(1.0, smooth(self.pulled))
        } else {
            let again = (self.gone - ON_THE_STRING) / (WAITS_AGAIN - ON_THE_STRING);
            waiting * smooth(again)
        }
    }
}

/// How the archer turns to shoot, and how far they lean back from it.
pub(super) fn stance(moves: &HeroMoves) -> Quat {
    let raised = smooth(moves.raised);
    let shot = Shot::last(moves);
    let sideways = (-0.30_f32).lerp(SIDE_ON + OPENS_UP * shot.reaching(), raised);
    y(sideways) * z(0.05 * raised) * x(0.13 * shot.jolt())
}

/// Smoothly through `places`, each at its time.
fn through(places: &[(f32, Vec3)], at: f32) -> Vec3 {
    let (first, last) = (places[0], places[places.len() - 1]);
    if at <= first.0 {
        return first.1;
    }
    let Some(next) = places.iter().position(|(time, _)| *time > at) else {
        return last.1;
    };
    let speed = |i: usize| {
        if i == 0 || i == places.len() - 1 {
            return Vec3::ZERO;
        }
        let (before, after) = (places[i - 1], places[i + 1]);
        (after.1 - before.1) / (after.0 - before.0)
    };
    let (from, to) = (places[next - 1], places[next]);
    let secs = to.0 - from.0;
    let curve = CubicSegment::new_bezier([
        from.1,
        from.1 + speed(next - 1) * secs / 3.0,
        to.1 - speed(next) * secs / 3.0,
        to.1,
    ]);
    curve.position((at - from.0) / secs)
}

/// Bend an arm so that its hand gets to `hand`, or as close as it can, with the elbow towards
/// `outward`. Returns where the elbow and the hand are.
fn reach(side: usize, shoulder: Vec3, hand: Vec3, outward: Vec3) -> (Vec3, Vec3) {
    let upper = SHOULDERS[side].distance(ELBOWS[side]);
    let fore = ELBOWS[side].distance(HANDS[side]);
    let way = (hand - shoulder).normalize_or(Vec3::NEG_Z);
    let far = hand
        .distance(shoulder)
        .clamp((upper - fore).abs() + 0.02, upper + fore - 0.002);
    let along = (upper * upper - fore * fore + far * far) / (2.0 * far);
    let off = (upper * upper - along * along).max(0.0).sqrt();
    let outward = outward
        .reject_from_normalized(way)
        .normalize_or(way.any_orthonormal_vector());
    let elbow = shoulder + way * along + outward * off;
    (elbow, shoulder + way * far)
}

/// A part from `joint` to `end`, which goes from `rest.0` to `rest.1` in the model.
fn bone(joint: Vec3, end: Vec3, rest: (Vec3, Vec3)) -> Transform {
    let (was, is) = (rest.1 - rest.0, end - joint);
    let turn = Quat::from_rotation_arc(was.normalize_or(Vec3::Y), is.normalize_or(Vec3::Y));
    Transform::from_translation(joint).with_rotation(turn)
}

/// How far a limb is bent for its string to reach `nock`. Both are seen from the grip, with the limb
/// at the top.
fn flex(nock: Vec3) -> f32 {
    let (limb, pulled) = ((TIP - BEND).yz(), (nock - BEND).yz());
    // The two halves of a string are as long as they are at rest.
    let string = TIP.yz().distance(NOCK.yz().with_x(nock.y));
    let cos = (limb.length_squared() + pulled.length_squared() - string * string)
        / (2.0 * limb.length() * pulled.length()).max(1e-4);
    let angle = |way: Vec2| way.y.atan2(way.x);
    (angle(pulled) - cos.clamp(-1.0, 1.0).acos() - angle(limb)).clamp(-0.2, 0.8)
}

/// Where the arms, the bow and the arrow are, with the archer's `torso` like that.
pub(super) fn hold_bow(moves: &HeroMoves, torso: Transform) -> Archer {
    let shot = Shot::last(moves);
    let raised = smooth(moves.raised);
    let working = smooth(moves.helping);
    let fallen = smooth(moves.fallen);
    let going = moves.pace.min(1.0);
    let step = moves.stride.sin();

    // Where they aim, and how the bow is held then: tilted a little, and flat for a volley.
    let aim = x(moves.pitch.clamp(-1.2, 1.2));
    let flat = if shot.volley {
        plateau(moves.special, 0.05, 0.22, 0.25)
    } else {
        0.0
    };
    let jolt = shot.jolt();
    let aimed_bow = aim * z(-0.24 - 1.05 * flat) * x(-0.34 * jolt);
    // The string hand stays at the cheek, and the bow moves away from it.
    let cheek = NECK + aim * CHEEK;
    let aimed_grip = cheek - aim * z(-0.24) * (NOCK + Vec3::Z * DRAW);

    // At ease it hangs across the body, with the arrow towards the ground.
    let sway = Vec3::new(0.02 * step, 0.012 * (moves.now * 1.9).sin(), -0.03 * step) * going;
    let eased_grip = torso.transform_point(Vec3::new(-0.13, 0.06, -0.41)) + sway;
    let eased_bow = torso.rotation * y(0.20) * x(-0.62 + 0.05 * step * going) * z(-1.02);

    let mut grip = eased_grip.lerp(aimed_grip, raised);
    let mut turn = eased_bow.slerp(aimed_bow, raised);
    // During work it's out of the way, and it lies on the ground next to whoever is down.
    let aside = torso.transform_point(Vec3::new(-0.34, -0.02, -0.30));
    grip = grip.lerp(aside, working);
    turn = turn.slerp(torso.rotation * x(-0.35) * z(0.15), working);
    grip = grip.lerp(Vec3::new(-0.50, -0.02, 0.02), fallen);
    turn = turn.slerp(y(FRAC_PI_2), fallen);

    let shoulders = SHOULDERS.map(|at| torso.transform_point(at));
    let (elbow_l, hand_l) = reach(0, shoulders[0], grip, Vec3::new(-0.5, -1.0, 0.25));
    let bow = Transform::from_translation(hand_l).with_rotation(turn);

    // The string, which still trembles when the arrow is gone.
    let draw = shot.draw(raised) * (1.0 - working) * (1.0 - fallen);
    let tremble = if shot.gone > 0.0 {
        0.035 * (-16.0 * shot.gone).exp() * (shot.gone * 95.0).cos()
    } else {
        0.0
    };
    let nock = NOCK + Vec3::Z * (DRAW * draw + tremble);
    let on_string = bow.transform_point(nock);
    let along_bow = bow.rotation * (ARROW_REST - nock);

    // Off the string, over the shoulder, and back with another arrow.
    let quiver = |at: Vec3| torso.transform_point(at);
    let way = [
        (0.0, cheek.lerp(on_string, 1.0 - raised)),
        (0.045, cheek + aim * Vec3::new(0.10, 0.02, 0.15)),
        (TAKES_ARROW, quiver(QUIVER)),
        (
            TAKES_ARROW + 0.05,
            quiver(QUIVER + Vec3::new(0.06, 0.15, -0.12)),
        ),
        (ON_THE_STRING, on_string),
    ];
    let busy = (0.0..ON_THE_STRING).contains(&shot.gone);
    let mut hand = if busy {
        through(&way, shot.gone)
    } else {
        on_string
    };
    let beat = (moves.now * 8.5).sin();
    let hammering = torso.transform_point(Vec3::new(0.20, 0.06 + 0.20 * beat, -0.42));
    hand = hand.lerp(hammering, working);
    let plea = 0.5 + 0.5 * (moves.now * 2.2).sin();
    hand = hand.lerp(Vec3::new(0.40, 0.16, -0.06 - 0.38 * plea), fallen);

    // The elbow is out to the side with the string pulled, and up with a hand in the quiver.
    let outward = Vec3::new(0.8, -0.7, 0.35)
        .lerp(Vec3::new(0.9, 0.25, 0.6), raised)
        .lerp(Vec3::new(0.9, 0.8, -0.1), shot.reaching());
    let (elbow_r, hand_r) = reach(1, shoulders[1], hand, outward);

    let in_hand = !(0.0..TAKES_ARROW).contains(&shot.gone) && working < 0.3 && fallen < 0.2;
    let arrow = in_hand.then(|| {
        let forward = along_bow.normalize_or(Vec3::NEG_Z);
        let pointing = |way: Vec3| Quat::from_rotation_arc(Vec3::NEG_Z, way.normalize());
        let laid = if busy {
            smooth((shot.gone - TAKES_ARROW) / (ON_THE_STRING - TAKES_ARROW))
        } else {
            1.0
        };
        let turn = pointing(torso.rotation * INTO_QUIVER).slerp(pointing(forward), laid);
        let middle = hand_r + turn * Vec3::NEG_Z * ARROW_LENGTH * 0.5;
        Transform::from_translation(middle).with_rotation(turn)
    });

    let flipped = nock * Vec3::new(1.0, -1.0, 1.0);
    let (bent_up, bent_down) = (x(flex(nock)), x(-flex(flipped)));
    let low = Vec3::new(1.0, -1.0, 1.0);
    let limb = |bend: Vec3, by: Quat| bow * Transform::from_translation(bend).with_rotation(by);
    let string = |bend: Vec3, by: Quat, rest: Vec3| {
        let tip = bend + by * (rest - bend);
        let half = bone(nock, tip, (Vec3::ZERO, Vec3::Y));
        bow * half.with_scale(Vec3::new(1.0, nock.distance(tip), 1.0))
    };
    Archer {
        upper_arms: [
            bone(shoulders[0], elbow_l, (SHOULDERS[0], ELBOWS[0])),
            bone(shoulders[1], elbow_r, (SHOULDERS[1], ELBOWS[1])),
        ],
        forearms: [
            bone(elbow_l, hand_l, (ELBOWS[0], HANDS[0])),
            bone(elbow_r, hand_r, (ELBOWS[1], HANDS[1])),
        ],
        bow,
        limbs: [limb(BEND, bent_up), limb(BEND * low, bent_down)],
        strings: [
            string(BEND, bent_up, TIP),
            string(BEND * low, bent_down, TIP * low),
        ],
        arrow,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::heroes::HeroKind;

    const WAITING: HeroMoves = HeroMoves {
        kind: HeroKind::Kestrel,
        now: 1.3,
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
        raised: 1.0,
        fallen: 0.0,
        revival: 0.0,
        helping: 0.0,
        flinch: 0.0,
    };

    fn held(moves: &HeroMoves) -> Archer {
        hold_bow(moves, Transform::from_rotation(stance(moves)))
    }

    fn windup() -> f32 {
        HeroKind::Kestrel.stats().windup_secs
    }

    #[test]
    fn the_string_stays_as_long_as_it_is_while_the_bow_bends() {
        assert!(flex(NOCK).abs() < 1e-4, "it's straight at rest");
        let mut last = -1.0;
        for i in 0..=10 {
            let nock = NOCK + Vec3::Z * DRAW * i as f32 / 10.0;
            let bent = flex(nock);
            assert!(bent > last, "the further it's pulled, the more it bends");
            last = bent;
            let tip = BEND + x(bent) * (TIP - BEND);
            assert!((tip.distance(nock) - TIP.distance(NOCK)).abs() < 1e-3);
        }
        assert!(last < 0.8, "it doesn't break");
    }

    #[test]
    fn a_drawn_arrow_points_where_they_aim() {
        for pitch in [-0.9, -0.3, 0.0, 0.5, 1.0] {
            let moves = HeroMoves {
                pitch,
                attack: windup() - 1e-3,
                ..WAITING
            };
            let arrow = held(&moves).arrow.expect("there's one on the string");
            let aim = x(pitch) * Vec3::NEG_Z;
            assert!(arrow.forward().dot(aim) > 0.985, "{pitch}: {arrow:?}");
        }
    }

    #[test]
    fn the_next_arrow_comes_out_of_the_quiver() {
        let after = |secs: f32| {
            let attack = windup() + secs;
            held(&HeroMoves { attack, ..WAITING }).arrow
        };
        assert!(after(-0.01).is_some());
        assert!(after(0.01).is_none(), "it's in the air");
        assert!(after(TAKES_ARROW - 0.01).is_none());
        let taken = after(TAKES_ARROW).expect("it's in hand");
        assert!(taken.forward().y < -0.5, "it was upside down in there");
        let volley = HeroMoves {
            special: 0.0,
            ..WAITING
        };
        assert!(held(&volley).arrow.is_none(), "a volley leaves at once");
    }

    #[test]
    fn the_hands_never_jump_while_they_keep_shooting() {
        let every = HeroKind::Kestrel.stats().attack_secs;
        let step = 1.0 / 480.0;
        let hands = |attack: f32| {
            let held = held(&HeroMoves { attack, ..WAITING });
            held.forearms
                .map(|arm| arm.transform_point(Vec3::Y * 0.2))
                .into_iter()
                .chain([held.bow.translation])
                .collect::<Vec<_>>()
        };
        let mut before = hands(every);
        for i in 0..=(every / step) as u32 {
            let now = hands(i as f32 * step);
            for (from, to) in before.iter().zip(&now) {
                assert!(from.distance(*to) < 0.06, "{i}: {from} {to}");
            }
            before = now;
        }
    }

    #[test]
    fn the_arms_reach_what_they_hold() {
        for raised in [0.0, 0.5, 1.0] {
            for attack in [0.0, 0.05, 0.12, 0.2, 0.3, f32::INFINITY] {
                let moves = HeroMoves {
                    raised,
                    attack,
                    pitch: 0.3,
                    ..WAITING
                };
                let held = held(&moves);
                for side in 0..2 {
                    let upper = ELBOWS[side] - SHOULDERS[side];
                    let end = held.upper_arms[side].transform_point(upper);
                    assert!(end.distance(held.forearms[side].translation) < 1e-3);
                }
                let palm = held.forearms[0].transform_point(HANDS[0] - ELBOWS[0]);
                assert!(palm.distance(held.bow.translation) < 1e-3);
                if let Some(arrow) = held.arrow {
                    let palm = held.forearms[1].transform_point(HANDS[1] - ELBOWS[1]);
                    let end = arrow.transform_point(Vec3::Z * ARROW_LENGTH * 0.5);
                    assert!(palm.distance(end) < 1e-3);
                }
            }
        }
    }
}
