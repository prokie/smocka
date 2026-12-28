//! The polygon arena's shape, and the ball's physics in it: the same pure functions on every peer,
//! and simple enough to test without an app.
//!
//! For 3–8 players, the arena is a regular `N`-gon with one open goal per player and circular
//! corner posts at every vertex. For 2 players (either at the start or as the final 1v1 after
//! shrinking from a triangle), it is a square with two opposing open goals and two solid side
//! walls.
//!
//! Each seat is worked out the same way, in its own terms: how far out from the centre something
//! is towards that seat's goal (along its [`seat_normal`](ArenaLayout::seat_normal)), and how far
//! along the side (its [`seat_tangent`](ArenaLayout::seat_tangent), which always points
//! screen-right when the camera sits behind that seat).

use std::f32::consts::{FRAC_PI_2, PI, TAU};

use bevy::math::Vec2;
use rand::RngExt;

use super::config::{
    BALL_HIT_SPEEDUP, BALL_MAX_BOUNCE_ANGLE, BALL_MAX_SPEED, BALL_SERVE_MAX_ANGLE,
    BALL_SERVE_MIN_ANGLE, BALL_SERVE_SPEED, BALL_SIZE, MAX_PLAYERS, MIN_PLAYERS, PADDLE_INSET,
    PADDLE_LENGTH, PADDLE_SPEED, PADDLE_THICKNESS, WALL_THICKNESS,
};
use smocka_shared::minigames::pong_paddle::{
    PaddleGeometry, PaddleShape, bounce_off_paddle_shape, hits_paddle_shape,
};

/// Solid side wall normals for the 2-player square arena (right and left).
const TWO_PLAYER_WALLS: [Vec2; 2] = [Vec2::X, Vec2::NEG_X];

/// The geometry of a Pong Royale arena for `players` active players (`2..=8`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ArenaLayout {
    players: u8,
}

impl ArenaLayout {
    /// The arena layout for `players` active players, clamped to `MIN_PLAYERS..=MAX_PLAYERS`.
    pub fn for_players(players: u8) -> Self {
        Self {
            players: players.clamp(MIN_PLAYERS as u8, MAX_PLAYERS as u8),
        }
    }

    /// Number of active players / open goals (`2..=8`).
    pub fn players(self) -> u8 {
        self.players
    }

    /// Number of sides of the enclosing regular polygon: 4 (a square) for 2 players, and
    /// `players` for 3–8 players.
    pub fn polygon_sides(self) -> usize {
        if self.players == 2 {
            4
        } else {
            self.players as usize
        }
    }

    /// Distance from the centre of the arena to each polygon vertex (where a corner post sits).
    pub fn circumradius(self) -> f32 {
        match self.polygon_sides() {
            3 => 330.0,
            4 => 295.0,
            5 => 285.0,
            6 => 292.0,
            7 => 300.0,
            _ => 310.0,
        }
    }

    /// Radius of each circular corner post at the polygon's vertices. Large enough that
    /// neighbouring paddles at full travel never overlap, even in a triangle.
    pub fn post_radius(self) -> f32 {
        match self.polygon_sides() {
            3 => 54.0,
            4 => 28.0,
            5 => 22.0,
            6 => 20.0,
            _ => 19.0,
        }
    }

    /// Distance from the centre of the arena to the midpoint of each side (the goal line).
    pub fn apothem(self) -> f32 {
        self.circumradius() * (PI / self.polygon_sides() as f32).cos()
    }

    /// Half the length of one polygon side, from its midpoint to an adjacent vertex.
    pub fn half_side(self) -> f32 {
        self.circumradius() * (PI / self.polygon_sides() as f32).sin()
    }

    /// Half the open goal width between the two corner posts on a side.
    pub fn goal_half_width(self) -> f32 {
        self.half_side() - self.post_radius()
    }

    /// Distance from the centre of the arena to each paddle's centre along its side normal.
    pub fn paddle_distance(self) -> f32 {
        self.apothem() - PADDLE_INSET
    }

    /// How far out from the centre the ball's centre must get past an open goal line to cost that
    /// player a life.
    pub fn goal_distance(self) -> f32 {
        self.apothem() + BALL_SIZE / 2.0
    }

    /// Furthest out the ball's centre gets towards a solid side wall (used for 2-player arenas).
    pub fn wall_reach(self) -> f32 {
        self.apothem() - WALL_THICKNESS - BALL_SIZE / 2.0
    }

    /// Angle in radians of `seat`'s outward normal. Seat 0 is always at `-π/2` (bottom).
    pub fn seat_angle(self, seat: u8) -> f32 {
        if self.players == 2 {
            if seat.is_multiple_of(2) {
                -FRAC_PI_2
            } else {
                FRAC_PI_2
            }
        } else {
            -FRAC_PI_2 + TAU * f32::from(seat % self.players) / f32::from(self.players)
        }
    }

    /// Outward unit normal pointing from the centre through `seat`'s goal.
    pub fn seat_normal(self, seat: u8) -> Vec2 {
        Vec2::from_angle(self.seat_angle(seat))
    }

    /// Unit vector along `seat`'s side, pointing screen-right when the viewer sits behind `seat`.
    pub fn seat_tangent(self, seat: u8) -> Vec2 {
        self.seat_normal(seat).perp()
    }

    /// Yaw in radians around `+Y` that rotates the default bottom camera behind `seat`.
    pub fn viewer_yaw(self, seat: u8) -> f32 {
        self.seat_angle(seat) + FRAC_PI_2
    }

    /// Where the centre of `seat`'s paddle is, `along` its side.
    pub fn paddle_centre(self, seat: u8, along: f32) -> Vec2 {
        self.seat_normal(seat) * self.paddle_distance() + self.seat_tangent(seat) * along
    }

    /// Furthest a paddle of `shape` can travel along its side in either direction while staying
    /// between the corner posts.
    pub fn paddle_max_along(self, shape: PaddleShape) -> f32 {
        (self.goal_half_width() - shape.half_length(PADDLE_LENGTH)).max(0.0)
    }

    /// Positions of the polygon's vertices at `radius` from the centre, in counter-clockwise order.
    pub fn polygon_vertices(self, radius: f32) -> Vec<Vec2> {
        let sides = self.polygon_sides();
        (0..sides)
            .map(|k| {
                let angle = -FRAC_PI_2 + TAU * (k as f32 + 0.5) / sides as f32;
                Vec2::from_angle(angle) * radius
            })
            .collect()
    }

    /// Centres of the circular corner posts at the polygon's vertices.
    pub fn vertices(self) -> Vec<Vec2> {
        self.polygon_vertices(self.circumradius())
    }

    /// Outward normals of the solid walls in this arena (the left and right walls for 2 players,
    /// empty for 3–8 players).
    pub fn wall_normals(self) -> &'static [Vec2] {
        if self.players == 2 {
            &TWO_PLAYER_WALLS
        } else {
            &[]
        }
    }

    /// Whether `position` has gone past the paddles on any open goal side.
    pub fn is_past_goal(self, position: Vec2) -> bool {
        let limit = self.apothem() - WALL_THICKNESS;
        (0..self.players).any(|seat| position.dot(self.seat_normal(seat)) > limit)
    }

    /// Target camera zoom for this arena size, so smaller polygons still fill the screen cleanly.
    pub fn camera_zoom(self) -> f32 {
        match self.polygon_sides() {
            3 => 0.93,
            4 => 0.75,
            5 => 0.82,
            6 => 0.89,
            7 => 0.95,
            _ => 1.0,
        }
    }
}

/// A [`PaddleShape::Classic`] paddle's position `along` its side after moving for `dt` seconds
/// with `input` (`[-1.0, 1.0]` along its [`seat_tangent`](ArenaLayout::seat_tangent)), kept
/// between the corner posts.
pub fn step_paddle(layout: ArenaLayout, along: f32, input: f32, dt: f32) -> f32 {
    step_paddle_with_shape(layout, along, PaddleShape::Classic, input, dt)
}

/// Shape-aware version of [`step_paddle`], clamping so the shape's outer ends stay between the
/// corner posts.
pub fn step_paddle_with_shape(
    layout: ArenaLayout,
    along: f32,
    shape: PaddleShape,
    input: f32,
    dt: f32,
) -> f32 {
    let max_along = layout.paddle_max_along(shape);
    (along + input.clamp(-1.0, 1.0) * PADDLE_SPEED * dt).clamp(-max_along, max_along)
}

/// The velocity of a ball served from the centre towards `seat`'s goal: [`BALL_SERVE_SPEED`], at
/// a random angle between [`BALL_SERVE_MIN_ANGLE`] and [`BALL_SERVE_MAX_ANGLE`] off straight at
/// it, to either side.
pub fn serve_velocity(layout: ArenaLayout, seat: u8, rng: &mut impl RngExt) -> Vec2 {
    let angle = rng.random_range(BALL_SERVE_MIN_ANGLE..=BALL_SERVE_MAX_ANGLE);
    let either_way = if rng.random_bool(0.5) { 1.0 } else { -1.0 };
    (layout.seat_normal(seat) * angle.cos() + layout.seat_tangent(seat) * either_way * angle.sin())
        * BALL_SERVE_SPEED
}

/// One paddle's motion and shape for this tick: where it started (`previous_along`), where it is
/// now (`along`), and its [`PaddleShape`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PaddleStep {
    pub previous_along: f32,
    pub along: f32,
    pub shape: PaddleShape,
}

/// Active paddles on the arena's seats for this tick.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ArenaPaddles {
    paddles: [Option<PaddleStep>; MAX_PLAYERS],
}

impl ArenaPaddles {
    pub fn with_paddle(self, seat: u8, along: f32) -> Self {
        self.with_shaped_paddle(seat, along, PaddleShape::Classic)
    }

    pub fn with_shaped_paddle(self, seat: u8, along: f32, shape: PaddleShape) -> Self {
        self.with_shaped_paddle_step(seat, along, along, shape)
    }

    pub fn with_shaped_paddle_step(
        mut self,
        seat: u8,
        previous_along: f32,
        along: f32,
        shape: PaddleShape,
    ) -> Self {
        if let Some(slot) = self.paddles.get_mut(seat as usize) {
            *slot = Some(PaddleStep {
                previous_along,
                along,
                shape,
            });
        }
        self
    }

    pub fn paddle(&self, seat: u8) -> Option<PaddleStep> {
        self.paddles.get(seat as usize).copied().flatten()
    }
}

/// The ball after a tick.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Step {
    pub position: Vec2,
    pub velocity: Vec2,
    /// The seat whose paddle deflected the ball this tick, if any.
    pub hit_paddle: Option<u8>,
    /// The seat whose goal the ball went into this tick, if it did.
    pub goal: Option<u8>,
}

/// The ball's position and velocity after moving for `dt` seconds from `position` at `velocity`,
/// bouncing off solid walls (when `players == 2`), circular corner posts and paddles, and whether
/// it went into a goal.
pub fn step_ball(
    layout: ArenaLayout,
    position: Vec2,
    velocity: Vec2,
    paddles: &ArenaPaddles,
    dt: f32,
) -> Step {
    let previous = position;
    let mut position = position + velocity * dt;
    let mut velocity = velocity;

    let wall_reach = layout.wall_reach();
    for &normal in layout.wall_normals() {
        (position, velocity) = bounce_off_wall(normal, wall_reach, position, velocity);
    }
    let post_radius = layout.post_radius();
    for vertex in layout.vertices() {
        (position, velocity) = bounce_off_post(vertex, post_radius, position, velocity);
    }
    let mut hit_paddle = None;
    for seat in 0..layout.players() {
        if let Some(paddle) = paddles.paddle(seat)
            && hits_paddle_shaped_step(layout, seat, paddle, previous, position, velocity)
        {
            velocity = bounce_off_paddle_shaped(
                layout,
                seat,
                paddle.along,
                paddle.shape,
                position,
                velocity,
            );
            velocity = (velocity * BALL_HIT_SPEEDUP).clamp_length_max(BALL_MAX_SPEED);
            hit_paddle = Some(seat);
        }
    }
    let goal_distance = layout.goal_distance();
    let goal = (0..layout.players())
        .filter_map(|seat| {
            let depth = position.dot(layout.seat_normal(seat));
            (depth > goal_distance).then_some((seat, depth))
        })
        .max_by(|(_, a), (_, b)| a.total_cmp(b))
        .map(|(seat, _)| seat);
    Step {
        position,
        velocity,
        hit_paddle,
        goal,
    }
}

/// Bounce the ball back off a solid wall with outward `normal` if it has reached `wall_reach`.
pub fn bounce_off_wall(
    normal: Vec2,
    wall_reach: f32,
    position: Vec2,
    velocity: Vec2,
) -> (Vec2, Vec2) {
    let out = position.dot(normal);
    if out <= wall_reach {
        return (position, velocity);
    }
    let position = position - normal * (out - wall_reach);
    let outwards = velocity.dot(normal);
    let velocity = if outwards > 0.0 {
        velocity - normal * 2.0 * outwards
    } else {
        velocity
    };
    (position, velocity)
}

/// Push the ball out of a circular corner post at `centre` with `radius` if it overlaps it, and
/// reflect its velocity away from the contact normal.
pub fn bounce_off_post(centre: Vec2, radius: f32, position: Vec2, velocity: Vec2) -> (Vec2, Vec2) {
    let min_dist = radius + BALL_SIZE / 2.0;
    let offset = position - centre;
    let dist_sq = offset.length_squared();
    if dist_sq >= min_dist * min_dist {
        return (position, velocity);
    }
    let away = if dist_sq > 1e-8 {
        offset / dist_sq.sqrt()
    } else {
        (-centre).normalize_or(Vec2::Y)
    };
    let position = centre + away * min_dist;
    let into = velocity.dot(away);
    let velocity = if into < 0.0 {
        velocity - away * 2.0 * into
    } else {
        velocity
    };
    (position, velocity)
}

fn paddle_geometry(
    layout: ArenaLayout,
    seat: u8,
    along: f32,
    shape: PaddleShape,
) -> PaddleGeometry {
    let normal = layout.seat_normal(seat);
    PaddleGeometry {
        centre: layout.paddle_centre(seat, along),
        inward: -normal,
        tangent: layout.seat_tangent(seat),
        shape,
        base_length: PADDLE_LENGTH,
        thickness: PADDLE_THICKNESS,
    }
}

/// Whether the ball, which was at `previous` when this tick began and is now at `ball`, hits the
/// front face of `seat`'s [`PaddleShape::Classic`] paddle, `along` its side.
pub fn hits_paddle(
    layout: ArenaLayout,
    seat: u8,
    along: f32,
    previous: Vec2,
    ball: Vec2,
    velocity: Vec2,
) -> bool {
    hits_paddle_shaped(
        layout,
        seat,
        along,
        PaddleShape::Classic,
        previous,
        ball,
        velocity,
    )
}

/// Shape-aware version of [`hits_paddle`].
pub fn hits_paddle_shaped(
    layout: ArenaLayout,
    seat: u8,
    along: f32,
    shape: PaddleShape,
    previous: Vec2,
    ball: Vec2,
    velocity: Vec2,
) -> bool {
    hits_paddle_shaped_step(
        layout,
        seat,
        PaddleStep {
            previous_along: along,
            along,
            shape,
        },
        previous,
        ball,
        velocity,
    )
}

/// Shape- and motion-aware version of [`hits_paddle`].
pub fn hits_paddle_shaped_step(
    layout: ArenaLayout,
    seat: u8,
    paddle: PaddleStep,
    previous: Vec2,
    ball: Vec2,
    velocity: Vec2,
) -> bool {
    hits_paddle_shape(
        paddle_geometry(layout, seat, paddle.along, paddle.shape),
        layout.paddle_centre(seat, paddle.previous_along),
        previous,
        ball,
        velocity,
        BALL_SIZE,
    )
}

/// The ball's velocity off `seat`'s [`PaddleShape::Classic`] paddle, `along` its side: same speed,
/// back into the arena, aimed by where it hit.
pub fn bounce_off_paddle(
    layout: ArenaLayout,
    seat: u8,
    along: f32,
    ball: Vec2,
    velocity: Vec2,
) -> Vec2 {
    bounce_off_paddle_shaped(layout, seat, along, PaddleShape::Classic, ball, velocity)
}

/// Shape-aware version of [`bounce_off_paddle`].
pub fn bounce_off_paddle_shaped(
    layout: ArenaLayout,
    seat: u8,
    along: f32,
    shape: PaddleShape,
    ball: Vec2,
    velocity: Vec2,
) -> Vec2 {
    bounce_off_paddle_shape(
        paddle_geometry(layout, seat, along, shape),
        ball,
        velocity,
        BALL_MAX_BOUNCE_ANGLE,
    )
}

#[cfg(test)]
mod tests {
    use std::f32::consts::PI;

    use bevy::math::Vec2;

    use super::{
        ArenaLayout, ArenaPaddles, bounce_off_paddle, bounce_off_post, hits_paddle, serve_velocity,
        step_ball, step_paddle,
    };
    use crate::config::{
        BALL_MAX_BOUNCE_ANGLE, BALL_MAX_SPEED, BALL_SERVE_MAX_ANGLE, BALL_SERVE_MIN_ANGLE,
        BALL_SERVE_SPEED, BALL_SIZE, MAX_PLAYERS, MIN_PLAYERS, PADDLE_INSET, PADDLE_LENGTH,
        PADDLE_THICKNESS,
    };
    use smocka_shared::config::network::TICK_RATE;
    use smocka_shared::minigames::pong_paddle::PaddleShape;

    const DT: f32 = 1.0 / TICK_RATE as f32;

    fn all_layouts() -> impl Iterator<Item = ArenaLayout> {
        (MIN_PLAYERS as u8..=MAX_PLAYERS as u8).map(ArenaLayout::for_players)
    }

    /// Where the ball's centre is when it just contacts the face of `seat`'s paddle, `along` it.
    fn at_face(layout: ArenaLayout, seat: u8, along: f32) -> Vec2 {
        layout.paddle_centre(seat, along)
            - layout.seat_normal(seat) * ((PADDLE_THICKNESS + BALL_SIZE) / 2.0 - 0.01)
    }

    #[test]
    fn every_seat_normal_and_tangent_are_unit_orthogonal_and_screen_right() {
        for layout in all_layouts() {
            for seat in 0..layout.players() {
                let normal = layout.seat_normal(seat);
                let tangent = layout.seat_tangent(seat);
                assert!((normal.length() - 1.0).abs() < 1e-5, "{layout:?} {seat}");
                assert!((tangent.length() - 1.0).abs() < 1e-5, "{layout:?} {seat}");
                assert!(normal.dot(tangent).abs() < 1e-5, "{layout:?} {seat}");
                // Looking inward (-normal), screen-right is -inward.perp() == normal.perp().
                let inward = -normal;
                let screen_right = -inward.perp();
                assert!(
                    tangent.distance(screen_right) < 1e-5,
                    "{layout:?} {seat}: tangent={tangent} screen_right={screen_right}"
                );
            }
        }
    }

    #[test]
    fn every_polygon_gives_room_between_the_centre_and_every_paddle() {
        for layout in all_layouts() {
            assert!(
                layout.paddle_distance() >= 150.0,
                "{layout:?}: paddle_distance={}",
                layout.paddle_distance()
            );
        }
    }

    #[test]
    fn paddles_fit_every_polygon_and_never_overlap_at_corners() {
        for layout in all_layouts() {
            let sides = layout.polygon_sides() as f32;
            let inner_edge_inset = PADDLE_INSET + PADDLE_THICKNESS / 2.0;
            let corner_bisector_margin = inner_edge_inset * (PI / sides).tan();
            assert!(
                layout.post_radius() > corner_bisector_margin,
                "{layout:?}: post_radius={} <= bisector_margin={corner_bisector_margin}",
                layout.post_radius()
            );
            for shape in PaddleShape::ALL {
                let max_along = layout.paddle_max_along(shape);
                assert!(
                    max_along > 20.0,
                    "{layout:?} {shape:?}: max_along={max_along}"
                );
                assert!(
                    (max_along + shape.half_length(PADDLE_LENGTH) - layout.goal_half_width()).abs()
                        < 1e-4,
                    "{layout:?} {shape:?}"
                );
            }
        }
    }

    #[test]
    fn paddles_move_along_their_side_and_stop_at_the_posts() {
        for layout in all_layouts() {
            let max_along = layout.paddle_max_along(PaddleShape::Classic);
            assert!(step_paddle(layout, 0.0, 1.0, DT) > 0.0);
            assert!(step_paddle(layout, 0.0, -1.0, DT) < 0.0);
            assert_eq!(step_paddle(layout, 0.0, 0.0, DT), 0.0);
            assert!((step_paddle(layout, max_along, 1.0, DT) - max_along).abs() < 1e-5);
        }
    }

    #[test]
    fn a_serve_heads_for_the_seats_goal_at_an_allowed_angle() {
        let mut rng = rand::rng();
        for layout in all_layouts() {
            for seat in 0..layout.players() {
                for _ in 0..20 {
                    let velocity = serve_velocity(layout, seat, &mut rng);
                    assert!((velocity.length() - BALL_SERVE_SPEED).abs() < 1e-3);
                    let angle = velocity.angle_to(layout.seat_normal(seat)).abs();
                    assert!(
                        (BALL_SERVE_MIN_ANGLE - 1e-4..=BALL_SERVE_MAX_ANGLE + 1e-4)
                            .contains(&angle),
                        "{layout:?} seat {seat}: {angle}"
                    );
                }
            }
        }
    }

    #[test]
    fn two_player_arena_bounces_off_side_walls_and_n_gons_have_no_walls() {
        let two = ArenaLayout::for_players(2);
        assert_eq!(two.wall_normals().len(), 2);
        for &normal in two.wall_normals() {
            let near_wall = normal * (two.wall_reach() - 1.0);
            let step = step_ball(two, near_wall, normal * 300.0, &ArenaPaddles::default(), DT);
            assert!(step.velocity.dot(normal) < 0.0);
            assert_eq!(step.goal, None);
        }
        for players in 3..=MAX_PLAYERS as u8 {
            assert!(ArenaLayout::for_players(players).wall_normals().is_empty());
        }
    }

    #[test]
    fn the_ball_bounces_off_every_corner_post() {
        for layout in all_layouts() {
            let radius = layout.post_radius();
            for vertex in layout.vertices() {
                let inward = (-vertex).normalize();
                let approaching = vertex + inward * (radius + BALL_SIZE / 2.0 - 1.0);
                let (pos, vel) = bounce_off_post(vertex, radius, approaching, -inward * 200.0);
                assert!(vel.dot(inward) > 0.0, "{layout:?} {vertex}");
                assert!(
                    (pos.distance(vertex) - (radius + BALL_SIZE / 2.0)).abs() < 1e-3,
                    "{layout:?} {vertex}"
                );
                // Clear of the post.
                assert_eq!(
                    bounce_off_post(vertex, radius, Vec2::ZERO, Vec2::ONE),
                    (Vec2::ZERO, Vec2::ONE)
                );
            }
        }
    }

    #[test]
    fn a_ball_over_an_open_goal_line_is_a_goal_for_that_seat() {
        for layout in all_layouts() {
            for seat in 0..layout.players() {
                let normal = layout.seat_normal(seat);
                let just_inside = normal * (layout.goal_distance() - 1.0);
                let step = step_ball(
                    layout,
                    just_inside,
                    normal * 300.0,
                    &ArenaPaddles::default(),
                    DT,
                );
                assert_eq!(step.goal, Some(seat), "{layout:?} seat {seat}");
                let not_yet = normal * (layout.apothem() - 10.0);
                let step = step_ball(
                    layout,
                    not_yet,
                    normal * 300.0,
                    &ArenaPaddles::default(),
                    DT,
                );
                assert_eq!(step.goal, None, "{layout:?} seat {seat}");
            }
        }
    }

    #[test]
    fn every_seats_paddle_sends_the_ball_back_into_the_arena() {
        for layout in all_layouts() {
            for seat in 0..layout.players() {
                let normal = layout.seat_normal(seat);
                let ball = at_face(layout, seat, 0.0);
                let previous = ball - normal * 2.0;
                let velocity = normal * 300.0;
                assert!(
                    hits_paddle(layout, seat, 0.0, previous, ball, velocity),
                    "{layout:?} seat {seat}"
                );
                let bounced = bounce_off_paddle(layout, seat, 0.0, ball, velocity);
                assert!(
                    (bounced + normal * 300.0).length() < 1e-3,
                    "{layout:?} seat {seat}"
                );
            }
        }
    }

    #[test]
    fn hitting_a_paddles_end_angles_the_ball_towards_that_end() {
        for layout in all_layouts() {
            for seat in 0..layout.players() {
                let along = 15.0;
                let normal = layout.seat_normal(seat);
                let tangent = layout.seat_tangent(seat);
                let ball = at_face(layout, seat, along) + tangent * PADDLE_LENGTH / 2.0;
                let bounced = bounce_off_paddle(layout, seat, along, ball, normal * 300.0);
                assert!(bounced.dot(tangent) > 0.0, "{layout:?} seat {seat}");
                let angle = bounced.angle_to(-normal).abs();
                assert!(
                    (angle - BALL_MAX_BOUNCE_ANGLE).abs() < 1e-4,
                    "{layout:?} seat {seat}"
                );
            }
        }
    }

    #[test]
    fn a_ball_beyond_the_paddles_end_or_already_past_it_misses() {
        for layout in all_layouts() {
            for seat in 0..layout.players() {
                let normal = layout.seat_normal(seat);
                let tangent = layout.seat_tangent(seat);
                let velocity = normal * 300.0;
                let beyond = at_face(layout, seat, 0.0) + tangent * (PADDLE_LENGTH + BALL_SIZE);
                assert!(!hits_paddle(
                    layout,
                    seat,
                    0.0,
                    beyond - normal * 2.0,
                    beyond,
                    velocity
                ));
                let behind = layout.paddle_centre(seat, 0.0);
                assert!(!hits_paddle(
                    layout,
                    seat,
                    0.0,
                    behind - normal * 2.0,
                    behind,
                    velocity
                ));
                let ball = at_face(layout, seat, 0.0);
                assert!(!hits_paddle(layout, seat, 0.0, ball, ball, -velocity));
            }
        }
    }

    #[test]
    fn a_paddle_hit_speeds_the_ball_up_to_its_limit() {
        let layout = ArenaLayout::for_players(6);
        let paddles = ArenaPaddles::default().with_paddle(0, 0.0);
        let normal = layout.seat_normal(0);
        let ball = at_face(layout, 0, 0.0) - normal * 1.0;
        for speed in [200.0, BALL_MAX_SPEED] {
            let step = step_ball(layout, ball, normal * speed, &paddles, DT);
            assert_eq!(step.hit_paddle, Some(0));
            assert!(step.velocity.dot(normal) < 0.0);
            assert!(step.velocity.length() > speed.min(BALL_MAX_SPEED - 1.0));
            assert!(step.velocity.length() <= BALL_MAX_SPEED + 1e-3);
        }
    }
}
