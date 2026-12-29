//! What only this player sees on the square: which figure is theirs, whom they'd pounce on, and
//! where their errand is.

use std::f32::consts::{PI, TAU};

use bevy::light::NotShadowCaster;
use bevy::prelude::*;
use lightyear::prelude::input::native::ActionState;
use lightyear::prelude::{Client, Connected, LocalId, LocalTimeline};

use super::figures::FigureVisual;
use super::{above, flat_on_ground};
use crate::PHASE;
use crate::blend_input::{BlendInput, IsOwn};
use crate::config::FIGURE_RADIUS;
use crate::errands::Errand;
use crate::figure::{Figure, FigureState, Unmasked};
use crate::square::Stop;
use smocka_shared::minigames::impact::unfrozen;
use smocka_shared::minigames::lighting::brighter;
use smocka_shared::minigames::model::Model;
use smocka_shared::players::{Player, local_peer_id, player_color};

const MARK_COLOR: Color = Color::srgb(1.0, 0.42, 0.20);
/// How much brighter than their colours these are.
const SHINE: f32 = 1.5;

/// How high over the ground each lies, so that they don't flicker into each other.
const STOP_HEIGHT: f32 = 0.022;
const PROGRESS_HEIGHT: f32 = 0.018;
const OWN_HEIGHT: f32 = 0.032;
const MARK_HEIGHT: f32 = 0.028;

#[derive(Component)]
struct OwnRing;

#[derive(Component)]
struct MarkRing;

/// The circle to stand in to run this player's errand.
#[derive(Component)]
struct StopRing;

/// Fills [`StopRing`] as they do.
#[derive(Component)]
struct ProgressDisc;

/// Points down at what this player's errand is at.
#[derive(Component)]
struct StopArrow;

/// Shows them.
pub(super) struct MarkersPlugin;

impl Plugin for MarkersPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(OnEnter(PHASE), spawn_markers);
        app.add_systems(
            PostUpdate,
            (mark_own_figure, mark_who_is_ahead, mark_stop)
                .before(TransformSystems::Propagate)
                .run_if(in_state(PHASE))
                .run_if(unfrozen),
        );
    }
}

fn spawn_markers(
    players: Query<&Player>,
    local_client: Query<&LocalId, (With<Client>, With<Connected>)>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut commands: Commands,
) {
    let local = local_peer_id(&local_client);
    let own = players
        .iter()
        .find(|player| Some(player.id) == local)
        .map_or(Color::WHITE, |player| player_color(player.color));
    let mut glowing = |color: Color| {
        materials.add(StandardMaterial {
            base_color: color,
            unlit: true,
            alpha_mode: AlphaMode::Blend,
            ..default()
        })
    };
    let ring_material = glowing(brighter(own, SHINE));
    let filling = glowing(brighter(own.with_alpha(0.42), SHINE));
    let mark_material = glowing(brighter(MARK_COLOR, 2.0));
    // In the sun, so its sides differ and it looks like it points somewhere.
    let arrow_material = materials.add(StandardMaterial {
        base_color: own,
        emissive: own.to_linear() * 0.18,
        perceptual_roughness: 0.6,
        ..default()
    });
    let ring = |inner: f32, outer: f32| Annulus::new(inner, outer).mesh().resolution(64).build();
    let flat = Transform::from_rotation(flat_on_ground());

    commands.spawn((
        OwnRing,
        Mesh3d(meshes.add(ring(FIGURE_RADIUS * 1.15, FIGURE_RADIUS * 1.45))),
        MeshMaterial3d(ring_material.clone()),
        NotShadowCaster,
        flat,
        Visibility::Hidden,
        DespawnOnExit(PHASE),
    ));
    commands.spawn((
        MarkRing,
        Mesh3d(meshes.add(ring(FIGURE_RADIUS * 1.10, FIGURE_RADIUS * 1.35))),
        MeshMaterial3d(mark_material),
        NotShadowCaster,
        flat,
        Visibility::Hidden,
        DespawnOnExit(PHASE),
    ));
    // One metre in radius, and scaled to the stop's.
    commands.spawn((
        StopRing,
        Mesh3d(meshes.add(ring(0.95, 1.0))),
        MeshMaterial3d(ring_material),
        NotShadowCaster,
        flat,
        Visibility::Hidden,
        DespawnOnExit(PHASE),
    ));
    commands.spawn((
        ProgressDisc,
        Mesh3d(meshes.add(Circle::new(1.0).mesh().resolution(64))),
        MeshMaterial3d(filling),
        NotShadowCaster,
        flat,
        Visibility::Hidden,
        DespawnOnExit(PHASE),
    ));
    commands.spawn((
        StopArrow,
        Mesh3d(meshes.add(arrow().build())),
        MeshMaterial3d(arrow_material),
        NotShadowCaster,
        Transform::default(),
        Visibility::Hidden,
        DespawnOnExit(PHASE),
    ));
}

/// An arrow that points down at its origin.
fn arrow() -> Model {
    let mut arrow = Model::default();
    arrow.add(
        Cone::new(0.42, 0.52).mesh().resolution(4),
        Color::WHITE,
        Transform::from_xyz(0.0, 0.26, 0.0).with_rotation(Quat::from_rotation_x(PI)),
    );
    arrow.add(
        Cuboid::new(0.24, 0.52, 0.24),
        Color::WHITE,
        Transform::from_xyz(0.0, 0.78, 0.0),
    );
    arrow
}

fn show(visibility: &mut Mut<Visibility>, shown: bool) {
    visibility.set_if_neq(if shown {
        Visibility::Inherited
    } else {
        Visibility::Hidden
    });
}

/// The marker with an `M`, which has neither an `A` nor a `B`.
type OneMarker<'w, 's, M, A, B = A> = Single<
    'w,
    's,
    (&'static mut Transform, &'static mut Visibility),
    (With<M>, Without<A>, Without<B>),
>;

type StillSecret = (With<FigureVisual>, Without<Unmasked>);

fn mark_own_figure(
    own: Query<&Transform, (IsOwn, With<FigureVisual>)>,
    ring: OneMarker<OwnRing, FigureVisual>,
) {
    let (mut transform, mut visibility) = ring.into_inner();
    let own = own.iter().next();
    show(&mut visibility, own.is_some());
    if let Some(own) = own {
        transform.translation = own.translation.with_y(OWN_HEIGHT);
    }
}

/// Put a ring under whoever this player would pounce on now.
fn mark_who_is_ahead(
    time: Res<Time>,
    own: Query<(&ActionState<BlendInput>, &FigureState), IsOwn>,
    figures: Query<(&Figure, &Transform), StillSecret>,
    ring: OneMarker<MarkRing, FigureVisual>,
) {
    let (mut transform, mut visibility) = ring.into_inner();
    let marked = own
        .iter()
        .next()
        .filter(|(_, state)| state.is_strolling())
        .and_then(|(input, _)| input.0.mark)
        .and_then(|number| figures.iter().find(|(figure, _)| figure.number == number));
    show(&mut visibility, marked.is_some());
    if let Some((_, there)) = marked {
        transform.translation = there.translation.with_y(MARK_HEIGHT);
        transform.scale = Vec3::splat(1.0 + 0.07 * (time.elapsed_secs() * 9.0).sin());
    }
}

/// How high up the thing at `stop` reaches, in metres.
pub(super) fn height_of(stop: Stop) -> f32 {
    match stop {
        Stop::Fountain => 2.3,
        Stop::Bakery | Stop::Flowers => 3.1,
        Stop::NoticeBoard => 2.4,
        Stop::Statue => 3.3,
        Stop::Postbox => 1.6,
    }
}

/// Show where this player's errand is, and how far along they are.
#[allow(clippy::too_many_arguments)]
fn mark_stop(
    time: Res<Time>,
    timeline: Res<LocalTimeline>,
    fixed: Res<Time<Fixed>>,
    local_client: Query<&LocalId, (With<Client>, With<Connected>)>,
    errands: Query<&Errand>,
    own: Query<(), (IsOwn, With<Figure>)>,
    ring: OneMarker<StopRing, ProgressDisc, StopArrow>,
    disc: OneMarker<ProgressDisc, StopRing, StopArrow>,
    arrow: OneMarker<StopArrow, StopRing, ProgressDisc>,
) {
    let local = local_peer_id(&local_client);
    let errand = errands
        .iter()
        .find(|errand| Some(errand.player) == local)
        .filter(|_| !own.is_empty());
    let (mut ring, mut ring_shown) = ring.into_inner();
    let (mut disc, mut disc_shown) = disc.into_inner();
    let (mut arrow, mut arrow_shown) = arrow.into_inner();
    show(&mut ring_shown, errand.is_some());
    show(&mut arrow_shown, errand.is_some());
    let progress = errand.map_or(0.0, |errand| {
        errand.progress(timeline.tick(), fixed.timestep())
    });
    show(&mut disc_shown, progress > 0.0);
    let Some(errand) = errand else {
        return;
    };
    let (middle, radius) = errand.stop.spot();
    let now = time.elapsed_secs();
    ring.translation = above(middle, STOP_HEIGHT);
    ring.scale = Vec3::splat(radius * (1.0 + 0.012 * (now * 4.0).sin()));
    disc.translation = above(middle, PROGRESS_HEIGHT);
    disc.scale = Vec3::splat(radius * progress.max(0.01));
    let bounce = (now * 4.0).sin().abs() * 0.30;
    arrow.translation = above(
        errand.stop.landmark(),
        height_of(errand.stop) + 0.25 + bounce,
    );
    arrow.rotation = Quat::from_rotation_y(now * 1.8 % TAU);
}
