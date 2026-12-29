//! Pouncing on someone: who a player would pounce on ([`mark_ahead`]), and what happens when they
//! get there. Another player is caught, and out for a moment. One of the townsfolk falls over, and
//! whoever knocked them over is dazed for everyone to see.

use bevy::prelude::*;
use lightyear::prelude::*;

use super::config::{
    BLUNDER_POINTS, CATCH_POINTS, CATCH_REACH, CATCH_RECOVERY, DAZED_TIME, MARK_ANGLE, POUNCE_RANGE,
};
use super::figure::{Doing, Figure, FigureState, GoneOn, Known, Person, Unmasked};
use super::round::{BlendInDirector, Scoreboard};
use super::{BlendInSystems, PHASE};
use smocka_shared::minigames::countdown::{countdown_ticks, has_started};
use smocka_shared::network::is_host;

/// Decides on the host who was caught.
pub struct PouncePlugin;

impl Plugin for PouncePlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            FixedUpdate,
            land_pounces
                .in_set(BlendInSystems::Catch)
                .run_if(is_host)
                .run_if(resource_exists::<BlendInDirector>)
                .run_if(in_state(PHASE))
                .run_if(has_started),
        );
    }
}

/// Which of `others`, each with its number and place, someone in `state` would pounce on: the
/// nearest one ahead, but rather someone straight ahead than someone a little nearer to the side.
pub fn mark_ahead(
    state: &FigureState,
    others: impl IntoIterator<Item = (u16, Vec2)>,
) -> Option<u16> {
    if !state.is_strolling() {
        return None;
    }
    let ahead = Vec2::from_angle(state.facing);
    others
        .into_iter()
        .filter_map(|(number, at)| {
            let off = at - state.position;
            let distance = off.length();
            // Someone standing right on top of them is ahead whichever way they are.
            let aside = if distance < 0.3 {
                0.0
            } else {
                ahead.angle_to(off).abs()
            };
            let marked = distance <= POUNCE_RANGE && aside <= MARK_ANGLE;
            marked.then_some((number, distance * (1.0 + aside)))
        })
        .min_by(|(_, a), (_, b)| a.total_cmp(b))
        .map(|(number, _)| number)
}

/// Someone who's been pounced on this tick.
struct Hit {
    pouncer: Entity,
    target: Entity,
    distance: f32,
    way: Vec2,
}

type Pounceable<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static Figure,
        &'static mut FigureState,
        Option<&'static Person>,
    ),
    Without<Unmasked>,
>;

/// Host only: knock over whoever a pounce has reached. Two players who fly at each other catch each
/// other.
fn land_pounces(
    timeline: Res<LocalTimeline>,
    fixed: Res<Time<Fixed>>,
    mut director: ResMut<BlendInDirector>,
    mut boards: Query<&mut Scoreboard>,
    mut figures: Pounceable,
    mut commands: Commands,
) {
    if director.is_over() {
        return;
    }
    let (now, timestep) = (timeline.tick(), fixed.timestep());
    let mut hits: Vec<Hit> = figures
        .iter()
        .filter_map(|(pouncer, _, state, _)| {
            let Doing::Pouncing { at: Some(at), .. } = state.doing else {
                return None;
            };
            let (target, _, there, _) =
                figures.iter().find(|(_, figure, ..)| figure.number == at)?;
            let off = there.position - state.position;
            (off.length() <= CATCH_REACH).then(|| Hit {
                pouncer,
                target,
                distance: off.length(),
                way: off
                    .try_normalize()
                    .unwrap_or_else(|| Vec2::from_angle(state.facing)),
            })
        })
        .collect();
    // Whoever is nearest gets them, if two are after the same one.
    hits.sort_by(|a, b| a.distance.total_cmp(&b.distance));
    let mut taken: Vec<Entity> = Vec::new();
    for hit in hits {
        if taken.contains(&hit.target) {
            continue;
        }
        let known = |entity| {
            let (.., person) = figures.get(entity).ok()?;
            person.map(|person| person.0.clone())
        };
        // Only players pounce.
        let Some(by) = known(hit.pouncer) else {
            continue;
        };
        taken.push(hit.target);
        let was = known(hit.target);
        if let Ok(mut board) = boards.single_mut() {
            board.record(&by, was.as_ref());
        }
        if let Ok((_, _, mut state, _)) = figures.get_mut(hit.pouncer) {
            let after = |time| now + countdown_ticks(time, timestep) as i32;
            state.doing = if was.is_some() {
                Doing::Recovering {
                    until: after(CATCH_RECOVERY),
                }
            } else {
                Doing::Dazed {
                    until: after(DAZED_TIME),
                }
            };
        }
        if let Some(was) = &was {
            director.caught(was.player, now, timestep);
        }
        commands.entity(hit.target).insert((
            Unmasked {
                was,
                by,
                way: hit.way,
            },
            GoneOn::after(now, timestep),
        ));
    }
}

impl Scoreboard {
    /// `by` knocked over `was`, or one of the townsfolk.
    fn record(&mut self, by: &Known, was: Option<&Known>) {
        if let Some(entry) = self.entry_mut(by.player) {
            if was.is_some() {
                entry.points += CATCH_POINTS;
                entry.catches += 1;
            } else {
                entry.points = entry.points.saturating_sub(BLUNDER_POINTS);
                entry.blunders += 1;
            }
        }
        if let Some(was) = was
            && let Some(entry) = self.entry_mut(was.player)
        {
            entry.caught += 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use bevy::prelude::*;
    use lightyear::prelude::{PeerId, Tick};

    use super::mark_ahead;
    use crate::config::POUNCE_RANGE;
    use crate::figure::{Doing, FigureState, Known};
    use crate::round::{ScoreEntry, Scoreboard};

    #[test]
    fn marks_the_nearest_one_ahead() {
        let me = FigureState::standing_at(Vec2::ZERO, Vec2::X);
        let (near, far) = ((1, Vec2::X), (2, Vec2::X * 2.0));
        assert_eq!(mark_ahead(&me, [far, near]), Some(1));
        let behind = (3, Vec2::NEG_X);
        assert_eq!(mark_ahead(&me, [behind]), None);
        let beyond = (4, Vec2::X * (POUNCE_RANGE + 0.1));
        assert_eq!(mark_ahead(&me, [beyond]), None);
        // Straight ahead rather than a little nearer to the side.
        let aside = (5, Vec2::from_angle(0.9) * 1.8);
        assert_eq!(mark_ahead(&me, [aside, far]), Some(2));
        let on_top = (6, Vec2::ZERO);
        assert_eq!(mark_ahead(&me, [on_top, near]), Some(6));
    }

    #[test]
    fn nobody_marks_anyone_while_dazed() {
        let dazed = FigureState {
            doing: Doing::Dazed { until: Tick(9) },
            ..FigureState::standing_at(Vec2::ZERO, Vec2::X)
        };
        assert_eq!(mark_ahead(&dazed, [(1, Vec2::X)]), None);
    }

    #[test]
    fn catching_players_scores_and_catching_townsfolk_costs() {
        let known = |id: u64| Known {
            player: PeerId::Netcode(id),
            name: String::new(),
            color: 0,
        };
        let (ada, bo) = (known(1), known(2));
        let mut board = Scoreboard(vec![
            ScoreEntry::new(ada.clone()),
            ScoreEntry::new(bo.clone()),
        ]);
        board.record(&ada, None);
        assert_eq!(board.0[0].points, 0, "never below nothing");
        board.record(&ada, Some(&bo));
        board.record(&ada, None);
        let points = |entry: &ScoreEntry| (entry.points, entry.catches, entry.blunders);
        assert_eq!(points(&board.0[0]), (1, 1, 2));
        assert_eq!((points(&board.0[1]), board.0[1].caught), ((0, 0, 0), 1));
    }
}
