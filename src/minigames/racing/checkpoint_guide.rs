//! Shows a driver where to go in 3D: a pulsing strip of glowing chevrons in their car's colour
//! lies across the road at the checkpoint their car needs next, pointing the way to drive. If
//! their car goes through a checkpoint out of order, a message says so and a floating 3D arrow by
//! the car points to the checkpoint it still needs.
//!
//! Local to each peer, for its own car only: worked out from that car's replicated
//! [`RaceProgress`] and where this peer sees it, so nothing extra is sent. Spectators see none of
//! it.

use std::f32::consts::{FRAC_PI_4, TAU};

use bevy::light::NotShadowCaster;
use bevy::prelude::*;
use lightyear::prelude::input::native::InputMarker;

use super::PHASE;
use super::RacingInput;
use super::car::{Car, CarState};
use super::progress::RaceProgress;
use super::track::TrackId;
use super::visuals::{WORLD_SCALE, car_rotation, from_world, sync_car_transform, to_world};
use crate::players::player_color;

/// How many chevrons the marker has, spread across the road.
const MARKER_CHEVRONS: usize = 3;
/// Slightly above the track and skid marks, below the cars.
const MARKER_Y: f32 = 0.04;
/// How often the marker pulses, per second.
const PULSE_PER_SECOND: f32 = 1.5;
/// How see-through the marker gets, at the faintest and the strongest of a pulse.
const MARKER_ALPHA: (f32, f32) = (0.35, 0.85);

/// How far from the car's centre the arrow sits (in 2D world units), towards the checkpoint it
/// needs.
const ARROW_DISTANCE: f32 = 22.0;
const ARROW_SCALE: f32 = 1.25;
/// Above the road and slightly lifted next to the car.
const ARROW_Y: f32 = 0.42;

const MESSAGE: &str = "Missed a checkpoint! Follow the arrow";
/// In screen pixels: the message's size, and how far below the top of the screen it is.
const MESSAGE_SIZE: f32 = 24.0;
const MESSAGE_TOP: f32 = 64.0;
const MESSAGE_COLOR: Color = Color::srgb(1.0, 0.82, 0.3);

/// The strip across the road at this player's next checkpoint. Its children are the chevrons.
#[derive(Component)]
pub struct NextCheckpointMarker;

/// One chevron of the [`NextCheckpointMarker`].
#[derive(Component)]
struct MarkerChevron(usize);

/// Points from this player's car to the checkpoint it needs, after it missed one.
#[derive(Component)]
pub struct MissedCheckpointArrow;

/// Says this player's car missed a checkpoint.
#[derive(Component)]
pub struct MissedCheckpointText;

/// Shared materials for the pulsing checkpoint chevrons and the missed-checkpoint arrow.
#[derive(Resource)]
struct GuideMaterials {
    marker: Handle<StandardMaterial>,
    arrow: Handle<StandardMaterial>,
}

/// What this peer has seen of its own car's way round the track.
#[derive(Resource, Debug, Default, PartialEq, Eq)]
pub struct CheckpointGuide {
    /// The checkpoint the car needs next, as last seen.
    next: Option<usize>,
    /// The checkpoint the car is in, if any, so entering one is noticed once.
    inside: Option<usize>,
    /// Whether the car went through a checkpoint out of order since it last reached the one it
    /// needed.
    pub missed: bool,
}

/// Added by [`RacingVisualsPlugin`](super::RacingVisualsPlugin).
pub struct CheckpointGuidePlugin;

impl Plugin for CheckpointGuidePlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<CheckpointGuide>();
        app.add_systems(OnEnter(PHASE), spawn_guide);
        app.add_systems(OnExit(PHASE), |mut commands: Commands| {
            commands.remove_resource::<GuideMaterials>();
        });
        app.add_systems(Update, follow_own_car.run_if(in_state(PHASE)));
        app.add_systems(
            PostUpdate,
            point_arrow
                .after(sync_car_transform)
                .before(TransformSystems::Propagate)
                .run_if(in_state(PHASE)),
        );
    }
}

/// Whether a car that needs checkpoint `next` (of `count`) went off course by entering
/// `entered`. The checkpoint it just reached doesn't count: the car is often still in it when
/// the host's word that it counted arrives.
pub fn out_of_order(entered: usize, next: usize, count: usize) -> bool {
    let just_reached = (next + count - 1) % count;
    entered != next && entered != just_reached
}

/// Spawns a chevron shape (`>`) pointing along `+X` made of two angled flat bars.
fn spawn_chevron_bars(
    parent: Entity,
    bar_mesh: &Handle<Mesh>,
    material: &Handle<StandardMaterial>,
    commands: &mut Commands,
) {
    for side in [-1.0_f32, 1.0] {
        commands.spawn((
            Mesh3d(bar_mesh.clone()),
            MeshMaterial3d(material.clone()),
            NotShadowCaster,
            Transform::from_xyz(0.0, 0.0, side * 0.145)
                .with_rotation(Quat::from_rotation_y(side * FRAC_PI_4)),
            ChildOf(parent),
        ));
    }
}

fn spawn_guide(
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut guide: ResMut<CheckpointGuide>,
    mut commands: Commands,
) {
    *guide = CheckpointGuide::default();
    let marker_mat = materials.add(StandardMaterial {
        base_color: Color::WHITE,
        unlit: true,
        alpha_mode: AlphaMode::Blend,
        ..default()
    });
    let arrow_mat = materials.add(StandardMaterial {
        base_color: Color::WHITE,
        unlit: true,
        alpha_mode: AlphaMode::Blend,
        ..default()
    });
    let bar_mesh = meshes.add(Cuboid::new(0.42, 0.04, 0.11));

    let marker = commands
        .spawn((
            NextCheckpointMarker,
            DespawnOnExit(PHASE),
            Transform::from_xyz(0.0, MARKER_Y, 0.0),
            Visibility::Hidden,
        ))
        .id();
    for index in 0..MARKER_CHEVRONS {
        let chevron = commands
            .spawn((
                MarkerChevron(index),
                Transform::default(),
                Visibility::Inherited,
                ChildOf(marker),
            ))
            .id();
        spawn_chevron_bars(chevron, &bar_mesh, &marker_mat, &mut commands);
    }

    let arrow = commands
        .spawn((
            MissedCheckpointArrow,
            DespawnOnExit(PHASE),
            Transform::from_xyz(0.0, ARROW_Y, 0.0).with_scale(Vec3::splat(ARROW_SCALE)),
            Visibility::Hidden,
        ))
        .id();
    spawn_chevron_bars(arrow, &bar_mesh, &arrow_mat, &mut commands);

    commands.insert_resource(GuideMaterials {
        marker: marker_mat,
        arrow: arrow_mat,
    });

    commands.spawn((
        DespawnOnExit(PHASE),
        Node {
            position_type: PositionType::Absolute,
            width: percent(100),
            top: px(MESSAGE_TOP),
            justify_content: JustifyContent::Center,
            ..default()
        },
        children![(
            MissedCheckpointText,
            Text::new(""),
            TextFont {
                font_size: FontSize::Px(MESSAGE_SIZE),
                ..default()
            },
            TextColor(MESSAGE_COLOR),
        )],
    ));
}

type OwnCar = (&'static Car, &'static CarState, &'static RaceProgress);
type MarkerParts = (&'static mut Transform, &'static mut Visibility);
type ArrowFilter = (With<MissedCheckpointArrow>, Without<Car>);

#[derive(bevy::ecs::system::SystemParam)]
struct GuideMarker<'w, 's> {
    mats: Option<Res<'w, GuideMaterials>>,
    materials: ResMut<'w, Assets<StandardMaterial>>,
    marker: Single<'w, 's, MarkerParts, With<NextCheckpointMarker>>,
    chevrons: Query<
        'w,
        's,
        (&'static MarkerChevron, &'static mut Transform),
        Without<NextCheckpointMarker>,
    >,
}

/// Put the 3D marker on this player's next checkpoint, notice when their car misses one, and show
/// or clear the message.
fn follow_own_car(
    time: Res<Time>,
    track: Option<Single<&TrackId>>,
    own_car: Query<OwnCar, With<InputMarker<RacingInput>>>,
    mut guide: ResMut<CheckpointGuide>,
    mut marker_ui: GuideMarker,
    mut message: Single<&mut Text, With<MissedCheckpointText>>,
) {
    let (mut marker_transform, mut marker_visibility) = marker_ui.marker.into_inner();
    let racing = track
        .map(|id| id.track())
        .zip(own_car.single().ok())
        .filter(|(_, (_, _, progress))| progress.place.is_none());
    let Some((track, (car, state, progress))) = racing else {
        marker_visibility.set_if_neq(Visibility::Hidden);
        guide.missed = false;
        if !message.0.is_empty() {
            message.0.clear();
        }
        return;
    };

    let count = track.checkpoints().len();
    let next = progress.next_checkpoint;
    if guide.next != Some(next) {
        guide.next = Some(next);
        guide.missed = false;
    }
    let inside = track.checkpoint_at(state.position);
    if inside != guide.inside {
        guide.inside = inside;
        if let Some(entered) = inside
            && out_of_order(entered, next, count)
            && !guide.missed
        {
            debug!(
                "{} ({:?}) missed checkpoint {next}: went through checkpoint {entered} instead",
                car.name, car.owner
            );
            guide.missed = true;
        }
    }

    let checkpoint = track.checkpoints()[next];
    marker_transform.translation = to_world(checkpoint.center(), MARKER_Y);
    marker_transform.rotation = car_rotation(checkpoint.heading());
    marker_visibility.set_if_neq(Visibility::Inherited);
    let pulse = (time.elapsed_secs() * PULSE_PER_SECOND * TAU).sin() * 0.5 + 0.5;
    let alpha = MARKER_ALPHA.0 + (MARKER_ALPHA.1 - MARKER_ALPHA.0) * pulse;
    if let Some(mats) = marker_ui.mats
        && let Some(mut mat) = marker_ui.materials.get_mut(&mats.marker)
    {
        mat.base_color = player_color(car.color).with_alpha(alpha);
    }

    // Spread evenly across the road along local Z (which maps from 2D perpendicular).
    let spacing = 2.0 * track.layout().road_half_width / MARKER_CHEVRONS as f32 * WORLD_SCALE;
    for (MarkerChevron(index), mut transform) in &mut marker_ui.chevrons {
        let from_middle = *index as f32 - (MARKER_CHEVRONS - 1) as f32 / 2.0;
        transform.translation = Vec3::new(0.0, 0.0, from_middle * spacing);
    }

    let shown = if guide.missed { MESSAGE } else { "" };
    if message.0 != shown {
        message.0 = shown.into();
    }
}

/// While this player's car has missed a checkpoint, point the 3D arrow from where the car is drawn
/// to the checkpoint it needs.
fn point_arrow(
    guide: Res<CheckpointGuide>,
    track: Option<Single<&TrackId>>,
    own_car: Query<(&Car, &RaceProgress, &Transform), With<InputMarker<RacingInput>>>,
    guide_mats: Option<Res<GuideMaterials>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    arrow: Single<MarkerParts, ArrowFilter>,
) {
    let (mut transform, mut visibility) = arrow.into_inner();
    let shown = track
        .map(|id| id.track())
        .zip(own_car.single().ok())
        .filter(|_| guide.missed);
    let Some((track, (car, progress, car_transform))) = shown else {
        visibility.set_if_neq(Visibility::Hidden);
        return;
    };
    let from = from_world(car_transform.translation);
    let to = track.checkpoints()[progress.next_checkpoint].center();
    let direction = (to - from).normalize_or(Vec2::X);
    transform.translation = to_world(from + direction * ARROW_DISTANCE, ARROW_Y);
    transform.rotation = car_rotation(direction.to_angle());
    if let Some(mats) = guide_mats
        && let Some(mut mat) = materials.get_mut(&mats.arrow)
    {
        mat.base_color = player_color(car.color);
    }
    visibility.set_if_neq(Visibility::Inherited);
}

#[cfg(test)]
mod tests {
    use bevy::ecs::system::RunSystemOnce;
    use bevy::prelude::*;
    use lightyear::prelude::PeerId;
    use lightyear::prelude::input::native::InputMarker;

    use super::{
        ARROW_DISTANCE, CheckpointGuide, MARKER_CHEVRONS, MESSAGE, MarkerChevron,
        MissedCheckpointArrow, MissedCheckpointText, NextCheckpointMarker, follow_own_car,
        out_of_order, point_arrow,
    };
    use crate::minigames::racing::RacingInput;
    use crate::minigames::racing::car::{Car, CarState};
    use crate::minigames::racing::progress::RaceProgress;
    use crate::minigames::racing::track::{Track, TrackId};
    use crate::minigames::racing::visuals::{WORLD_SCALE, from_world, to_world};

    const TRACK: TrackId = TrackId::FigureEight;

    fn track() -> &'static Track {
        TRACK.track()
    }

    fn race(progress: RaceProgress, position: Vec2) -> (World, Entity) {
        let mut world = World::new();
        world.insert_resource(Time::<()>::default());
        world.init_resource::<Assets<StandardMaterial>>();
        world.init_resource::<CheckpointGuide>();
        world.spawn(TRACK);
        let car = world
            .spawn((
                Car {
                    owner: PeerId::Netcode(1),
                    name: "Ada".into(),
                    color: 0,
                },
                CarState::parked(position, 0.0),
                progress,
                InputMarker::<RacingInput>::default(),
                Transform::from_translation(to_world(position, 0.0)),
            ))
            .id();
        world.spawn((
            NextCheckpointMarker,
            Transform::default(),
            Visibility::Hidden,
        ));
        for index in 0..MARKER_CHEVRONS {
            world.spawn((MarkerChevron(index), Transform::default()));
        }
        world.spawn((MissedCheckpointText, Text::new("")));
        world.spawn((
            MissedCheckpointArrow,
            Transform::default(),
            Visibility::Hidden,
        ));
        (world, car)
    }

    fn follow(world: &mut World) {
        world.run_system_once(follow_own_car).unwrap();
    }

    fn marker(world: &mut World) -> (Transform, Visibility) {
        let (transform, visibility) = world
            .query_filtered::<(&Transform, &Visibility), With<NextCheckpointMarker>>()
            .single(world)
            .unwrap();
        (*transform, *visibility)
    }

    fn message(world: &mut World) -> String {
        world
            .query_filtered::<&Text, With<MissedCheckpointText>>()
            .single(world)
            .unwrap()
            .0
            .clone()
    }

    fn move_car(world: &mut World, car: Entity, position: Vec2) {
        *world.get_mut::<CarState>(car).unwrap() = CarState::parked(position, 0.0);
        world.get_mut::<Transform>(car).unwrap().translation = to_world(position, 0.0);
    }

    #[test]
    fn the_marker_lies_across_the_road_at_the_next_checkpoint() {
        let (mut world, _) = race(RaceProgress::on_grid(), track().grid_position(0));
        follow(&mut world);

        let next = track().checkpoints()[1];
        let (transform, visibility) = marker(&mut world);
        assert_eq!(visibility, Visibility::Inherited);
        assert!(from_world(transform.translation).distance(next.center()) < 1e-3);
        // The chevrons point along +X before turning.
        let pointing = from_world(transform.rotation * Vec3::X);
        assert!(pointing.angle_to(Vec2::from_angle(next.heading())).abs() < 1e-3);
        // Spread across the road along local Z, the middle one in the middle.
        let spacing = 2.0 * track().layout().road_half_width / MARKER_CHEVRONS as f32 * WORLD_SCALE;
        let mut across: Vec<f32> = world
            .query_filtered::<&Transform, With<MarkerChevron>>()
            .iter(&world)
            .map(|transform| transform.translation.z)
            .collect();
        across.sort_by(f32::total_cmp);
        assert!((across[0] + spacing).abs() < 1e-5);
        assert!(across[1].abs() < 1e-5);
        assert!((across[2] - spacing).abs() < 1e-5);
        assert_eq!(message(&mut world), "");
    }

    #[test]
    fn crossing_the_line_off_the_grid_isnt_a_miss() {
        let (mut world, car) = race(RaceProgress::on_grid(), track().grid_position(0));
        follow(&mut world);
        move_car(&mut world, car, track().checkpoints()[0].center());
        follow(&mut world);
        assert!(!world.resource::<CheckpointGuide>().missed);
        assert_eq!(message(&mut world), "");
    }

    #[test]
    fn a_missed_checkpoint_is_shown_until_the_car_reaches_it() {
        let (mut world, car) = race(RaceProgress::on_grid(), track().grid_position(0));
        follow(&mut world);

        // Needs checkpoint 1, but went through 3.
        move_car(&mut world, car, track().checkpoints()[3].center());
        follow(&mut world);
        assert!(world.resource::<CheckpointGuide>().missed);
        assert_eq!(message(&mut world), MESSAGE);

        // Still missed after leaving it.
        move_car(&mut world, car, Vec2::new(150.0, 0.0));
        follow(&mut world);
        assert_eq!(message(&mut world), MESSAGE);

        // The host counts checkpoint 1: back on course.
        world.get_mut::<RaceProgress>(car).unwrap().next_checkpoint = 2;
        follow(&mut world);
        assert!(!world.resource::<CheckpointGuide>().missed);
        assert_eq!(message(&mut world), "");
    }

    #[test]
    fn nothing_shows_once_the_car_has_finished() {
        let finished = RaceProgress {
            place: Some(1),
            ..RaceProgress::on_grid()
        };
        let (mut world, _) = race(finished, track().checkpoints()[3].center());
        follow(&mut world);
        assert_eq!(marker(&mut world).1, Visibility::Hidden);
        assert_eq!(message(&mut world), "");
    }

    #[test]
    fn nothing_shows_for_a_spectator() {
        let (mut world, car) = race(RaceProgress::on_grid(), track().grid_position(0));
        world.entity_mut(car).remove::<InputMarker<RacingInput>>();
        follow(&mut world);
        assert_eq!(marker(&mut world).1, Visibility::Hidden);
    }

    #[test]
    fn the_arrow_points_from_the_car_to_the_checkpoint_it_needs_only_after_a_miss() {
        let from = Vec2::new(150.0, 0.0);
        let (mut world, _) = race(RaceProgress::on_grid(), from);
        let arrow = |world: &mut World| {
            world.run_system_once(point_arrow).unwrap();
            let (transform, visibility) = world
                .query_filtered::<(&Transform, &Visibility), With<MissedCheckpointArrow>>()
                .single(world)
                .unwrap();
            (*transform, *visibility)
        };
        assert_eq!(arrow(&mut world).1, Visibility::Hidden);

        world.resource_mut::<CheckpointGuide>().missed = true;
        let (transform, visibility) = arrow(&mut world);
        assert_eq!(visibility, Visibility::Inherited);
        let towards = (track().checkpoints()[1].center() - from).normalize();
        let expected = from + towards * ARROW_DISTANCE;
        assert!(from_world(transform.translation).distance(expected) < 1e-3);
    }

    #[test]
    fn the_checkpoint_needed_is_in_order() {
        assert!(!out_of_order(3, 3, 7));
    }

    #[test]
    fn the_one_just_reached_is_in_order() {
        assert!(!out_of_order(2, 3, 7));
        // At the start the car needs checkpoint 1, and crosses the line (0) first.
        assert!(!out_of_order(0, 1, 7));
        // Needing the line again, it may still be in the last checkpoint.
        assert!(!out_of_order(6, 0, 7));
    }

    #[test]
    fn skipping_ahead_or_going_back_is_out_of_order() {
        assert!(out_of_order(4, 2, 7));
        assert!(out_of_order(1, 3, 7));
        assert!(out_of_order(0, 2, 7));
    }

    #[test]
    fn chevron_bars_meet_at_positive_x_tip() {
        let mut world = World::new();
        let parent = world.spawn_empty().id();
        let bar = Handle::default();
        let mat = Handle::default();
        super::spawn_chevron_bars(parent, &bar, &mat, &mut world.commands());
        world.flush();

        let half_len = 0.21;
        let transforms: Vec<Transform> = world
            .query_filtered::<&Transform, With<ChildOf>>()
            .iter(&world)
            .copied()
            .collect();
        assert_eq!(transforms.len(), 2);

        let tip_gap = (transforms[0].transform_point(Vec3::X * half_len)
            - transforms[1].transform_point(Vec3::X * half_len))
        .length();
        let tail_gap = (transforms[0].transform_point(Vec3::NEG_X * half_len)
            - transforms[1].transform_point(Vec3::NEG_X * half_len))
        .length();
        assert!(
            tip_gap < tail_gap,
            "chevron bars should converge at +X tip (tip_gap={tip_gap}, tail_gap={tail_gap})"
        );
    }
}
