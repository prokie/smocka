//! What a dodge roll looks like: a gunner ducks and leaves a trail of fading copies of itself, and
//! a small bar by this player's own gunner shows when it can roll again.

use std::f32::consts::PI;

use bevy::prelude::*;
use lightyear::prelude::LocalTimeline;
use lightyear::prelude::input::native::InputMarker;

use super::health_bars::label_side;
use super::{HEALTH_BAR_Z, SyncGunnerTransform};
use crate::minigames::impact::unfrozen;
use crate::minigames::shootout::config::{GUNNER_RADIUS, ROLL_SECONDS};
use crate::minigames::shootout::gunner::Gunner;
use crate::minigames::shootout::roll::{GunnerRolled, Roll};
use crate::minigames::shootout::{PHASE, ShootoutInput};
use crate::players::player_color;

/// How much smaller a gunner looks halfway through a roll.
const DUCK: f32 = 0.22;
/// How many copies a roll leaves behind, and how long each takes to fade, in seconds.
const GHOSTS: f32 = 6.0;
const GHOST_SECONDS: f32 = 0.25;
const GHOST_ALPHA: f32 = 0.4;
/// Behind the gunners, in front of the paint on the floor.
const GHOST_Z: f32 = 0.9;

const METER_SIZE: Vec2 = Vec2::new(16.0, 2.0);
const METER_EDGE: f32 = 0.6;
/// From the gunner's centre, on the other side of it than its health bar.
const METER_OFFSET_Y: f32 = GUNNER_RADIUS + 5.0;
const METER_BACK_COLOR: Color = Color::srgba(0.1, 0.1, 0.14, 0.85);
const METER_COLOR: Color = Color::srgb(0.55, 0.9, 1.0);

/// On a gunner drawn rolling.
#[derive(Component, Default)]
struct Rolling {
    age: f32,
    ghosts: f32,
}

/// A fading copy of a gunner where it rolled past.
#[derive(Component)]
struct Ghost {
    age: f32,
}

/// The cooldown bar by this player's own gunner. Hidden while it can roll.
#[derive(Component)]
struct RollMeter;

/// The part of the [`RollMeter`] that grows.
#[derive(Component)]
struct RollMeterFill;

/// Draws dodge rolls and their cooldown.
pub(super) struct RollVisualsPlugin;

impl Plugin for RollVisualsPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(OnEnter(PHASE), spawn_roll_meter);
        app.add_observer(start_rolling);
        app.add_systems(
            Update,
            (draw_rolls, fade_ghosts)
                .run_if(in_state(PHASE))
                .run_if(unfrozen),
        );
        app.add_systems(
            PostUpdate,
            update_roll_meter
                .after(SyncGunnerTransform)
                .before(TransformSystems::Propagate)
                .run_if(in_state(PHASE)),
        );
    }
}

fn start_rolling(rolled: On<GunnerRolled>, mut commands: Commands) {
    if let Ok(mut gunner) = commands.get_entity(rolled.gunner) {
        gunner.insert(Rolling::default());
    }
}

fn draw_rolls(
    time: Res<Time>,
    mut gunners: Query<(Entity, &Gunner, &mut Rolling, &Sprite, &mut Transform)>,
    mut commands: Commands,
) {
    for (entity, gunner, mut rolling, sprite, mut transform) in &mut gunners {
        rolling.age += time.delta_secs();
        let progress = (rolling.age / ROLL_SECONDS).min(1.0);
        transform.scale = Vec3::splat(1.0 - DUCK * (progress * PI).sin());
        if rolling.ghosts < progress * GHOSTS {
            rolling.ghosts += 1.0;
            commands.spawn((
                Ghost { age: 0.0 },
                Sprite {
                    color: player_color(gunner.color).with_alpha(GHOST_ALPHA),
                    ..sprite.clone()
                },
                Transform {
                    translation: transform.translation.with_z(GHOST_Z),
                    ..*transform
                },
                DespawnOnExit(PHASE),
            ));
        }
        if progress >= 1.0 {
            transform.scale = Vec3::ONE;
            commands.entity(entity).remove::<Rolling>();
        }
    }
}

fn fade_ghosts(
    time: Res<Time>,
    mut ghosts: Query<(Entity, &mut Ghost, &mut Sprite)>,
    mut commands: Commands,
) {
    for (entity, mut ghost, mut sprite) in &mut ghosts {
        ghost.age += time.delta_secs();
        if ghost.age >= GHOST_SECONDS {
            commands.entity(entity).despawn();
            continue;
        }
        let alpha = GHOST_ALPHA * (1.0 - ghost.age / GHOST_SECONDS);
        sprite.color.set_alpha(alpha);
    }
}

fn spawn_roll_meter(mut commands: Commands) {
    commands.spawn((
        RollMeter,
        DespawnOnExit(PHASE),
        Visibility::Hidden,
        Sprite::from_color(METER_BACK_COLOR, METER_SIZE + 2.0 * METER_EDGE),
        Transform::from_xyz(0.0, 0.0, HEALTH_BAR_Z),
        children![(
            RollMeterFill,
            Sprite::from_color(METER_COLOR, METER_SIZE),
            Transform::from_xyz(0.0, 0.0, 0.1),
        )],
    ));
}

type OwnGunner = (
    With<InputMarker<ShootoutInput>>,
    Without<RollMeter>,
    Without<RollMeterFill>,
);

type OnlyFill = (With<RollMeterFill>, Without<RollMeter>);

/// Keep the [`RollMeter`] by this player's own gunner, growing from the left as the cooldown
/// passes.
fn update_roll_meter(
    timeline: Res<LocalTimeline>,
    own: Option<Single<(&Roll, &Transform), OwnGunner>>,
    mut meter: Single<(&mut Transform, &mut Visibility), With<RollMeter>>,
    mut fill: Single<(&mut Transform, &mut Sprite), OnlyFill>,
) {
    let (ref mut meter, ref mut visibility) = *meter;
    let recovered = own
        .as_ref()
        .map_or(1.0, |own| own.0.recovered(timeline.tick()));
    let Some(own) = own.filter(|_| recovered < 1.0) else {
        visibility.set_if_neq(Visibility::Hidden);
        return;
    };
    visibility.set_if_neq(Visibility::Inherited);
    let gunner = own.1.translation;
    meter.translation.x = gunner.x;
    meter.translation.y = gunner.y - label_side(gunner.y) * METER_OFFSET_Y;
    let width = METER_SIZE.x * recovered;
    fill.0.translation.x = (width - METER_SIZE.x) / 2.0;
    fill.1.custom_size = Some(Vec2::new(width, METER_SIZE.y));
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use bevy::ecs::system::RunSystemOnce;
    use bevy::prelude::*;
    use bevy::state::app::StatesPlugin;
    use bevy::time::TimeUpdateStrategy;
    use lightyear::prelude::input::native::InputMarker;
    use lightyear::prelude::{LocalTimeline, PeerId};

    use super::{
        Ghost, METER_SIZE, RollMeter, RollMeterFill, Rolling, draw_rolls, fade_ghosts,
        spawn_roll_meter, start_rolling, update_roll_meter,
    };
    use crate::minigames::shootout::ShootoutInput;
    use crate::minigames::shootout::config::ROLL_COOLDOWN_TICKS;
    use crate::minigames::shootout::gunner::Gunner;
    use crate::minigames::shootout::roll::{GunnerRolled, Roll, StartedRoll};

    #[test]
    fn the_meter_follows_your_gunner_and_fills_up_until_it_can_roll_again() {
        let mut world = World::new();
        world.init_resource::<LocalTimeline>();
        world.run_system_once(spawn_roll_meter).unwrap();
        let tick = world.resource::<LocalTimeline>().tick();
        let gunner = world
            .spawn((
                Roll::default(),
                InputMarker::<ShootoutInput>::default(),
                Transform::from_xyz(30.0, 40.0, 1.0),
            ))
            .id();
        // Whether it's shown, where, and how full.
        let meter = |world: &mut World| {
            world.run_system_once(update_roll_meter).unwrap();
            let (at, visibility) = world
                .query_filtered::<(&Transform, &Visibility), With<RollMeter>>()
                .single(world)
                .unwrap();
            let (at, shown) = (at.translation, *visibility != Visibility::Hidden);
            let fill = world
                .query_filtered::<&Sprite, With<RollMeterFill>>()
                .single(world)
                .unwrap();
            (shown, at.x, fill.custom_size.unwrap().x / METER_SIZE.x)
        };
        assert!(!meter(&mut world).0, "it can roll");

        world.get_mut::<Roll>(gunner).unwrap().0 = Some(StartedRoll {
            tick,
            direction: 0.0,
        });
        let half = ROLL_COOLDOWN_TICKS as i32 / 2;
        world.resource_mut::<LocalTimeline>().apply_delta(half);
        let (shown, x, full) = meter(&mut world);
        assert!(shown && (x - 30.0).abs() < 1e-3, "{x}");
        assert!((full - 0.5).abs() < 0.02, "{full}");

        world.resource_mut::<LocalTimeline>().apply_delta(half + 1);
        assert!(!meter(&mut world).0, "it can roll again");
    }

    #[test]
    fn a_rolling_gunner_ducks_leaves_ghosts_and_is_back_to_normal_after() {
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, StatesPlugin));
        app.insert_resource(TimeUpdateStrategy::ManualDuration(Duration::from_millis(
            16,
        )));
        app.add_observer(start_rolling);
        app.add_systems(Update, (draw_rolls, fade_ghosts).chain());
        let gunner = app
            .world_mut()
            .spawn((
                Gunner {
                    owner: PeerId::Netcode(1),
                    name: "Ada".into(),
                    color: 1,
                    team: None,
                },
                Sprite::default(),
                Transform::default(),
            ))
            .id();
        app.update();
        app.world_mut().trigger(GunnerRolled { gunner });
        let mut smallest: f32 = 1.0;
        let mut most_ghosts = 0;
        for _ in 0..40 {
            app.update();
            let world = app.world_mut();
            smallest = smallest.min(world.get::<Transform>(gunner).unwrap().scale.x);
            most_ghosts = most_ghosts.max(world.query::<&Ghost>().iter(world).count());
        }
        assert!(smallest < 0.85, "{smallest}");
        assert!(most_ghosts >= 4, "{most_ghosts}");
        let world = app.world_mut();
        assert_eq!(world.get::<Transform>(gunner).unwrap().scale, Vec3::ONE);
        assert!(world.get::<Rolling>(gunner).is_none());
        assert_eq!(world.query::<&Ghost>().iter(world).count(), 0);
    }
}
