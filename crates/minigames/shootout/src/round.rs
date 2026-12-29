//! When a shootout starts and ends: the countdown, knockouts, placements and abandoning if
//! everyone else leaves.
//!
//! The host keeps [`ShootoutDirector`] for the round, recording each knockout with the tick it
//! happened on so players knocked out on the same tick share a place. In free-for-all, once at
//! most one gunner remains, the shootout ends; in team mode, it ends once at most one team has
//! survivors. Either way, it's won if at least one knockout happened, or abandoned if every other
//! player or team simply left.

use std::time::Duration;

use bevy::prelude::*;
use lightyear::prelude::*;

use super::arena::ArenaId;
use super::config::{
    PICKUP_FIRST_DELAY, PICKUP_INTERVAL, SUDDEN_DEATH_DELAY, SUDDEN_DEATH_SHRINK,
    ZONE_DAMAGE_INTERVAL,
};
use super::gunner::{Gunner, Health};
use super::team::{ShootoutMode, Team};
use super::{ARENA_SETTING, BOUNCE_SETTING, MODE_SETTING, PHASE, ShootoutSystems};
use smocka_shared::minigames::countdown::{START_COUNTDOWN, StartTick};
use smocka_shared::minigames::outcome::{MinigameEnded, MinigameResult, Placement};
use smocka_shared::minigames::settings::MinigameSettings;
use smocka_shared::network::is_host;

/// Host only: timing for the countdown, centre pickups and sudden death in the next shootout.
/// Defaults to [`START_COUNTDOWN`] and the constants in [`config`](super::config); tests can
/// shorten them without waiting tens of seconds.
#[derive(Resource, Debug, Clone, Copy, PartialEq, Eq)]
pub struct ShootoutRules {
    /// How long everyone waits at their spawn before they can move and shoot.
    pub countdown: Duration,
    pub pickup_first_delay: Duration,
    pub pickup_interval: Duration,
    pub sudden_death_delay: Duration,
    pub sudden_death_shrink: Duration,
    pub zone_damage_interval: Duration,
}

impl Default for ShootoutRules {
    fn default() -> Self {
        Self {
            countdown: START_COUNTDOWN,
            pickup_first_delay: PICKUP_FIRST_DELAY,
            pickup_interval: PICKUP_INTERVAL,
            sudden_death_delay: SUDDEN_DEATH_DELAY,
            sudden_death_shrink: SUDDEN_DEATH_SHRINK,
            zone_damage_interval: ZONE_DAMAGE_INTERVAL,
        }
    }
}

/// Host only: mode and knockouts so far in this shootout. Exists while playing.
#[derive(Resource, Debug, Default)]
pub struct ShootoutDirector {
    mode: ShootoutMode,
    /// Knocked-out gunners in the order they went out, with the tick they were knocked out on.
    knocked_out: Vec<(Gunner, Tick)>,
    /// Those who went out and don't have a paint mortar yet, and where they went out.
    waiting: Vec<(Gunner, Vec2)>,
    /// Set once the shootout has handed control back to the session, so it only does that once.
    over: bool,
}

impl ShootoutDirector {
    /// A fresh director for a shootout played in `mode`.
    pub fn new(mode: ShootoutMode) -> Self {
        Self {
            mode,
            ..Self::default()
        }
    }

    /// Record that `gunner` was knocked out on `tick`, at `spot`.
    pub fn record_knockout(&mut self, gunner: Gunner, tick: Tick, spot: Vec2) {
        self.waiting.push((gunner.clone(), spot));
        self.knocked_out.push((gunner, tick));
    }

    /// Whether the shootout has ended.
    pub(super) fn is_over(&self) -> bool {
        self.over
    }

    /// Whether anyone who went out is waiting for a paint mortar (see [`mortar`](super::mortar)).
    pub(super) fn has_waiting(&self) -> bool {
        !self.waiting.is_empty()
    }

    /// Those waiting for a paint mortar, and where they went out. They don't wait any longer.
    pub(super) fn take_waiting(&mut self) -> Vec<(Gunner, Vec2)> {
        std::mem::take(&mut self.waiting)
    }
}

/// Who [`apply_damage`] hits, and where they are.
pub struct Target<'a> {
    pub entity: Entity,
    pub gunner: &'a Gunner,
    pub position: Vec2,
}

/// Host only: deal one hit of damage to `target` from `source`. When health reaches zero, records
/// the knockout in `director` and despawns `target`, returning `true`.
pub fn apply_damage(
    director: Option<&mut ShootoutDirector>,
    commands: &mut Commands,
    target: Target,
    health: &mut Health,
    tick: Tick,
    source: &str,
) -> bool {
    let gunner = target.gunner;
    health.remaining = health.remaining.saturating_sub(1);
    debug!(
        "{} ({:?}) hit by {source} ({}/{} hp left)",
        gunner.name, gunner.owner, health.remaining, health.max
    );
    if health.remaining == 0 {
        info!(
            "{} ({:?}) knocked out by {source} on tick {}",
            gunner.name, gunner.owner, tick.0
        );
        if let Some(director) = director {
            director.record_knockout(gunner.clone(), tick, target.position);
        }
        commands.entity(target.entity).despawn();
        return true;
    }
    false
}

/// Host only: ends the shootout.
pub struct RoundPlugin;

impl Plugin for RoundPlugin {
    fn build(&self, app: &mut App) {
        app.component::<ArenaId>().replicate();
        app.init_resource::<ShootoutRules>();
        app.add_systems(OnEnter(PHASE), start_round.run_if(is_host));
        app.add_systems(OnExit(PHASE), |mut commands: Commands| {
            commands.remove_resource::<ShootoutDirector>();
        });
        app.add_systems(
            FixedUpdate,
            end_shootout
                .in_set(ShootoutSystems::Finish)
                .run_if(is_host)
                .run_if(resource_exists::<ShootoutDirector>)
                .run_if(in_state(PHASE)),
        );
    }
}

/// Host only: set the round up, and count down to its start (see
/// [`countdown`](smocka_shared::minigames::countdown)). Until then, gunners can't walk or shoot,
/// and the pickup and sudden-death clocks wait.
fn start_round(
    rules: Res<ShootoutRules>,
    settings: Res<MinigameSettings>,
    timeline: Res<LocalTimeline>,
    fixed: Res<Time<Fixed>>,
    mut commands: Commands,
) {
    let mode = ShootoutMode::from_setting(settings.get(MODE_SETTING));
    let arena = ArenaId::from_setting(settings.get(ARENA_SETTING));
    let start = StartTick::after(timeline.tick(), rules.countdown, fixed.timestep());
    info!(
        "Shootout ({}, {}, paint ball bounce {}) starts in {} s, on tick {}",
        mode.name(),
        arena.name(),
        BOUNCE_SETTING.setting().label(settings.get(BOUNCE_SETTING)),
        rules.countdown.as_secs_f32().ceil() as u32,
        start.0.0
    );
    commands.spawn((
        start,
        arena,
        DespawnOnExit(PHASE),
        Replicate::to_clients(NetworkTarget::All),
    ));
    commands.insert_resource(ShootoutDirector::new(mode));
}

/// Host only: once at most one gunner (free-for-all) or one team (teams) is left, either finish
/// the shootout with placements or abandon it if nobody was knocked out (meaning every other
/// player or the whole opposing team left).
pub(super) fn end_shootout(
    mut director: ResMut<ShootoutDirector>,
    gunners: Query<&Gunner>,
    mut commands: Commands,
) {
    if director.over {
        return;
    }
    let survivors: Vec<Gunner> = gunners.iter().cloned().collect();
    match director.mode {
        ShootoutMode::FreeForAll => {
            if survivors.len() >= 2 {
                return;
            }
        }
        ShootoutMode::Teams => {
            let has_blue = survivors
                .iter()
                .any(|gunner| gunner.team == Some(Team::Blue));
            let has_red = survivors
                .iter()
                .any(|gunner| gunner.team == Some(Team::Red));
            if has_blue && has_red {
                return;
            }
        }
    }
    director.over = true;

    if director.knocked_out.is_empty() {
        match (director.mode, survivors.first()) {
            (ShootoutMode::Teams, Some(gunner)) => info!(
                "Abandoning the team shootout: every player on the opposing team left (remaining: {:?})",
                gunner.team
            ),
            (ShootoutMode::FreeForAll, Some(gunner)) => info!(
                "Abandoning the shootout: every other player left, leaving {} ({:?}) alone",
                gunner.name, gunner.owner
            ),
            (_, None) => info!("Abandoning the shootout: every player has left"),
        }
        commands.trigger(MinigameEnded::Abandoned);
        return;
    }

    let (placements, summary) = match director.mode {
        ShootoutMode::FreeForAll => (
            shootout_placements(&survivors, &director.knocked_out),
            shootout_summary(survivors.len()),
        ),
        ShootoutMode::Teams => {
            let winning_team = survivors.first().and_then(|gunner| gunner.team);
            (
                team_shootout_placements(&survivors, &director.knocked_out),
                team_shootout_summary(winning_team),
            )
        }
    };
    let winners: Vec<&str> = placements
        .iter()
        .filter(|placement| placement.place == 1)
        .map(|placement| placement.name.as_str())
        .collect();
    info!("Shootout over ({summary}): winner(s) {winners:?}");
    commands.trigger(MinigameEnded::Won(MinigameResult {
        placements,
        summary,
    }));
}

/// The results screen's line under the headline in free-for-all mode.
pub fn shootout_summary(survivors: usize) -> String {
    if survivors == 0 {
        "No survivors".into()
    } else {
        "Last one standing".into()
    }
}

/// The results screen's line under the headline in team mode.
pub fn team_shootout_summary(winning_team: Option<Team>) -> String {
    match winning_team {
        Some(team) => format!("{} team wins", team.name()),
        None => "No survivors".into(),
    }
}

/// Final placements for a free-for-all shootout: any surviving gunner(s) first, then knocked-out
/// gunners from last-out to first-out. Players knocked out on the same tick share a place, and
/// the next place skips ahead.
pub fn shootout_placements(survivors: &[Gunner], knocked_out: &[(Gunner, Tick)]) -> Vec<Placement> {
    let mut placements = Vec::with_capacity(survivors.len() + knocked_out.len());
    for gunner in survivors {
        placements.push(placement_for(gunner, 1, String::new()));
    }

    let mut eliminated: Vec<&(Gunner, Tick)> = knocked_out.iter().collect();
    // Latest knockout first; preserve insertion order within the same tick.
    eliminated.sort_by(|(_, a), (_, b)| b.cmp(a));

    let mut previous_tick: Option<Tick> = None;
    let mut current_place = (survivors.len() + 1) as u32;
    for (index, (gunner, tick)) in eliminated.into_iter().enumerate() {
        if previous_tick != Some(*tick) {
            current_place = (survivors.len() + index + 1) as u32;
            previous_tick = Some(*tick);
        }
        placements.push(placement_for(gunner, current_place, String::new()));
    }
    placements
}

/// Final placements for a team shootout: everyone on the winning team (including teammates
/// knocked out earlier) ties for 1st, and everyone on the losing team ties for the place below
/// them so teammates always earn the same points. If no survivors remain (simultaneous final
/// knockouts), everyone ties for 1st.
pub fn team_shootout_placements(
    survivors: &[Gunner],
    knocked_out: &[(Gunner, Tick)],
) -> Vec<Placement> {
    let winning_team = survivors.first().and_then(|gunner| gunner.team);
    let mut eliminated: Vec<&(Gunner, Tick)> = knocked_out.iter().collect();
    eliminated.sort_by(|(_, a), (_, b)| b.cmp(a));

    let all: Vec<&Gunner> = survivors
        .iter()
        .chain(eliminated.into_iter().map(|(gunner, _)| gunner))
        .collect();

    let team_note = |gunner: &Gunner| {
        gunner
            .team
            .map_or_else(String::new, |team| team.name().to_string())
    };

    let Some(winner) = winning_team else {
        return all
            .into_iter()
            .map(|gunner| placement_for(gunner, 1, team_note(gunner)))
            .collect();
    };

    let (winners, losers): (Vec<&Gunner>, Vec<&Gunner>) = all
        .into_iter()
        .partition(|gunner| gunner.team == Some(winner));
    let loser_place = (winners.len() + 1) as u32;

    let mut placements = Vec::with_capacity(winners.len() + losers.len());
    for gunner in winners {
        placements.push(placement_for(gunner, 1, team_note(gunner)));
    }
    for gunner in losers {
        placements.push(placement_for(gunner, loser_place, team_note(gunner)));
    }
    placements
}

fn placement_for(gunner: &Gunner, place: u32, note: String) -> Placement {
    Placement {
        player: gunner.owner,
        name: gunner.name.clone(),
        color: gunner.color,
        place,
        note,
    }
}

#[cfg(test)]
mod tests {
    use lightyear::prelude::{PeerId, Tick};

    use super::{
        shootout_placements, shootout_summary, team_shootout_placements, team_shootout_summary,
    };
    use crate::gunner::Gunner;
    use crate::team::Team;
    use smocka_shared::minigames::outcome::MinigameResult;
    use smocka_shared::standings::points_for;

    fn gunner(id: u64, name: &str) -> Gunner {
        Gunner {
            owner: PeerId::Netcode(id),
            name: name.into(),
            color: id as u8,
            team: None,
        }
    }

    fn team_gunner(id: u64, name: &str, team: Team) -> Gunner {
        Gunner {
            owner: PeerId::Netcode(id),
            name: name.into(),
            color: team.color_index(),
            team: Some(team),
        }
    }

    #[test]
    fn survivor_wins_and_knocked_out_place_from_last_out_to_first() {
        let placements = shootout_placements(
            &[gunner(1, "Ada")],
            &[(gunner(2, "Bo"), Tick(30)), (gunner(3, "Cy"), Tick(60))],
        );
        let labels: Vec<String> = placements.iter().map(|p| p.describe()).collect();
        assert_eq!(labels, ["1st Ada", "2nd Cy", "3rd Bo"]);
        assert_eq!(shootout_summary(1), "Last one standing");
    }

    #[test]
    fn simultaneous_knockouts_share_a_place() {
        // Double knockout leaves no survivors: both tie for 1st.
        let tie_win = shootout_placements(
            &[],
            &[(gunner(1, "Ada"), Tick(50)), (gunner(2, "Bo"), Tick(50))],
        );
        let labels: Vec<String> = tie_win.iter().map(|p| p.describe()).collect();
        assert_eq!(labels, ["1st Ada", "1st Bo"]);
        assert_eq!(shootout_summary(0), "No survivors");

        // Mid-round double knockout shares 2nd and skips 3rd.
        let placements = shootout_placements(
            &[gunner(1, "Ada")],
            &[
                (gunner(4, "Di"), Tick(20)),
                (gunner(2, "Bo"), Tick(40)),
                (gunner(3, "Cy"), Tick(40)),
            ],
        );
        let labels: Vec<String> = placements.iter().map(|p| p.describe()).collect();
        assert_eq!(labels, ["1st Ada", "2nd Bo", "2nd Cy", "4th Di"]);
    }

    #[test]
    fn team_win_places_all_winning_teammates_first_and_all_losers_together() {
        // Ada (Blue) survives; Cy (Blue) was knocked out earlier; Bo and Di (Red) were knocked out.
        let placements = team_shootout_placements(
            &[team_gunner(1, "Ada", Team::Blue)],
            &[
                (team_gunner(3, "Cy", Team::Blue), Tick(20)),
                (team_gunner(2, "Bo", Team::Red), Tick(35)),
                (team_gunner(4, "Di", Team::Red), Tick(50)),
            ],
        );
        let labels: Vec<String> = placements.iter().map(|p| p.describe()).collect();
        assert_eq!(
            labels,
            [
                "1st Ada (Blue)",
                "1st Cy (Blue)",
                "3rd Di (Red)",
                "3rd Bo (Red)",
            ]
        );
        assert_eq!(team_shootout_summary(Some(Team::Blue)), "Blue team wins");

        // Both Blue teammates earn 2 points (beating both Red players); both Red players earn 0.
        let result = MinigameResult {
            placements,
            summary: team_shootout_summary(Some(Team::Blue)),
        };
        let points: Vec<u32> = result
            .placements
            .iter()
            .map(|p| points_for(p, &result))
            .collect();
        assert_eq!(points, [2, 2, 0, 0]);
    }

    #[test]
    fn team_draw_on_simultaneous_final_knockouts_ties_everyone_for_first() {
        let placements = team_shootout_placements(
            &[],
            &[
                (team_gunner(1, "Ada", Team::Blue), Tick(40)),
                (team_gunner(2, "Bo", Team::Red), Tick(40)),
            ],
        );
        let labels: Vec<String> = placements.iter().map(|p| p.describe()).collect();
        assert_eq!(labels, ["1st Ada (Blue)", "1st Bo (Red)"]);
        assert_eq!(team_shootout_summary(None), "No survivors");
    }
}
