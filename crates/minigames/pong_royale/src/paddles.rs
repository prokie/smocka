//! Each player's paddle: whose it is, which polygon seat it defends, how far along that side it
//! is, and how many lives its player has left.

use bevy::prelude::*;
use lightyear::prelude::input::native::ActionState;
use lightyear::prelude::*;
use serde::{Deserialize, Serialize};

use super::arena::step_paddle_with_shape;
use super::play::ArenaState;
use super::royale_input::RoyaleInput;
use super::{PHASE, RoyaleSystems};
use smocka_shared::minigames::pong_paddle::PaddleShape;
use smocka_shared::network::Simulated;
use smocka_shared::players::Player;

/// Who plays this paddle, which polygon seat (`0..players`) it defends, and what shape it has.
/// `seat` updates whenever the arena shrinks after a knockout or disconnect.
#[derive(Component, Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Paddle {
    pub owner: PeerId,
    pub name: String,
    /// The owner's [`Player::color`], an index for
    /// [`player_color`](smocka_shared::players::player_color).
    pub color: u8,
    /// Index of this player's side on the current polygon (`0..ArenaState::players`).
    pub seat: u8,
    pub shape: PaddleShape,
}

/// How far along its side the paddle is (see
/// [`ArenaLayout::paddle_centre`](super::arena::ArenaLayout::paddle_centre)). Changes every tick:
/// predicted for its owner, interpolated for everyone else.
#[derive(Component, Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
pub struct PaddlePosition(pub f32);

/// Host-only copy of where the paddle was at the start of the current fixed tick, before it moved,
/// so shaped paddle hit detection compares against its previous contour.
#[derive(Component, Clone, Copy, Debug, PartialEq)]
pub struct PreviousPaddlePosition(pub f32);

impl Ease for PaddlePosition {
    fn interpolating_curve_unbounded(start: Self, end: Self) -> impl Curve<Self> {
        FunctionCurve::new(Interval::UNIT, move |t| {
            PaddlePosition(start.0.lerp(end.0, t))
        })
    }
}

/// How many lives the paddle's player has left. Only changes on the host. At none, the paddle
/// goes and the polygon shrinks to remove their side.
#[derive(Component, Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
pub struct Lives(pub u32);

/// Registers the paddles' replicated components, and moves them.
pub struct PaddlePlugin;

impl Plugin for PaddlePlugin {
    fn build(&self, app: &mut App) {
        app.component::<Paddle>().replicate();
        app.component::<PaddlePosition>()
            .replicate()
            .predict()
            .add_linear_interpolation();
        app.component::<Lives>().replicate();

        app.add_systems(FixedUpdate, move_paddles.in_set(RoyaleSystems::MovePaddles));
    }
}

/// Host only: a paddle for `player` on `seat`, with `lives`. `link` is the player's link to the
/// host, and `host` the host's own player, if it has one.
///
/// The host's own player is left out of [`InterpolationTarget`]: the host holds every paddle as
/// it really is, and would otherwise mark the others interpolated and never move them smoothly.
pub fn spawn_paddle(
    commands: &mut Commands,
    player: &Player,
    link: Entity,
    seat: u8,
    shape: PaddleShape,
    lives: u32,
    host: Option<PeerId>,
) {
    let owner = player.id;
    commands.spawn((
        Paddle {
            owner,
            name: player.name.clone(),
            color: player.color,
            seat,
            shape,
        },
        PaddlePosition(0.0),
        PreviousPaddlePosition(0.0),
        Lives(lives),
        DespawnOnExit(PHASE),
        Replicate::to_clients(NetworkTarget::All),
        PredictionTarget::to_clients(NetworkTarget::Single(owner)),
        InterpolationTarget::to_clients(NetworkTarget::from_exclude(
            [Some(owner), host].into_iter().flatten(),
        )),
        // Despawned when its player's client disconnects.
        ControlledBy {
            owner: link,
            lifetime: Lifetime::default(),
        },
    ));
}

type SimulatedPaddles<'w, 's> = Query<
    'w,
    's,
    (
        &'static Paddle,
        &'static mut PaddlePosition,
        Option<&'static mut PreviousPaddlePosition>,
        &'static ActionState<RoyaleInput>,
    ),
    Simulated,
>;

/// Runs on the host for every paddle, and on each player's machine for their own (the one it
/// predicts). Everyone else's is interpolated there, so it's left alone. Lightyear re-runs it
/// during rollback, so it only reads the input, the current arena layout, and the position.
fn move_paddles(
    time: Res<Time>,
    arena: Option<Single<&ArenaState>>,
    mut paddles: SimulatedPaddles,
) {
    let Some(arena) = arena else {
        return;
    };
    let layout = arena.layout();
    for (paddle, mut position, previous, input) in &mut paddles {
        if let Some(mut previous) = previous {
            previous.0 = position.0;
        }
        let along = step_paddle_with_shape(
            layout,
            position.0,
            paddle.shape,
            input.0.along(),
            time.delta_secs(),
        );
        position.set_if_neq(PaddlePosition(along));
    }
}
