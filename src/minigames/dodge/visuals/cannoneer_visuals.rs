//! Knocked-out players at their cannons: each stands on top of theirs, and sees a mark on the floor
//! where they aim, with the lane their cannonball would take. The disc in the mark grows as the
//! cannon loads. Nobody else sees it: they only see the cannon turn, until it fires.

use bevy::light::NotShadowCaster;
use bevy::prelude::*;
use lightyear::prelude::input::native::InputMarker;
use lightyear::prelude::{DisableReplicateHierarchy, LocalTimeline, Tick};

use super::hazard_visuals::{CannonVisual, aim_cannons, fade, glowing, marked_lane};
use super::{flat_on_floor, insert_figure, pointing};
use crate::minigames::countdown::countdown_ticks;
use crate::minigames::dodge::PHASE;
use crate::minigames::dodge::cannoneer::{CannonAim, Cannoneer};
use crate::minigames::dodge::config::{BALL_RADIUS, CREW_RELOAD, PLAYER_HEIGHT};
use crate::minigames::dodge::dodge_input::DodgeInput;
use crate::minigames::dodge::dodger::on_floor;
use crate::minigames::dodge::hazards::{Cannonball, cannon_position};
use crate::minigames::impact::unfrozen;
use crate::minigames::lighting::brighter;
use crate::minigames::smoothing::{Smoothed, remember_previous_tick, smoothed};
use crate::players::player_color;

/// How big those on the cannons are next to those on the floor.
const RIDER_SCALE: f32 = 0.8;
/// The top of a cannon over the point it turns around, where its rider stands (metres).
const CANNON_TOP: f32 = 0.55;

/// The ring around the mark, and the disc in it once the cannon is loaded (metres).
const MARK_RING: (f32, f32) = (0.50, 0.62);
const MARK_DISC: f32 = 0.42;
/// How bright the ring is, as a multiple of its player's colour.
const MARK_GLOW: f32 = 3.0;
/// How strong the ring is while the cannon loads and once it's loaded, and the lane then too.
const RING_STRENGTH: (f32, f32) = (0.35, 0.95);
const LANE_STRENGTH: (f32, f32) = (0.05, 0.16);
/// Heights over the floor: the lane under those of cannonballs, the mark over them.
const LANE_HEIGHT: f32 = 0.012;
const MARK_HEIGHT: f32 = 0.024;

/// Draws the cannoneers, and this player's own mark.
pub struct CannoneerVisualsPlugin;

impl Plugin for CannoneerVisualsPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            FixedFirst,
            remember_previous_tick::<CannonAim>.run_if(in_state(PHASE)),
        );
        app.add_systems(
            Update,
            (
                attach_riders,
                turn_riders.after(aim_cannons),
                attach_own_mark,
                draw_own_mark.run_if(unfrozen),
            )
                .chain()
                .run_if(in_state(PHASE)),
        );
    }
}

/// A [`Cannoneer`] that has been given its figure.
#[derive(Component)]
pub(super) struct Rider;

/// Stand every new cannoneer on their cannon.
fn attach_riders(
    mut commands: Commands,
    assets: Res<AssetServer>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    crews: Query<(Entity, &Cannoneer), Without<Rider>>,
) {
    for (entity, crew) in &crews {
        let standing = CANNON_TOP + PLAYER_HEIGHT * 0.5 * RIDER_SCALE;
        let figure = commands
            .spawn((
                Transform::from_xyz(0.0, standing, 0.0).with_scale(Vec3::splat(RIDER_SCALE)),
                Visibility::default(),
                DisableReplicateHierarchy,
            ))
            .id();
        let color = player_color(crew.color);
        insert_figure(
            &mut commands,
            &assets,
            &mut meshes,
            &mut materials,
            figure,
            color,
        );
        commands
            .entity(entity)
            .insert((
                Rider,
                Transform::from_translation(on_floor(cannon_position(crew.cannon))),
                Visibility::default(),
            ))
            .add_child(figure);
    }
}

/// Turn cannoneers along with their cannons.
fn turn_riders(
    cannons: Query<(&CannonVisual, &Transform), Without<Rider>>,
    mut riders: Query<(&Cannoneer, &mut Transform), With<Rider>>,
) {
    for (crew, mut transform) in &mut riders {
        if let Some((_, cannon)) = cannons
            .iter()
            .find(|(cannon, _)| cannon.index == crew.cannon)
        {
            *transform = *cannon;
        }
    }
}

/// Where this player aims their cannon. Only on their own screen.
#[derive(Component)]
struct OwnMark {
    crew: Entity,
    disc: Entity,
    lane: Entity,
    ring_material: Handle<StandardMaterial>,
    lane_material: Handle<StandardMaterial>,
}

/// On this player's own [`Cannoneer`] once it has its [`OwnMark`].
#[derive(Component)]
struct Marked;

type OwnUnmarked = (With<InputMarker<DodgeInput>>, Without<Marked>);

fn attach_own_mark(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    own: Query<(Entity, &Cannoneer), OwnUnmarked>,
) {
    for (crew, cannoneer) in &own {
        let color = player_color(cannoneer.color);
        // See-through from the start, for `fade` to change how much.
        let bright = brighter(color.with_alpha(RING_STRENGTH.0), MARK_GLOW);
        let ring_material = materials.add(glowing(bright));
        let lane_material = materials.add(glowing(color.with_alpha(LANE_STRENGTH.0)));
        let ring = Annulus::new(MARK_RING.0, MARK_RING.1).mesh().resolution(48);
        let disc = commands
            .spawn((
                Mesh3d(meshes.add(Circle::new(MARK_DISC).mesh().resolution(48).build())),
                MeshMaterial3d(ring_material.clone()),
                NotShadowCaster,
                Transform::from_scale(Vec3::ZERO),
            ))
            .id();
        let lane = commands
            .spawn((
                Mesh3d(meshes.add(Rectangle::new(1.0, 2.0 * BALL_RADIUS))),
                MeshMaterial3d(lane_material.clone()),
                NotShadowCaster,
                Transform::from_scale(Vec3::ZERO),
                DespawnOnExit(PHASE),
            ))
            .id();
        commands
            .spawn((
                OwnMark {
                    crew,
                    disc,
                    lane,
                    ring_material: ring_material.clone(),
                    lane_material,
                },
                Mesh3d(meshes.add(ring.build())),
                MeshMaterial3d(ring_material),
                NotShadowCaster,
                Transform::from_rotation(flat_on_floor()),
                DespawnOnExit(PHASE),
            ))
            .add_child(disc);
        commands.entity(crew).insert(Marked);
    }
}

/// `range` blended from while the cannon loads to once it's loaded.
fn strength((loading, loaded): (f32, f32), is_loaded: bool) -> f32 {
    if is_loaded { loaded } else { loading }
}

/// How far loaded the cannon is on `tick`, from 0 to 1, if that takes `reload` ticks.
fn loaded_share(aim: CannonAim, tick: Tick, reload: u32) -> f32 {
    let left = (aim.loaded_at - tick) as f32 / reload.max(1) as f32;
    (1.0 - left).clamp(0.0, 1.0)
}

/// The lane's marks, from where `cannon` aimed along `direction` would send a ball.
fn lane_transform(cannon: u8, direction: f32) -> Transform {
    let shot = Cannonball {
        cannon,
        direction,
        speed: 1.0,
        fires_at: Tick(0),
        fired_by: None,
    };
    let (from, to) = marked_lane(shot);
    let along = pointing(direction);
    let middle = on_floor(cannon_position(cannon)) + along * Vec3::X * (from + to) * 0.5;
    Transform {
        translation: middle + Vec3::Y * LANE_HEIGHT,
        rotation: along * flat_on_floor(),
        // The strip is 1 m long.
        scale: Vec3::new((to - from).max(0.001), 1.0, 1.0),
    }
}

/// Keep this player's mark where they aim, and take it away with their cannon.
fn draw_own_mark(
    timeline: Res<LocalTimeline>,
    fixed: Res<Time<Fixed>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut crews: Query<(&Cannoneer, Smoothed<CannonAim>), Without<OwnMark>>,
    marks: Query<(Entity, &OwnMark)>,
    mut parts: Query<&mut Transform, Without<Cannoneer>>,
    mut commands: Commands,
) {
    let tick = timeline.tick();
    let reload = countdown_ticks(CREW_RELOAD, fixed.timestep());
    for (entity, mark) in &marks {
        let Ok((crew, (current, previous, _))) = crews.get_mut(mark.crew) else {
            commands.entity(mark.lane).despawn();
            commands.entity(entity).despawn();
            continue;
        };
        let aim = smoothed(current, previous, fixed.overstep_fraction());
        if let Ok(mut transform) = parts.get_mut(entity) {
            transform.translation = on_floor(aim.mark) + Vec3::Y * MARK_HEIGHT;
        }
        if let Ok(mut disc) = parts.get_mut(mark.disc) {
            let share = loaded_share(aim, tick, reload);
            disc.scale = Vec3::new(share.max(0.001), share.max(0.001), 1.0);
        }
        if let Ok(mut lane) = parts.get_mut(mark.lane) {
            *lane = lane_transform(crew.cannon, aim.direction_from(crew.cannon));
        }
        let loaded = aim.is_loaded(tick);
        let ring = strength(RING_STRENGTH, loaded);
        fade(&mut materials, &mark.ring_material, ring);
        let lane = strength(LANE_STRENGTH, loaded);
        fade(&mut materials, &mark.lane_material, lane);
    }
}

#[cfg(test)]
mod tests {
    use bevy::prelude::*;
    use lightyear::prelude::Tick;

    use super::{lane_transform, loaded_share};
    use crate::minigames::dodge::cannoneer::CannonAim;
    use crate::minigames::dodge::config::{ARENA_RADIUS, CANNON_COUNT};
    use crate::minigames::dodge::hazards::cannon_position;

    #[test]
    fn the_lane_runs_from_the_rim_through_the_mark() {
        for cannon in 0..CANNON_COUNT {
            let aim = CannonAim {
                mark: Vec2::new(3.0, -4.0),
                loaded_at: Tick(0),
            };
            let lane = lane_transform(cannon, aim.direction_from(cannon));
            let [start, end] = [-0.5, 0.5].map(|end| lane.transform_point(Vec3::X * end).xz());
            let from = cannon_position(cannon);
            assert!(start.distance(from) < end.distance(from), "{cannon}");
            assert!(start.length() < ARENA_RADIUS && end.length() < ARENA_RADIUS);
            let along = (end - start).normalize();
            assert!(along.perp_dot(aim.mark - start).abs() < 1e-3, "{cannon}");
        }
    }

    #[test]
    fn the_disc_grows_until_the_cannon_is_loaded() {
        let aim = CannonAim {
            mark: Vec2::ZERO,
            loaded_at: Tick(400),
        };
        let share = |tick: u32| loaded_share(aim, Tick(tick), 400);
        assert!(share(0) <= 0.0);
        assert!((share(200) - 0.5).abs() < 1e-5);
        assert!(share(400) >= 1.0 && share(900) >= 1.0);
    }
}
