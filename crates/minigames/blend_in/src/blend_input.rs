//! Reading this player's Blend In controls into a [`BlendInput`] each tick, for the host.
//!
//! Keys only walk in eight directions, so sticks do too, and so do the townsfolk. Otherwise anyone
//! walking a little off would give away what they are.

use std::f32::consts::FRAC_PI_4;

use bevy::ecs::entity::{EntityMapper, MapEntities};
use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use bevy_enhanced_input::prelude::{Action, TriggerState};
use lightyear::input::client::InputSystems;
use lightyear::input::server::InputValidationAppExt;
use lightyear::prelude::input::native::{ActionState, InputMarker};
use lightyear::prelude::*;
use serde::{Deserialize, Serialize};

use super::PHASE;
use super::figure::{Doing, Figure, FigureState, Unmasked};
use super::pounce::mark_ahead;
use smocka_shared::controls::{actions, fired, strength};
use smocka_shared::minigames::mark_controlled;

/// How far a stick has to be pushed to walk. There's no walking slower.
const PUSHED: f32 = 0.4;

/// What someone on the square is doing this tick, whether a player or one of the townsfolk.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Default, Reflect)]
pub struct BlendInput {
    /// Which way to walk: `1` right, `-1` left, `0` neither.
    pub x: i8,
    /// `1` down the screen (towards the camera), `-1` up, `0` neither.
    pub z: i8,
    /// Whether the pounce control is held.
    pub pounce: bool,
    /// The [`Figure::number`] of whoever this player would pounce on, or is pouncing on.
    pub mark: Option<u16>,
}

impl MapEntities for BlendInput {
    fn map_entities<M: EntityMapper>(&mut self, _entity_mapper: &mut M) {}
}

impl BlendInput {
    /// Walking the one of the eight directions nearest to `way` (x, z), or standing still if it's
    /// too short.
    pub fn walking(way: Vec2) -> Self {
        if way.length() < PUSHED || !way.is_finite() {
            return Self::default();
        }
        let (sin, cos) = ((way.to_angle() / FRAC_PI_4).round() * FRAC_PI_4).sin_cos();
        Self {
            x: cos.round() as i8,
            z: sin.round() as i8,
            ..default()
        }
    }

    /// Pouncing on whoever `state` is already flying at, if it is.
    ///
    /// The host may miss the tick a pounce started on, if the connection is bad. It then starts it
    /// as soon as it hears of it, and has to know who it was for.
    pub(crate) fn still_pouncing(state: &FigureState) -> Option<Self> {
        match state.doing {
            Doing::Pouncing { at, .. } => Some(Self {
                pounce: true,
                mark: at,
                ..default()
            }),
            _ => None,
        }
    }

    /// Which way to walk over the ground (x, z), of length 1, or zero to stand still.
    pub fn direction(self) -> Vec2 {
        // Whatever a modified client sends.
        Vec2::new(f32::from(self.x.signum()), f32::from(self.z.signum())).normalize_or_zero()
    }
}

/// Buffers this player's walking and pouncing.
pub struct BlendInputPlugin;

impl Plugin for BlendInputPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            FixedPreUpdate,
            buffer_blend_input
                .in_set(InputSystems::WriteClientInputs)
                .run_if(in_state(PHASE)),
        );
        app.add_plugins(input::native::InputPlugin::<BlendInput>::default());
        app.add_input_validator(
            lightyear::prelude::server::input::authorize_controlled_targets::<
                input::native::NativeStateSequence<BlendInput>,
            >,
        );
        app.add_observer(mark_controlled::<Figure, BlendInput>);
    }
}

#[derive(SystemParam)]
struct BlendActions<'w, 's> {
    up: Single<'w, 's, (&'static Action<actions::Up>, &'static TriggerState)>,
    down: Single<'w, 's, (&'static Action<actions::Down>, &'static TriggerState)>,
    left: Single<'w, 's, (&'static Action<actions::Left>, &'static TriggerState)>,
    right: Single<'w, 's, (&'static Action<actions::Right>, &'static TriggerState)>,
    pounce: Single<'w, 's, &'static TriggerState, With<Action<actions::Dash>>>,
}

/// Picks out this player's own figure, unless it was just knocked over.
pub(crate) type IsOwn = (With<InputMarker<BlendInput>>, Without<Unmasked>);

/// Everyone else, as this player sees them.
type Others<'w, 's> = Query<
    'w,
    's,
    (&'static Figure, &'static FigureState),
    (Without<InputMarker<BlendInput>>, Without<Unmasked>),
>;

fn buffer_blend_input(
    actions: BlendActions,
    others: Others,
    mut own: Query<(&FigureState, &mut ActionState<BlendInput>), IsOwn>,
) {
    let way = Vec2::new(
        strength(actions.right.0, actions.right.1) - strength(actions.left.0, actions.left.1),
        strength(actions.down.0, actions.down.1) - strength(actions.up.0, actions.up.1),
    );
    for (state, mut input) in &mut own {
        let pouncing = BlendInput::still_pouncing(state);
        input.0 = BlendInput {
            pounce: fired(&actions.pounce) || pouncing.is_some(),
            mark: match pouncing {
                Some(pouncing) => pouncing.mark,
                None => mark_ahead(state, seen(&others)),
            },
            ..BlendInput::walking(way)
        };
    }
}

/// The number and place of each of `others`.
fn seen<'a>(others: &'a Others) -> impl Iterator<Item = (u16, Vec2)> + 'a {
    others
        .iter()
        .map(|(figure, state)| (figure.number, state.position))
}

#[cfg(test)]
mod tests {
    use std::f32::consts::{FRAC_1_SQRT_2, TAU};

    use bevy::math::Vec2;

    use lightyear::prelude::Tick;

    use super::BlendInput;
    use crate::figure::{Doing, FigureState};

    #[test]
    fn a_pounce_keeps_saying_whom_it_is_for() {
        let mut state = FigureState::standing_at(Vec2::ZERO, Vec2::X);
        assert_eq!(BlendInput::still_pouncing(&state), None);
        let until = Tick(40);
        state.doing = Doing::Pouncing { until, at: Some(7) };
        let input = BlendInput::still_pouncing(&state).unwrap();
        assert!(input.pounce);
        assert_eq!(input.mark, Some(7));
        state.doing = Doing::Recovering { until };
        assert_eq!(BlendInput::still_pouncing(&state), None);
    }

    #[test]
    fn sticks_walk_the_eight_ways_keys_do_at_the_same_speed() {
        for step in 0..64 {
            let way = Vec2::from_angle(step as f32 * TAU / 64.0);
            let walked = BlendInput::walking(way * 0.6).direction();
            assert!((walked.length() - 1.0).abs() < 1e-5, "{way}");
            assert!(walked.dot(way) > 0.92, "{way} -> {walked}");
            let (x, y) = (walked.x.abs(), walked.y.abs());
            assert!(
                x < 1e-5 || y < 1e-5 || (x - FRAC_1_SQRT_2).abs() < 1e-5,
                "{walked}"
            );
        }
        // Both keys at once, which is longer than any stick can be pushed.
        let diagonal = BlendInput::walking(Vec2::new(1.0, -1.0));
        assert_eq!((diagonal.x, diagonal.z), (1, -1));
    }

    #[test]
    fn a_barely_touched_stick_stands_still() {
        assert_eq!(
            BlendInput::walking(Vec2::new(0.2, -0.2)),
            BlendInput::default()
        );
        assert_eq!(BlendInput::default().direction(), Vec2::ZERO);
        assert_eq!(
            BlendInput::walking(Vec2::splat(f32::NAN)),
            BlendInput::default()
        );
    }

    #[test]
    fn nobody_is_faster_whatever_their_client_sends() {
        let wild = BlendInput {
            x: 100,
            z: -128,
            ..BlendInput::default()
        };
        assert!((wild.direction().length() - 1.0).abs() < 1e-5);
    }
}
