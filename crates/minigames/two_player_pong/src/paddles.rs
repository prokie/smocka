use bevy::prelude::*;
use lightyear::prelude::input::native::ActionState;
use lightyear::prelude::*;
use serde::{Deserialize, Serialize};

use super::PHASE;
use super::PongSystems;
use super::config::{PADDLE_HEIGHT, PADDLE_SPEED, PADDLE_X_OFFSET, WALL_THICKNESS};
use super::pong_input::PongInput;
use smocka_shared::config::display::VIEW_HEIGHT;
use smocka_shared::minigames::outcome::Participants;
use smocka_shared::minigames::pong_paddle::{PaddleShape, PlayerPaddleShape};
use smocka_shared::network::is_host;
use smocka_shared::party::Party;
use smocka_shared::players::{Player, local_peer_id};

/// Which player controls this paddle, and what shape it has. Set once at spawn, copied from
/// [`Player`] so names and colours stay available even if a player disconnects.
#[derive(Component, Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Paddle {
    pub owner: PeerId,
    pub name: String,
    pub side: Side,
    /// The owner's [`Player::color`], an index for
    /// [`player_color`](smocka_shared::players::player_color).
    pub color: u8,
    pub shape: PaddleShape,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
pub enum Side {
    Left,
    Right,
}

/// Changes every tick. Predicted for the owner, interpolated for everyone else but the host,
/// which simulates every paddle.
#[derive(Component, Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
pub struct PaddlePosition(pub Vec2);

/// Host-only copy of where the paddle was at the start of the current fixed tick, before it moved,
/// so shaped paddle hit detection checks the ball's previous position against the paddle's
/// previous contour.
#[derive(Component, Clone, Copy, Debug, PartialEq)]
pub struct PreviousPaddlePosition(pub Vec2);

impl Ease for PaddlePosition {
    fn interpolating_curve_unbounded(start: Self, end: Self) -> impl Curve<Self> {
        FunctionCurve::new(Interval::UNIT, move |t| {
            PaddlePosition(Vec2::lerp(start.0, end.0, t))
        })
    }
}

pub struct PaddlePlugin;

impl Plugin for PaddlePlugin {
    fn build(&self, app: &mut App) {
        app.component::<Paddle>().replicate();

        app.component::<PaddlePosition>()
            .replicate()
            .predict()
            .add_linear_interpolation();

        app.add_systems(OnEnter(PHASE), spawn_paddles.run_if(is_host));
        app.add_systems(
            FixedUpdate,
            move_paddles
                .in_set(PongSystems::MovePaddles)
                .run_if(in_state(PHASE)),
        );
    }
}

impl Side {
    /// Returns the x position of the paddle based on its side.
    pub fn x_pos(self) -> f32 {
        match self {
            Side::Left => -PADDLE_X_OFFSET,
            Side::Right => PADDLE_X_OFFSET,
        }
    }

    /// The other side of the arena.
    pub fn opponent(self) -> Side {
        match self {
            Side::Left => Side::Right,
            Side::Right => Side::Left,
        }
    }
}

/// The two [`Participants`] get a paddle, left then right; everyone else watches. If one has left
/// already, Pong is abandoned for lack of paddles. During a [`Party`], each paddle's shape is
/// randomized; otherwise each player gets the shape they picked on the setup screen.
fn spawn_paddles(
    mut commands: Commands,
    participants: Single<&Participants>,
    party: Option<Single<&Party>>,
    players: Query<(&Player, Option<&PlayerPaddleShape>, &ControlledBy)>,
    host: Query<&LocalId, (With<Client>, With<Connected>)>,
) {
    let host = local_peer_id(&host);
    let seated: Vec<_> = participants
        .0
        .iter()
        .filter_map(|id| players.iter().find(|(player, _, _)| player.id == *id))
        .collect();
    let [
        (left, left_shape, left_link),
        (right, right_shape, right_link),
    ] = seated[..]
    else {
        info!(
            "Pong needs 2 players, but {} of its {} participants are here",
            seated.len(),
            participants.0.len()
        );
        return;
    };
    let in_party = party.is_some();
    let mut rng = rand::rng();
    let mut shape_for = |picked: Option<&PlayerPaddleShape>| {
        if in_party {
            PaddleShape::random(&mut rng)
        } else {
            picked.map_or(PaddleShape::Classic, |shape| shape.0)
        }
    };
    let left_shape = shape_for(left_shape);
    let right_shape = shape_for(right_shape);
    spawn_paddle(
        &mut commands,
        left,
        left_link.owner,
        Side::Left,
        left_shape,
        host,
    );
    spawn_paddle(
        &mut commands,
        right,
        right_link.owner,
        Side::Right,
        right_shape,
        host,
    );
}

/// A paddle for `player` on `side`. `link` is the player's link to the host, and `host` the
/// host's own player, if it has one.
///
/// The host's own player is left out of [`InterpolationTarget`]: the host simulates every paddle,
/// and would otherwise mark the others [`Interpolated`], so they'd be drawn without smoothing
/// (see [`smoothing`](smocka_shared::minigames::smoothing)).
fn spawn_paddle(
    commands: &mut Commands,
    player: &Player,
    link: Entity,
    side: Side,
    shape: PaddleShape,
    host: Option<PeerId>,
) {
    let owner = player.id;
    commands.spawn((
        Paddle {
            owner,
            name: player.name.clone(),
            side,
            color: player.color,
            shape,
        },
        DespawnOnExit(PHASE),
        PaddlePosition(Vec2::new(side.x_pos(), 0.0)),
        PreviousPaddlePosition(Vec2::new(side.x_pos(), 0.0)),
        Replicate::to_clients(NetworkTarget::All),
        PredictionTarget::to_clients(NetworkTarget::Single(owner)),
        InterpolationTarget::to_clients(NetworkTarget::from_exclude(
            [Some(owner), host].into_iter().flatten(),
        )),
        ControlledBy {
            owner: link,
            lifetime: Lifetime::default(),
        },
    ));
}

/// Runs on the host for every paddle and on each client for its own predicted one. Lightyear
/// re-runs it during rollback, so it must only depend on the input and the current position.
fn move_paddles(
    time: Res<Time>,
    mut paddles: Query<(
        &Paddle,
        &mut PaddlePosition,
        Option<&mut PreviousPaddlePosition>,
        &ActionState<PongInput>,
    )>,
) {
    for (paddle, mut position, previous, input) in &mut paddles {
        if let Some(mut previous) = previous {
            previous.0 = position.0;
        }
        let y = step_with_shape(position.0.y, paddle.shape, input.0, time.delta_secs());
        position.set_if_neq(PaddlePosition(Vec2::new(position.0.x, y)));
    }
}

fn step_with_shape(y: f32, shape: PaddleShape, input: PongInput, dt: f32) -> f32 {
    let direction = input.direction();
    let max_y = VIEW_HEIGHT / 2.0 - WALL_THICKNESS - shape.half_length(PADDLE_HEIGHT);
    (y + direction * PADDLE_SPEED * dt).clamp(-max_y, max_y)
}

#[cfg(test)]
fn step(y: f32, input: PongInput, dt: f32) -> f32 {
    step_with_shape(y, PaddleShape::Classic, input, dt)
}

#[cfg(test)]
mod tests {
    use super::{PongInput, Side, step};
    use crate::config::{PADDLE_MAX_Y, PADDLE_SPEED};
    use smocka_shared::config::display::VIEW_WIDTH;

    #[test]
    fn paddles_are_inside_the_view() {
        for side in [Side::Left, Side::Right] {
            assert!(side.x_pos().abs() < VIEW_WIDTH / 2.0);
        }
    }

    #[test]
    fn step_moves_in_the_input_direction() {
        assert_eq!(step(0.0, PongInput::UP, 0.5), PADDLE_SPEED * 0.5);
        assert_eq!(step(0.0, PongInput::DOWN, 0.5), -PADDLE_SPEED * 0.5);
        assert_eq!(step(10.0, PongInput::IDLE, 0.5), 10.0);
        let half = step(0.0, PongInput::from_analog(0.5, 0.0), 0.5);
        assert!((half - PADDLE_SPEED * 0.25).abs() < 2.0);
    }

    #[test]
    fn step_stays_inside_the_arena() {
        assert_eq!(step(PADDLE_MAX_Y, PongInput::UP, 1.0), PADDLE_MAX_Y);
        assert_eq!(step(-PADDLE_MAX_Y, PongInput::DOWN, 1.0), -PADDLE_MAX_Y);
    }
}
