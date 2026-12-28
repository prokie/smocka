//! Sudden-death closing fire ring: once a round runs long, the ring shrinks toward the centre of
//! the arena and burns fighters who remain outside it.

use std::collections::HashMap;
use std::time::Duration;

use avian3d::prelude::Position;
use bevy::prelude::*;
use lightyear::prelude::*;
use serde::{Deserialize, Serialize};

use super::body::{Fighter, Health};
use super::combat::{HitKind, MeleeChannel, MeleeCombatFeedback, MeleeHitEvent};
use super::config::{FIRE_RING_MIN_RADIUS, FIRE_RING_START_RADIUS, ZONE_DAMAGE};
use super::round::{MeleeDirector, MeleeRules, start_round};
use super::{MeleeSystems, PHASE};
use lightyear::prelude::server::ClientOf;
use smocka_shared::network::is_host;
use smocka_shared::session::undecided;

/// Replicated circular safe zone centred at `(0, 0)`.
#[derive(Component, Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
pub struct FireRing {
    pub radius: f32,
    pub active: bool,
}

impl FireRing {
    pub const fn full() -> Self {
        Self {
            radius: FIRE_RING_START_RADIUS,
            active: false,
        }
    }

    pub fn at_progress(progress: f32) -> Self {
        let t = progress.clamp(0.0, 1.0);
        Self {
            radius: FIRE_RING_START_RADIUS.lerp(FIRE_RING_MIN_RADIUS, t),
            active: true,
        }
    }

    pub fn contains(self, position: Vec3) -> bool {
        Vec2::new(position.x, position.z).length() <= self.radius
    }
}

#[derive(Resource, Debug)]
struct ZoneState {
    elapsed: Duration,
    delay: Duration,
    shrink: Duration,
    damage_interval: Duration,
    outside_time: HashMap<Entity, Duration>,
}

impl ZoneState {
    fn from_rules(rules: &MeleeRules) -> Self {
        Self {
            elapsed: Duration::ZERO,
            delay: rules.sudden_death_delay,
            shrink: rules.sudden_death_shrink,
            damage_interval: rules.zone_damage_interval,
            outside_time: HashMap::new(),
        }
    }
}

/// Registers [`FireRing`] replication, sudden-death shrinking and zone damage on the host.
pub struct ZonePlugin;

impl Plugin for ZonePlugin {
    fn build(&self, app: &mut App) {
        app.component::<FireRing>().replicate();
        app.add_systems(
            OnEnter(PHASE),
            spawn_ring.after(start_round).run_if(is_host),
        );
        app.add_systems(OnExit(PHASE), |mut commands: Commands| {
            commands.remove_resource::<ZoneState>();
        });
        app.add_systems(
            FixedUpdate,
            step_fire_ring
                .in_set(MeleeSystems::Zone)
                .run_if(in_state(PHASE))
                .run_if(undecided)
                .run_if(is_host),
        );
    }
}

fn spawn_ring(rules: Res<MeleeRules>, mut commands: Commands) {
    commands.insert_resource(ZoneState::from_rules(&rules));
    commands.spawn((
        FireRing::full(),
        DespawnOnExit(PHASE),
        Replicate::to_clients(NetworkTarget::All),
    ));
}

#[allow(clippy::too_many_arguments)]
fn step_fire_ring(
    time: Res<Time<Fixed>>,
    timeline: Res<LocalTimeline>,
    mut zone: ResMut<ZoneState>,
    mut ring: Single<&mut FireRing>,
    mut fighters: Query<(Entity, &Fighter, &Position, &mut Health)>,
    mut senders: Query<&mut MessageSender<MeleeHitEvent>, With<ClientOf>>,
    mut director: ResMut<MeleeDirector>,
    mut commands: Commands,
) {
    let dt = time.delta();
    zone.elapsed += dt;
    if zone.elapsed < zone.delay {
        return;
    }
    let was_active = ring.active;
    let progress = if zone.shrink.is_zero() {
        1.0
    } else {
        zone.elapsed.saturating_sub(zone.delay).as_secs_f32() / zone.shrink.as_secs_f32()
    };
    **ring = FireRing::at_progress(progress);
    if !was_active {
        info!("Sudden death fire ring closing in Medieval Melee");
    }

    let current = **ring;
    let interval = zone.damage_interval;
    for (entity, fighter, pos, mut health) in &mut fighters {
        if !health.is_alive() || current.contains(pos.0) {
            zone.outside_time.remove(&entity);
            continue;
        }
        let outside = zone.outside_time.entry(entity).or_insert(Duration::ZERO);
        *outside += dt;
        if *outside < interval {
            continue;
        }
        *outside = outside.saturating_sub(interval);
        health.remaining = health.remaining.saturating_sub(ZONE_DAMAGE);
        if !health.is_alive() {
            director.record_elimination(fighter.clone(), timeline.tick().0);
            info!(
                "{} ({:?}) was burned out by the fire ring",
                fighter.name, fighter.owner
            );
            let event = MeleeHitEvent {
                kind: HitKind::KnockedOut,
                attacker: fighter.owner,
                defender: fighter.owner,
                weapon: super::loadout::WeaponKind::Longsword,
                position: pos.0,
                damage: ZONE_DAMAGE,
            };
            commands.trigger(MeleeCombatFeedback(event));
            for mut sender in &mut senders {
                sender.send::<MeleeChannel>(event);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use bevy::math::Vec3;

    use super::FireRing;
    use crate::config::{FIRE_RING_MIN_RADIUS, FIRE_RING_START_RADIUS};

    #[test]
    fn fire_ring_shrinks_and_checks_distance() {
        let full = FireRing::full();
        assert!(!full.active);
        assert!(full.contains(Vec3::ZERO));
        assert!((full.radius - FIRE_RING_START_RADIUS).abs() < 1e-4);

        let done = FireRing::at_progress(1.0);
        assert!(done.active);
        assert!((done.radius - FIRE_RING_MIN_RADIUS).abs() < 1e-4);
        assert!(done.contains(Vec3::new(2.0, 0.0, 0.0)));
        assert!(!done.contains(Vec3::new(6.0, 0.0, 0.0)));
    }
}
