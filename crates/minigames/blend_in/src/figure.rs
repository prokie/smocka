//! Everyone on the square: a figure each, all alike. The host spawns them all, and what it sends
//! doesn't say which are players and which are townsfolk: [`Person`] and
//! [`Townsperson`](super::townsfolk::Townsperson) stay on the host. Only when someone is
//! [`Unmasked`], or [`Revealed`] as the round ends, does everyone learn who they were.
//!
//! A joiner predicts their own figure and interpolates everyone else's. The host does neither: it
//! holds every figure as it really is.

use std::time::Duration;

use bevy::prelude::*;
use lightyear::prelude::*;
use serde::{Deserialize, Serialize};

use super::PHASE;
use super::config::{MISS_RECOVERY, UNMASKED_TIME};
use smocka_shared::minigames::countdown::countdown_ticks;
use smocka_shared::minigames::util::{lerp_angle, normalize_angle};
use smocka_shared::network::is_host;
use smocka_shared::players::Player;

/// Someone on the square.
#[derive(Component, Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
pub struct Figure {
    /// Tells them apart from the others in this round. Given out in no particular order, so it
    /// doesn't tell what they are.
    pub number: u16,
}

/// What someone on the square is up to.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Doing {
    /// Walking or standing about, like everyone.
    #[default]
    Strolling,
    /// Flying at someone, or at nobody, until this tick.
    Pouncing { until: Tick, at: Option<u16> },
    /// Getting back up after a pounce.
    Recovering { until: Tick },
    /// Seeing stars after knocking over one of the townsfolk.
    Dazed { until: Tick },
}

/// Where a figure is and what it's doing. Predicted by its own player, interpolated for everyone
/// else.
#[derive(Component, Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
pub struct FigureState {
    /// Where it stands (x, z), in metres.
    pub position: Vec2,
    /// Which way it faces, in radians from `+x` towards `+z`. In `-π..π`.
    pub facing: f32,
    pub doing: Doing,
    /// Whether the pounce control was let go since the last pounce, so holding it doesn't keep
    /// pouncing.
    pub pounce_ready: bool,
}

impl FigureState {
    /// Someone standing at `position` (x, z), facing `way`.
    pub fn standing_at(position: Vec2, way: Vec2) -> Self {
        Self {
            position,
            facing: normalize_angle(way.to_angle()),
            doing: Doing::Strolling,
            pounce_ready: true,
        }
    }

    /// The same figure on tick `now`, done with whatever was to last until then.
    pub fn settled(mut self, now: Tick, timestep: Duration) -> Self {
        if let Doing::Pouncing { until, .. } = self.doing
            && now >= until
        {
            self.doing = Doing::Recovering {
                until: until + countdown_ticks(MISS_RECOVERY, timestep) as i32,
            };
        }
        if let Doing::Recovering { until } | Doing::Dazed { until } = self.doing
            && now >= until
        {
            self.doing = Doing::Strolling;
        }
        self
    }

    /// Whether it's just walking or standing about.
    pub fn is_strolling(self) -> bool {
        self.doing == Doing::Strolling
    }
}

impl Ease for FigureState {
    fn interpolating_curve_unbounded(start: Self, end: Self) -> impl Curve<Self> {
        FunctionCurve::new(Interval::UNIT, move |t| FigureState {
            // Avoid 1-ULP drift from `a * (1 - t) + a * t` when a figure is standing still.
            position: if start.position == end.position {
                start.position
            } else {
                start.position.lerp(end.position, t)
            },
            facing: lerp_angle(start.facing, end.facing, t),
            ..end
        })
    }
}

/// Which player someone turned out to be. Copied from the [`Player`], so it's still known if they
/// leave.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct Known {
    pub player: PeerId,
    pub name: String,
    /// Colour index for [`player_color`](smocka_shared::players::player_color).
    pub color: u8,
}

impl From<&Player> for Known {
    fn from(player: &Player) -> Self {
        Self {
            player: player.id,
            name: player.name.clone(),
            color: player.color,
        }
    }
}

/// Host only, on a figure: the player it is. Never sent.
#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub struct Person(pub Known);

/// On a figure that was knocked over, for everyone to see who it was. It's out of the round, and
/// gone a moment later.
#[derive(Component, Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Unmasked {
    /// The player it was, or `None` for one of the townsfolk.
    pub was: Option<Known>,
    /// The player who pounced, who is known now too.
    pub by: Known,
    /// Which way they were knocked over (x, z), of length 1.
    pub way: Vec2,
}

/// On every player's figure once the round is over: who they were all along.
#[derive(Component, Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct Revealed(pub Known);

/// Host only: the tick a figure is removed on.
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct GoneOn(Tick);

impl GoneOn {
    /// A while after tick `now`, once everyone has seen who it was.
    pub(super) fn after(now: Tick, timestep: Duration) -> Self {
        Self(now + countdown_ticks(UNMASKED_TIME, timestep) as i32)
    }
}

/// Host only: what it takes to put figures on the square, and their numbers.
#[derive(Resource, Debug)]
pub struct FigureSpawner {
    next_number: u16,
    /// The hosting player.
    host: Option<PeerId>,
}

impl FigureSpawner {
    pub fn new(host: Option<PeerId>) -> Self {
        Self {
            next_number: 0,
            host,
        }
    }

    /// Put someone on the square in `state`, on every peer.
    ///
    /// The host's own player is left out of [`InterpolationTarget`]: otherwise the host marks these
    /// figures [`Interpolated`] for itself, though it never interpolates them, and systems that skip
    /// interpolated figures (moving, smoothing) would skip them on the host too.
    fn spawn<'a>(
        &mut self,
        commands: &'a mut Commands,
        state: FigureState,
        player: Option<PeerId>,
    ) -> EntityCommands<'a> {
        let number = self.next_number;
        self.next_number = self.next_number.wrapping_add(1);
        commands.spawn((
            Figure { number },
            state,
            DespawnOnExit(PHASE),
            Replicate::to_clients(NetworkTarget::All),
            InterpolationTarget::to_clients(NetworkTarget::from_exclude(
                [player, self.host].into_iter().flatten(),
            )),
        ))
    }

    /// Put one of the townsfolk on the square, doing what `townsperson` says.
    pub fn townsperson(
        &mut self,
        commands: &mut Commands,
        state: FigureState,
        townsperson: impl Bundle,
    ) {
        self.spawn(commands, state, None).insert(townsperson);
    }

    /// Put `known` on the square, whose player is linked by `link`. They're removed when their
    /// client disconnects.
    pub fn player(
        &mut self,
        commands: &mut Commands,
        state: FigureState,
        known: Known,
        link: Entity,
    ) {
        let player = known.player;
        self.spawn(commands, state, Some(player)).insert((
            Person(known),
            PredictionTarget::to_clients(NetworkTarget::Single(player)),
            ControlledBy {
                owner: link,
                lifetime: Lifetime::default(),
            },
        ));
    }
}

/// Registers the replicated figure components.
pub struct FigurePlugin;

impl Plugin for FigurePlugin {
    fn build(&self, app: &mut App) {
        app.component::<Figure>().replicate();
        app.component::<FigureState>()
            .replicate()
            .predict()
            .add_linear_interpolation();
        app.component::<Unmasked>().replicate();
        app.component::<Revealed>().replicate();

        app.add_observer(announce_unmasked);
        app.add_systems(OnExit(PHASE), |mut commands: Commands| {
            commands.remove_resource::<FigureSpawner>();
        });
        app.add_systems(
            FixedUpdate,
            remove_unmasked
                .in_set(super::BlendInSystems::Finish)
                .run_if(is_host)
                .run_if(in_state(PHASE)),
        );
    }
}

/// Log on every peer who was knocked over by whom.
fn announce_unmasked(trigger: On<Add<Unmasked>>, figures: Query<&Unmasked>) {
    let Ok(Unmasked { was, by, .. }) = figures.get(trigger.entity) else {
        return;
    };
    match was {
        Some(was) => info!(
            "{} ({:?}) caught {} ({:?})",
            by.name, by.player, was.name, was.player
        ),
        None => info!(
            "{} ({:?}) knocked over one of the townsfolk",
            by.name, by.player
        ),
    }
}

/// Host only: take away those who were knocked over, once everyone has seen who they were.
fn remove_unmasked(
    timeline: Res<LocalTimeline>,
    gone: Query<(Entity, &GoneOn)>,
    mut commands: Commands,
) {
    for (entity, on) in &gone {
        if timeline.tick() >= on.0 {
            commands.entity(entity).despawn();
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use bevy::prelude::*;
    use lightyear::prelude::Tick;

    use super::{Doing, FigureState};
    use crate::config::MISS_RECOVERY;

    const TIMESTEP: Duration = Duration::from_millis(10);

    fn doing(doing: Doing) -> FigureState {
        FigureState {
            doing,
            ..FigureState::standing_at(Vec2::ZERO, Vec2::X)
        }
    }

    #[test]
    fn a_pounce_ends_in_getting_up_and_then_in_strolling() {
        let pouncing = doing(Doing::Pouncing {
            until: Tick(100),
            at: Some(3),
        });
        assert_eq!(pouncing.settled(Tick(99), TIMESTEP), pouncing);
        let recovered = Tick(100) + (MISS_RECOVERY.as_millis() / 10) as i32;
        let up = Doing::Recovering { until: recovered };
        assert_eq!(pouncing.settled(Tick(100), TIMESTEP).doing, up);
        assert!(doing(up).settled(recovered, TIMESTEP).is_strolling());
        assert!(!doing(up).settled(recovered - 1u32, TIMESTEP).is_strolling());
        // Even if it wasn't looked at in the meantime.
        assert!(pouncing.settled(recovered, TIMESTEP).is_strolling());
    }

    #[test]
    fn a_figure_turns_the_short_way_between_two_states() {
        let from = FigureState::standing_at(Vec2::ZERO, Vec2::new(-1.0, -0.1));
        let to = FigureState::standing_at(Vec2::X, Vec2::new(-1.0, 0.1));
        let halfway = FigureState::interpolating_curve_unbounded(from, to).sample_unchecked(0.5);
        assert!(halfway.position.distance(Vec2::X * 0.5) < 1e-6);
        assert!((halfway.facing.abs() - std::f32::consts::PI).abs() < 1e-4);
    }
}
