//! Round lifecycle for Sumo: countdown, the shrinking circular platform, eliminating cars that
//! fall off the edge, and finishing once at most one car remains.

use std::time::Duration;

use bevy::prelude::*;
use lightyear::prelude::*;
use serde::{Deserialize, Serialize};

use super::car::{SumoCar, SumoCarState};
use super::config::{INITIAL_RADIUS, MIN_RADIUS, SHRINK_DELAY, shrink_duration};
use super::{PHASE, SHRINK_SPEED_SETTING, SumoSystems};
use crate::minigames::countdown::{START_COUNTDOWN, StartTick};
use crate::minigames::outcome::{MinigameEnded, MinigameResult, Placement};
use crate::minigames::settings::MinigameSettings;
use crate::network::is_host;

/// Host only: timing overrides for the next Sumo round. Defaults match production gameplay; tests
/// shorten them so rounds finish quickly.
#[derive(Resource, Debug, Clone, Copy, PartialEq, Eq)]
pub struct SumoRules {
    pub countdown: Duration,
    pub shrink_delay: Duration,
    /// When set, overrides the host's `Ring shrink` lobby setting.
    pub shrink_duration_override: Option<Duration>,
}

impl Default for SumoRules {
    fn default() -> Self {
        Self {
            countdown: START_COUNTDOWN,
            shrink_delay: SHRINK_DELAY,
            shrink_duration_override: None,
        }
    }
}

/// The round platform everyone fights on. Replicated from the host to every peer so visuals match
/// the exact knock-off radius.
#[derive(Component, Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
pub struct SumoPlatform {
    /// Current safe radius from `(0, 0)`, in world units. Cars past this fall off.
    pub radius: f32,
    /// Whether the platform has begun shrinking.
    pub shrinking: bool,
    /// Seconds elapsed since play started (after the countdown).
    pub elapsed: f32,
}

impl Default for SumoPlatform {
    fn default() -> Self {
        Self {
            radius: INITIAL_RADIUS,
            shrinking: false,
            elapsed: 0.0,
        }
    }
}

impl SumoPlatform {
    /// Advance the platform by `dt` seconds given `delay` before shrinking starts and `duration`
    /// to reach [`MIN_RADIUS`].
    pub fn advance(&mut self, dt: f32, delay: Duration, duration: Duration) {
        self.elapsed += dt.max(0.0);
        let delay_secs = delay.as_secs_f32();
        if self.elapsed < delay_secs {
            return;
        }
        self.shrinking = true;
        let shrink_secs = duration.as_secs_f32();
        let t = if shrink_secs <= 0.0 {
            1.0
        } else {
            ((self.elapsed - delay_secs) / shrink_secs).clamp(0.0, 1.0)
        };
        self.radius = INITIAL_RADIUS + (MIN_RADIUS - INITIAL_RADIUS) * t;
    }

    /// Whether a car centred at `position` has fallen off the platform.
    pub fn is_outside(self, position: Vec2) -> bool {
        position.length() > self.radius
    }
}

/// Host only: tracks cars knocked off the platform so placements can be awarded in reverse order.
#[derive(Resource, Debug, Default)]
pub struct SumoDirector {
    eliminated: Vec<(SumoCar, Tick)>,
    over: bool,
}

impl SumoDirector {
    pub fn record_elimination(&mut self, car: SumoCar, tick: Tick) {
        self.eliminated.push((car, tick));
    }
}

/// Registers [`SumoPlatform`] replication and runs the host's round lifecycle.
pub struct SumoRoundPlugin;

impl Plugin for SumoRoundPlugin {
    fn build(&self, app: &mut App) {
        app.component::<SumoPlatform>().replicate();
        app.init_resource::<SumoRules>();
        app.add_systems(OnEnter(PHASE), start_round.run_if(is_host));
        app.add_systems(OnExit(PHASE), |mut commands: Commands| {
            commands.remove_resource::<SumoDirector>();
        });
        app.add_systems(
            FixedUpdate,
            (shrink_platform, eliminate_fallen_cars, end_sumo)
                .chain()
                .in_set(SumoSystems::Finish)
                .run_if(is_host)
                .run_if(resource_exists::<SumoDirector>)
                .run_if(in_state(PHASE)),
        );
    }
}

fn start_round(
    rules: Res<SumoRules>,
    timeline: Res<LocalTimeline>,
    fixed: Res<Time<Fixed>>,
    mut commands: Commands,
) {
    let start = StartTick::after(timeline.tick(), rules.countdown, fixed.timestep());
    info!(
        "Sumo starts in {} s, on tick {}",
        rules.countdown.as_secs_f32().ceil() as u32,
        start.0.0
    );
    commands.spawn((
        start,
        SumoPlatform::default(),
        DespawnOnExit(PHASE),
        Replicate::to_clients(NetworkTarget::All),
    ));
    commands.insert_resource(SumoDirector::default());
}

fn shrink_platform(
    time: Res<Time>,
    timeline: Res<LocalTimeline>,
    rules: Res<SumoRules>,
    settings: Res<MinigameSettings>,
    mut round: Single<(&StartTick, &mut SumoPlatform)>,
) {
    if !round.0.has_started(timeline.tick()) {
        return;
    }
    let duration = rules
        .shrink_duration_override
        .unwrap_or_else(|| shrink_duration(settings.get(SHRINK_SPEED_SETTING)));
    let was_shrinking = round.1.shrinking;
    round
        .1
        .advance(time.delta_secs(), rules.shrink_delay, duration);
    if !was_shrinking && round.1.shrinking {
        info!("Sumo platform is shrinking");
    }
}

fn eliminate_fallen_cars(
    timeline: Res<LocalTimeline>,
    platform: Single<&SumoPlatform>,
    cars: Query<(Entity, &SumoCar, &SumoCarState)>,
    mut director: ResMut<SumoDirector>,
    mut commands: Commands,
) {
    let tick = timeline.tick();
    for (entity, car, state) in &cars {
        if platform.is_outside(state.position) {
            info!(
                "{} ({:?}) fell off the Sumo platform on tick {}",
                car.name, car.owner, tick.0
            );
            director.record_elimination(car.clone(), tick);
            commands.entity(entity).despawn();
        }
    }
}

fn end_sumo(mut director: ResMut<SumoDirector>, cars: Query<&SumoCar>, mut commands: Commands) {
    if director.over {
        return;
    }
    let survivors: Vec<SumoCar> = cars.iter().cloned().collect();
    if survivors.len() >= 2 {
        return;
    }
    director.over = true;

    if director.eliminated.is_empty() {
        match survivors.first() {
            Some(car) => info!(
                "Abandoning Sumo: every other player left, leaving {} ({:?}) alone",
                car.name, car.owner
            ),
            None => info!("Abandoning Sumo: every player has left"),
        }
        commands.trigger(MinigameEnded::Abandoned);
        return;
    }

    let placements = sumo_placements(&survivors, &director.eliminated);
    let summary = sumo_summary(survivors.len());
    let winners: Vec<&str> = placements
        .iter()
        .filter(|placement| placement.place == 1)
        .map(|placement| placement.name.as_str())
        .collect();
    info!("Sumo over ({summary}): winner(s) {winners:?}");
    commands.trigger(MinigameEnded::Won(MinigameResult {
        placements,
        summary,
    }));
}

/// Placements for a finished Sumo round: any survivor takes 1st, followed by eliminated cars in
/// reverse order of elimination. Cars knocked off on the same tick share a place.
pub fn sumo_placements(survivors: &[SumoCar], eliminated: &[(SumoCar, Tick)]) -> Vec<Placement> {
    let mut placements = Vec::with_capacity(survivors.len() + eliminated.len());
    for car in survivors {
        placements.push(placement(car, 1, "last car on the ring"));
    }

    let mut ordered: Vec<&(SumoCar, Tick)> = eliminated.iter().collect();
    ordered.sort_by_key(|a| std::cmp::Reverse(a.1));

    let mut place = placements.len() as u32 + 1;
    let mut last_tick: Option<Tick> = None;
    for (index, (car, tick)) in ordered.iter().enumerate() {
        if last_tick != Some(*tick) {
            place = (survivors.len() + index) as u32 + 1;
            last_tick = Some(*tick);
        }
        placements.push(placement(car, place, "knocked off"));
    }
    placements
}

fn placement(car: &SumoCar, place: u32, note: &str) -> Placement {
    Placement {
        player: car.owner,
        name: car.name.clone(),
        color: car.color,
        place,
        note: note.into(),
    }
}

pub fn sumo_summary(survivors: usize) -> String {
    if survivors == 1 {
        "Last car standing".into()
    } else {
        "Double ring-out!".into()
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use bevy::math::Vec2;
    use lightyear::prelude::{PeerId, Tick};

    use super::{SumoCar, SumoPlatform, sumo_placements, sumo_summary};
    use crate::minigames::sumo::config::{INITIAL_RADIUS, MIN_RADIUS};

    fn car(id: u64, name: &str) -> SumoCar {
        SumoCar {
            owner: PeerId::Netcode(id),
            name: name.into(),
            color: id as u8,
        }
    }

    #[test]
    fn platform_waits_then_shrinks_linearly_to_minimum() {
        let mut platform = SumoPlatform::default();
        let delay = Duration::from_secs(4);
        let duration = Duration::from_secs(10);

        platform.advance(3.0, delay, duration);
        assert!(!platform.shrinking);
        assert_eq!(platform.radius, INITIAL_RADIUS);

        platform.advance(6.0, delay, duration);
        assert!(platform.shrinking);
        let mid = (INITIAL_RADIUS + MIN_RADIUS) / 2.0;
        assert!((platform.radius - mid).abs() < 1e-3);

        platform.advance(10.0, delay, duration);
        assert_eq!(platform.radius, MIN_RADIUS);
        assert!(platform.is_outside(Vec2::new(MIN_RADIUS + 1.0, 0.0)));
        assert!(!platform.is_outside(Vec2::new(MIN_RADIUS - 1.0, 0.0)));
    }

    #[test]
    fn last_car_wins_and_same_tick_ring_outs_tie() {
        let a = car(1, "Ada");
        let b = car(2, "Bo");
        let c = car(3, "Cy");

        let placements = sumo_placements(&[a], &[(b, Tick(10)), (c, Tick(10))]);
        assert_eq!(placements.len(), 3);
        assert_eq!(
            (placements[0].name.as_str(), placements[0].place),
            ("Ada", 1)
        );
        assert_eq!(placements[1].place, 2);
        assert_eq!(placements[2].place, 2);
        assert_eq!(sumo_summary(1), "Last car standing");
        assert_eq!(sumo_summary(0), "Double ring-out!");
    }
}
