//! What everything that happens looks like: ice that splinters, lightning, the Warden's light, the
//! Bellringer's rings, and how much of it can be felt through the camera.

use std::f32::consts::{PI, TAU};

use bevy::asset::RenderAssetUsages;
use bevy::light::NotShadowCaster;
use bevy::mesh::{Indices, PrimitiveTopology};
use bevy::prelude::*;
use lightyear::prelude::{Client, Connected, LocalId, LocalTimeline};
use rand::RngExt;

use super::figures::{AttackSeen, FoeFigure, Stomped};
use super::hazards::ember_color;
use super::shots::{ARROW_COLOR, SLUSH_COLOR, SPARK_COLOR};
use crate::PHASE;
use crate::body::{Hero, Vitals};
use crate::combat::{RALLY_RADIUS, THUNDER_RADIUS, TOLL_RADIUS};
use crate::config::PLAYER_HEIGHT;
use crate::embers::EmberKind;
use crate::foes::{Act, BOULDER_RADIUS, FoeKind, RUMBLE_RADIUS, SONG_RADIUS};
use crate::fortress::{GATE, HEARTFIRE};
use crate::happenings::{Happened, Happening};
use crate::hazards::{ICE_RADIUS, Omen, PIT_RADIUS};
use crate::heroes::{Attack, HeroKind};
use crate::missiles::MissileKind;
use smocka_shared::camera::GameplayCamera;
use smocka_shared::minigames::bursts::{Bursts, PuffBurst, SparkSpray, Throw};
use smocka_shared::minigames::effect_materials::EffectMaterials;
use smocka_shared::minigames::impact::{Impact, unfrozen};
use smocka_shared::minigames::lighting::brighter;
use smocka_shared::players::local_peer_id;

const ICE: Color = Color::srgb(0.62, 0.88, 1.0);
const DEEP_ICE: Color = Color::srgb(0.26, 0.52, 0.86);
const SNOW: Color = Color::srgba(0.90, 0.95, 1.0, 0.50);
const SUN: Color = Color::srgb(1.0, 0.80, 0.36);
const BRONZE: Color = Color::srgb(1.0, 0.68, 0.32);
const WOOD: Color = Color::srgb(0.42, 0.28, 0.18);
const STONE_DUST: Color = Color::srgb(0.55, 0.60, 0.70);
/// A Chanter's voice, and whoever it spurs on.
const SONG: Color = Color::srgb(0.72, 0.42, 1.0);
/// Further away than this, nothing shakes the camera.
const FELT_FROM: f32 = 30.0;

/// The bright edge a swing leaves in the air.
#[derive(Component)]
struct Sweep {
    /// Seconds until the swing comes down, and since.
    delay: f32,
    age: f32,
    lasts: f32,
    color: Color,
    base: Transform,
    /// From which side to which it goes.
    turn: (f32, f32),
}

/// A bolt from the sky.
#[derive(Component)]
struct Bolt(f32);

pub(super) struct EffectsPlugin;

impl Plugin for EffectsPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(OnEnter(PHASE), make_models);
        app.add_systems(OnExit(PHASE), |mut commands: Commands| {
            commands.remove_resource::<EffectModels>();
        });
        app.add_observer(show_happening);
        app.add_observer(show_attack);
        app.add_observer(feel_stomp);
        app.add_systems(
            Update,
            (move_sweeps, fade_bolts, breathe_frost, blaze)
                .run_if(in_state(PHASE))
                .run_if(unfrozen),
        );
    }
}

fn puffs(count: usize, speed: f32, size: (f32, f32), lasts: f32) -> PuffBurst {
    PuffBurst {
        count,
        speed,
        spread_y: speed * 0.6,
        drag: 2.2,
        lift: 0.4,
        scale: size,
        lasts,
    }
}

fn sparks(count: usize, speed: f32, lasts: f32) -> SparkSpray {
    SparkSpray {
        count,
        speed,
        gravity: 9.0,
        lasts,
    }
}

fn throw(count: usize, speed: f32, lasts: f32) -> Throw {
    Throw {
        count,
        speed,
        towards: Vec2::ZERO,
        lasts,
    }
}

/// A jagged line from the origin up to 1 m, 2 cm across at its thickest, seen from all sides.
fn bolt_mesh(seed: u64) -> Mesh {
    use rand::SeedableRng;
    let mut rng = rand::rngs::StdRng::seed_from_u64(seed);
    const BENDS: usize = 13;
    let mut spine = vec![Vec3::ZERO];
    for i in 1..=BENDS {
        let up = i as f32 / BENDS as f32;
        let stray = 0.045 * (up * PI).sin().max(0.25);
        spine.push(Vec3::new(
            rng.random_range(-stray..stray),
            up,
            rng.random_range(-stray..stray),
        ));
    }
    let (mut positions, mut indices) = (Vec::new(), Vec::new());
    let mut ribbon = |line: &[Vec3], wide: f32| {
        for side in [Vec3::X, Vec3::Z] {
            let first = positions.len() as u32;
            for at in line {
                positions.extend([*at - side * wide, *at + side * wide]);
            }
            for i in 0..line.len() as u32 - 1 {
                let a = first + i * 2;
                indices.extend([a, a + 1, a + 2, a + 1, a + 3, a + 2]);
            }
        }
    };
    ribbon(&spine, 0.010);
    for from in [4, 7, 10] {
        let mut branch = vec![spine[from]];
        let out = Vec2::from_angle(rng.random_range(0.0..TAU));
        for i in 1..4 {
            let step = Vec3::new(out.x, -0.9, out.y) * 0.035 * i as f32;
            let stray = Vec3::new(
                rng.random_range(-0.01..0.01),
                0.0,
                rng.random_range(-0.01..0.01),
            );
            branch.push(spine[from] + step + stray);
        }
        ribbon(&branch, 0.005);
    }
    let normals = vec![Vec3::Y; positions.len()];
    Mesh::new(
        PrimitiveTopology::TriangleList,
        RenderAssetUsages::RENDER_WORLD,
    )
    .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, positions)
    .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, normals)
    .with_inserted_indices(Indices::U32(indices))
}

/// A crescent lying flat ahead, 1 m out, `half` radians to each side.
fn crescent_mesh(half: f32) -> Mesh {
    const SEGMENTS: u32 = 16;
    let (mut positions, mut colors, mut indices) = (Vec::new(), Vec::new(), Vec::new());
    for i in 0..=SEGMENTS {
        let share = i as f32 / SEGMENTS as f32;
        let (sin, cos) = (-half + share * 2.0 * half).sin_cos();
        let taper = (share * PI).sin().max(0.0).powf(0.7);
        for (out, shine) in [
            (1.0 - 0.42 * taper, 0.0),
            (1.0 - 0.10 * taper, taper),
            (1.0, 0.2),
        ] {
            positions.push(Vec3::new(sin * out, 0.0, -cos * out));
            colors.push([1.0, 1.0, 1.0, shine]);
        }
    }
    for i in 0..SEGMENTS {
        for row in 0..2 {
            let a = i * 3 + row;
            indices.extend([a, a + 3, a + 1, a + 1, a + 3, a + 4]);
        }
    }
    let normals = vec![Vec3::Y; positions.len()];
    Mesh::new(
        PrimitiveTopology::TriangleList,
        RenderAssetUsages::RENDER_WORLD,
    )
    .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, positions)
    .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, normals)
    .with_inserted_attribute(Mesh::ATTRIBUTE_COLOR, colors)
    .with_inserted_indices(Indices::U32(indices))
}

#[derive(Resource)]
struct EffectModels {
    bolt: Handle<Mesh>,
    lightning: Handle<StandardMaterial>,
    crescent: Handle<Mesh>,
}

fn make_models(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
) {
    commands.insert_resource(EffectModels {
        bolt: meshes.add(bolt_mesh(5)),
        lightning: materials.add(StandardMaterial {
            base_color: brighter(Color::srgb(0.75, 0.88, 1.0), 9.0),
            unlit: true,
            alpha_mode: AlphaMode::Add,
            cull_mode: None,
            ..default()
        }),
        crescent: meshes.add(crescent_mesh(0.95)),
    });
}

/// How much of something at `at` is felt at the camera, from 0 to 1.
fn felt(camera: Option<Vec3>, at: Vec3) -> f32 {
    camera.map_or(0.0, |camera| {
        (1.0 - camera.distance(at) / FELT_FROM).clamp(0.0, 1.0)
    })
}

#[allow(clippy::too_many_arguments)]
fn show_happening(
    trigger: On<Happened>,
    you: Query<&LocalId, (With<Client>, With<Connected>)>,
    camera: Query<&Transform, With<GameplayCamera>>,
    impact: Option<ResMut<Impact>>,
    models: Option<Res<EffectModels>>,
    mut bursts: Bursts,
    mut commands: Commands,
) {
    let you = local_peer_id(&you);
    let camera = camera.iter().next().map(|camera| camera.translation);
    let mut shake = 0.0_f32;
    let mut kick = None;
    match trigger.event().0 {
        Happening::FoeHurt {
            kind,
            at,
            killed,
            by,
            ..
        } => {
            let stats = kind.stats();
            let middle = at + Vec3::Y * stats.height * 0.55;
            if killed {
                let big = match kind {
                    // The burst that follows shows the rest of a Rumbler.
                    FoeKind::Nibbler | FoeKind::Rumbler => 1.0,
                    FoeKind::Spitter => 1.4,
                    FoeKind::Brute => 2.4,
                    FoeKind::Colossus => 6.0,
                    FoeKind::Rimewing => 1.3,
                    FoeKind::Chanter => 1.7,
                };
                let count = (8.0 * big) as usize;
                bursts.shards(middle, brighter(ICE, 1.1), throw(count, 5.0 + big, 0.9));
                bursts.shards(middle, DEEP_ICE, throw(count / 2, 4.0 + big, 1.1));
                bursts.puffs(
                    middle,
                    SNOW,
                    puffs(
                        3 + big as usize * 2,
                        1.4 * big.sqrt(),
                        (0.5 * big, 1.3 * big),
                        0.8,
                    ),
                );
                if kind == FoeKind::Nibbler {
                    // Its belly was full of embers.
                    bursts.sparks(
                        middle,
                        brighter(Color::srgb(1.0, 0.5, 0.2), 3.0),
                        sparks(5, 3.5, 0.5),
                    );
                } else {
                    bursts.light(
                        middle,
                        brighter(ICE, 1.4).with_alpha(0.6),
                        (0.3, 1.6 * big),
                        0.35,
                    );
                }
                if by.is_some() && by == you {
                    shake = 0.06 * big;
                }
                if kind == FoeKind::Colossus {
                    shake = 0.9;
                    bursts.ring(at + Vec3::Y * 0.2, brighter(ICE, 1.8), (1.0, 14.0), 0.9);
                    bursts.flash_light(middle, ICE, 900_000.0, 40.0, 0.8);
                }
            } else {
                bursts.shards(middle, brighter(ICE, 1.05), throw(4, 4.0, 0.5));
            }
        }
        Happening::HeroHurt { hero, at, damage } => {
            let red = Color::srgb(1.0, 0.45, 0.40);
            bursts.shards(at + Vec3::Y * 0.3, red, throw(5, 3.0, 0.4));
            if Some(hero) == you {
                shake = (0.10 + damage * 0.008).min(0.5);
                kick = Some((camera.map_or(Vec3::Z, |camera| at - camera), 0.15));
            }
        }
        Happening::HeroDown { at, .. } => {
            bursts.puffs(at - Vec3::Y * 0.6, SNOW, puffs(6, 1.6, (0.5, 1.3), 0.8));
            bursts.ring(
                at - Vec3::Y * 0.8,
                Color::srgba(1.0, 0.4, 0.4, 0.8),
                (0.4, 2.6),
                0.6,
            );
        }
        Happening::HeroUp { at, .. } => {
            let feet = at - Vec3::Y * (PLAYER_HEIGHT / 2.0 - 0.1);
            bursts.ring(feet, brighter(SUN, 1.6), (0.3, 2.4), 0.6);
            bursts.light(at, brighter(SUN, 1.5).with_alpha(0.6), (0.4, 1.8), 0.5);
            bursts.sparks(
                at,
                brighter(SUN, 2.6),
                SparkSpray {
                    gravity: -2.0,
                    ..sparks(12, 3.0, 0.8)
                },
            );
        }
        Happening::Burst { kind, at } => match kind {
            MissileKind::Arrow => {
                bursts.sparks(at, brighter(ARROW_COLOR, 2.0), sparks(4, 3.5, 0.25));
            }
            MissileKind::Spark => {
                bursts.light(
                    at,
                    brighter(SPARK_COLOR, 2.2).with_alpha(0.7),
                    (0.3, 2.3),
                    0.24,
                );
                bursts.ring(at, brighter(SPARK_COLOR, 2.0), (0.2, 2.2), 0.26);
                bursts.sparks(at, brighter(SPARK_COLOR, 3.2), sparks(9, 6.0, 0.35));
                bursts.flash_light(at, SPARK_COLOR, 120_000.0, 9.0, 0.22);
            }
            MissileKind::Slush => {
                bursts.shards(at, brighter(SLUSH_COLOR, 1.3), throw(8, 4.5, 0.6));
                bursts.puffs(
                    at,
                    SLUSH_COLOR.with_alpha(0.35),
                    puffs(4, 1.3, (0.4, 1.3), 0.5),
                );
            }
            MissileKind::Boulder => {
                bursts.ring(at, brighter(ICE, 1.8), (0.5, BOULDER_RADIUS), 0.4);
                bursts.shards(at, brighter(ICE, 1.1), throw(16, 7.0, 0.9));
                bursts.shards(at, DEEP_ICE, throw(10, 5.5, 1.1));
                bursts.puffs(at, SNOW, puffs(9, 3.4, (0.7, 2.2), 0.9));
                shake = 0.55 * felt(camera, at);
            }
        },
        Happening::Special { hero, kind, at } => {
            let own = Some(hero) == you;
            let feet = at - Vec3::Y * (PLAYER_HEIGHT / 2.0 - 0.12);
            match kind {
                HeroKind::Kestrel => {
                    bursts.light(
                        at,
                        brighter(ARROW_COLOR, 1.5).with_alpha(0.5),
                        (0.2, 1.2),
                        0.2,
                    );
                    bursts.sparks(at, brighter(ARROW_COLOR, 2.4), sparks(10, 5.0, 0.35));
                    shake = if own { 0.12 } else { 0.0 };
                }
                HeroKind::Tempest => {
                    if let Some(models) = models {
                        let tall = 34.0;
                        commands.spawn((
                            Bolt(0.0),
                            Mesh3d(models.bolt.clone()),
                            MeshMaterial3d(models.lightning.clone()),
                            Transform::from_translation(at)
                                .with_rotation(Quat::from_rotation_y(
                                    rand::rng().random_range(0.0..TAU),
                                ))
                                .with_scale(Vec3::new(20.0, tall, 20.0)),
                            NotShadowCaster,
                            DespawnOnExit(PHASE),
                        ));
                    }
                    let ground = at + Vec3::Y * 0.15;
                    bursts.ring(
                        ground,
                        brighter(SPARK_COLOR, 2.6),
                        (0.4, THUNDER_RADIUS),
                        0.4,
                    );
                    bursts.light(at + Vec3::Y, brighter(SPARK_COLOR, 2.6), (0.6, 3.6), 0.28);
                    bursts.sparks(ground, brighter(SPARK_COLOR, 3.6), sparks(24, 9.0, 0.6));
                    bursts.flash_light(at + Vec3::Y * 3.0, SPARK_COLOR, 2_400_000.0, 40.0, 0.35);
                    bursts.puffs(ground, SNOW, puffs(8, 3.0, (0.6, 1.8), 0.8));
                    shake = 0.5 * felt(camera, at) + if own { 0.1 } else { 0.0 };
                }
                HeroKind::Warden => {
                    bursts.ring(feet, brighter(SUN, 2.2), (0.6, RALLY_RADIUS), 0.7);
                    bursts.ring(feet + Vec3::Y * 0.4, brighter(SUN, 1.5), (0.3, 3.6), 0.4);
                    bursts.light(
                        at + Vec3::Y * 0.6,
                        brighter(SUN, 2.0).with_alpha(0.6),
                        (0.5, 3.2),
                        0.5,
                    );
                    bursts.sparks(
                        at,
                        brighter(SUN, 3.0),
                        SparkSpray {
                            gravity: -3.0,
                            ..sparks(26, 5.0, 1.0)
                        },
                    );
                    bursts.flash_light(at + Vec3::Y, SUN, 520_000.0, 18.0, 0.6);
                    shake = if own { 0.16 } else { 0.0 };
                }
                HeroKind::Bellringer => {
                    for (i, lasts) in [(1.0, 0.55), (0.72, 0.65), (0.45, 0.75)] {
                        let color = brighter(BRONZE, 2.2 * i);
                        bursts.ring(feet + Vec3::Y * 0.1, color, (0.4, TOLL_RADIUS * i), lasts);
                    }
                    bursts.puffs(feet, SNOW, puffs(10, 4.2, (0.6, 1.9), 0.9));
                    bursts.shards(feet, STONE_DUST, throw(10, 5.0, 0.7));
                    bursts.flash_light(at, BRONZE, 260_000.0, 14.0, 0.4);
                    shake = 0.55 * felt(camera, at).powi(2);
                }
            }
        }
        Happening::Slam { at } => {
            let ground = at + Vec3::Y * 0.12;
            bursts.ring(ground, brighter(ICE, 1.8), (0.8, 5.0), 0.5);
            bursts.puffs(ground, SNOW, puffs(14, 5.0, (0.9, 2.8), 1.1));
            bursts.shards(ground, brighter(DEEP_ICE, 1.2), throw(18, 8.0, 1.0));
            shake = 0.95 * felt(camera, at);
        }
        Happening::Roar { at } => {
            let mouth = at + Vec3::Y * FoeKind::Colossus.stats().height * 0.75;
            for (radius, lasts) in [(18.0, 0.8), (13.0, 1.0), (8.0, 1.2)] {
                bursts.ring(mouth, brighter(ICE, 1.8), (1.0, radius), lasts);
            }
            bursts.puffs(mouth, SNOW, puffs(18, 8.0, (0.8, 3.2), 1.3));
            bursts.flash_light(mouth, ICE, 1_200_000.0, 45.0, 1.0);
            shake = 0.9;
        }
        Happening::Song { at } => {
            let feet = at + Vec3::Y * 0.15;
            for (share, lasts) in [(1.0, 0.9), (0.66, 1.05), (0.33, 1.2)] {
                let color = brighter(SONG, 2.4 * share).with_alpha(0.8);
                bursts.ring(feet, color, (0.4, SONG_RADIUS * share), lasts);
            }
            bursts.light(at + Vec3::Y * 2.4, brighter(SONG, 2.4), (0.2, 1.3), 0.7);
            bursts.flash_light(at + Vec3::Y * 2.4, SONG, 260_000.0, 16.0, 0.8);
        }
        Happening::Rumbled { at } => {
            let middle = at + Vec3::Y * 0.6;
            bursts.light(middle, brighter(ICE, 3.0), (0.5, RUMBLE_RADIUS), 0.26);
            bursts.ring(
                at + Vec3::Y * 0.15,
                brighter(ICE, 2.4),
                (0.6, RUMBLE_RADIUS * 1.15),
                0.4,
            );
            bursts.shards(middle, brighter(ICE, 1.3), throw(22, 9.0, 0.9));
            bursts.shards(middle, STONE_DUST, throw(10, 7.0, 1.0));
            bursts.puffs(middle, SNOW, puffs(12, 4.6, (0.8, 2.6), 0.9));
            bursts.flash_light(middle, ICE, 700_000.0, 20.0, 0.35);
            shake = 0.65 * felt(camera, at);
        }
        Happening::Omen(omen) => match omen {
            // The falls crack, far up behind the keep.
            Omen::Icefall => shake = 0.35,
            Omen::Burrow => shake = 0.22,
            Omen::Blizzard => {}
            Omen::Flare => {
                let at = HEARTFIRE + Vec3::Y * 2.0;
                bursts.light(at, brighter(SUN, 3.0), (0.8, 5.5), 0.8);
                bursts.sparks(at, brighter(SUN, 3.4), sparks(40, 9.0, 1.4));
                bursts.ring(at, brighter(SUN, 2.2), (0.8, 12.0), 0.9);
                bursts.flash_light(at + Vec3::Y, SUN, 1_100_000.0, 34.0, 1.0);
            }
        },
        Happening::IceFell { at } => {
            let ground = at + Vec3::Y * 0.12;
            bursts.ring(ground, brighter(ICE, 1.8), (0.4, ICE_RADIUS * 1.2), 0.35);
            bursts.shards(at + Vec3::Y * 0.7, brighter(ICE, 1.15), throw(16, 7.0, 0.9));
            bursts.shards(at + Vec3::Y * 0.4, DEEP_ICE, throw(8, 5.0, 1.0));
            bursts.puffs(ground, SNOW, puffs(8, 3.2, (0.5, 1.7), 0.8));
            shake = 0.45 * felt(camera, at).powi(2);
        }
        Happening::PitOpened { at } => {
            let ground = at + Vec3::Y * 0.2;
            bursts.puffs(ground, SNOW, puffs(16, 3.6, (0.7, 2.4), 1.1));
            bursts.shards(ground, STONE_DUST, throw(18, 7.5, 1.0));
            bursts.shards(ground, brighter(ICE, 1.0), throw(8, 6.0, 1.0));
            bursts.ring(ground, SNOW.with_alpha(0.8), (0.6, PIT_RADIUS * 2.0), 0.5);
            shake = 0.4 * felt(camera, at);
        }
        Happening::EmberTaken { hero, kind, at } => {
            let color = ember_color(kind);
            let feet = at - Vec3::Y * (PLAYER_HEIGHT / 2.0 - 0.12);
            let far = if kind == EmberKind::Warmth { 9.0 } else { 2.6 };
            bursts.ring(feet, brighter(color, 2.2), (0.3, far), 0.6);
            bursts.light(at, brighter(color, 2.4).with_alpha(0.6), (0.3, 2.0), 0.45);
            bursts.sparks(
                at,
                brighter(color, 3.2),
                SparkSpray {
                    gravity: -3.0,
                    ..sparks(22, 4.0, 0.9)
                },
            );
            bursts.flash_light(at, color, 260_000.0, 12.0, 0.45);
            shake = if Some(hero) == you { 0.10 } else { 0.0 };
        }
        Happening::GateHit => {
            let at = GATE.center() - Vec3::Z * 0.6;
            let mut rng = rand::rng();
            let at = at
                + Vec3::new(
                    rng.random_range(-1.8..1.8),
                    rng.random_range(-0.8..0.8),
                    0.0,
                );
            bursts.shards(at, WOOD, throw(5, 4.0, 0.7));
            bursts.puffs(at, SNOW, puffs(2, 0.8, (0.4, 1.0), 0.5));
            shake = 0.16 * felt(camera, at);
        }
        Happening::GateBroke => {
            for x in [-1.8, 0.0, 1.8] {
                let at = GATE.center() + Vec3::X * x;
                bursts.shards(at, WOOD, throw(16, 8.0, 1.2));
                bursts.shards(at, STONE_DUST, throw(5, 5.0, 1.0));
                bursts.puffs(at, SNOW, puffs(7, 3.0, (0.9, 2.6), 1.2));
            }
            bursts.flash_light(
                GATE.center(),
                Color::srgb(1.0, 0.7, 0.4),
                500_000.0,
                22.0,
                0.5,
            );
            shake = 0.75;
        }
        Happening::GateStands => {
            let at = GATE.center();
            bursts.ring(at.with_y(0.15), brighter(SUN, 1.6), (0.6, 4.5), 0.7);
            bursts.sparks(at, brighter(SUN, 2.6), sparks(20, 4.0, 0.8));
        }
        Happening::HeartHit => {
            let at = HEARTFIRE + Vec3::Y * 1.6;
            bursts.sparks(
                at,
                brighter(Color::srgb(1.0, 0.5, 0.2), 3.4),
                sparks(14, 5.0, 0.7),
            );
            bursts.puffs(
                at,
                Color::srgba(0.25, 0.25, 0.30, 0.4),
                puffs(3, 0.8, (0.5, 1.6), 0.8),
            );
            shake = 0.15 * felt(camera, at);
        }
        Happening::Wave { .. } | Happening::BellReady => {}
        Happening::BellRang { .. } => {
            let at = crate::fortress::BELL + Vec3::Y * 3.0;
            bursts.ring(at, brighter(BRONZE, 2.4), (0.8, 16.0), 1.1);
            bursts.ring(at, brighter(BRONZE, 1.6), (0.4, 9.0), 1.3);
            bursts.flash_light(at, BRONZE, 700_000.0, 26.0, 0.9);
            shake = 0.25;
        }
        Happening::Avalanche => shake = 0.85,
        Happening::Dawn => {
            bursts.confetti(HEARTFIRE + Vec3::Y * 3.0, 60, 9.0, Some(SUN));
            bursts.light(
                HEARTFIRE + Vec3::Y * 2.0,
                brighter(SUN, 3.0),
                (1.0, 9.0),
                1.2,
            );
            bursts.flash_light(HEARTFIRE + Vec3::Y * 3.0, SUN, 1_600_000.0, 45.0, 1.4);
        }
        Happening::Fell => {
            let at = HEARTFIRE + Vec3::Y * 1.8;
            bursts.puffs(
                at,
                Color::srgba(0.12, 0.13, 0.18, 0.6),
                puffs(16, 2.4, (1.2, 4.2), 1.6),
            );
            shake = 0.6;
        }
    }
    if let Some(mut impact) = impact {
        if shake > 0.0 {
            impact.shake(shake);
        }
        if let Some((way, amount)) = kick {
            impact.kick(way.normalize_or_zero(), amount);
        }
    }
}

fn fade_bolts(
    time: Res<Time>,
    mut bolts: Query<(Entity, &mut Bolt, &mut Transform, &mut Visibility)>,
    mut commands: Commands,
) {
    for (entity, mut bolt, mut place, mut visibility) in &mut bolts {
        bolt.0 += time.delta_secs();
        if bolt.0 > 0.32 {
            commands.entity(entity).despawn();
            continue;
        }
        // It strikes twice, thinner the second time.
        let on = bolt.0 < 0.11 || (0.15..0.27).contains(&bolt.0);
        visibility.set_if_neq(if on {
            Visibility::Inherited
        } else {
            Visibility::Hidden
        });
        let wide = if bolt.0 < 0.13 { 20.0 } else { 11.0 };
        place.scale.x = wide;
        place.scale.z = wide;
    }
}

fn show_attack(
    trigger: On<AttackSeen>,
    models: Option<Res<EffectModels>>,
    mut bursts: Bursts,
    mut commands: Commands,
) {
    let event = trigger.event();
    let stats = event.kind.stats();
    let turn = Quat::from_rotation_y(event.yaw);
    let Attack::Swing { reach, half_angle } = stats.attack else {
        // Magic leaves with a glint. An arrow is seen to leave the bow.
        if event.kind == HeroKind::Tempest {
            let at = event.at + turn * Vec3::new(0.35, 0.45, -0.6);
            bursts.light(
                at,
                brighter(SPARK_COLOR, 1.6).with_alpha(0.5),
                (0.1, 0.45),
                0.14,
            );
        }
        return;
    };
    let Some(models) = models else {
        return;
    };
    let side = if event.backhand { 1.0 } else { -1.0 };
    let color = match event.kind {
        HeroKind::Bellringer => BRONZE,
        _ => Color::srgb(1.0, 0.94, 0.78),
    };
    // The bell comes straight down, and the sword across.
    let tilt = match event.kind {
        HeroKind::Bellringer => 0.0,
        _ => 0.30 * side,
    };
    commands.spawn((
        Sweep {
            delay: stats.windup_secs * 0.7,
            age: 0.0,
            lasts: 0.20,
            color,
            base: Transform::from_translation(event.at + Vec3::Y * 0.12)
                .with_rotation(turn * Quat::from_rotation_z(tilt))
                .with_scale(Vec3::splat(reach * 0.94)),
            turn: (-side * half_angle * 0.55, side * half_angle * 0.55),
        },
        Mesh3d(models.crescent.clone()),
        Transform::default(),
        Visibility::Hidden,
        NotShadowCaster,
        DespawnOnExit(PHASE),
    ));
}

fn move_sweeps(
    time: Res<Time>,
    mut sweeps: Query<(Entity, &mut Sweep, &mut Transform, &mut Visibility)>,
    mut shared: ResMut<EffectMaterials>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut commands: Commands,
) {
    let dt = time.delta_secs();
    for (entity, mut sweep, mut place, mut visibility) in &mut sweeps {
        if sweep.delay > 0.0 {
            sweep.delay -= dt;
            continue;
        }
        sweep.age += dt;
        let share = sweep.age / sweep.lasts;
        if share >= 1.0 {
            commands.entity(entity).despawn();
            continue;
        }
        let out = 1.0 - (1.0 - share).powi(3);
        let turn = sweep.turn.0.lerp(sweep.turn.1, out);
        *place = sweep.base;
        place.rotation *= Quat::from_rotation_y(turn);
        visibility.set_if_neq(Visibility::Inherited);
        let color = brighter(sweep.color, 1.5).with_alpha(0.75);
        commands.entity(entity).insert(MeshMaterial3d(shared.fading(
            &mut materials,
            color,
            1.0 - share,
        )));
    }
}

fn feel_stomp(
    trigger: On<Stomped>,
    camera: Query<&Transform, With<GameplayCamera>>,
    impact: Option<ResMut<Impact>>,
    mut bursts: Bursts,
) {
    let Stomped { at, heavy } = *trigger.event();
    let size = if heavy { 1.6 } else { 0.6 };
    let count = if heavy { 5 } else { 2 };
    bursts.puffs(
        at + Vec3::Y * 0.1,
        SNOW,
        puffs(count, 1.4 * size, (0.5 * size, 1.4 * size), 0.6),
    );
    if let Some(mut impact) = impact
        && heavy
    {
        let camera = camera.iter().next().map(|camera| camera.translation);
        impact.shake(0.34 * felt(camera, at));
    }
}

/// Cold comes off the big ones, sparks off whoever a song spurs on, and snow off what rolls.
fn breathe_frost(
    time: Res<Time>,
    figures: Query<(&FoeFigure, &Transform)>,
    mut left: Local<f32>,
    mut bursts: Bursts,
) {
    *left -= time.delta_secs();
    if *left > 0.0 {
        return;
    }
    *left = 0.16;
    let mut rng = rand::rng();
    for (figure, place) in &figures {
        let stats = figure.kind.stats();
        let mut around = |share: std::ops::Range<f32>| {
            let up = rng.random_range(share) * stats.height;
            let out = Vec2::from_angle(rng.random_range(0.0..TAU)) * stats.radius * 0.8;
            place.transform_point(Vec3::new(out.x, up, out.y))
        };
        if figure.hurried {
            let rising = SparkSpray {
                gravity: -3.0,
                ..sparks(1, 0.8, 0.55)
            };
            bursts.sparks(around(0.1..0.9), brighter(SONG, 3.0), rising);
        }
        if figure.act == Act::Roll {
            let behind = place.translation + Vec3::Y * 0.15;
            bursts.puffs(behind, SNOW, puffs(2, 1.2, (0.4, 1.2), 0.7));
            continue;
        }
        let at = around(0.45..0.95);
        let chance = match figure.kind {
            FoeKind::Colossus => 1.0,
            _ if figure.champion => 0.6,
            FoeKind::Brute => 0.25,
            _ => continue,
        };
        if rng.random_range(0.0..1.0) > chance {
            continue;
        }
        let size = stats.radius * 0.5;
        bursts.puffs(
            at,
            SNOW.with_alpha(0.20),
            PuffBurst {
                spread_y: -0.5,
                lift: -0.3,
                ..puffs(1, 0.4, (size, size * 2.4), 1.1)
            },
        );
    }
}

/// Whoever picked up a Blaze burns with it.
fn blaze(
    time: Res<Time>,
    timeline: Res<LocalTimeline>,
    heroes: Query<(&Vitals, &Transform), With<Hero>>,
    mut left: Local<f32>,
    mut bursts: Bursts,
) {
    *left -= time.delta_secs();
    if *left > 0.0 {
        return;
    }
    *left = 0.05;
    let mut rng = rand::rng();
    let color = brighter(ember_color(EmberKind::Blaze), 3.4);
    for (vitals, place) in &heroes {
        if vitals.is_up() && vitals.blaze_left(timeline.tick()) > 0 {
            let out = Vec2::from_angle(rng.random_range(0.0..TAU)) * 0.42;
            let up = rng.random_range(-0.8..0.5);
            let at = place.translation + Vec3::new(out.x, up, out.y);
            let rising = SparkSpray {
                gravity: -4.0,
                ..sparks(1, 0.7, 0.5)
            };
            bursts.sparks(at, color, rising);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_happens_far_away_isnt_felt() {
        assert!((felt(Some(Vec3::ZERO), Vec3::ZERO) - 1.0).abs() < 1e-6);
        assert!(felt(Some(Vec3::ZERO), Vec3::X * 15.0) > 0.4);
        assert!(felt(Some(Vec3::ZERO), Vec3::X * 90.0).abs() < 1e-6);
        assert!(felt(None, Vec3::ZERO).abs() < 1e-6);
    }
}
