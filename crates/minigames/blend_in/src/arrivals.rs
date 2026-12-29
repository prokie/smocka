//! Newcomers: every few seconds some people walk in through the gates, and as many of the townsfolk
//! go home. A player who was caught comes back as one of them, so nobody knows which.

use bevy::prelude::*;
use lightyear::prelude::*;
use rand::RngExt;
use rand::seq::SliceRandom;

use super::config::ARRIVALS_AT_ONCE;
use super::errands::Errand;
use super::figure::{FigureSpawner, FigureState, Known, Unmasked};
use super::round::{BlendInDirector, BlendInRules};
use super::square::GATES;
use super::townsfolk::Townsperson;
use super::{BlendInSystems, PHASE};
use smocka_shared::minigames::countdown::{countdown_ticks, has_started};
use smocka_shared::network::is_host;
use smocka_shared::players::Player;

/// Has the host let people in and out.
pub struct ArrivalsPlugin;

impl Plugin for ArrivalsPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            FixedUpdate,
            let_people_in
                .in_set(BlendInSystems::Arrive)
                .run_if(is_host)
                .run_if(resource_exists::<BlendInDirector>)
                .run_if(resource_exists::<FigureSpawner>)
                .run_if(in_state(PHASE))
                .run_if(has_started),
        );
    }
}

type Townsfolk<'w, 's> =
    Query<'w, 's, (&'static FigureState, &'static mut Townsperson), Without<Unmasked>>;

/// Host only: let the next few people in, once it's time.
#[allow(clippy::too_many_arguments)]
fn let_people_in(
    timeline: Res<LocalTimeline>,
    fixed: Res<Time<Fixed>>,
    rules: Res<BlendInRules>,
    mut director: ResMut<BlendInDirector>,
    mut spawner: ResMut<FigureSpawner>,
    players: Query<(&Player, &ControlledBy)>,
    mut errands: Query<&mut Errand>,
    mut townsfolk: Townsfolk,
    mut commands: Commands,
) {
    let (now, timestep) = (timeline.tick(), fixed.timestep());
    if now < director.next_arrivals || director.is_over() {
        return;
    }
    let mut rng = rand::rng();
    let wait = rules.arrival_interval.mul_f32(rng.random_range(0.8..1.2));
    director.next_arrivals = now + countdown_ticks(wait, timestep) as i32;

    let back = director.take_returning(now, GATES.len());
    let crowd = director.crowd;
    let coming = if crowd == 0 {
        back.len()
    } else {
        ARRIVALS_AT_ONCE.max(back.len() + 1)
    };
    let mut gates = GATES;
    gates.shuffle(&mut rng);
    let mut strangers = 0;
    for (index, gate) in gates.into_iter().take(coming).enumerate() {
        let state = FigureState::standing_at(gate.threshold(), -gate.out);
        let returning = back
            .get(index)
            .and_then(|id| players.iter().find(|(player, _)| player.id == *id));
        if let Some((player, link)) = returning {
            debug!("{} ({:?}) is back on the square", player.name, player.id);
            spawner.player(&mut commands, state, Known::from(player), link.owner);
            for mut errand in &mut errands {
                if errand.player == player.id {
                    errand.renew(&mut rng);
                }
            }
        } else if crowd > 0 {
            let someone = Townsperson::arriving(&mut rng);
            spawner.townsperson(&mut commands, state, someone);
            strangers += 1;
        }
    }

    let mut staying: Vec<_> = townsfolk
        .iter_mut()
        .filter(|(_, townsperson)| !townsperson.is_leaving())
        .collect();
    let too_many = (staying.len() + strangers).saturating_sub(crowd);
    staying.shuffle(&mut rng);
    for (state, townsperson) in staying.iter_mut().take(too_many) {
        townsperson.go_home(state.position, &mut rng);
    }
}
