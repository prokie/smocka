//! Knights who are knocked out go flying, away from whoever struck them: their body goes loose as
//! it was drawn last, weapon and shield in hand, tumbles through the arena and off its walls, and
//! shrinks away (see [`tumble`](smocka_shared::minigames::tumble)). Local to each peer.

use avian3d::prelude::{SpatialQuery, SpatialQueryFilter};
use bevy::prelude::*;

use super::knights::KnightBody;
use crate::PHASE;
use crate::arena::MeleeLayer;
use crate::body::Fighter;
use crate::combat::{HitKind, MeleeCombatFeedback};
use crate::config::{GRAVITY, PLAYER_HEIGHT};
use smocka_shared::minigames::impact::unfrozen;
use smocka_shared::minigames::outline::OcclusionSilhouette;
use smocka_shared::minigames::tumble::{Obstacles, Tumble, Tumbles};

/// How long a body is seen for, in seconds.
const BODY_DURATION: f32 = 2.4;
/// How far from its middle a body lying down reaches.
const BODY_RADIUS: f32 = 0.28;
/// How fast a blow throws a body up, and along: this much, and this much more per knockback of the
/// weapon. All in metres per second.
const THROW_UP: f32 = 4.4;
const THROW_ALONG: f32 = 2.0;
const THROW_PER_KNOCKBACK: f32 = 0.65;
/// How fast someone falls over backwards when nobody struck them, in metres per second.
const COLLAPSE: Vec2 = Vec2::new(1.4, 2.2);
/// How far above the floor a body still notices it. It only has to be more than a body reaches.
const FLOOR_PROBE: f32 = 2.0;

/// Shows knights being knocked out.
pub(super) struct KnockoutsPlugin;

impl Plugin for KnockoutsPlugin {
    fn build(&self, app: &mut App) {
        app.add_observer(throw_knocked_out_knight);
        app.add_systems(
            Update,
            tumble_through_the_arena
                .run_if(in_state(PHASE))
                .run_if(unfrozen),
        );
    }
}

/// The velocity a knight is thrown at that was struck from `attacker`, relative to it, with a
/// weapon of this much knockback. `attacker` is `None` if nobody struck them, and then they fall
/// `backwards`.
fn throw(attacker: Option<Vec3>, knockback: f32, backwards: Vec3) -> Vec3 {
    let away = attacker.and_then(|attacker| (-attacker).with_y(0.0).try_normalize());
    match away {
        Some(away) => away * (THROW_ALONG + THROW_PER_KNOCKBACK * knockback) + Vec3::Y * THROW_UP,
        None => backwards * COLLAPSE.x + Vec3::Y * COLLAPSE.y,
    }
}

type Knights<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static KnightBody,
        &'static Transform,
        &'static mut OcclusionSilhouette,
    ),
>;

fn throw_knocked_out_knight(
    trigger: On<MeleeCombatFeedback>,
    fighters: Query<(&Fighter, &Transform)>,
    mut knights: Knights,
    parts: Query<&Transform>,
    mut commands: Commands,
) {
    let hit = trigger.event().0;
    if hit.kind != HitKind::KnockedOut {
        return;
    }
    let Some((entity, knight, body, mut silhouette)) = knights
        .iter_mut()
        .find(|(_, knight, ..)| knight.owner == hit.defender)
    else {
        return;
    };
    // The fire ring's victims are their own attackers.
    let attacker = fighters
        .iter()
        .find(|(fighter, _)| fighter.owner == hit.attacker && hit.attacker != hit.defender)
        .map(|(_, attacker)| attacker.translation - body.translation);
    let velocity = throw(
        attacker,
        hit.weapon.stats().knockback,
        body.rotation * Vec3::Z,
    );
    let mut tumble = Tumble::thrown(velocity)
        .with_gravity(GRAVITY)
        .lasting(BODY_DURATION)
        .sized(BODY_RADIUS, PLAYER_HEIGHT * 0.5);
    for limb in knight.limbs() {
        let posed: Vec<(Entity, Transform)> = limb
            .into_iter()
            .filter_map(|part| Some((part, *parts.get(part).ok()?)))
            .collect();
        if let Some(&(_, first)) = posed.first() {
            tumble = tumble.with_limb(first.translation, posed);
        }
    }
    silhouette.enabled = false;
    // Without `KnightBody`, it no longer follows its fighter.
    commands
        .entity(entity)
        .remove::<KnightBody>()
        .insert(tumble);
}

/// The arena's floors, walls, blocks and ramps.
struct Arena<'a, 'w, 's> {
    space: &'a SpatialQuery<'w, 's>,
    filter: SpatialQueryFilter,
}

impl Obstacles for Arena<'_, '_, '_> {
    fn floor(&self, at: Vec3) -> Option<f32> {
        self.space
            .cast_ray(at, Dir3::NEG_Y, FLOOR_PROBE, true, &self.filter)
            .map(|hit| at.y - hit.distance)
    }

    fn wall(&self, from: Vec3, to: Vec3, reach: f32) -> Option<(Vec3, Vec3)> {
        let (way, distance) = Dir3::new_and_length((to - from).with_y(0.0)).ok()?;
        let hit = self
            .space
            .cast_ray(from, way, distance + reach, true, &self.filter)?;
        // Ramps are floors.
        let normal = (hit.normal.y.abs() < 0.5).then(|| hit.normal.with_y(0.0))?;
        Some((from + way * (hit.distance - reach), normal.try_normalize()?))
    }
}

fn tumble_through_the_arena(space: SpatialQuery, mut tumbles: Tumbles) {
    tumbles.step(&Arena {
        space: &space,
        filter: SpatialQueryFilter::from_mask(MeleeLayer::Arena),
    });
}

#[cfg(test)]
mod tests {
    use bevy::prelude::*;

    use super::{COLLAPSE, throw};
    use crate::loadout::WeaponKind;

    #[test]
    fn a_blow_throws_away_from_the_attacker_and_harder_with_heavier_weapons() {
        let attacker = Vec3::new(0.0, 0.8, -1.5);
        let by = |weapon: WeaponKind| throw(Some(attacker), weapon.stats().knockback, Vec3::X);
        let sword = by(WeaponKind::Longsword);
        assert!(sword.z > 3.0 && sword.x.abs() < 1e-5 && sword.y > 0.0);
        assert!(by(WeaponKind::Mace).z > sword.z);
    }

    #[test]
    fn whoever_the_fire_gets_falls_over_backwards() {
        let burned = throw(None, 6.0, Vec3::Z);
        assert_eq!(burned, Vec3::new(0.0, COLLAPSE.y, COLLAPSE.x));
        // Nor does an attacker in the very same place make for a throw to nowhere.
        assert!(throw(Some(Vec3::ZERO), 6.0, Vec3::Z).is_finite());
    }
}
