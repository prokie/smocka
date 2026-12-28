//! Those who are out, sitting on a cushion that floats beside the ring, and the cushions they
//! throw: each marks where it's about to land with a circle that fills up as it flies. The mark a
//! thrower aims with is only on their own screen, and its disc grows until they can throw again.

use bevy::ecs::system::SystemParam;
use bevy::light::NotShadowCaster;
use bevy::prelude::*;
use lightyear::prelude::input::native::InputMarker;
use lightyear::prelude::{
    DisableReplicateHierarchy, Interpolated, InterpolationTimeline, LocalTimeline, NetworkTimeline,
    Tick,
};

use super::{SumoWrestlerAssets, WORLD_SCALE, flat_on_floor, spawn_wrestler_meshes, to_world};
use crate::PHASE;
use crate::config::{CUSHION_FLIGHT, CUSHION_REACH, CUSHION_RELOAD};
use crate::cushions::{Cushion, CushionAim, CushionThrower, seat_position};
use crate::sumo_input::SumoInput;
use crate::wrestler::SumoWrestler;
use smocka_shared::minigames::countdown::countdown_ticks;
use smocka_shared::minigames::impact::unfrozen;
use smocka_shared::minigames::lighting::brighter;
use smocka_shared::minigames::smoothing::{Smoothed, remember_previous_tick, smoothed};
use smocka_shared::players::player_color;

/// How big those beside the ring are next to those in it.
const SITTER_SCALE: f32 = 0.85;
/// The top of the cushion a thrower sits on, and how far it floats up and down (metres).
const SEAT_HEIGHT: f32 = 0.10;
const SEAT_BOB: f32 = 0.06;
/// How far a sitting wrestler sinks onto the cushion, and how far their legs go forward.
const SITTING_DOWN: f32 = 0.20;
const LEGS_FORWARD: f32 = 0.34;
/// How long throwing lifts a thrower off their cushion, in seconds, and how high (metres).
const HOP_SECONDS: f32 = 0.32;
const HOP_HEIGHT: f32 = 0.35;

/// The size of a cushion, and how big the one a thrower sits on is next to it (metres).
const CUSHION_SIZE: Vec3 = Vec3::new(0.86, 0.17, 0.86);
const SEAT_SCALE: f32 = 1.45;
/// Where a cushion leaves its thrower's hands, how high it flies over the straight way to where it
/// lands (metres), and how often it turns around on the way.
const THROWN_FROM: f32 = 1.0;
const ARC_HEIGHT: f32 = 3.4;
const TURNS: f32 = 1.5;
/// How long a cushion lies there before it's gone, in seconds.
const LIES_FOR: f32 = 0.55;
const BUTTON_COLOR: Color = Color::srgb(0.96, 0.90, 0.74);

/// How far from where it lands a cushion shoves, in metres.
const REACH: f32 = CUSHION_REACH * WORLD_SCALE;
const RING_WIDTH: f32 = 0.09;
/// How bright marks are, as a multiple of their player's colour.
const MARK_GLOW: f32 = 2.6;
/// How strong the ring and the disc of a landing cushion are.
const LANDING_STRENGTH: (f32, f32) = (0.9, 0.32);
/// How strong a thrower's own ring is while they reach for a cushion, and once they have one.
const AIM_STRENGTH: (f32, f32) = (0.35, 0.95);
/// How big the disc in it is then, next to the ring.
const AIM_DISC: f32 = 0.35;
/// Heights over the ring, over its lines and the wrestlers' shadows.
const LANDING_HEIGHT: f32 = 0.030;
const AIM_HEIGHT: f32 = 0.036;

/// Local only: a cushion has just left its thrower's hands.
#[derive(Event, Debug, Clone, Copy)]
pub(crate) struct CushionThrown;

/// Local only: a cushion has just landed.
#[derive(Event, Debug, Clone, Copy)]
pub(crate) struct CushionLanded {
    /// Where, in the 3D scene.
    pub(crate) position: Vec3,
    pub(crate) color: Color,
}

/// Draws the throwers, their cushions, and this player's own mark.
pub(super) struct CushionVisualsPlugin;

impl Plugin for CushionVisualsPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(OnEnter(PHASE), load_cushion_assets);
        app.add_systems(OnExit(PHASE), |mut commands: Commands| {
            commands.remove_resource::<CushionAssets>();
        });
        app.add_systems(
            FixedFirst,
            remember_previous_tick::<CushionAim>.run_if(in_state(PHASE)),
        );
        app.add_systems(
            Update,
            (
                seat_sitters,
                attach_own_mark,
                attach_cushions,
                (animate_sitters, draw_own_mark, draw_cushions).run_if(unfrozen),
            )
                .chain()
                .run_if(in_state(PHASE))
                .run_if(resource_exists::<CushionAssets>),
        );
    }
}

/// What all cushions and marks are made of, but for their colours.
#[derive(Resource)]
struct CushionAssets {
    slab: Handle<Mesh>,
    stuffing: Handle<Mesh>,
    button: Handle<Mesh>,
    button_material: Handle<StandardMaterial>,
    ring: Handle<Mesh>,
    disc: Handle<Mesh>,
}

fn load_cushion_assets(
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut commands: Commands,
) {
    commands.insert_resource(CushionAssets {
        slab: meshes.add(Cuboid::from_size(CUSHION_SIZE * Vec3::new(1.0, 0.62, 1.0))),
        stuffing: meshes.add(Sphere::new(0.5).mesh().uv(20, 12)),
        button: meshes.add(Sphere::new(0.055).mesh().uv(10, 8)),
        button_material: materials.add(StandardMaterial {
            base_color: BUTTON_COLOR,
            perceptual_roughness: 0.6,
            ..default()
        }),
        ring: meshes.add(
            Annulus::new(REACH - RING_WIDTH, REACH)
                .mesh()
                .resolution(64),
        ),
        disc: meshes.add(Circle::new(REACH).mesh().resolution(64)),
    });
}

/// The moment each frame shows, in ticks: as wrestlers are drawn, so cushions hit them on time.
#[derive(SystemParam)]
struct ViewClock<'w, 's> {
    timeline: Res<'w, LocalTimeline>,
    fixed: Res<'w, Time<Fixed>>,
    interpolation: Option<Res<'w, InterpolationTimeline>>,
    watched: Query<'w, 's, (), (With<SumoWrestler>, With<Interpolated>)>,
}

impl ViewClock<'_, '_> {
    /// How many seconds after tick `tick` the moment is. Negative before it.
    fn since(&self, tick: Tick) -> f32 {
        // Those who only watch see the wrestlers as they were a moment ago.
        let past = self
            .interpolation
            .as_deref()
            .filter(|interpolation| !self.watched.is_empty() && interpolation.is_synced())
            .map(|interpolation| interpolation.now());
        let (now, overstep) = match past {
            Some(past) => (past.tick(), past.overstep().to_f32()),
            None => (self.timeline.tick() - 1, self.fixed.overstep_fraction()),
        };
        ((now - tick) as f32 + overstep) * self.fixed.timestep().as_secs_f32()
    }
}

/// A material for marks: it glows in `color` whatever the light.
fn mark_material(color: Color, alpha: f32) -> StandardMaterial {
    StandardMaterial {
        base_color: brighter(color.with_alpha(alpha), MARK_GLOW),
        unlit: true,
        alpha_mode: AlphaMode::Blend,
        ..default()
    }
}

fn fade(materials: &mut Assets<StandardMaterial>, material: &Handle<StandardMaterial>, alpha: f32) {
    if let Some(mut material) = materials.get_mut(material) {
        material.base_color.set_alpha(alpha);
    }
}

/// A square cushion in `color`, plump in the middle, with a button on each side.
fn spawn_cushion_meshes(
    commands: &mut Commands,
    materials: &mut Assets<StandardMaterial>,
    assets: &CushionAssets,
    color: Color,
) -> Entity {
    let cloth = materials.add(StandardMaterial {
        base_color: color,
        perceptual_roughness: 0.82,
        ..default()
    });
    let cushion = commands
        .spawn((
            Mesh3d(assets.slab.clone()),
            MeshMaterial3d(cloth.clone()),
            Transform::default(),
            Visibility::default(),
            DisableReplicateHierarchy,
        ))
        .id();
    commands.spawn((
        Mesh3d(assets.stuffing.clone()),
        MeshMaterial3d(cloth),
        Transform::from_scale(CUSHION_SIZE * Vec3::new(1.08, 1.35, 1.08)),
        ChildOf(cushion),
        DisableReplicateHierarchy,
    ));
    for side in [-1.0, 1.0] {
        commands.spawn((
            Mesh3d(assets.button.clone()),
            MeshMaterial3d(assets.button_material.clone()),
            Transform::from_xyz(0.0, side * CUSHION_SIZE.y * 0.66, 0.0)
                .with_scale(Vec3::new(1.0, 0.45, 1.0)),
            ChildOf(cushion),
            DisableReplicateHierarchy,
        ));
    }
    cushion
}

/// On a [`CushionThrower`] that has its figure.
#[derive(Component)]
pub(super) struct Sitter {
    figure: Entity,
    /// Seconds since they last threw.
    thrown: f32,
}

/// Sit every new thrower down on their cushion, facing the ring.
fn seat_sitters(
    throwers: Query<(Entity, &CushionThrower), Without<Sitter>>,
    wrestlers: Option<Res<SumoWrestlerAssets>>,
    cushions: Res<CushionAssets>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut commands: Commands,
) {
    let Some(wrestlers) = wrestlers else {
        return;
    };
    for (entity, thrower) in &throwers {
        let color = player_color(thrower.color);
        let rig = spawn_wrestler_meshes(&mut commands, &mut materials, &wrestlers, color, true);
        for (leg, side) in [(rig.left_leg, -1.0), (rig.right_leg, 1.0)] {
            commands.entity(leg).insert(
                Transform::from_xyz(LEGS_FORWARD, SITTING_DOWN + 0.10, side * 0.26)
                    .with_rotation(Quat::from_rotation_z(0.9)),
            );
        }
        commands.entity(rig.pivot).insert(sitting(0.0));
        let seat = spawn_cushion_meshes(&mut commands, &mut materials, &cushions, color);
        commands.entity(seat).insert(
            Transform::from_xyz(0.0, SEAT_HEIGHT - CUSHION_SIZE.y * SEAT_SCALE * 0.5, 0.0)
                .with_scale(Vec3::splat(SEAT_SCALE)),
        );
        let at = to_world(seat_position(thrower.seat), 0.0);
        commands
            .entity(entity)
            .insert((
                Sitter {
                    figure: rig.pivot,
                    thrown: HOP_SECONDS,
                },
                // Wrestlers look along +X.
                Transform::from_translation(at)
                    .with_rotation(Quat::from_rotation_y((at.z).atan2(-at.x))),
                Visibility::default(),
            ))
            .add_children(&[rig.pivot, seat]);
    }
}

/// How a sitting figure is placed, `hop` metres over the cushion.
fn sitting(hop: f32) -> Transform {
    Transform::from_xyz(0.0, SEAT_HEIGHT - SITTING_DOWN * SITTER_SCALE + hop, 0.0)
        .with_scale(Vec3::splat(SITTER_SCALE))
}

/// Float the seats up and down, and have throwers hop as they throw.
fn animate_sitters(
    time: Res<Time>,
    mut sitters: Query<(&CushionThrower, &mut Sitter, &mut Transform)>,
    mut figures: Query<&mut Transform, Without<Sitter>>,
) {
    for (thrower, mut sitter, mut transform) in &mut sitters {
        let phase = time.elapsed_secs() * 1.8 + f32::from(thrower.seat) * 1.3;
        transform.translation.y = phase.sin() * SEAT_BOB;
        if sitter.thrown >= HOP_SECONDS {
            continue;
        }
        sitter.thrown = (sitter.thrown + time.delta_secs()).min(HOP_SECONDS);
        let hop = (sitter.thrown / HOP_SECONDS * std::f32::consts::PI).sin();
        if let Ok(mut figure) = figures.get_mut(sitter.figure) {
            *figure = sitting(hop * HOP_HEIGHT);
        }
    }
}

/// Where this player aims. Only on their own screen.
#[derive(Component)]
struct OwnMark {
    thrower: Entity,
    disc: Entity,
    material: Handle<StandardMaterial>,
}

/// On this player's own [`CushionThrower`] once it has its [`OwnMark`].
#[derive(Component)]
struct Marked;

type OwnUnmarked = (With<InputMarker<SumoInput>>, Without<Marked>);

fn attach_own_mark(
    own: Query<(Entity, &CushionThrower), OwnUnmarked>,
    assets: Res<CushionAssets>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut commands: Commands,
) {
    for (entity, thrower) in &own {
        let color = player_color(thrower.color);
        let material = materials.add(mark_material(color, AIM_STRENGTH.0));
        let disc = commands
            .spawn((
                Mesh3d(assets.disc.clone()),
                MeshMaterial3d(material.clone()),
                NotShadowCaster,
                Transform::from_scale(Vec3::ZERO),
            ))
            .id();
        commands
            .spawn((
                OwnMark {
                    thrower: entity,
                    disc,
                    material: material.clone(),
                },
                Mesh3d(assets.ring.clone()),
                MeshMaterial3d(material),
                NotShadowCaster,
                Transform::from_rotation(flat_on_floor()),
                DespawnOnExit(PHASE),
            ))
            .add_child(disc);
        commands.entity(entity).insert(Marked);
    }
}

/// How close a thrower is to having another cushion on `tick`, from 0 to 1, if that takes `reload`
/// ticks.
fn ready_share(aim: CushionAim, tick: Tick, reload: u32) -> f32 {
    let left = (aim.ready_at - tick) as f32 / reload.max(1) as f32;
    (1.0 - left).clamp(0.0, 1.0)
}

/// Keep this player's mark where they aim, and take it away with their seat.
fn draw_own_mark(
    timeline: Res<LocalTimeline>,
    fixed: Res<Time<Fixed>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut throwers: Query<Smoothed<CushionAim>, With<CushionThrower>>,
    marks: Query<(Entity, &OwnMark)>,
    mut parts: Query<&mut Transform, Without<CushionThrower>>,
    mut commands: Commands,
) {
    let tick = timeline.tick();
    let reload = countdown_ticks(CUSHION_RELOAD, fixed.timestep());
    for (entity, mark) in &marks {
        let Ok((current, previous, _)) = throwers.get_mut(mark.thrower) else {
            commands.entity(entity).despawn();
            continue;
        };
        let aim = smoothed(current, previous, fixed.overstep_fraction());
        if let Ok(mut transform) = parts.get_mut(entity) {
            transform.translation = to_world(aim.mark, AIM_HEIGHT);
        }
        if let Ok(mut disc) = parts.get_mut(mark.disc) {
            let share = (ready_share(aim, tick, reload) * AIM_DISC).max(0.001);
            disc.scale = Vec3::new(share, share, 1.0);
        }
        let (reaching, ready) = AIM_STRENGTH;
        let strength = if aim.is_ready(tick) { ready } else { reaching };
        fade(&mut materials, &mark.material, strength);
    }
}

/// The parts of a [`Cushion`] on screen, and what has been shown of it.
#[derive(Component)]
struct CushionVisual {
    body: Entity,
    ring: Entity,
    disc: Entity,
    ring_material: Handle<StandardMaterial>,
    disc_material: Handle<StandardMaterial>,
    landed: bool,
}

/// Give each new cushion its body, and the circle where it's about to land.
fn attach_cushions(
    clock: ViewClock,
    cushions: Query<(Entity, &Cushion), Without<CushionVisual>>,
    assets: Res<CushionAssets>,
    mut sitters: Query<(&CushionThrower, &mut Sitter)>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut commands: Commands,
) {
    for (entity, cushion) in &cushions {
        let color = player_color(cushion.color);
        let body = spawn_cushion_meshes(&mut commands, &mut materials, &assets, color);
        let ring_material = materials.add(mark_material(color, LANDING_STRENGTH.0));
        let disc_material = materials.add(mark_material(color, LANDING_STRENGTH.1));
        let on_target = Transform::from_translation(to_world(cushion.target, LANDING_HEIGHT))
            .with_rotation(flat_on_floor());
        let mut mark = |mesh: &Handle<Mesh>, material: &Handle<StandardMaterial>| {
            commands
                .spawn((
                    Mesh3d(mesh.clone()),
                    MeshMaterial3d(material.clone()),
                    NotShadowCaster,
                    on_target,
                    DisableReplicateHierarchy,
                ))
                .id()
        };
        let ring = mark(&assets.ring, &ring_material);
        let disc = mark(&assets.disc, &disc_material);
        commands.entity(body).insert(flying(cushion, 0.0));
        // One that landed before this player got here has nothing left to show.
        let landed = clock.since(cushion.lands_at) >= 0.0;
        commands
            .entity(entity)
            .insert((
                CushionVisual {
                    body,
                    ring,
                    disc,
                    ring_material,
                    disc_material,
                    landed,
                },
                Transform::default(),
                Visibility::default(),
            ))
            .add_children(&[body, ring, disc]);
        if landed {
            continue;
        }
        commands.trigger(CushionThrown);
        let thrower = sitters
            .iter_mut()
            .find(|(thrower, _)| thrower.owner == cushion.thrown_by);
        if let Some((_, mut sitter)) = thrower {
            sitter.thrown = 0.0;
        }
    }
}

/// Where `cushion` is `progress` of the way from its thrower (0) to where it lands (1).
fn flying(cushion: &Cushion, progress: f32) -> Transform {
    let from = to_world(seat_position(cushion.seat), THROWN_FROM);
    let to = to_world(cushion.target, CUSHION_SIZE.y * 0.5);
    let arc = 4.0 * progress * (1.0 - progress) * ARC_HEIGHT;
    let turned = progress * TURNS * std::f32::consts::TAU;
    // It lands flat, however it wobbles on the way.
    let tilt = (progress * std::f32::consts::PI).sin() * 0.7;
    Transform::from_translation(from.lerp(to, progress) + Vec3::Y * arc)
        .with_rotation(Quat::from_rotation_y(turned) * Quat::from_rotation_z(tilt))
}

/// Fly the cushions, fill up the circles where they land, and squash them there.
fn draw_cushions(
    clock: ViewClock,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut cushions: Query<(&Cushion, &mut CushionVisual)>,
    mut parts: Query<&mut Transform, Without<CushionVisual>>,
    mut commands: Commands,
) {
    for (cushion, mut visual) in &mut cushions {
        let since = clock.since(cushion.lands_at);
        let progress = (1.0 + since / CUSHION_FLIGHT.as_secs_f32()).clamp(0.0, 1.0);
        let left = 1.0 - (since / LIES_FOR).clamp(0.0, 1.0);
        if let Ok(mut body) = parts.get_mut(visual.body) {
            *body = flying(cushion, progress);
            if since >= 0.0 {
                // It flattens as it hits, puffs up again, and then shrinks away.
                let squash = 1.0 - 0.55 * (-since * 14.0).exp();
                let size = left.sqrt().max(0.001);
                body.scale = Vec3::new(size * (2.0 - squash), size * squash, size * (2.0 - squash));
            }
        }
        if let Ok(mut disc) = parts.get_mut(visual.disc) {
            disc.scale = Vec3::splat(progress.max(0.001));
        }
        // What marks where it landed fades fast.
        let fading = 1.0 - (since / 0.25).clamp(0.0, 1.0);
        fade(
            &mut materials,
            &visual.ring_material,
            LANDING_STRENGTH.0 * fading,
        );
        fade(
            &mut materials,
            &visual.disc_material,
            LANDING_STRENGTH.1 * fading,
        );
        if let Ok(mut ring) = parts.get_mut(visual.ring) {
            ring.scale = Vec3::splat(1.0 + 0.25 * (1.0 - fading));
        }
        if since >= 0.0 && !visual.landed {
            visual.landed = true;
            commands.trigger(CushionLanded {
                position: to_world(cushion.target, 0.0),
                color: player_color(cushion.color),
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use bevy::prelude::*;
    use lightyear::prelude::{PeerId, Tick};

    use super::{flying, ready_share};
    use crate::cushions::{Cushion, CushionAim, SEATS, seat_position};
    use crate::visuals::{VIEW_ASPECT, WRESTLER_TOP_HEIGHT, camera_at_rest, to_world, view_angle};

    #[test]
    fn a_cushion_flies_from_its_seat_and_lands_flat_on_its_mark() {
        let cushion = Cushion {
            thrown_by: PeerId::Netcode(1),
            color: 0,
            seat: 2,
            target: Vec2::new(40.0, -25.0),
            lands_at: Tick(0),
        };
        let [start, middle, end] = [0.0, 0.5, 1.0].map(|progress| flying(&cushion, progress));
        assert_eq!(start.translation.xz(), to_world(seat_position(2), 0.0).xz());
        assert!(middle.translation.y > start.translation.y.max(end.translation.y) + 1.0);
        assert!(
            end.translation
                .xz()
                .distance(to_world(cushion.target, 0.0).xz())
                < 1e-4
        );
        assert!((end.rotation * Vec3::Y).distance(Vec3::Y) < 1e-3);
    }

    #[test]
    fn the_disc_grows_until_theres_another_cushion() {
        let aim = CushionAim {
            mark: Vec2::ZERO,
            ready_at: Tick(400),
        };
        let share = |tick: u32| ready_share(aim, Tick(tick), 400);
        assert!(share(0) <= 0.0);
        assert!((share(200) - 0.5).abs() < 1e-5);
        assert!(share(400) >= 1.0 && share(900) >= 1.0);
    }

    #[test]
    fn every_seat_is_in_view_on_any_screen() {
        let camera = camera_at_rest().to_matrix().inverse();
        for aspect in [1.0, 4.0 / 3.0, VIEW_ASPECT, 21.0 / 9.0] {
            let half_height = (view_angle(aspect) * 0.5).tan();
            for seat in 0..SEATS {
                for height in [-0.2, WRESTLER_TOP_HEIGHT] {
                    let at = camera.transform_point3(to_world(seat_position(seat), height));
                    let (x, y) = (at.x / -at.z, at.y / -at.z);
                    assert!(y.abs() < half_height, "seat {seat} at {aspect}: {y}");
                    assert!(
                        x.abs() < half_height * aspect,
                        "seat {seat} at {aspect}: {x}"
                    );
                }
            }
        }
    }
}
