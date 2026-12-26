//! Trail storage, spatial-grid collision detection, and ordered-reliable trail replication.
//!
//! The host stores every solid trail segment in [`TrailMap`] (with a uniform spatial grid for
//! fast hit queries), detects wall/trail/head-on crashes, and streams batches of new segments plus
//! clear events over [`CurveChannel`] to remote clients. Every peer appends received segments into
//! [`LocalTrailStore`], which [`CurveFeverVisualsPlugin`](super::CurveFeverVisualsPlugin) turns
//! into neon tubes.

use std::collections::HashMap;

use bevy::prelude::*;
use lightyear::prelude::{server::ClientOf, *};
use serde::{Deserialize, Serialize};

use super::config::{HEAD_RADIUS, SELF_SAFE_EXTRA_ARC, TRAIL_GRID_CELL, TRAIL_SAMPLE_DIST};
use super::curve::{
    CurveAlive, CurveCrashed, CurveEffects, CurveHead, CurveState, CurveStep, hits_wall,
};
use super::powerups::{PowerupKind, PowerupPickedUp};
use super::round::{CurveFeverBoard, CurveFeverDirector};
use super::{CurveFeverSystems, PHASE};
use crate::minigames::countdown::StartTick;
use crate::network::is_host;

/// Ordered, reliable server-to-client channel carrying trail batches, trail clears, and power-up
/// pickup callouts so segments and clears can never reorder across frames.
pub struct CurveChannel;

/// One solid trail capsule sent from host to clients.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
pub struct NetTrailSegment {
    pub owner: PeerId,
    pub color: u8,
    pub from: Vec2,
    pub to: Vec2,
    pub radius: f32,
}

/// Ordered server-to-client events for Curve Fever.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub enum CurveNetMessage {
    /// New solid trail segments laid during `round`.
    TrailBatch {
        round: u32,
        segments: Vec<NetTrailSegment>,
    },
    /// All trails were erased (either by a `ClearTrails` power-up or starting a fresh `round`).
    TrailsCleared { round: u32 },
    /// A power-up was collected at `position`, for floating callout text and chime SFX on clients.
    PowerupCollected {
        kind: PowerupKind,
        position: Vec2,
        color: u8,
    },
}

/// Host-side solid trail segment including the curve's cumulative arc distance when it was laid,
/// so self-collision ignores only the immediate safe neck behind the head.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TrailSegment {
    pub owner: PeerId,
    pub color: u8,
    pub from: Vec2,
    pub to: Vec2,
    pub radius: f32,
    pub distance_at_end: f32,
}

/// Host-only collision index of every solid trail segment in the current round.
#[derive(Resource, Default, Debug)]
pub struct TrailMap {
    segments: Vec<TrailSegment>,
    cells: HashMap<(i32, i32), Vec<usize>>,
    /// The start point of the next pending segment for each curve currently drawing a trail.
    anchors: HashMap<PeerId, Vec2>,
}

impl TrailMap {
    /// Remove every stored trail segment and active drawing anchor.
    pub fn clear(&mut self) {
        self.segments.clear();
        self.cells.clear();
        self.anchors.clear();
    }

    /// Number of solid segments stored this round.
    pub fn len(&self) -> usize {
        self.segments.len()
    }

    /// Whether no trail segments have been laid yet.
    pub fn is_empty(&self) -> bool {
        self.segments.is_empty()
    }

    /// Every stored solid segment formatted for network replication to a late-joining client.
    pub fn net_segments(&self) -> Vec<NetTrailSegment> {
        self.segments
            .iter()
            .map(|seg| NetTrailSegment {
                owner: seg.owner,
                color: seg.color,
                from: seg.from,
                to: seg.to,
                radius: seg.radius,
            })
            .collect()
    }

    /// Drop the active drawing anchor for `owner` (used when entering a gap, wrapping, or dying).
    pub fn break_anchor(&mut self, owner: PeerId) -> Option<Vec2> {
        self.anchors.remove(&owner)
    }

    /// Current anchor for `owner`, if they are mid-stroke.
    pub fn anchor(&self, owner: PeerId) -> Option<Vec2> {
        self.anchors.get(&owner).copied()
    }

    /// Set the current stroke anchor for `owner`.
    pub fn set_anchor(&mut self, owner: PeerId, point: Vec2) {
        self.anchors.insert(owner, point);
    }

    /// Insert a solid trail segment into the list and every spatial grid cell its AABB overlaps.
    pub fn insert(&mut self, seg: TrailSegment) {
        let index = self.segments.len();
        self.segments.push(seg);
        let (min_x, max_x, min_y, max_y) = segment_cell_bounds(seg.from, seg.to, seg.radius);
        for cx in min_x..=max_x {
            for cy in min_y..=max_y {
                self.cells.entry((cx, cy)).or_default().push(index);
            }
        }
    }

    /// Check whether a curve head moving from `from` to `to` (with radius `head_radius` and total
    /// traveled arc length `current_distance`) collides with any solid trail segment. Returns the
    /// owner of the hit trail, if any.
    pub fn hits_trail(
        &self,
        owner: PeerId,
        from: Vec2,
        to: Vec2,
        head_radius: f32,
        current_distance: f32,
    ) -> Option<PeerId> {
        let query_pad = head_radius + super::config::THICK_TRAIL_RADIUS;
        let (min_x, max_x, min_y, max_y) = segment_cell_bounds(from, to, query_pad);
        for cx in min_x..=max_x {
            for cy in min_y..=max_y {
                let Some(indices) = self.cells.get(&(cx, cy)) else {
                    continue;
                };
                for &idx in indices {
                    let seg = &self.segments[idx];
                    if seg.owner == owner {
                        let safe_arc = head_radius + seg.radius + SELF_SAFE_EXTRA_ARC;
                        if current_distance - seg.distance_at_end < safe_arc {
                            continue;
                        }
                    }
                    let hit_dist = head_radius + seg.radius;
                    if segment_segment_distance_sq(from, to, seg.from, seg.to)
                        <= hit_dist * hit_dist
                    {
                        return Some(seg.owner);
                    }
                }
            }
        }
        None
    }
}

fn cell_coord(value: f32) -> i32 {
    (value / TRAIL_GRID_CELL).floor() as i32
}

fn segment_cell_bounds(a: Vec2, b: Vec2, pad: f32) -> (i32, i32, i32, i32) {
    (
        cell_coord(a.x.min(b.x) - pad),
        cell_coord(a.x.max(b.x) + pad),
        cell_coord(a.y.min(b.y) - pad),
        cell_coord(a.y.max(b.y) + pad),
    )
}

/// Minimum squared distance between two line segments `ab` and `cd` in 2D.
pub fn segment_segment_distance_sq(a: Vec2, b: Vec2, c: Vec2, d: Vec2) -> f32 {
    if segments_intersect(a, b, c, d) {
        return 0.0;
    }
    point_segment_distance_sq(a, c, d)
        .min(point_segment_distance_sq(b, c, d))
        .min(point_segment_distance_sq(c, a, b))
        .min(point_segment_distance_sq(d, a, b))
}

/// Minimum squared distance from point `p` to line segment `ab`.
pub fn point_segment_distance_sq(p: Vec2, a: Vec2, b: Vec2) -> f32 {
    let ab = b - a;
    let len_sq = ab.length_squared();
    if len_sq <= 1e-8 {
        return p.distance_squared(a);
    }
    let t = ((p - a).dot(ab) / len_sq).clamp(0.0, 1.0);
    p.distance_squared(a + ab * t)
}

fn cross_2d(a: Vec2, b: Vec2) -> f32 {
    a.x * b.y - a.y * b.x
}

fn segments_intersect(a: Vec2, b: Vec2, c: Vec2, d: Vec2) -> bool {
    let ab = b - a;
    let cd = d - c;
    let denom = cross_2d(ab, cd);
    if denom.abs() <= 1e-8 {
        return false;
    }
    let ac = c - a;
    let t = cross_2d(ac, cd) / denom;
    let u = cross_2d(ac, ab) / denom;
    (0.0..=1.0).contains(&t) && (0.0..=1.0).contains(&u)
}

/// Local rendered trail buffer kept on every peer (host and clients). Visuals append newly arrived
/// segments incrementally to their meshes and start over whenever `generation` bumps.
#[derive(Resource, Default, Debug)]
pub struct LocalTrailStore {
    pub round: u32,
    pub generation: u64,
    pub segments: Vec<NetTrailSegment>,
    /// Most recent confirmed trail endpoint per curve, used to bridge the tiny prediction neck on
    /// the local player's own curve with zero visual gap.
    pub last_endpoint: HashMap<PeerId, (Vec2, f32)>,
}

impl LocalTrailStore {
    /// Erase every local trail segment and bump [`generation`](Self::generation).
    pub fn clear(&mut self, round: u32) {
        self.round = round;
        self.generation = self.generation.wrapping_add(1);
        self.segments.clear();
        self.last_endpoint.clear();
    }

    /// Append a segment if it belongs to the current (or a newer) round.
    pub fn push(&mut self, round: u32, seg: NetTrailSegment) {
        if round < self.round {
            return;
        }
        if round > self.round {
            self.clear(round);
        }
        self.last_endpoint.insert(seg.owner, (seg.to, seg.radius));
        self.segments.push(seg);
    }
}

/// Host-only ordered outbox of [`CurveNetMessage`]s flushed to every remote client at the end of
/// each fixed tick.
#[derive(Resource, Default, Debug)]
pub struct CurveOutbox {
    pending_round: u32,
    pending_segments: Vec<NetTrailSegment>,
    messages: Vec<CurveNetMessage>,
}

impl CurveOutbox {
    /// Reset the outbox when leaving Curve Fever.
    pub fn reset(&mut self) {
        self.pending_round = 0;
        self.pending_segments.clear();
        self.messages.clear();
    }

    fn flush_segments_into_messages(&mut self) {
        if !self.pending_segments.is_empty() {
            let segments = std::mem::take(&mut self.pending_segments);
            self.messages.push(CurveNetMessage::TrailBatch {
                round: self.pending_round,
                segments,
            });
        }
    }

    /// Queue a newly laid trail segment for `round`.
    pub fn push_segment(&mut self, round: u32, seg: NetTrailSegment) {
        if !self.pending_segments.is_empty() && self.pending_round != round {
            self.flush_segments_into_messages();
        }
        self.pending_round = round;
        self.pending_segments.push(seg);
    }

    /// Queue a trail clear event for `round`, discarding any unsent segments from before the clear.
    pub fn clear_trails(&mut self, round: u32) {
        self.pending_segments.clear();
        self.pending_round = round;
        self.messages.push(CurveNetMessage::TrailsCleared { round });
    }

    /// Queue a power-up collection notice for remote clients.
    pub fn powerup_collected(&mut self, kind: PowerupKind, position: Vec2, color: u8) {
        self.flush_segments_into_messages();
        self.messages.push(CurveNetMessage::PowerupCollected {
            kind,
            position,
            color,
        });
    }

    /// Drain all queued messages in chronological order.
    fn drain(&mut self) -> Vec<CurveNetMessage> {
        self.flush_segments_into_messages();
        std::mem::take(&mut self.messages)
    }
}

/// Host-only marker on client links that have already received the current round's trail snapshot.
#[derive(Component)]
struct SyncedTrails;

/// Maximum segments per snapshot message sent to a late-joining client.
const SNAPSHOT_CHUNK: usize = 256;

/// Registers [`CurveChannel`] and [`CurveNetMessage`], runs host collision & trail recording, and
/// receives trail/power-up events on joiners.
pub struct TrailsPlugin;

impl Plugin for TrailsPlugin {
    fn build(&self, app: &mut App) {
        app.add_channel::<CurveChannel>(ChannelSettings {
            mode: ChannelMode::OrderedReliable(ReliableSettings::default()),
            ..default()
        })
        .add_direction(NetworkDirection::ServerToClient);
        app.register_message::<CurveNetMessage>()
            .add_direction(NetworkDirection::ServerToClient);

        app.init_resource::<TrailMap>();
        app.init_resource::<LocalTrailStore>();
        app.init_resource::<CurveOutbox>();

        app.add_systems(OnEnter(PHASE), reset_trails);
        app.add_systems(
            OnExit(PHASE),
            (reset_trails, clear_synced_trails.run_if(is_host)),
        );
        app.add_systems(
            FixedUpdate,
            check_collisions_and_record_trails
                .in_set(CurveFeverSystems::TrailsAndHits)
                .run_if(is_host)
                .run_if(resource_exists::<CurveFeverDirector>)
                .run_if(in_state(PHASE)),
        );
        app.add_systems(
            FixedUpdate,
            (sync_trails_to_new_clients, flush_curve_outbox)
                .chain()
                .after(CurveFeverSystems::Finish)
                .run_if(is_host)
                .run_if(in_state(PHASE)),
        );
        app.add_systems(
            Update,
            receive_curve_messages.run_if(in_state(PHASE).and_then(not(is_host))),
        );
    }
}

fn clear_synced_trails(links: Query<Entity, With<SyncedTrails>>, mut commands: Commands) {
    for entity in &links {
        commands.entity(entity).remove::<SyncedTrails>();
    }
}

fn reset_trails(
    mut trail_map: ResMut<TrailMap>,
    mut local_trails: ResMut<LocalTrailStore>,
    mut outbox: ResMut<CurveOutbox>,
) {
    trail_map.clear();
    local_trails.clear(1);
    outbox.reset();
}

type HostCurve<'w> = (
    Entity,
    &'w CurveHead,
    &'w CurveState,
    &'w mut CurveAlive,
    &'w CurveEffects,
    &'w CurveStep,
);

#[allow(clippy::too_many_arguments)]
fn check_collisions_and_record_trails(
    timeline: Res<LocalTimeline>,
    start: Option<Single<&StartTick>>,
    board: Option<Single<&CurveFeverBoard>>,
    mut director: ResMut<CurveFeverDirector>,
    mut trail_map: ResMut<TrailMap>,
    mut local_trails: ResMut<LocalTrailStore>,
    mut outbox: ResMut<CurveOutbox>,
    mut curves: Query<HostCurve>,
    mut commands: Commands,
) {
    let (Some(start), Some(board)) = (start, board) else {
        return;
    };
    let tick = timeline.tick();
    if board.round_note.is_some() || !start.has_started(tick) {
        return;
    }

    // Snapshot every alive curve that stepped this tick for symmetric collision checks.
    struct Snapshot {
        entity: Entity,
        head: CurveHead,
        prev: Vec2,
        pos: Vec2,
        distance: f32,
        wrapped: bool,
        drawing: bool,
        ghost: bool,
        can_wrap: bool,
        radius: f32,
    }

    let snapshots: Vec<Snapshot> = curves
        .iter()
        .filter(|(_, _, _, alive, _, step)| alive.0 && step.stepped)
        .map(|(entity, head, state, _, effects, step)| Snapshot {
            entity,
            head: head.clone(),
            prev: step.prev_position,
            pos: state.position,
            distance: state.distance,
            wrapped: step.wrapped,
            drawing: state.is_drawing(),
            ghost: effects.is_ghost(tick),
            can_wrap: effects.can_wrap(tick),
            radius: effects.trail_radius(tick),
        })
        .collect();

    if snapshots.is_empty() {
        return;
    }

    // Determine all crashes simultaneously so head-on collisions eliminate both curves fairly.
    let mut crashed_entities: Vec<(Entity, CurveHead, Vec2, &'static str)> = Vec::new();
    let head_hit_sq = (2.0 * HEAD_RADIUS) * (2.0 * HEAD_RADIUS);

    let arena = board.arena();
    for (i, a) in snapshots.iter().enumerate() {
        let mut reason: Option<&'static str> = None;

        if !a.can_wrap && hits_wall(a.pos, arena) {
            reason = Some("wall");
        } else if !a.ghost {
            let seg_from = if a.wrapped { a.pos } else { a.prev };
            if trail_map
                .hits_trail(a.head.owner, seg_from, a.pos, HEAD_RADIUS, a.distance)
                .is_some()
            {
                reason = Some("trail");
            } else {
                for (j, b) in snapshots.iter().enumerate() {
                    if i == j || b.ghost {
                        continue;
                    }
                    if a.pos.distance_squared(b.pos) <= head_hit_sq {
                        reason = Some("head-on");
                        break;
                    }
                }
            }
        }

        if let Some(cause) = reason {
            crashed_entities.push((a.entity, a.head.clone(), a.pos, cause));
        }
    }

    // Apply eliminations first so crashed curves don't lay extra segments after dying.
    for (entity, head, pos, cause) in &crashed_entities {
        if let Ok((_, _, _, mut alive, _, _)) = curves.get_mut(*entity) {
            alive.0 = false;
        }
        trail_map.break_anchor(head.owner);
        info!(
            "{} ({:?}) crashed ({cause}) in Curve Fever on tick {}",
            head.name, head.owner, tick.0
        );
        director.record_crash(head.clone(), tick);
        commands.trigger(CurveCrashed {
            position: *pos,
            color: head.color,
        });
    }

    // Record trail segments for still-alive curves.
    let round = board.round;
    for snap in &snapshots {
        if crashed_entities
            .iter()
            .any(|(e, _, _, _)| *e == snap.entity)
        {
            continue;
        }
        let owner = snap.head.owner;
        if snap.wrapped {
            trail_map.break_anchor(owner);
            if snap.drawing && !snap.ghost {
                trail_map.set_anchor(owner, snap.pos);
            }
            continue;
        }

        if snap.drawing && !snap.ghost {
            match trail_map.anchor(owner) {
                None => {
                    trail_map.set_anchor(owner, snap.prev);
                    if snap.pos.distance(snap.prev) >= TRAIL_SAMPLE_DIST {
                        emit_segment(
                            round,
                            &snap.head,
                            snap.prev,
                            snap.pos,
                            snap.radius,
                            snap.distance,
                            &mut trail_map,
                            &mut local_trails,
                            &mut outbox,
                        );
                        trail_map.set_anchor(owner, snap.pos);
                    }
                }
                Some(anchor) => {
                    if snap.pos.distance(anchor) >= TRAIL_SAMPLE_DIST {
                        emit_segment(
                            round,
                            &snap.head,
                            anchor,
                            snap.pos,
                            snap.radius,
                            snap.distance,
                            &mut trail_map,
                            &mut local_trails,
                            &mut outbox,
                        );
                        trail_map.set_anchor(owner, snap.pos);
                    }
                }
            }
        } else if let Some(anchor) = trail_map.break_anchor(owner)
            && snap.prev.distance(anchor) > 0.5
        {
            emit_segment(
                round,
                &snap.head,
                anchor,
                snap.prev,
                snap.radius,
                snap.distance,
                &mut trail_map,
                &mut local_trails,
                &mut outbox,
            );
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn emit_segment(
    round: u32,
    head: &CurveHead,
    from: Vec2,
    to: Vec2,
    radius: f32,
    distance_at_end: f32,
    trail_map: &mut TrailMap,
    local_trails: &mut LocalTrailStore,
    outbox: &mut CurveOutbox,
) {
    trail_map.insert(TrailSegment {
        owner: head.owner,
        color: head.color,
        from,
        to,
        radius,
        distance_at_end,
    });
    let net = NetTrailSegment {
        owner: head.owner,
        color: head.color,
        from,
        to,
        radius,
    };
    local_trails.push(round, net);
    outbox.push_segment(round, net);
}

type UnsyncedCurveLinks<'w, 's> = Query<
    'w,
    's,
    (Entity, &'static mut MessageSender<CurveNetMessage>),
    (
        With<ClientOf>,
        With<Connected>,
        Without<Client>,
        Without<SyncedTrails>,
    ),
>;

type RemoteCurveLinks<'w, 's> = Query<
    'w,
    's,
    &'static mut MessageSender<CurveNetMessage>,
    (With<ClientOf>, Without<Client>, With<SyncedTrails>),
>;

/// Host only: send all existing segments of the current round to any client that just connected
/// mid-round so spectators immediately see every trail already on the board.
fn sync_trails_to_new_clients(
    board: Option<Single<&CurveFeverBoard>>,
    trail_map: Res<TrailMap>,
    mut links: UnsyncedCurveLinks,
    mut commands: Commands,
) {
    let Some(board) = board else {
        return;
    };
    let round = board.round;
    let snapshot = trail_map.net_segments();
    for (entity, mut sender) in &mut links {
        sender.send::<CurveChannel>(CurveNetMessage::TrailsCleared { round });
        for chunk in snapshot.chunks(SNAPSHOT_CHUNK) {
            sender.send::<CurveChannel>(CurveNetMessage::TrailBatch {
                round,
                segments: chunk.to_vec(),
            });
        }
        commands.entity(entity).insert(SyncedTrails);
    }
}

fn flush_curve_outbox(mut outbox: ResMut<CurveOutbox>, mut links: RemoteCurveLinks) {
    let messages = outbox.drain();
    if messages.is_empty() {
        return;
    }
    for msg in messages {
        for mut sender in &mut links {
            sender.send::<CurveChannel>(msg.clone());
        }
    }
}

type RemoteCurveReceivers<'w, 's> =
    Query<'w, 's, &'static mut MessageReceiver<CurveNetMessage>, (With<Client>, Without<LinkOf>)>;

pub(super) fn receive_curve_messages(
    mut receivers: RemoteCurveReceivers,
    mut local_trails: ResMut<LocalTrailStore>,
    mut commands: Commands,
) {
    for mut receiver in &mut receivers {
        for msg in receiver.receive() {
            match msg {
                CurveNetMessage::TrailBatch { round, segments } => {
                    for seg in segments {
                        if seg.from.is_finite() && seg.to.is_finite() && seg.radius.is_finite() {
                            local_trails.push(round, seg);
                        }
                    }
                }
                CurveNetMessage::TrailsCleared { round } => {
                    local_trails.clear(round);
                }
                CurveNetMessage::PowerupCollected {
                    kind,
                    position,
                    color,
                } => {
                    if position.is_finite() {
                        commands.trigger(PowerupPickedUp {
                            kind,
                            position,
                            color,
                        });
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use bevy::math::Vec2;
    use lightyear::prelude::PeerId;

    use super::{TrailMap, TrailSegment, point_segment_distance_sq, segment_segment_distance_sq};
    use crate::minigames::curvefever::config::{HEAD_RADIUS, TRAIL_RADIUS};

    #[test]
    fn crossing_segments_have_zero_distance() {
        let d = segment_segment_distance_sq(
            Vec2::new(-10.0, 0.0),
            Vec2::new(10.0, 0.0),
            Vec2::new(0.0, -10.0),
            Vec2::new(0.0, 10.0),
        );
        assert!(d < 1e-6);
    }

    #[test]
    fn parallel_segments_measure_perpendicular_gap() {
        let d = segment_segment_distance_sq(
            Vec2::new(0.0, 0.0),
            Vec2::new(10.0, 0.0),
            Vec2::new(0.0, 3.0),
            Vec2::new(10.0, 3.0),
        );
        assert!((d - 9.0).abs() < 1e-4);
        assert!(
            (point_segment_distance_sq(Vec2::new(5.0, 3.0), Vec2::ZERO, Vec2::X * 10.0) - 9.0)
                .abs()
                < 1e-4
        );
    }

    #[test]
    fn trail_map_skips_own_neck_but_catches_own_old_loop_and_rival_trails() {
        let mut map = TrailMap::default();
        let ada = PeerId::Netcode(1);
        let bo = PeerId::Netcode(2);

        // Ada's early trail at distance 10.0
        map.insert(TrailSegment {
            owner: ada,
            color: 0,
            from: Vec2::new(0.0, 0.0),
            to: Vec2::new(10.0, 0.0),
            radius: TRAIL_RADIUS,
            distance_at_end: 10.0,
        });
        // Ada's recent neck at distance 45.0
        map.insert(TrailSegment {
            owner: ada,
            color: 0,
            from: Vec2::new(40.0, 0.0),
            to: Vec2::new(45.0, 0.0),
            radius: TRAIL_RADIUS,
            distance_at_end: 45.0,
        });
        // Bo's trail right near Ada's neck
        map.insert(TrailSegment {
            owner: bo,
            color: 1,
            from: Vec2::new(45.0, -5.0),
            to: Vec2::new(45.0, 5.0),
            radius: TRAIL_RADIUS,
            distance_at_end: 5.0,
        });

        // Touching own recent neck (current_distance = 48.0, diff = 3.0 < safe_arc) is ignored.
        assert_eq!(
            map.hits_trail(
                ada,
                Vec2::new(45.0, 0.0),
                Vec2::new(45.2, 0.0),
                HEAD_RADIUS,
                48.0
            ),
            Some(bo) // hits Bo's trail, not Ada's own neck!
        );

        // Looping back into Ada's own old trail (current_distance = 80.0) DOES self-collide.
        assert_eq!(
            map.hits_trail(
                ada,
                Vec2::new(5.0, -3.0),
                Vec2::new(5.0, 3.0),
                HEAD_RADIUS,
                80.0
            ),
            Some(ada)
        );
    }

    #[test]
    fn net_segments_preserves_all_stored_trails_for_late_joiners() {
        let mut map = TrailMap::default();
        let ada = PeerId::Netcode(1);
        let bo = PeerId::Netcode(2);
        map.insert(TrailSegment {
            owner: ada,
            color: 0,
            from: Vec2::ZERO,
            to: Vec2::X * 5.0,
            radius: TRAIL_RADIUS,
            distance_at_end: 5.0,
        });
        map.insert(TrailSegment {
            owner: bo,
            color: 3,
            from: Vec2::Y,
            to: Vec2::new(2.0, 4.0),
            radius: TRAIL_RADIUS,
            distance_at_end: 3.6,
        });
        let net = map.net_segments();
        assert_eq!(net.len(), 2);
        assert_eq!(net[0].owner, ada);
        assert_eq!(net[0].to, Vec2::X * 5.0);
        assert_eq!(net[1].owner, bo);
        assert_eq!(net[1].color, 3);
    }
}
