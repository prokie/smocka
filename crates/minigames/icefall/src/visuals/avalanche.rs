//! The avalanche the Great Bell brings: snow breaks loose from the cliffs on both sides, meets on
//! the lake, and lies there for a while before it sinks away.

use std::f32::consts::{PI, TAU};

use bevy::light::NotShadowCaster;
use bevy::prelude::*;
use rand::RngExt;

use crate::PHASE;
use crate::fortress::HALF_X;
use crate::happenings::{Happened, Happening};
use smocka_shared::minigames::bursts::{Bursts, PuffBurst};
use smocka_shared::minigames::impact::unfrozen;

const LUMPS: usize = 230;
const CLOUDS: usize = 44;
/// When the snow reaches the lake after the bell, in seconds. The horde is hit a moment later.
const FALL_SECS: f32 = 1.25;
/// How long it rolls on over the lake, and how long it lies there before it's gone.
const ROLL_SECS: f32 = 1.1;
const LIES_UNTIL: f32 = 7.5;
const SINK_SECS: f32 = 2.6;
/// How high up it breaks loose.
const FROM_HEIGHT: f32 = 15.0;

/// One lump of snow, or a cloud of it, and how long ago the bell rang, in seconds.
#[derive(Component)]
struct Tumbling {
    age: f32,
    delay: f32,
    side: f32,
    z: f32,
    /// How far over the lake it ends up.
    rests_at: f32,
    size: f32,
    pace: f32,
    shift: f32,
    cloud: bool,
}

pub(super) struct AvalanchePlugin;

impl Plugin for AvalanchePlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Powder>();
        app.add_systems(OnEnter(PHASE), |mut powder: ResMut<Powder>| powder.0 = 0);
        app.add_observer(break_loose);
        app.add_systems(Update, tumble.run_if(in_state(PHASE)).run_if(unfrozen));
    }
}

type Made = Option<(
    Handle<Mesh>,
    Handle<StandardMaterial>,
    Handle<StandardMaterial>,
)>;

fn break_loose(
    trigger: On<Happened>,
    meshes: Option<ResMut<Assets<Mesh>>>,
    materials: Option<ResMut<Assets<StandardMaterial>>>,
    mut made: Local<Made>,
    mut powder: ResMut<Powder>,
    mut commands: Commands,
) {
    match trigger.event().0 {
        Happening::BellRang { .. } => {}
        Happening::Avalanche => {
            // Powder goes up all over the lake.
            powder.0 = 14;
            return;
        }
        _ => return,
    }
    let (Some(mut meshes), Some(mut materials)) = (meshes, materials) else {
        return;
    };
    let (ball, snow, cloud) = made
        .get_or_insert_with(|| {
            let ball = Sphere::new(1.0).mesh().ico(2).expect("a coarse sphere");
            let snow = |alpha: f32, shine: f32| StandardMaterial {
                base_color: Color::srgba(0.90, 0.95, 1.0, alpha),
                emissive: LinearRgba::rgb(0.55, 0.72, 1.0) * shine,
                perceptual_roughness: 1.0,
                reflectance: 0.0,
                alpha_mode: if alpha < 1.0 {
                    AlphaMode::Blend
                } else {
                    AlphaMode::Opaque
                },
                ..default()
            };
            (
                meshes.add(ball),
                materials.add(snow(1.0, 0.03)),
                materials.add(snow(0.22, 0.05)),
            )
        })
        .clone();
    let mut rng = rand::rng();
    for index in 0..LUMPS + CLOUDS {
        let is_cloud = index >= LUMPS;
        let tumbling = Tumbling {
            age: 0.0,
            delay: rng.random_range(0.0..0.55),
            side: if index % 2 == 0 { -1.0 } else { 1.0 },
            z: rng.random_range(-31.0..-4.5),
            rests_at: rng.random_range(0.0_f32..1.0).powf(0.8) * (HALF_X - 1.0),
            size: if is_cloud {
                rng.random_range(1.8..3.8)
            } else {
                rng.random_range(0.35..1.35)
            },
            pace: rng.random_range(4.0..9.0),
            shift: rng.random_range(0.0..TAU),
            cloud: is_cloud,
        };
        let material = if is_cloud { &cloud } else { &snow };
        let mut spawned = commands.spawn((
            place(&tumbling),
            tumbling,
            Mesh3d(ball.clone()),
            MeshMaterial3d(material.clone()),
            DespawnOnExit(PHASE),
        ));
        if is_cloud {
            spawned.insert(NotShadowCaster);
        }
    }
}

/// How many more puffs of powder go up over the lake.
#[derive(Resource, Default)]
struct Powder(u32);

/// Where it is by now.
fn place(lump: &Tumbling) -> Transform {
    let since = lump.age - lump.delay;
    let foot = lump.side * (HALF_X + 0.5);
    let top = Vec3::new(lump.side * (HALF_X + 6.5), FROM_HEIGHT, lump.z);
    let fall = (since / FALL_SECS).clamp(0.0, 1.0);
    let roll = ((since - FALL_SECS) / ROLL_SECS).clamp(0.0, 1.0);
    let rolled = 1.0 - (1.0 - roll).powi(2);
    let rests = lump.side * lump.rests_at;
    let mut at = if fall < 1.0 {
        // Faster and faster down the cliff.
        let down = fall * fall;
        top.lerp(Vec3::new(foot, 0.4, lump.z), down)
    } else {
        Vec3::new(foot.lerp(rests, rolled), 0.4, lump.z)
    };
    let moving = if since <= 0.0 { 0.0 } else { 1.0 - roll };
    let bounce = (lump.age * lump.pace + lump.shift).sin().abs() * moving;
    at.y += bounce * (0.7 + lump.size * 0.4) + if lump.cloud { 1.6 } else { 0.0 };
    // It lies flatter than it rolled, and sinks into the lake in the end.
    let sunk = ((lump.age - LIES_UNTIL) / SINK_SECS).clamp(0.0, 1.0);
    let gone = if lump.cloud {
        // Clouds are the first to go.
        ((since - FALL_SECS - 0.6) / 1.6).clamp(0.0, 1.0)
    } else {
        sunk
    };
    let settled = if lump.cloud { 0.0 } else { roll };
    at.y -= settled * 0.32 + sunk * lump.size;
    let size = lump.size * (1.0 - gone).max(0.001);
    let grows = if lump.cloud {
        0.5 + 0.9 * fall
    } else {
        0.45 + 0.55 * fall
    };
    let turn = (lump.age * lump.pace).min((lump.delay + FALL_SECS + ROLL_SECS) * lump.pace);
    Transform {
        translation: at,
        rotation: Quat::from_rotation_z(lump.side * turn) * Quat::from_rotation_y(lump.shift),
        scale: Vec3::new(
            1.0 + 0.35 * settled,
            1.0 - 0.45 * settled,
            1.0 + 0.35 * settled,
        ) * size
            * grows,
    }
}

fn tumble(
    time: Res<Time>,
    mut lumps: Query<(Entity, &mut Tumbling, &mut Transform)>,
    mut powder: ResMut<Powder>,
    mut bursts: Bursts,
    mut commands: Commands,
) {
    let dt = time.delta_secs();
    for (entity, mut lump, mut at) in &mut lumps {
        lump.age += dt;
        if lump.age > LIES_UNTIL + SINK_SECS {
            commands.entity(entity).despawn();
            continue;
        }
        *at = place(&lump);
    }
    if powder.0 > 0 {
        powder.0 -= 1;
        let mut rng = rand::rng();
        for _ in 0..3 {
            let at = Vec3::new(
                rng.random_range(-19.0..19.0),
                0.6,
                rng.random_range(-29.0..-4.0),
            );
            bursts.puffs(
                at,
                Color::srgba(0.90, 0.95, 1.0, 0.42),
                PuffBurst {
                    count: 5,
                    speed: 3.4,
                    spread_y: 3.0,
                    drag: 1.7,
                    lift: 0.5,
                    scale: (1.4, 4.6),
                    lasts: 1.5 + 0.2 * PI * rng.random_range(0.0..1.0),
                },
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lump(age: f32) -> Tumbling {
        Tumbling {
            age,
            delay: 0.2,
            side: 1.0,
            z: -10.0,
            rests_at: 6.0,
            size: 0.8,
            pace: 5.0,
            shift: 0.0,
            cloud: false,
        }
    }

    #[test]
    fn snow_comes_down_the_cliff_and_stops_on_the_lake() {
        assert!(place(&lump(0.0)).translation.y > FROM_HEIGHT - 1.0);
        let landed = place(&lump(0.2 + FALL_SECS)).translation;
        assert!(landed.x < HALF_X + 1.0 && landed.y < 2.5, "{landed}");
        let lying = place(&lump(LIES_UNTIL)).translation;
        assert!((lying.x - 6.0).abs() < 0.1 && lying.y < 0.6, "{lying}");
        let sunk = place(&lump(LIES_UNTIL + SINK_SECS));
        assert!(sunk.scale.max_element() < 0.05);
    }
}
