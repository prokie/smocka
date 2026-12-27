//! Draws what there is to dodge, and marks where it's about to hit: laser arms, cannons with their
//! lanes and cannonballs, and bombs with their circles.

use std::f32::consts::FRAC_PI_2;

use bevy::light::{NotShadowCaster, NotShadowReceiver};
use bevy::prelude::*;
use bevy::world_serialization::WorldAssetRoot;
use lightyear::prelude::DisableReplicateHierarchy;

use super::{ViewClock, flat_on_floor, pointing};
use crate::minigames::countdown::StartTick;
use crate::minigames::dodge::PHASE;
use crate::minigames::dodge::cannoneer::{CannonAim, Cannoneer};
use crate::minigames::dodge::config::{
    ARENA_RADIUS, BALL_RADIUS, BLAST_RADIUS, BOMB_RADIUS, CANNON_COUNT, HUB_RADIUS, LASER_ARMS,
    LASER_HEIGHT, LASER_RADIUS,
};
use crate::minigames::dodge::dodger::on_floor;
use crate::minigames::dodge::hazards::{Bomb, Cannonball, Lasers, cannon_position};
use crate::minigames::gltf_models::{MaterialFinish, TeamColorTint, load_glb_scene};
use crate::minigames::impact::unfrozen;
use crate::minigames::lighting::brighter;
use crate::players::player_color;

const CANNON_BARREL_GLB: &str = "minigames/dodge/cannon_barrel.glb";
const CANNON_STAND_GLB: &str = "minigames/dodge/cannon_stand.glb";
const BOMB_GLB: &str = "minigames/dodge/bomb.glb";

const LASER_COLOR: Color = Color::srgb(1.0, 0.08, 0.22);
const LASER_CORE_COLOR: Color = Color::srgb(1.0, 0.86, 0.88);
const LANE_COLOR: Color = Color::srgb(1.0, 0.55, 0.08);
const BLAST_MARK_COLOR: Color = Color::srgb(1.0, 0.22, 0.10);
const CANNON_COLOR: Color = Color::srgb(0.30, 0.32, 0.42);
const BORE_COLOR: Color = Color::srgb(0.05, 0.05, 0.08);
const BALL_COLOR: Color = Color::srgb(0.98, 0.52, 0.16);
const BOMB_COLOR: Color = Color::srgb(0.36, 0.36, 0.46);
const FUSE_COLOR: Color = Color::srgb(1.0, 0.80, 0.30);
/// How much brighter than their colours the beams, the fuses and the edges of the bombs' circles
/// are, to glow.
const LASER_GLOW: f32 = 7.0;
const FUSE_GLOW: f32 = 10.0;
const BLAST_MARK_GLOW: f32 = 5.0;

/// How far inside the rim the marks of a lane stop, so their corners don't stick out over it.
const LANE_INSET: f32 = 0.3;
/// Heights of the marks on the floor, over its lines and under the dodgers' shadows.
const LANE_HEIGHT: f32 = 0.014;
const BLAST_MARK_HEIGHT: f32 = 0.018;
const LASER_GLOW_HEIGHT: f32 = 0.022;

/// How far the end of a cannon's barrel is from where it stands, and how thick the barrel is.
const BARREL_LENGTH: f32 = 1.25;
const BARREL_RADIUS: f32 = 0.52;
/// How far a cannon jumps back as it fires, and how long it takes to come forward again.
const RECOIL: f32 = 0.45;
const RECOIL_TIME: f32 = 0.35;
/// How fast a cannon turns to aim, as the share of the way left after a second.
const AIM_DECAY: f32 = 0.0005;

/// Local only: a cannon fired.
#[derive(Event, Debug, Clone, Copy, PartialEq)]
pub struct CannonFired {
    pub muzzle: Vec3,
}

/// Local only: a cannonball broke against the hub.
#[derive(Event, Debug, Clone, Copy, PartialEq)]
pub struct BallBurst {
    pub position: Vec3,
}

/// Local only: a bomb went off.
#[derive(Event, Debug, Clone, Copy, PartialEq)]
pub struct BombExploded {
    pub position: Vec3,
}

/// Local only: a new laser arm began to burn.
#[derive(Event, Debug, Clone, Copy, PartialEq)]
pub struct LaserLit;

/// Draws the hazards.
pub struct HazardVisualsPlugin;

impl Plugin for HazardVisualsPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(OnEnter(PHASE), (spawn_cannons, spawn_laser_arms));
        app.add_systems(
            Update,
            (
                draw_lasers.run_if(unfrozen),
                aim_cannons.run_if(unfrozen),
                attach_ball_visuals,
                draw_balls.run_if(unfrozen),
                attach_bomb_visuals,
                draw_bombs.run_if(unfrozen),
            )
                .chain()
                .run_if(in_state(PHASE)),
        );
    }
}

/// A material that glows in `color` whatever the light, see-through if the colour is.
pub(super) fn glowing(color: Color) -> StandardMaterial {
    StandardMaterial {
        base_color: color,
        unlit: true,
        alpha_mode: if color.alpha() < 1.0 {
            AlphaMode::Blend
        } else {
            AlphaMode::Opaque
        },
        ..default()
    }
}

/// Set `material`'s alpha.
pub(super) fn fade(
    materials: &mut Assets<StandardMaterial>,
    material: &Handle<StandardMaterial>,
    alpha: f32,
) {
    if let Some(mut material) = materials.get_mut(material) {
        material.base_color.set_alpha(alpha);
    }
}

/// Laser arm `index`: turned with the arm, and hidden without one.
#[derive(Component)]
struct ArmVisual {
    index: usize,
    /// The beam, thinner while it charges.
    beam: Entity,
    lit: bool,
}

/// Every arm there can be, hidden until it shows up.
fn spawn_laser_arms(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
) {
    let length = ARENA_RADIUS - HUB_RADIUS;
    let middle = HUB_RADIUS + length * 0.5;
    let core = meshes.add(Cylinder::new(LASER_RADIUS * 0.55, length));
    let glow = meshes.add(Cylinder::new(LASER_RADIUS * 1.6, length));
    let floor = meshes.add(Rectangle::new(length, 0.5));
    let core_material = materials.add(glowing(brighter(LASER_CORE_COLOR, LASER_GLOW)));
    let glow_material = materials.add(glowing(brighter(LASER_COLOR.with_alpha(0.75), LASER_GLOW)));
    let floor_material = materials.add(glowing(LASER_COLOR.with_alpha(0.28)));

    for index in 0..LASER_ARMS.len() {
        let beam = commands
            .spawn((
                Transform::from_xyz(middle, LASER_HEIGHT, 0.0)
                    .with_rotation(Quat::from_rotation_z(FRAC_PI_2)),
                Visibility::default(),
                children![
                    (
                        Mesh3d(core.clone()),
                        MeshMaterial3d(core_material.clone()),
                        NotShadowCaster,
                    ),
                    (
                        Mesh3d(glow.clone()),
                        MeshMaterial3d(glow_material.clone()),
                        NotShadowCaster,
                    ),
                ],
            ))
            .id();
        commands
            .spawn((
                ArmVisual {
                    index,
                    beam,
                    lit: false,
                },
                Transform::default(),
                Visibility::Hidden,
                DespawnOnExit(PHASE),
                // The light it throws on the floor shows where to jump.
                children![(
                    Mesh3d(floor.clone()),
                    MeshMaterial3d(floor_material.clone()),
                    NotShadowCaster,
                    Transform::from_xyz(middle, LASER_GLOW_HEIGHT, 0.0)
                        .with_rotation(flat_on_floor()),
                )],
            ))
            .add_child(beam);
    }
}

/// Turn the arms, and show new ones charging: a thin, flickering beam that doesn't hurt yet.
fn draw_lasers(
    clock: ViewClock,
    time: Res<Time>,
    round: Option<Single<(&StartTick, &Lasers)>>,
    mut arms: Query<(&mut ArmVisual, &mut Transform, &mut Visibility)>,
    mut beams: Query<&mut Transform, Without<ArmVisual>>,
    mut commands: Commands,
) {
    let Some(round) = round else {
        return;
    };
    let (start, lasers) = *round;
    let elapsed = clock.since(start.0);
    for (mut visual, mut transform, mut visibility) in &mut arms {
        let Some(arm) = lasers.arm(visual.index, elapsed) else {
            visibility.set_if_neq(Visibility::Hidden);
            continue;
        };
        let burning = arm.charge >= 1.0;
        let flickered_off = !burning && (time.elapsed_secs() * 11.0).fract() > 0.65;
        visibility.set_if_neq(if flickered_off {
            Visibility::Hidden
        } else {
            Visibility::Visible
        });
        transform.rotation = pointing(arm.angle);
        if let Ok(mut beam) = beams.get_mut(visual.beam) {
            let thick = if burning { 1.0 } else { 0.35 };
            beam.scale = Vec3::new(thick, 1.0, thick);
        }
        if burning && !visual.lit {
            visual.lit = true;
            commands.trigger(LaserLit);
        }
    }
}

/// Cannon `index`, turned towards what it aims at.
#[derive(Component)]
pub(super) struct CannonVisual {
    pub(super) index: u8,
    barrel: Entity,
}

/// Every cannon round the rim: Blender models, or cylinders for any that's missing.
fn spawn_cannons(
    mut commands: Commands,
    assets: Res<AssetServer>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
) {
    let barrel_glb = load_glb_scene(&assets, CANNON_BARREL_GLB);
    let stand_glb = load_glb_scene(&assets, CANNON_STAND_GLB);
    let need_iron = barrel_glb.is_none() || stand_glb.is_none();
    let iron = need_iron.then(|| {
        materials.add(StandardMaterial {
            base_color: CANNON_COLOR,
            metallic: 0.72,
            perceptual_roughness: 0.32,
            ..default()
        })
    });
    let barrel_fallback = barrel_glb.is_none().then(|| {
        let mut material = |color: Color| {
            materials.add(StandardMaterial {
                base_color: color,
                perceptual_roughness: 0.55,
                ..default()
            })
        };
        (
            iron.clone().expect("allocated for barrel fallback"),
            material(BALL_COLOR),
            material(BORE_COLOR),
            meshes.add(Sphere::new(BARREL_RADIUS * 1.15)),
            meshes.add(Cylinder::new(BARREL_RADIUS, BARREL_LENGTH)),
            meshes.add(Cylinder::new(BARREL_RADIUS * 1.12, 0.16)),
            meshes.add(Cylinder::new(BARREL_RADIUS * 0.85, 0.17)),
        )
    });
    let stand_fallback = stand_glb.is_none().then(|| {
        (
            meshes.add(Cylinder::new(0.75, 1.2)),
            iron.expect("allocated for stand fallback"),
        )
    });

    for index in 0..CANNON_COUNT {
        let at = cannon_position(index);
        let mut barrel = commands.spawn((Transform::default(), Visibility::default()));
        if let Some(scene) = &barrel_glb {
            barrel.insert((
                WorldAssetRoot(scene.clone()),
                TeamColorTint::NONE.with_finish(MaterialFinish::PolishedMetal),
            ));
        } else if let Some((iron, band, dark, breech, tube, ring, bore)) = &barrel_fallback {
            barrel.insert(children![
                (
                    Mesh3d(tube.clone()),
                    MeshMaterial3d(iron.clone()),
                    Transform::from_xyz(BARREL_LENGTH * 0.5, 0.0, 0.0)
                        .with_rotation(Quat::from_rotation_z(FRAC_PI_2)),
                ),
                (
                    Mesh3d(ring.clone()),
                    MeshMaterial3d(band.clone()),
                    Transform::from_xyz(BARREL_LENGTH, 0.0, 0.0)
                        .with_rotation(Quat::from_rotation_z(FRAC_PI_2)),
                ),
                (
                    Mesh3d(bore.clone()),
                    MeshMaterial3d(dark.clone()),
                    Transform::from_xyz(BARREL_LENGTH, 0.0, 0.0)
                        .with_rotation(Quat::from_rotation_z(FRAC_PI_2)),
                ),
                (Mesh3d(breech.clone()), MeshMaterial3d(iron.clone())),
            ]);
        }
        let barrel = barrel.id();
        let mut pedestal =
            commands.spawn((Transform::from_xyz(0.0, -1.0, 0.0), Visibility::default()));
        if let Some(scene) = &stand_glb {
            pedestal.insert((
                WorldAssetRoot(scene.clone()),
                TeamColorTint::NONE.with_finish(MaterialFinish::PolishedMetal),
            ));
        } else if let Some((stand, iron)) = &stand_fallback {
            pedestal.insert((Mesh3d(stand.clone()), MeshMaterial3d(iron.clone())));
        }
        let pedestal = pedestal.id();
        commands
            .spawn((
                CannonVisual { index, barrel },
                Transform::from_translation(on_floor(at) + Vec3::Y * 0.5)
                    .with_rotation(pointing((-at).to_angle())),
                Visibility::default(),
                DespawnOnExit(PHASE),
            ))
            .add_children(&[barrel, pedestal]);
    }
}

/// Turn the cannons to where they're about to fire, or where whoever is at them aims, and jump back
/// as they fire.
pub(super) fn aim_cannons(
    clock: ViewClock,
    time: Res<Time>,
    balls: Query<&Cannonball>,
    crews: Query<(&Cannoneer, &CannonAim)>,
    mut cannons: Query<(&CannonVisual, &mut Transform)>,
    mut barrels: Query<&mut Transform, Without<CannonVisual>>,
) {
    let turned = 1.0 - AIM_DECAY.powf(time.delta_secs());
    for (cannon, mut transform) in &mut cannons {
        // The next one it fires, or the one it just did.
        let shot = balls
            .iter()
            .filter(|ball| ball.cannon == cannon.index)
            .map(|ball| (clock.since(ball.fires_at), ball))
            .filter(|(since, _)| *since < RECOIL_TIME)
            .max_by(|(a, _), (b, _)| a.total_cmp(b));
        let aimed_at = || {
            let (crew, aim) = crews.iter().find(|(crew, _)| crew.cannon == cannon.index)?;
            Some(aim.direction_from(crew.cannon))
        };
        let direction = shot.map(|(_, ball)| ball.direction).or_else(aimed_at);
        if let Some(direction) = direction {
            transform.rotation = transform.rotation.slerp(pointing(direction), turned);
        }
        let recoil = shot
            .filter(|(since, _)| *since >= 0.0)
            .map_or(0.0, |(since, _)| {
                RECOIL * (1.0 - since / RECOIL_TIME).powi(2)
            });
        if let Ok(mut barrel) = barrels.get_mut(cannon.barrel) {
            barrel.translation.x = -recoil;
        }
    }
}

/// On a cannonball or bomb once it has its figure and its mark on the floor.
#[derive(Component)]
struct HazardVisual {
    /// The ball or bomb itself.
    body: Entity,
    /// Fills up until it fires or lands.
    filling: Entity,
    mark_material: Handle<StandardMaterial>,
    filling_material: Handle<StandardMaterial>,
    /// How long before it fired or landed this peer first drew it.
    warned: f32,
    /// Whether this peer has seen it fire or land.
    went_off: bool,
    burst: bool,
}

impl HazardVisual {
    /// How far the time from the first warning to it going off has passed, from 0 to 1, `since`
    /// seconds after it goes off.
    fn progress(&self, since: f32) -> f32 {
        (1.0 + since / self.warned).clamp(0.0, 1.0)
    }
}

/// The stretch of `ball`'s lane that's marked, in metres from its cannon.
pub(super) fn marked_lane(ball: Cannonball) -> (f32, f32) {
    let lane = ball.lane();
    let ends = if lane.hits_hub {
        lane.ends
    } else {
        lane.ends - LANE_INSET
    };
    (lane.enters + LANE_INSET, ends)
}

/// Mark each new cannonball's lane on the floor, in the colour of whoever fired it. The entity itself stays at the origin: its parts
/// move.
fn attach_ball_visuals(
    clock: ViewClock,
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    balls: Query<(Entity, &Cannonball), Without<HazardVisual>>,
    crews: Query<&Cannoneer>,
) {
    for (entity, ball) in &balls {
        let fired_by = crews.iter().find(|crew| ball.fired_by == Some(crew.owner));
        let (lane_color, ball_color) = fired_by.map_or((LANE_COLOR, BALL_COLOR), |crew| {
            (player_color(crew.color), player_color(crew.color))
        });
        let (from, to) = marked_lane(*ball);
        let length = to - from;
        let mark_material = materials.add(glowing(lane_color.with_alpha(0.2)));
        let filling_material = materials.add(glowing(lane_color.with_alpha(0.35)));
        let strip = meshes.add(Rectangle::new(1.0, 2.0 * BALL_RADIUS));
        let body = commands
            .spawn((
                Mesh3d(meshes.add(Sphere::new(BALL_RADIUS))),
                MeshMaterial3d(materials.add(StandardMaterial {
                    base_color: ball_color,
                    emissive: LinearRgba::from(ball_color) * 0.35,
                    perceptual_roughness: 0.5,
                    ..default()
                })),
                // It's red hot: the shade of its cannon and the hub would look like a stain.
                NotShadowReceiver,
                Transform::default(),
                Visibility::Hidden,
                DisableReplicateHierarchy,
            ))
            .id();
        // Along the lane from where it comes in over the rim. The strips are 1 m long, stretched
        // to fit.
        let along = pointing(ball.direction);
        let start = on_floor(cannon_position(ball.cannon)) + along * Vec3::X * from;
        let filling = commands
            .spawn((
                Mesh3d(strip.clone()),
                MeshMaterial3d(filling_material.clone()),
                NotShadowCaster,
                Transform::from_rotation(flat_on_floor()).with_scale(Vec3::new(0.0, 1.0, 1.0)),
            ))
            .id();
        let mark = commands
            .spawn((
                Transform::from_translation(start + Vec3::Y * LANE_HEIGHT).with_rotation(along),
                Visibility::default(),
                DisableReplicateHierarchy,
                children![(
                    Mesh3d(strip),
                    MeshMaterial3d(mark_material.clone()),
                    NotShadowCaster,
                    Transform::from_xyz(length * 0.5, 0.0, 0.0)
                        .with_rotation(flat_on_floor())
                        .with_scale(Vec3::new(length, 1.0, 1.0)),
                )],
            ))
            .add_child(filling)
            .id();
        let since = clock.since(ball.fires_at);
        commands
            .entity(entity)
            .insert((
                HazardVisual {
                    body,
                    filling,
                    mark_material,
                    filling_material,
                    warned: (-since).max(0.1),
                    went_off: since >= 0.0,
                    burst: since >= 0.0,
                },
                Transform::default(),
                Visibility::default(),
            ))
            .add_children(&[body, mark]);
    }
}

/// Fill the lanes up as the cannons are about to fire, then fly the cannonballs along them.
fn draw_balls(
    clock: ViewClock,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut balls: Query<(&Cannonball, &mut HazardVisual)>,
    mut parts: Query<(&mut Transform, &mut Visibility), Without<HazardVisual>>,
    mut commands: Commands,
) {
    for (ball, mut visual) in &mut balls {
        let since = clock.since(ball.fires_at);
        let lane = ball.lane();
        let progress = visual.progress(since);
        if let Ok((mut filling, _)) = parts.get_mut(visual.filling) {
            let (from, to) = marked_lane(*ball);
            let filled = (to - from) * progress;
            filling.translation = Vec3::new(filled * 0.5, 0.002, 0.0);
            filling.scale.x = filled.max(0.001);
        }
        // The lane stays marked until the ball has passed.
        let left = 1.0 - (since * ball.speed / lane.ends).clamp(0.0, 1.0);
        fade(&mut materials, &visual.mark_material, 0.2 * left);
        fade(&mut materials, &visual.filling_material, 0.4 * left);

        let position = ball.position(since);
        if let Ok((mut body, mut visibility)) = parts.get_mut(visual.body) {
            visibility.set_if_neq(if position.is_some() {
                Visibility::Inherited
            } else {
                Visibility::Hidden
            });
            if let Some(position) = position {
                body.translation = position;
            }
        }
        let direction = pointing(ball.direction) * Vec3::X;
        if since >= 0.0 && !visual.went_off {
            visual.went_off = true;
            let muzzle = on_floor(cannon_position(ball.cannon)) + direction * BARREL_LENGTH;
            commands.trigger(CannonFired {
                muzzle: muzzle + Vec3::Y * 0.5,
            });
        }
        if lane.hits_hub && since >= ball.lasts() && !visual.burst {
            visual.burst = true;
            let end = on_floor(cannon_position(ball.cannon)) + direction * lane.ends;
            commands.trigger(BallBurst {
                position: end + Vec3::Y * 0.5,
            });
        }
    }
}

/// Mark each new bomb's circle on the floor. As with cannonballs, only its parts move.
fn attach_bomb_visuals(
    clock: ViewClock,
    assets: Res<AssetServer>,
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    bombs: Query<(Entity, &Bomb), Without<HazardVisual>>,
) {
    for (entity, bomb) in &bombs {
        let edge = brighter(BLAST_MARK_COLOR.with_alpha(0.9), BLAST_MARK_GLOW);
        let mark_material = materials.add(glowing(edge));
        let filling_material = materials.add(glowing(BLAST_MARK_COLOR.with_alpha(0.35)));
        let body = commands
            .spawn((
                Transform::from_xyz(0.0, 100.0, 0.0),
                Visibility::default(),
                DisableReplicateHierarchy,
            ))
            .id();
        // Its shadow would fall beside where it lands.
        if let Some(scene) = load_glb_scene(&assets, BOMB_GLB) {
            commands.entity(body).insert((
                WorldAssetRoot(scene),
                TeamColorTint::NONE
                    .without_shadow()
                    .with_finish(MaterialFinish::PolishedMetal),
            ));
        } else {
            let shell = materials.add(StandardMaterial {
                base_color: BOMB_COLOR,
                metallic: 0.55,
                perceptual_roughness: 0.24,
                clearcoat: 0.45,
                clearcoat_perceptual_roughness: 0.18,
                ..default()
            });
            let fuse = materials.add(glowing(brighter(FUSE_COLOR, FUSE_GLOW)));
            commands.entity(body).insert((
                Mesh3d(meshes.add(Sphere::new(BOMB_RADIUS))),
                MeshMaterial3d(shell),
                NotShadowCaster,
                children![(
                    Mesh3d(meshes.add(Sphere::new(0.13))),
                    MeshMaterial3d(fuse),
                    NotShadowCaster,
                    Transform::from_xyz(0.0, BOMB_RADIUS + 0.06, 0.0),
                )],
            ));
        }
        let on_target = on_floor(bomb.target) + Vec3::Y * BLAST_MARK_HEIGHT;
        let ring = Annulus::new(BLAST_RADIUS - 0.09, BLAST_RADIUS).mesh();
        let filling = commands
            .spawn((
                Mesh3d(meshes.add(Circle::new(BLAST_RADIUS).mesh().resolution(48).build())),
                MeshMaterial3d(filling_material.clone()),
                NotShadowCaster,
                Transform::from_translation(on_target)
                    .with_rotation(flat_on_floor())
                    .with_scale(Vec3::ZERO),
                DisableReplicateHierarchy,
            ))
            .id();
        let mark = commands
            .spawn((
                Mesh3d(meshes.add(ring.resolution(48).build())),
                MeshMaterial3d(mark_material.clone()),
                NotShadowCaster,
                Transform::from_translation(on_target).with_rotation(flat_on_floor()),
                DisableReplicateHierarchy,
            ))
            .id();
        let since = clock.since(bomb.lands_at);
        commands
            .entity(entity)
            .insert((
                HazardVisual {
                    body,
                    filling,
                    mark_material,
                    filling_material,
                    warned: (-since).max(0.1),
                    went_off: since >= 0.0,
                    burst: true,
                },
                Transform::default(),
                Visibility::default(),
            ))
            .add_children(&[body, filling, mark]);
    }
}

/// Fill the circles up as the bombs fall, and take both away as they go off.
fn draw_bombs(
    clock: ViewClock,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut bombs: Query<(&Bomb, &mut HazardVisual)>,
    mut parts: Query<(&mut Transform, &mut Visibility), Without<HazardVisual>>,
    mut commands: Commands,
) {
    for (bomb, mut visual) in &mut bombs {
        let since = clock.since(bomb.lands_at);
        let progress = visual.progress(since);
        if let Ok((mut filling, _)) = parts.get_mut(visual.filling) {
            filling.scale = Vec3::splat(progress.max(0.001));
        }
        // What's left fades fast.
        let left = 1.0 - (since / 0.25).clamp(0.0, 1.0);
        fade(&mut materials, &visual.mark_material, 0.9 * left);
        let filled = 0.25 + 0.25 * progress;
        fade(&mut materials, &visual.filling_material, filled * left);

        let position = bomb.position(since);
        if let Ok((mut body, mut visibility)) = parts.get_mut(visual.body) {
            visibility.set_if_neq(if position.is_some() {
                Visibility::Inherited
            } else {
                Visibility::Hidden
            });
            if let Some(position) = position {
                body.translation = position;
            }
        }
        if since >= 0.0 && !visual.went_off {
            visual.went_off = true;
            commands.trigger(BombExploded {
                position: on_floor(bomb.target),
            });
        }
    }
}
