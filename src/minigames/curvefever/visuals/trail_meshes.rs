//! Curve Fever's trails: neon tubes lying on the arena floor, exactly as wide and as rounded at
//! the ends as what curves crash into, and their light on the floor around them.
//!
//! There can be thousands of segments, so they're drawn a [`CHUNK`] to a mesh, and only the
//! newest mesh is ever sent to the graphics card again.

use std::collections::HashMap;
use std::f32::consts::{FRAC_PI_4, PI};

use bevy::asset::RenderAssetUsages;
use bevy::camera::visibility::{NoFrustumCulling, VisibilitySystems};
use bevy::light::NotShadowCaster;
use bevy::mesh::{Indices, PrimitiveTopology};
use bevy::prelude::*;
use lightyear::prelude::input::native::InputMarker;
use lightyear::prelude::{LocalTimeline, PeerId, Tick};

use super::heads::sync_head_transform;
use crate::minigames::bursts::{Bursts, Throw};
use crate::minigames::curvefever::PHASE;
use crate::minigames::curvefever::curve::{CurveAlive, CurveEffects, CurveHead, CurveState};
use crate::minigames::curvefever::curve_input::CurveInput;
use crate::minigames::curvefever::trails::{
    LocalTrailStore, NetTrailSegment, receive_curve_messages,
};
use crate::minigames::impact::unfrozen;
use crate::minigames::lighting::brighter;
use crate::minigames::tabletop::{WORLD_SCALE, from_world, to_world};
use crate::players::player_color;

/// How many segments one mesh holds.
const CHUNK: usize = 512;

/// How bright a trail is at the floor, halfway up and along its top, as shares of its colour. The
/// top glows. The sides are the same all over: they can be seen edge-on, where antialiasing would
/// continue any change past the edge, down to black.
const SHADES: [f32; 3] = [0.75, 0.75, 4.0];
/// How far up its side halfway is, as an angle.
const HALFWAY: f32 = FRAC_PI_4;
/// How many corners a rounded end has between its two sides.
const END_CORNERS: usize = 3;

/// The light on the floor beside a trail: how far past its edge it reaches in world units, how
/// high it's drawn in metres (over the grid), how strong it is in the middle, and how much
/// brighter than the trail's colour.
const LIGHT_REACH: f32 = 5.0;
const LIGHT_HEIGHT: f32 = 0.011;
const LIGHT_STRENGTH: f32 = 0.26;
const LIGHT_GLOW: f32 = 1.5;
/// How many flat pieces its rounded ends are made of.
const LIGHT_END_CORNERS: usize = 8;

/// The longest stretch drawn between the end of this player's trail and their head, in world
/// units: more means the trail doesn't lead there.
const LIVE_NECK_MAX_DIST: f32 = 22.0;
const LIVE_NECK_MIN_DIST: f32 = 0.35;

/// When trails are cleared, bits fly off every so many segments, from this many places at most.
const SHATTER_STEP: usize = 9;
const SHATTER_PLACES: usize = 70;
const SHATTER: Throw = Throw {
    count: 3,
    speed: 2.6,
    towards: Vec2::ZERO,
    lasts: 0.6,
};
const SHATTER_GLOW: f32 = 4.0;

/// Draws the trails.
pub(super) struct TrailMeshesPlugin;

impl Plugin for TrailMeshesPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(OnEnter(PHASE), start_drawing);
        app.add_systems(OnExit(PHASE), |mut commands: Commands| {
            commands.remove_resource::<DrawnTrails>();
        });
        app.add_systems(
            Update,
            draw_trails
                .after(receive_curve_messages)
                .run_if(in_state(PHASE))
                .run_if(unfrozen),
        );
        app.add_systems(
            PostUpdate,
            draw_live_neck
                .after(sync_head_transform)
                .before(VisibilitySystems::VisibilityPropagate)
                .run_if(in_state(PHASE))
                .run_if(unfrozen),
        );
    }
}

/// How much of the [`LocalTrailStore`] has been drawn, and what's needed to draw more.
#[derive(Resource)]
struct DrawnTrails {
    generation: u64,
    count: usize,
    /// Where each curve's trail ends, as in its last segment.
    ends: HashMap<PeerId, NetTrailSegment>,
    /// For tubes, and for their light.
    materials: [Handle<StandardMaterial>; 2],
    chunks: Vec<Entity>,
    /// The newest chunk's tubes and light.
    meshes: [Handle<Mesh>; 2],
    tubes: TrailGeometry,
    light: TrailGeometry,
    /// Where bits fly off when the trails are cleared, and in whose colour.
    shatters: Vec<(Vec2, u8)>,
}

/// The stretch between the end of this player's trail and their head, which the host hasn't
/// confirmed yet.
#[derive(Component)]
struct LiveNeck;

/// Trails being put together into a mesh.
#[derive(Debug, Default)]
struct TrailGeometry {
    positions: Vec<Vec3>,
    colors: Vec<[f32; 4]>,
    indices: Vec<u32>,
}

/// The corners of a cut across a trail, from its right edge over its top to its left edge.
type Cut = [u32; 5];

impl TrailGeometry {
    /// Add a corner on a trail of `radius` whose middle is at `centre`: `side` is which way it is
    /// from there, and `level` indexes [`SHADES`], from the floor to the top.
    fn corner(&mut self, centre: Vec2, side: Vec2, level: usize, radius: f32, color: Color) -> u32 {
        let (up, out) = (level as f32 * HALFWAY).sin_cos();
        let height = up * radius * WORLD_SCALE;
        let index = self.positions.len() as u32;
        self.positions
            .push(to_world(centre + side * out * radius, height));
        let shade = brighter(color, SHADES[level]);
        self.colors.push(shade.to_linear().to_f32_array());
        index
    }

    fn cut(&mut self, centre: Vec2, ahead: Vec2, radius: f32, color: Color) -> Cut {
        let (left, right) = (ahead.perp(), -ahead.perp());
        [(right, 0), (right, 1), (right, 2), (left, 1), (left, 0)]
            .map(|(side, level)| self.corner(centre, side, level, radius, color))
    }

    /// Round off the end of a trail at `cut`, which goes `ahead`.
    fn end(&mut self, cut: Cut, centre: Vec2, ahead: Vec2, radius: f32, color: Color) {
        let top = cut[2];
        // Round from its right side to its left.
        let (mut low, mut high) = (cut[0], cut[1]);
        for corner in 1..=END_CORNERS + 1 {
            let (next_low, next_high) = if corner > END_CORNERS {
                (cut[4], cut[3])
            } else {
                let turn = corner as f32 / (END_CORNERS + 1) as f32;
                let side = Vec2::from_angle(PI * turn).rotate(-ahead.perp());
                (
                    self.corner(centre, side, 0, radius, color),
                    self.corner(centre, side, 1, radius, color),
                )
            };
            self.indices
                .extend([low, next_low, next_high, low, next_high, high]);
            self.indices.extend([high, next_high, top]);
            (low, high) = (next_low, next_high);
        }
    }

    /// Add the stretch between two points, with a rounded end. It also gets a rounded start,
    /// unless it `continues` another that ends there.
    fn add(&mut self, from: Vec2, to: Vec2, radius: f32, color: Color, continues: bool) {
        let ahead = (to - from).try_normalize().unwrap_or(Vec2::X);
        let back = self.cut(from, ahead, radius, color);
        let front = self.cut(to, ahead, radius, color);
        for (back, front) in back.windows(2).zip(front.windows(2)) {
            self.indices.extend([back[0], front[0], front[1]]);
            self.indices.extend([back[0], front[1], back[1]]);
        }
        self.end(front, to, ahead, radius, color);
        if !continues {
            let turned = [back[4], back[3], back[2], back[1], back[0]];
            self.end(turned, from, -ahead, radius, color);
        }
    }

    /// Add a cut across the light of a trail that goes `ahead` through `centre`: bright in the
    /// middle, as much as `strength` says, and gone at both edges.
    fn light_cut(
        &mut self,
        centre: Vec2,
        ahead: Vec2,
        radius: f32,
        color: Color,
        strength: f32,
    ) -> [u32; 3] {
        let color = brighter(color, LIGHT_GLOW);
        [(-1.0, 0.0), (0.0, strength), (1.0, 0.0)].map(|(side, strength)| {
            let index = self.positions.len() as u32;
            let at = centre + ahead.perp() * side * (radius + LIGHT_REACH);
            self.positions.push(to_world(at, LIGHT_HEIGHT));
            let shade = color.with_alpha(LIGHT_STRENGTH * strength);
            self.colors.push(shade.to_linear().to_f32_array());
            index
        })
    }

    /// Add the light between two cuts, from [`light_cut`](Self::light_cut).
    fn light_between(&mut self, back: [u32; 3], front: [u32; 3]) {
        for (back, front) in back.windows(2).zip(front.windows(2)) {
            self.indices.extend([back[0], front[0], front[1]]);
            self.indices.extend([back[0], front[1], back[1]]);
        }
    }

    /// Round off the light at the `end` of a trail that goes `ahead` to it.
    fn fade_light(&mut self, end: Vec2, ahead: Vec2, radius: f32, color: Color) {
        let [_, middle, _] = self.light_cut(end, ahead, radius, color, 1.0);
        let mut last = middle;
        for corner in 0..=LIGHT_END_CORNERS {
            let turn = corner as f32 / LIGHT_END_CORNERS as f32;
            let side = Vec2::from_angle(PI * turn).rotate(-ahead.perp());
            let index = self.positions.len() as u32;
            let at = end + side * (radius + LIGHT_REACH);
            self.positions.push(to_world(at, LIGHT_HEIGHT));
            let gone = brighter(color, LIGHT_GLOW).with_alpha(0.0);
            self.colors.push(gone.to_linear().to_f32_array());
            if corner > 0 {
                self.indices.extend([middle, last, index]);
            }
            last = index;
        }
    }

    /// Add the light beside `segment`, which continues `last` or starts a new trail.
    fn add_light(&mut self, segment: &NetTrailSegment, last: Option<&NetTrailSegment>) {
        let color = player_color(segment.color);
        let ahead = way(segment);
        if last.is_none() {
            self.fade_light(segment.from, -ahead, segment.radius, color);
        }
        // From the same cut as the last one ends in, so there's no seam where it turns or gets
        // thicker.
        let start = last.unwrap_or(segment);
        let back = self.light_cut(segment.from, way(start), start.radius, color, 1.0);
        let front = self.light_cut(segment.to, ahead, segment.radius, color, 1.0);
        self.light_between(back, front);
    }

    fn mesh(&self) -> Mesh {
        Mesh::new(
            PrimitiveTopology::TriangleList,
            RenderAssetUsages::MAIN_WORLD | RenderAssetUsages::RENDER_WORLD,
        )
        .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, self.positions.clone())
        .with_inserted_attribute(Mesh::ATTRIBUTE_COLOR, self.colors.clone())
        .with_inserted_indices(Indices::U32(self.indices.clone()))
    }
}

/// Which way `segment` goes.
fn way(segment: &NetTrailSegment) -> Vec2 {
    (segment.to - segment.from)
        .try_normalize()
        .unwrap_or(Vec2::X)
}

impl DrawnTrails {
    /// Add `segment` to the newest chunk.
    fn add(&mut self, segment: &NetTrailSegment) {
        let color = player_color(segment.color);
        let last = self.ends.insert(segment.owner, *segment);
        // From the exact point where the last one ended, unless there's a gap.
        let continued = last.filter(|last| last.to == segment.from);
        let as_thick =
            continued.is_some_and(|last| (last.radius - segment.radius).abs() < f32::EPSILON);
        self.tubes
            .add(segment.from, segment.to, segment.radius, color, as_thick);
        if let (Some(last), None) = (last, continued) {
            self.light
                .fade_light(last.to, way(&last), last.radius, player_color(last.color));
        }
        self.light.add_light(segment, continued.as_ref());
        if self.count.is_multiple_of(SHATTER_STEP) {
            self.shatters.push((segment.to, segment.color));
        }
        self.count += 1;
    }
}

/// What every piece of trail is drawn with. It never moves, and is always in view.
fn trail_bundle(mesh: Handle<Mesh>, material: Handle<StandardMaterial>) -> impl Bundle {
    (
        Mesh3d(mesh),
        MeshMaterial3d(material),
        Transform::default(),
        NotShadowCaster,
        NoFrustumCulling,
        DespawnOnExit(PHASE),
    )
}

fn start_drawing(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
) {
    // The colours are the meshes' own.
    let tubes = materials.add(StandardMaterial {
        unlit: true,
        ..default()
    });
    let light = materials.add(StandardMaterial {
        unlit: true,
        alpha_mode: AlphaMode::Blend,
        // Drawn before everything else you can see through, as it's under all of it.
        depth_bias: -40.0,
        ..default()
    });
    // Something to draw until there's a neck.
    let mut neck = TrailGeometry::default();
    neck.add(Vec2::ZERO, Vec2::X, 1.0, Color::WHITE, true);
    commands.spawn((
        LiveNeck,
        trail_bundle(meshes.add(neck.mesh()), tubes.clone()),
        Visibility::Hidden,
    ));
    commands.insert_resource(DrawnTrails {
        generation: u64::MAX,
        count: 0,
        ends: HashMap::new(),
        materials: [tubes, light],
        chunks: Vec::new(),
        meshes: default(),
        tubes: TrailGeometry::default(),
        light: TrailGeometry::default(),
        shatters: Vec::new(),
    });
}

/// Draw the segments that were laid since the last frame, or break up all trails if they were
/// cleared: by a power-up, or for the next round.
fn draw_trails(
    trails: Res<LocalTrailStore>,
    mut drawn: ResMut<DrawnTrails>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut bursts: Bursts,
    mut commands: Commands,
) {
    if drawn.generation != trails.generation {
        drawn.generation = trails.generation;
        for chunk in drawn.chunks.drain(..) {
            commands.entity(chunk).despawn();
        }
        let every = drawn.shatters.len().div_ceil(SHATTER_PLACES).max(1);
        for (at, color) in drawn.shatters.drain(..).step_by(every) {
            let color = brighter(player_color(color), SHATTER_GLOW);
            bursts.shards(to_world(at, 0.06), color, SHATTER);
        }
        drawn.count = 0;
        drawn.ends.clear();
    }

    while drawn.count < trails.segments.len() {
        let first = drawn.count / CHUNK * CHUNK;
        let new_chunk = drawn.count == first;
        if new_chunk {
            drawn.tubes = TrailGeometry::default();
            drawn.light = TrailGeometry::default();
        }
        let end = (first + CHUNK).min(trails.segments.len());
        for segment in &trails.segments[drawn.count..end] {
            drawn.add(segment);
        }
        let new = [drawn.tubes.mesh(), drawn.light.mesh()];
        if new_chunk {
            drawn.meshes = new.map(|mesh| meshes.add(mesh));
            for part in 0..drawn.meshes.len() {
                let (mesh, material) = (&drawn.meshes[part], &drawn.materials[part]);
                let chunk = commands.spawn(trail_bundle(mesh.clone(), material.clone()));
                let chunk = chunk.id();
                drawn.chunks.push(chunk);
            }
        } else {
            for (newest, mesh) in drawn.meshes.iter().zip(new) {
                if let Some(mut newest) = meshes.get_mut(newest) {
                    *newest = mesh;
                }
            }
        }
    }
}

type OwnCurve = (
    &'static CurveHead,
    &'static CurveState,
    &'static CurveAlive,
    &'static CurveEffects,
    &'static Transform,
);

/// Bridge the gap between the last trail endpoint the host confirmed and this player's head, so
/// their trail always reaches it.
fn draw_live_neck(
    timeline: Option<Res<LocalTimeline>>,
    trails: Res<LocalTrailStore>,
    own_curve: Query<OwnCurve, With<InputMarker<CurveInput>>>,
    neck: Single<(&Mesh3d, &mut Visibility), With<LiveNeck>>,
    mut meshes: ResMut<Assets<Mesh>>,
) {
    let (mesh, mut visibility) = neck.into_inner();
    let tick = timeline.map_or(Tick(0), |timeline| timeline.tick());
    let ends = own_curve
        .single()
        .ok()
        .filter(|(_, state, alive, effects, _)| {
            alive.0 && state.is_drawing() && !effects.is_ghost(tick)
        })
        .and_then(|(head, _, _, _, place)| {
            let &(end, radius) = trails.last_endpoint.get(&head.owner)?;
            Some((end, from_world(place.translation), radius, head.color))
        })
        .filter(|(end, head, _, _)| {
            (LIVE_NECK_MIN_DIST..=LIVE_NECK_MAX_DIST).contains(&end.distance(*head))
        });
    let Some((end, head, radius, color)) = ends else {
        visibility.set_if_neq(Visibility::Hidden);
        return;
    };
    let mut neck = TrailGeometry::default();
    neck.add(end, head, radius, player_color(color), true);
    if let Some(mut mesh) = meshes.get_mut(&mesh.0) {
        *mesh = neck.mesh();
    }
    visibility.set_if_neq(Visibility::Inherited);
}

#[cfg(test)]
mod tests {
    use bevy::ecs::system::RunSystemOnce;
    use bevy::prelude::*;
    use lightyear::prelude::PeerId;

    use super::{CHUNK, DrawnTrails, TrailGeometry, draw_trails, start_drawing};
    use crate::config::network::TICK_RATE;
    use crate::minigames::curvefever::config::{
        BASE_SPEED, BASE_TURN_RATE, SLOW_DOWN_FACTOR, SPEED_SCALES, THICK_TRAIL_RADIUS,
        TRAIL_RADIUS,
    };
    use crate::minigames::curvefever::trails::{
        LocalTrailStore, NetTrailSegment, point_segment_distance_sq,
    };
    use crate::minigames::effect_materials::EffectMaterials;
    use crate::minigames::tabletop::from_world;

    const FROM: Vec2 = Vec2::new(-20.0, 11.0);
    const TO: Vec2 = Vec2::new(-14.0, 19.0);

    fn trail(continues: bool) -> TrailGeometry {
        let mut trail = TrailGeometry::default();
        trail.add(FROM, TO, TRAIL_RADIUS, Color::WHITE, continues);
        trail
    }

    #[test]
    fn a_trail_is_as_wide_and_rounded_as_what_curves_crash_into() {
        let trail = trail(false);
        let reach =
            |at: &Vec3| point_segment_distance_sq(from_world(*at), FROM, TO).sqrt() / TRAIL_RADIUS;
        for at in &trail.positions {
            assert!(reach(at) < 1.001, "{at} sticks out");
            assert!((0.0..=0.1).contains(&at.y));
        }
        // Every way out from its ends and sides, something at the floor reaches the edge.
        let ahead = (TO - FROM).normalize();
        for (end, way) in [
            (TO, ahead),
            (FROM, -ahead),
            (TO, ahead.perp()),
            (FROM, -ahead.perp()),
        ] {
            let edge = end + way * TRAIL_RADIUS;
            assert!(
                trail
                    .positions
                    .iter()
                    .any(|at| at.y < 1e-4 && from_world(*at).distance(edge) < 1e-2),
                "nothing at {edge}"
            );
        }
    }

    #[test]
    fn a_trail_faces_up_and_outwards() {
        for continues in [false, true] {
            let trail = trail(continues);
            for corners in trail.indices.chunks(3) {
                let [a, b, c] = [0, 1, 2].map(|corner| trail.positions[corners[corner] as usize]);
                let normal = (b - a).cross(c - a);
                assert!(normal.y > 0.0, "{a} {b} {c} looks down or is empty");
            }
        }
    }

    #[test]
    fn the_light_of_a_trail_that_turns_has_no_seams_or_folds() {
        // The slowest curve there is, so the one that turns tightest, with the widest trail.
        let scale = SPEED_SCALES.into_iter().fold(f32::MAX, f32::min);
        let step = BASE_SPEED * scale * SLOW_DOWN_FACTOR / TICK_RATE as f32;
        let turn = BASE_TURN_RATE * scale.sqrt() / TICK_RATE as f32;
        let mut light = TrailGeometry::default();
        let mut last: Option<NetTrailSegment> = None;
        for tick in 0..40 {
            let from = last.map_or(FROM, |last| last.to);
            let segment = NetTrailSegment {
                owner: PeerId::Netcode(1),
                color: 0,
                from,
                to: from + Vec2::from_angle(turn * tick as f32) * step,
                radius: THICK_TRAIL_RADIUS,
            };
            let before = light.positions.len();
            light.add_light(&segment, last.as_ref());
            if last.is_some() {
                let [end, start] = [before - 3, before].map(|cut| &light.positions[cut..cut + 3]);
                assert_eq!(end, start, "a seam at {from}");
            }
            last = Some(segment);
        }
        for corners in light.indices.chunks(3) {
            let [a, b, c] = [0, 1, 2].map(|corner| light.positions[corners[corner] as usize]);
            assert!((b - a).cross(c - a).y > 0.0, "{a} {b} {c}");
        }
    }

    #[test]
    fn new_segments_are_added_a_chunk_at_a_time_and_clearing_starts_over() {
        let mut world = World::new();
        world.init_resource::<Assets<Mesh>>();
        world.init_resource::<Assets<StandardMaterial>>();
        world.init_resource::<EffectMaterials>();
        world.init_resource::<LocalTrailStore>();
        world.run_system_once(start_drawing).unwrap();
        let neck_only = world.query::<&Mesh3d>().iter(&world).count();
        let lay = |world: &mut World, count: usize| {
            for step in 0..count {
                let from = Vec2::X * step as f32;
                let segment = NetTrailSegment {
                    owner: PeerId::Netcode(1),
                    color: 0,
                    from,
                    to: from + Vec2::X,
                    radius: TRAIL_RADIUS,
                };
                world.resource_mut::<LocalTrailStore>().push(1, segment);
            }
            world.run_system_once(draw_trails).unwrap();
        };
        world.resource_mut::<LocalTrailStore>().clear(1);

        lay(&mut world, 10);
        lay(&mut world, CHUNK);
        assert_eq!(world.resource::<DrawnTrails>().count, CHUNK + 10);
        // The tubes and the light of two chunks.
        assert_eq!(world.resource::<DrawnTrails>().chunks.len(), 4);
        let meshes = world.query::<&Mesh3d>().iter(&world).count();
        assert_eq!(meshes, neck_only + 4);

        world.resource_mut::<LocalTrailStore>().clear(2);
        world.run_system_once(draw_trails).unwrap();
        assert_eq!(world.resource::<DrawnTrails>().count, 0);
        assert_eq!(world.query::<&Mesh3d>().iter(&world).count(), neck_only);
    }

    #[test]
    fn draw_trails_runs_after_receive_curve_messages_in_update() {
        use bevy::ecs::schedule::NodeId;

        use super::{TrailMeshesPlugin, receive_curve_messages};

        let mut app = App::new();
        app.add_plugins(TrailMeshesPlugin);
        app.add_systems(Update, receive_curve_messages);
        // Remove just `Update` so `Schedules` remains in the world while `initialize` runs.
        let mut schedule = app
            .world_mut()
            .resource_mut::<Schedules>()
            .remove(Update)
            .unwrap();
        schedule.initialize(app.world_mut()).unwrap();
        let mut receive = None;
        let mut draw = None;
        for (key, system) in schedule.systems().unwrap() {
            let name = system.name();
            if name.ends_with("receive_curve_messages") {
                receive = Some(NodeId::System(key));
            } else if name.ends_with("draw_trails") {
                draw = Some(NodeId::System(key));
            }
        }
        let (receive, draw) = (receive.unwrap(), draw.unwrap());
        // `.after(fn)` edges target the function's `SystemTypeSet` in `dependency()`,
        // while `hierarchy()` links that set to the system node itself.
        let hierarchy = schedule.graph().hierarchy().graph();
        let owning_set = |target: NodeId| {
            hierarchy.nodes().find(|&node| {
                let mut members = hierarchy.neighbors(node);
                members.next() == Some(target) && members.next().is_none()
            })
        };
        let mut starts = vec![receive];
        starts.extend(owning_set(receive));
        let mut targets = std::collections::HashSet::from([draw]);
        targets.extend(owning_set(draw));

        let graph = schedule.graph().dependency().graph();
        let mut stack = starts;
        let mut visited = std::collections::HashSet::new();
        let mut found = false;
        while let Some(node) = stack.pop() {
            if targets.contains(&node) {
                found = true;
                break;
            }
            if visited.insert(node) {
                stack.extend(graph.neighbors(node));
            }
        }
        assert!(
            found,
            "draw_trails must depend on receive_curve_messages in Update"
        );
    }
}
