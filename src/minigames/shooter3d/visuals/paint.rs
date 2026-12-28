//! Paint in the air: the balls players fire, and the droplets they burst into. Where droplets fly
//! is up to each peer: nothing about them is sent, and they never hit anything.

use bevy::ecs::system::SystemParam;
use bevy::light::NotShadowCaster;
use bevy::prelude::*;
use rand::RngExt;

use super::gun::Muzzle;
use crate::camera::GameplayCamera;
use crate::menu::callouts::{TextEffect, WorldPopupSpec, spawn_world_popup};
use crate::minigames::bursts::spawn_flash_light;
use crate::minigames::effect_materials::EffectMaterials;
use crate::minigames::impact::unfrozen;
use crate::minigames::lighting::brighter;
use crate::minigames::shooter3d::PHASE;
use crate::minigames::shooter3d::body::{Shooter, ShooterKnockedOut};
use crate::minigames::shooter3d::config::PAINT_BALL_RADIUS;
use crate::minigames::shooter3d::shots::{
    PaintBall, PaintBallPlayerHit, PaintBallPosition, PaintBallWallHit,
};
use crate::minigames::shooter3d::spectate::Viewpoint;
use crate::minigames::smoothing::{Smoothed, remember_previous_tick, smoothed};
use crate::players::player_color;

/// How bright paint balls are, as a multiple of their player's colour.
const BALL_GLOW: f32 = 3.8;
/// How much longer than wide a ball is drawn, for speed.
const BALL_STRETCH: f32 = 1.7;
/// Balls really start in front of the player's eyes, so they go where the crosshair points. They're
/// drawn coming out of the gun, and join their real path within this time (seconds).
const LEAVE_GUN_TIME: f32 = 0.12;
/// How big they are at first, as a share of their real size: about as wide as the barrel.
const LEAVE_GUN_SIZE: f32 = 0.3;
/// Further from the gun than this, a ball is drawn where it is (metres).
const LEAVE_GUN_DISTANCE: f32 = 1.2;

/// What share of its colour a droplet keeps in the shade.
const DROPLET_SHINE: f32 = 0.45;
/// How fast droplets fall (metres per second squared).
const DROPLET_GRAVITY: f32 = 14.0;
/// The most droplets at once. Bursts past that are left out.
const MAX_DROPLETS: usize = 400;
/// Nothing bursts nearer the camera than this, where it would hide everything else (metres).
const CLEAR_VIEW: f32 = 1.3;

/// Draws balls in flight, and bursts them into droplets.
pub(super) struct PaintPlugin;

impl Plugin for PaintPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(OnEnter(PHASE), prepare_paint);
        app.add_systems(OnExit(PHASE), |mut commands: Commands| {
            commands.remove_resource::<PaintMeshes>();
        });
        app.add_systems(
            FixedFirst,
            remember_previous_tick::<PaintBallPosition>.run_if(in_state(PHASE)),
        );
        app.add_systems(
            Update,
            (
                attach_ball_visuals,
                (move_balls, move_droplets).run_if(unfrozen),
            )
                .chain()
                .run_if(in_state(PHASE)),
        );
        app.add_observer(burst_on_wall);
        app.add_observer(burst_on_player);
        app.add_observer(burst_on_knockout);
    }
}

/// The shapes of balls and droplets. Only there during a round.
#[derive(Resource)]
struct PaintMeshes {
    ball: Handle<Mesh>,
    droplet: Handle<Mesh>,
}

/// A player's `color`, as bright as their paint balls.
pub(super) fn glowing_paint(color: Color) -> Color {
    brighter(color, BALL_GLOW)
}

fn prepare_paint(mut commands: Commands, mut meshes: ResMut<Assets<Mesh>>) {
    commands.insert_resource(PaintMeshes {
        ball: meshes.add(Sphere::new(PAINT_BALL_RADIUS)),
        droplet: meshes.add(Sphere::new(1.0).mesh().uv(10, 6)),
    });
}

/// A [`PaintBall`] that has been given its looks.
#[derive(Component)]
struct BallVisual {
    /// How far to the side of its real path it's drawn at first, to come out of the gun.
    aside: Vec3,
    /// How long it has been drawn (seconds).
    age: f32,
}

/// Every gun's [`Muzzle`], and whose eyes this peer sees through.
#[derive(SystemParam)]
struct Muzzles<'w, 's> {
    viewpoint: Viewpoint<'w, 's>,
    muzzles: Query<'w, 's, (&'static Muzzle, &'static GlobalTransform)>,
}

impl Muzzles<'_, '_> {
    /// How far from the path of `ball`, which is at `position`, the end of its player's gun is.
    /// Zero if it has already left the gun behind.
    fn aside(&self, ball: &PaintBall, position: Vec3) -> Vec3 {
        let viewed = self.viewpoint.player() == Some(ball.shooter);
        let owner = (!viewed).then_some(ball.shooter);
        self.muzzles
            .iter()
            .find(|(muzzle, _)| muzzle.0 == owner)
            .map(|(_, at)| at.translation() - position)
            .filter(|gap| gap.length() < LEAVE_GUN_DISTANCE)
            .map_or(Vec3::ZERO, |gap| {
                gap.reject_from_normalized(ball.velocity.normalize_or(Vec3::NEG_Z))
            })
    }
}

/// Give every new [`PaintBall`] a bright mesh in its shooter's colour.
fn attach_ball_visuals(
    mut commands: Commands,
    meshes: Res<PaintMeshes>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut effects: ResMut<EffectMaterials>,
    muzzles: Muzzles,
    balls: Query<(Entity, &PaintBall, &PaintBallPosition), Without<BallVisual>>,
) {
    for (entity, ball, position) in &balls {
        let color = glowing_paint(player_color(ball.color));
        let aside = muzzles.aside(ball, position.0);
        commands.entity(entity).insert((
            BallVisual { aside, age: 0.0 },
            Mesh3d(meshes.ball.clone()),
            MeshMaterial3d(effects.glowing(&mut materials, color)),
            flying(position.0 + aside, ball.velocity, LEAVE_GUN_SIZE),
        ));
    }
}

/// A ball at `position`, stretched the way it flies, at `size` times its real size.
fn flying(position: Vec3, velocity: Vec3, size: f32) -> Transform {
    Transform {
        translation: position,
        rotation: Quat::from_rotation_arc(Vec3::NEG_Z, velocity.normalize_or(Vec3::NEG_Z)),
        scale: Vec3::new(1.0, 1.0, BALL_STRETCH) * size,
    }
}

/// Draw each [`PaintBall`] smoothly between fixed ticks. After leaving the gun it grows to its real
/// size and joins its real path.
fn move_balls(
    time: Res<Time>,
    fixed: Res<Time<Fixed>>,
    mut balls: Query<(Smoothed<PaintBallPosition>, &PaintBall, &mut BallVisual)>,
) {
    let overstep = fixed.overstep_fraction();
    for ((current, previous, mut transform), ball, mut visual) in &mut balls {
        let left = (1.0 - visual.age / LEAVE_GUN_TIME).max(0.0);
        let position = smoothed(current, previous, overstep).0;
        // Only balls that are seen leaving a gun grow.
        let size = if visual.aside == Vec3::ZERO {
            1.0
        } else {
            1.0.lerp(LEAVE_GUN_SIZE, left)
        };
        *transform = flying(position + visual.aside * left * left, ball.velocity, size);
        visual.age += time.delta_secs();
    }
}

/// A bit of paint thrown off by a burst.
#[derive(Component)]
struct Droplet {
    velocity: Vec3,
    /// How big it starts (metres). It shrinks to nothing.
    radius: f32,
    /// How long it has been flying, and how long it lasts (seconds).
    age: f32,
    lifetime: f32,
}

/// Paint thrown every way from a point.
struct Burst {
    at: Vec3,
    /// Added to every droplet's velocity.
    push: Vec3,
    /// The most speed a droplet gets on top of that, and its biggest radius.
    speed: f32,
    radius: f32,
    count: usize,
    /// The colours to take turns with.
    colors: [u8; 2],
}

/// Spawns [`Burst`]s.
#[derive(SystemParam)]
struct Bursts<'w, 's> {
    commands: Commands<'w, 's>,
    meshes: Option<Res<'w, PaintMeshes>>,
    materials: ResMut<'w, Assets<StandardMaterial>>,
    effects: ResMut<'w, EffectMaterials>,
    camera: Option<Single<'w, 's, &'static GlobalTransform, With<GameplayCamera>>>,
    droplets: Query<'w, 's, (), With<Droplet>>,
}

impl Bursts<'_, '_> {
    fn spawn(&mut self, burst: &Burst) {
        let Some(meshes) = &self.meshes else {
            return;
        };
        let near = |camera: &GlobalTransform| camera.translation().distance(burst.at) < CLEAR_VIEW;
        if self.camera.as_deref().is_some_and(|camera| near(camera))
            || self.droplets.iter().len() + burst.count > MAX_DROPLETS
        {
            return;
        }
        let paint = burst.colors.map(|color| {
            let color = player_color(color);
            self.effects.lit(&mut self.materials, color, DROPLET_SHINE)
        });
        let mut rng = rand::rng();
        for index in 0..burst.count {
            let mut any = || rng.random_range(-1.0..=1.0);
            let way = Vec3::new(any(), any(), any()).normalize_or(Vec3::Y);
            let radius = burst.radius * rng.random_range(0.4..=1.0);
            self.commands.spawn((
                Droplet {
                    velocity: burst.push + way * burst.speed * rng.random_range(0.3..=1.0),
                    radius,
                    age: 0.0,
                    lifetime: rng.random_range(0.35..=0.7),
                },
                Mesh3d(meshes.droplet.clone()),
                MeshMaterial3d(paint[index % paint.len()].clone()),
                Transform::from_translation(burst.at).with_scale(Vec3::splat(radius)),
                NotShadowCaster,
                DespawnOnExit(PHASE),
            ));
        }
    }
}

fn burst_on_wall(hit: On<PaintBallWallHit>, mut bursts: Bursts) {
    bursts.spawn(&Burst {
        at: hit.position,
        push: hit.normal * 2.6,
        speed: 2.4,
        radius: 0.045,
        count: 9,
        colors: [hit.color; 2],
    });
    spawn_flash_light(
        &mut bursts.commands,
        PHASE,
        hit.position + hit.normal * 0.25,
        player_color(hit.color),
        35_000.0,
        4.0,
        0.15,
    );
}

fn burst_on_player(hit: On<PaintBallPlayerHit>, mut bursts: Bursts) {
    bursts.spawn(&Burst {
        at: hit.position,
        push: Vec3::Y * 1.5,
        speed: 3.6,
        radius: 0.055,
        count: 14,
        colors: [hit.color; 2],
    });
    spawn_flash_light(
        &mut bursts.commands,
        PHASE,
        hit.position,
        player_color(hit.color),
        55_000.0,
        5.5,
        0.20,
    );
}

/// A knocked-out player bursts into their own paint and that of whoever got them.
fn burst_on_knockout(
    knockout: On<ShooterKnockedOut>,
    shooters: Query<(&Shooter, &GlobalTransform)>,
    mut bursts: Bursts,
) {
    let find = |id| shooters.iter().find(|(shooter, _)| shooter.owner == id);
    let Some((victim, at)) = find(knockout.victim) else {
        return;
    };
    let by = find(knockout.shooter).map_or(victim.color, |(shooter, _)| shooter.color);
    bursts.spawn(&Burst {
        at: at.translation(),
        push: Vec3::Y * 3.0,
        speed: 5.0,
        radius: 0.11,
        count: 44,
        colors: [victim.color, by],
    });
    spawn_flash_light(
        &mut bursts.commands,
        PHASE,
        at.translation() + Vec3::Y * 0.4,
        player_color(by),
        110_000.0,
        9.0,
        0.38,
    );
    spawn_world_popup(
        &mut bursts.commands,
        PHASE,
        WorldPopupSpec::new(
            "KO!",
            at.translation() + Vec3::Y * 1.15,
            Color::srgb(1.0, 0.30, 0.28),
        )
        .with_font_size(24.0)
        .with_duration(1.25)
        .with_rise_speed(1.5)
        .with_effect(TextEffect::impact_shake()),
    );
}

fn move_droplets(
    time: Res<Time>,
    mut droplets: Query<(Entity, &mut Droplet, &mut Transform)>,
    mut commands: Commands,
) {
    let dt = time.delta_secs();
    for (entity, mut droplet, mut transform) in &mut droplets {
        droplet.age += dt;
        let left = 1.0 - droplet.age / droplet.lifetime;
        if left <= 0.0 {
            commands.entity(entity).despawn();
            continue;
        }
        droplet.velocity.y -= DROPLET_GRAVITY * dt;
        transform.translation += droplet.velocity * dt;
        transform.scale = Vec3::splat(droplet.radius * left.sqrt());
    }
}

/// Size a gun's flash: `kick` is 1 as it fires, and falls to 0.
pub(super) fn flash_size(kick: f32, transform: &mut Transform, visibility: &mut Mut<Visibility>) {
    // Gone well before the gun has settled.
    let size = (kick * 2.0 - 1.0).max(0.0);
    visibility.set_if_neq(if size > 0.0 {
        Visibility::Inherited
    } else {
        Visibility::Hidden
    });
    if size > 0.0 {
        transform.scale = Vec3::splat(size);
    }
}

#[cfg(test)]
mod tests {
    use bevy::prelude::*;
    use lightyear::prelude::PeerId;

    use super::{
        CLEAR_VIEW, Droplet, LEAVE_GUN_DISTANCE, MAX_DROPLETS, Muzzles, PaintMeshes, burst_on_wall,
        move_droplets,
    };
    use crate::camera::GameplayCamera;
    use crate::minigames::effect_materials::EffectMaterials;
    use crate::minigames::shooter3d::shots::{PaintBall, PaintBallWallHit};
    use crate::minigames::shooter3d::spectate::Watched;
    use crate::minigames::shooter3d::visuals::gun::Muzzle;

    const ADA: PeerId = PeerId::Netcode(1);
    const BO: PeerId = PeerId::Netcode(2);

    fn droplets(world: &mut World) -> usize {
        world.query::<&Droplet>().iter(world).count()
    }

    fn world_with_paint() -> World {
        let mut world = World::new();
        world.init_resource::<Time>();
        world.init_resource::<Assets<StandardMaterial>>();
        world.init_resource::<EffectMaterials>();
        world.insert_resource(PaintMeshes {
            ball: Handle::default(),
            droplet: Handle::default(),
        });
        world.spawn((GameplayCamera, GlobalTransform::IDENTITY));
        world.add_observer(burst_on_wall);
        world
    }

    fn hit_wall(world: &mut World, distance: f32) {
        world.trigger(PaintBallWallHit {
            position: Vec3::NEG_Z * distance,
            normal: Vec3::Z,
            color: 7,
        });
        world.flush();
    }

    #[test]
    fn paint_bursts_but_never_in_your_face_or_without_end() {
        let mut world = world_with_paint();
        hit_wall(&mut world, CLEAR_VIEW * 0.9);
        assert_eq!(droplets(&mut world), 0);
        hit_wall(&mut world, CLEAR_VIEW * 1.1);
        assert!(droplets(&mut world) > 0);
        for _ in 0..MAX_DROPLETS {
            hit_wall(&mut world, 5.0);
        }
        assert!(droplets(&mut world) <= MAX_DROPLETS);
    }

    #[test]
    fn droplets_are_gone_within_a_second() {
        let mut world = world_with_paint();
        hit_wall(&mut world, 5.0);
        for _ in 0..10 {
            world
                .resource_mut::<Time>()
                .advance_by(std::time::Duration::from_millis(100));
            world.run_system_cached(move_droplets).unwrap();
        }
        assert_eq!(droplets(&mut world), 0);
    }

    #[test]
    fn balls_come_out_of_the_gun_you_see() {
        let mut world = World::new();
        world.insert_resource(Watched(Some(ADA)));
        let at = |x: f32, y: f32, z: f32| GlobalTransform::from_xyz(x, y, z);
        // The gun in front of the camera, and the ones in Ada's and Bo's hands.
        world.spawn((Muzzle(None), at(0.2, -0.1, -0.6)));
        world.spawn((Muzzle(Some(ADA)), at(0.0, -0.5, 0.0)));
        world.spawn((Muzzle(Some(BO)), at(-0.3, 0.0, 0.0)));
        let mut aside = |shooter, position: Vec3| {
            world
                .run_system_cached_with(
                    |In((shooter, position)), muzzles: Muzzles| {
                        let ball = PaintBall {
                            shooter,
                            color: 0,
                            team: None,
                            velocity: Vec3::NEG_Z * 40.0,
                            ticks_left: 1,
                            authoritative: false,
                        };
                        muzzles.aside(&ball, position)
                    },
                    (shooter, position),
                )
                .unwrap()
        };
        // Only sideways: how far along its path it is stays right.
        let start = Vec3::NEG_Z * 0.4;
        assert!(aside(ADA, start).distance(Vec3::new(0.2, -0.1, 0.0)) < 1e-5);
        assert!(aside(BO, start).distance(Vec3::new(-0.3, 0.0, 0.0)) < 1e-5);
        // A ball that shows up late is already on its way.
        let late = Vec3::NEG_Z * (LEAVE_GUN_DISTANCE + 1.0);
        assert_eq!(aside(BO, late), Vec3::ZERO);
    }
}
