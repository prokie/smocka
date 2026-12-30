//! Sparks, wooden shield splinters, impact camera shake/freeze and pickup shimmer bursts using
//! [`EffectMaterials`] and [`Impact`].

use std::collections::HashMap;
use std::f32::consts::PI;

use bevy::asset::RenderAssetUsages;
use bevy::mesh::{Indices, PrimitiveTopology};
use bevy::prelude::*;
use lightyear::prelude::{Client, Connected, LocalId, LocalTimeline, Tick};
use rand::RngExt;

use crate::PHASE;
use crate::body::{CombatState, Fighter, Gear, Health, SwingPhase};
use crate::combat::{BLADE_MIN_REACH, HitKind, MeleeCombatFeedback, active_sweep_curve};
use crate::loadout::WeaponKind;
use crate::pickups::LocalPickupTaken;
use smocka_shared::minigames::bursts::spawn_flash_light;
use smocka_shared::minigames::effect_materials::EffectMaterials;
use smocka_shared::minigames::impact::{Impact, unfrozen};
use smocka_shared::minigames::lighting::brighter;
use smocka_shared::players::local_peer_id;

const GLINT_LIFETIME: f32 = 0.11;

#[derive(Resource, Default)]
struct SwingVfxState {
    slash_meshes: HashMap<WeaponKind, Handle<Mesh>>,
    thrust_mesh: Option<Handle<Mesh>>,
    glint_mesh: Option<Handle<Mesh>>,
    ring_mesh: Option<Handle<Mesh>>,
    last_glint: HashMap<Entity, Tick>,
    last_slash: HashMap<Entity, Tick>,
}

#[derive(Clone, Copy)]
enum SwingVfxMotion {
    /// Crescent slash rotating smoothly along [`active_sweep_curve`] across the weapon's true arc.
    Slash {
        base_rot: Quat,
        start_yaw: f32,
        end_yaw: f32,
        sweep_duration: f32,
    },
    /// Spear thrust streak extending along `-Z` from [`BLADE_MIN_REACH`] to full `reach`.
    Thrust {
        max_length: f32,
        sweep_duration: f32,
    },
}

#[derive(Component)]
struct SlashVfx {
    age: f32,
    lifetime: f32,
    base_scale: Vec3,
    color: Color,
    motion: SwingVfxMotion,
}

#[derive(Component)]
struct GlintVfx {
    age: f32,
    lifetime: f32,
    color: Color,
    max_scale: f32,
}

#[derive(Component)]
struct ImpactRingVfx {
    age: f32,
    lifetime: f32,
    max_scale: f32,
    color: Color,
}

#[derive(Component)]
struct Particle {
    velocity: Vec3,
    age: f32,
    lifetime: f32,
    gravity: f32,
    color: Color,
    fade: bool,
}

pub(super) struct EffectsPlugin;

impl Plugin for EffectsPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<SwingVfxState>();
        app.add_observer(on_combat_feedback);
        app.add_observer(on_pickup_taken);
        app.add_systems(OnExit(PHASE), clear_swing_vfx_state);
        app.add_systems(
            Update,
            (step_particles, spawn_swing_vfx, step_swing_vfx)
                .run_if(unfrozen)
                .run_if(in_state(PHASE)),
        );
    }
}

fn clear_swing_vfx_state(mut state: ResMut<SwingVfxState>) {
    state.last_glint.clear();
    state.last_slash.clear();
}

/// Double-sided curved crescent slash ribbon in the XZ plane, centred around `-Z` and spanning
/// `±ribbon_half_arc` radians out to unit radius `1.0`.
fn slash_arc_mesh(ribbon_half_arc: f32) -> Mesh {
    const SEGMENTS: usize = 12;
    const OUTER_R: f32 = 1.0;
    const INNER_R: f32 = 0.56;

    let mut positions = Vec::with_capacity((SEGMENTS + 1) * 2);
    let mut normals = Vec::with_capacity((SEGMENTS + 1) * 2);
    for i in 0..=SEGMENTS {
        let u = i as f32 / SEGMENTS as f32;
        let angle = -ribbon_half_arc + u * (2.0 * ribbon_half_arc);
        // Taper the blade width cleanly toward both ends of the crescent.
        let taper = (u * PI).sin().powf(0.65);
        let inner = OUTER_R - (OUTER_R - INNER_R) * taper;
        let sin = angle.sin();
        let cos = angle.cos();
        positions.push([sin * inner, 0.0, -cos * inner]);
        positions.push([sin * OUTER_R, 0.0, -cos * OUTER_R]);
        normals.push([0.0, 1.0, 0.0]);
        normals.push([0.0, 1.0, 0.0]);
    }

    let mut indices = Vec::with_capacity(SEGMENTS * 12);
    for i in 0..SEGMENTS {
        let base = (i * 2) as u32;
        // Top face
        indices.extend_from_slice(&[base, base + 2, base + 1, base + 1, base + 2, base + 3]);
        // Bottom face (double-sided so single-sided fading materials never backface-cull)
        indices.extend_from_slice(&[base, base + 1, base + 2, base + 1, base + 3, base + 2]);
    }

    let mut mesh = Mesh::new(
        PrimitiveTopology::TriangleList,
        RenderAssetUsages::RENDER_WORLD,
    );
    mesh.insert_attribute(Mesh::ATTRIBUTE_POSITION, positions);
    mesh.insert_attribute(Mesh::ATTRIBUTE_NORMAL, normals);
    mesh.insert_indices(Indices::U32(indices));
    mesh
}

/// Double-sided tapered thrust streak along `-Z` for spears.
fn thrust_streak_mesh() -> Mesh {
    let positions = vec![
        [0.0, 0.0, 0.0],
        [-0.14, 0.0, -0.35],
        [0.14, 0.0, -0.35],
        [0.0, 0.0, -1.0],
    ];
    let normals = vec![[0.0, 1.0, 0.0]; 4];
    let indices = vec![
        // Top faces
        0, 2, 1, 1, 2, 3, // Bottom faces
        0, 1, 2, 1, 3, 2,
    ];
    let mut mesh = Mesh::new(
        PrimitiveTopology::TriangleList,
        RenderAssetUsages::RENDER_WORLD,
    );
    mesh.insert_attribute(Mesh::ATTRIBUTE_POSITION, positions);
    mesh.insert_attribute(Mesh::ATTRIBUTE_NORMAL, normals);
    mesh.insert_indices(Indices::U32(indices));
    mesh
}

/// Double-sided flat circular shock-ring in the XY plane for melee impact bursts.
fn impact_ring_mesh() -> Mesh {
    const SEGMENTS: usize = 16;
    const INNER_R: f32 = 0.70;
    const OUTER_R: f32 = 1.0;

    let mut positions = Vec::with_capacity((SEGMENTS + 1) * 2);
    let mut normals = Vec::with_capacity((SEGMENTS + 1) * 2);
    for i in 0..=SEGMENTS {
        let angle = (i as f32 / SEGMENTS as f32) * std::f32::consts::TAU;
        let (sin, cos) = angle.sin_cos();
        positions.push([cos * INNER_R, sin * INNER_R, 0.0]);
        positions.push([cos * OUTER_R, sin * OUTER_R, 0.0]);
        normals.push([0.0, 0.0, 1.0]);
        normals.push([0.0, 0.0, 1.0]);
    }

    let mut indices = Vec::with_capacity(SEGMENTS * 12);
    for i in 0..SEGMENTS {
        let base = (i * 2) as u32;
        indices.extend_from_slice(&[base, base + 1, base + 2, base + 1, base + 3, base + 2]);
        indices.extend_from_slice(&[base, base + 2, base + 1, base + 1, base + 2, base + 3]);
    }

    let mut mesh = Mesh::new(
        PrimitiveTopology::TriangleList,
        RenderAssetUsages::RENDER_WORLD,
    );
    mesh.insert_attribute(Mesh::ATTRIBUTE_POSITION, positions);
    mesh.insert_attribute(Mesh::ATTRIBUTE_NORMAL, normals);
    mesh.insert_indices(Indices::U32(indices));
    mesh
}

#[derive(Clone, Copy)]
struct Burst {
    center: Vec3,
    count: usize,
    speed: f32,
    size: f32,
    color: Color,
    glowing: bool,
}

fn spawn_burst(
    commands: &mut Commands,
    meshes: &mut Assets<Mesh>,
    materials: &mut Assets<StandardMaterial>,
    effect_mats: &mut EffectMaterials,
    burst: Burst,
) {
    let mut rng = rand::rng();
    let mesh = meshes.add(Sphere::new(burst.size).mesh().ico(0).unwrap());
    let mat = if burst.glowing {
        effect_mats.glowing(materials, burst.color)
    } else {
        effect_mats.lit(materials, burst.color, 0.45)
    };
    for _ in 0..burst.count {
        let dir = Vec3::new(
            rng.random_range(-1.0..1.0),
            rng.random_range(0.1..1.2),
            rng.random_range(-1.0..1.0),
        )
        .normalize_or(Vec3::Y);
        commands.spawn((
            Particle {
                velocity: dir * burst.speed * rng.random_range(0.55..1.25),
                age: 0.0,
                lifetime: rng.random_range(0.25..0.55),
                gravity: if burst.glowing { 6.0 } else { 14.0 },
                color: burst.color,
                fade: !burst.glowing,
            },
            Mesh3d(mesh.clone()),
            MeshMaterial3d(mat.clone()),
            Transform::from_translation(burst.center),
            DespawnOnExit(PHASE),
        ));
    }
}

#[allow(clippy::too_many_arguments)]
fn on_combat_feedback(
    trigger: On<MeleeCombatFeedback>,
    local_client: Query<&LocalId, (With<Client>, With<Connected>)>,
    fighters: Query<(&Fighter, &Transform)>,
    mut impact: ResMut<Impact>,
    mut vfx_state: ResMut<SwingVfxState>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut effect_mats: ResMut<EffectMaterials>,
    mut commands: Commands,
) {
    let event = trigger.event().0;
    let you = local_peer_id(&local_client);
    let is_attacker = you == Some(event.attacker);
    let is_defender = you == Some(event.defender);
    let involved = is_attacker || is_defender;
    let heavy = event.weapon.is_two_handed() || event.weapon == WeaponKind::Mace;
    let pos_of = |peer| {
        fighters
            .iter()
            .find(|(f, _)| f.owner == peer)
            .map(|(_, tf)| tf.translation)
    };
    let strike_dir = pos_of(event.attacker)
        .zip(pos_of(event.defender))
        .and_then(|(a, d)| (d - a).with_y(0.0).try_normalize());
    let burst = match event.kind {
        HitKind::Clean => {
            if involved {
                let freeze = if heavy { 0.035 } else { 0.020 };
                impact.hitstop(freeze, 0.35);
                if let Some(dir) = strike_dir {
                    let strength = if is_defender {
                        if heavy { 0.85 } else { 0.65 }
                    } else if heavy {
                        0.45
                    } else {
                        0.30
                    };
                    impact.kick(dir, strength);
                }
            }
            Burst {
                center: event.position,
                count: 10,
                speed: 4.2,
                size: 0.06,
                color: Color::srgb(0.88, 0.16, 0.14),
                glowing: false,
            }
        }
        HitKind::Blocked => {
            if involved {
                impact.shake(0.22);
                if let Some(dir) = strike_dir {
                    // Defender absorbs a push along the blow; attacker feels weapon recoil back.
                    let kick_dir = if is_defender { dir } else { -dir };
                    impact.kick(kick_dir, 0.45);
                }
            }
            spawn_flash_light(
                &mut commands,
                PHASE,
                event.position,
                Color::srgb(1.0, 0.85, 0.45),
                55_000.0,
                5.0,
                0.18,
            );
            Burst {
                center: event.position,
                count: 9,
                speed: 5.5,
                size: 0.035,
                color: brighter(Color::srgb(1.0, 0.85, 0.45), 3.0),
                glowing: true,
            }
        }
        HitKind::Parried => {
            if involved {
                impact.hitstop(0.045, 0.50);
                if let Some(dir) = strike_dir {
                    // Both feel the blade snapped back toward the attacker.
                    let strength = if is_attacker { 0.85 } else { 0.55 };
                    impact.kick(-dir, strength);
                }
            }
            spawn_flash_light(
                &mut commands,
                PHASE,
                event.position,
                Color::srgb(1.0, 0.92, 0.35),
                110_000.0,
                7.0,
                0.28,
            );
            Burst {
                center: event.position,
                count: 18,
                speed: 7.2,
                size: 0.045,
                color: brighter(Color::srgb(1.0, 0.92, 0.35), 4.0),
                glowing: true,
            }
        }
        HitKind::ShieldBroken => {
            if involved {
                impact.hitstop(0.045, 0.65);
                if let Some(dir) = strike_dir {
                    impact.kick(dir, if is_defender { 1.0 } else { 0.50 });
                }
            }
            spawn_flash_light(
                &mut commands,
                PHASE,
                event.position,
                Color::srgb(1.0, 0.65, 0.25),
                85_000.0,
                6.5,
                0.28,
            );
            Burst {
                center: event.position,
                count: 16,
                speed: 6.0,
                size: 0.075,
                color: Color::srgb(0.55, 0.36, 0.20),
                glowing: false,
            }
        }
        HitKind::KnockedOut => {
            if involved {
                impact.knockout(0.80);
                if let Some(dir) = strike_dir {
                    impact.kick(dir, if is_defender { 1.0 } else { 0.50 });
                }
            } else {
                impact.shake(0.30);
            }
            spawn_flash_light(
                &mut commands,
                PHASE,
                event.position + Vec3::Y * 0.4,
                Color::srgb(1.0, 0.28, 0.18),
                120_000.0,
                8.5,
                0.38,
            );
            Burst {
                center: event.position,
                count: 22,
                speed: 7.0,
                size: 0.075,
                color: brighter(Color::srgb(1.0, 0.35, 0.20), 2.8),
                glowing: true,
            }
        }
    };
    spawn_burst(
        &mut commands,
        &mut meshes,
        &mut materials,
        &mut effect_mats,
        burst,
    );

    if let Some((ring_color, max_scale, lifetime)) = match event.kind {
        HitKind::Clean => Some((Color::srgba(1.0, 0.72, 0.65, 0.78), 0.50, 0.14)),
        HitKind::Blocked => Some((Color::srgba(1.0, 0.88, 0.45, 0.82), 0.48, 0.15)),
        HitKind::Parried => Some((Color::srgba(1.0, 0.94, 0.35, 0.95), 0.74, 0.22)),
        HitKind::ShieldBroken => Some((Color::srgba(1.0, 0.62, 0.22, 0.90), 0.78, 0.22)),
        HitKind::KnockedOut => None,
    } {
        let ring_mesh = vfx_state
            .ring_mesh
            .get_or_insert_with(|| meshes.add(impact_ring_mesh()))
            .clone();
        let mat = effect_mats.fading(&mut materials, ring_color, 1.0);
        // Spawn a crossed pair of tilted shock-rings so the burst reads clearly from every angle.
        for rot in [
            Quat::from_euler(EulerRot::YXZ, 0.4, 0.35, 0.0),
            Quat::from_euler(EulerRot::YXZ, -1.1, -0.35, 0.0),
        ] {
            commands.spawn((
                ImpactRingVfx {
                    age: 0.0,
                    lifetime,
                    max_scale,
                    color: ring_color,
                },
                Mesh3d(ring_mesh.clone()),
                MeshMaterial3d(mat.clone()),
                Transform::from_translation(event.position)
                    .with_rotation(rot)
                    .with_scale(Vec3::splat(max_scale * 0.2)),
                DespawnOnExit(PHASE),
            ));
        }
    }
}

fn on_pickup_taken(
    trigger: On<LocalPickupTaken>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut effect_mats: ResMut<EffectMaterials>,
    mut commands: Commands,
) {
    let pos = trigger.event().0.position;
    spawn_flash_light(
        &mut commands,
        PHASE,
        pos + Vec3::Y * 0.3,
        Color::srgb(1.0, 0.88, 0.35),
        55_000.0,
        5.5,
        0.25,
    );
    spawn_burst(
        &mut commands,
        &mut meshes,
        &mut materials,
        &mut effect_mats,
        Burst {
            center: pos,
            count: 10,
            speed: 3.2,
            size: 0.045,
            color: brighter(Color::srgb(1.0, 0.88, 0.35), 3.0),
            glowing: true,
        },
    );
}

fn step_particles(
    time: Res<Time>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut effect_mats: ResMut<EffectMaterials>,
    mut particles: Query<(
        Entity,
        &mut Particle,
        &mut Transform,
        &mut MeshMaterial3d<StandardMaterial>,
    )>,
    mut commands: Commands,
) {
    let dt = time.delta_secs();
    for (entity, mut p, mut tf, mut mat) in &mut particles {
        p.age += dt;
        if p.age >= p.lifetime {
            commands.entity(entity).despawn();
            continue;
        }
        p.velocity.y -= p.gravity * dt;
        tf.translation += p.velocity * dt;
        let left = 1.0 - p.age / p.lifetime;
        tf.scale = Vec3::splat(left.max(0.15));
        if p.fade {
            mat.0 = effect_mats.fading(&mut materials, p.color, left);
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn spawn_swing_vfx(
    fixed: Res<Time<Fixed>>,
    timeline: Res<LocalTimeline>,
    fighters: Query<(Entity, &Transform, &Gear, &CombatState, &Health), With<Fighter>>,
    mut state: ResMut<SwingVfxState>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut effect_mats: ResMut<EffectMaterials>,
    mut commands: Commands,
) {
    let tick = timeline.tick();
    let fixed_dt = fixed.timestep().as_secs_f32();
    for (entity, tf, gear, combat, health) in &fighters {
        if !health.is_alive() {
            continue;
        }
        let Some(start) = combat.swing_start else {
            continue;
        };
        let elapsed = ((tick - start).max(0) as f32 + fixed.overstep_fraction()) * fixed_dt;
        let Some(phase) = combat.swing_phase_at(elapsed) else {
            continue;
        };
        let weapon = combat.swing_weapon;
        let side = if combat.swing_side >= 0 { 1.0 } else { -1.0 };

        match phase {
            SwingPhase::Windup(t) if t >= 0.70 => {
                if state.last_glint.get(&entity) == Some(&start) {
                    continue;
                }
                state.last_glint.insert(entity, start);
                let mesh = state
                    .glint_mesh
                    .get_or_insert_with(|| meshes.add(Sphere::new(1.0).mesh().ico(0).unwrap()))
                    .clone();
                let heavy = weapon.is_two_handed() || weapon == WeaponKind::Mace;
                let color = if heavy {
                    Color::srgba(1.0, 0.90, 0.45, 0.92)
                } else {
                    Color::srgba(0.95, 0.97, 1.0, 0.72)
                };
                let max_scale = if heavy { 0.16 } else { 0.10 };
                let local_offset = if weapon == WeaponKind::Spear {
                    Vec3::new(0.45, 0.35, 0.25)
                } else {
                    Vec3::new(0.55 * side, 0.55, 0.05)
                };
                let world_pos = tf.translation + tf.rotation * local_offset;
                let mat = effect_mats.fading(&mut materials, color, 1.0);
                commands.spawn((
                    GlintVfx {
                        age: 0.0,
                        lifetime: GLINT_LIFETIME,
                        color,
                        max_scale,
                    },
                    Mesh3d(mesh),
                    MeshMaterial3d(mat),
                    Transform::from_translation(world_pos).with_scale(Vec3::splat(max_scale * 0.4)),
                    DespawnOnExit(PHASE),
                ));
            }
            SwingPhase::Active(_) => {
                if state.last_slash.get(&entity) == Some(&start) {
                    continue;
                }
                state.last_slash.insert(entity, start);
                let stats = weapon.stats();
                let heavy = weapon.is_two_handed() || weapon == WeaponKind::Mace;
                let color = if heavy {
                    Color::srgba(1.0, 0.94, 0.80, 0.75)
                } else {
                    Color::srgba(0.92, 0.96, 1.0, 0.62)
                };
                let mat = effect_mats.fading(&mut materials, color, 1.0);
                let origin = tf.translation + Vec3::Y * 0.25;

                if weapon == WeaponKind::Spear {
                    let mesh = state
                        .thrust_mesh
                        .get_or_insert_with(|| meshes.add(thrust_streak_mesh()))
                        .clone();
                    let max_length = (stats.reach - BLADE_MIN_REACH).max(0.25);
                    let forward = tf.rotation * Vec3::NEG_Z;
                    let init_scale = Vec3::new(1.0, 1.0, max_length * 0.15);
                    commands.spawn((
                        SlashVfx {
                            age: 0.0,
                            lifetime: stats.active_secs * 1.15,
                            base_scale: Vec3::ONE,
                            color,
                            motion: SwingVfxMotion::Thrust {
                                max_length,
                                sweep_duration: stats.active_secs,
                            },
                        },
                        Mesh3d(mesh),
                        MeshMaterial3d(mat),
                        Transform::from_translation(origin + forward * BLADE_MIN_REACH)
                            .with_rotation(tf.rotation)
                            .with_scale(init_scale),
                        DespawnOnExit(PHASE),
                    ));
                } else {
                    let half_arc = stats.cone_half_angle_deg.to_radians();
                    let ribbon_half = half_arc * 0.5;
                    let mesh = state
                        .slash_meshes
                        .entry(weapon)
                        .or_insert_with(|| meshes.add(slash_arc_mesh(ribbon_half)))
                        .clone();
                    let reach_scale = stats.reach;
                    let lead_scale = Vec3::new(reach_scale, 1.0, reach_scale);
                    let lead_roll = Quat::from_rotation_z(0.16 * side);
                    let start_yaw = -(half_arc - ribbon_half) * side;
                    let end_yaw = (half_arc - ribbon_half) * side;
                    let lead_base_rot = tf.rotation * lead_roll;
                    let _ = gear;
                    // Leading steel-bright edge arc sweeping cleanly inside `±cone_half_angle_deg`
                    // at the weapon's true `reach`.
                    commands.spawn((
                        SlashVfx {
                            age: 0.0,
                            lifetime: stats.active_secs,
                            base_scale: lead_scale,
                            color,
                            motion: SwingVfxMotion::Slash {
                                base_rot: lead_base_rot,
                                start_yaw,
                                end_yaw,
                                sweep_duration: stats.active_secs,
                            },
                        },
                        Mesh3d(mesh.clone()),
                        MeshMaterial3d(mat),
                        Transform::from_translation(origin)
                            .with_rotation(lead_base_rot * Quat::from_rotation_y(start_yaw))
                            .with_scale(lead_scale),
                        DespawnOnExit(PHASE),
                    ));

                    // Wider translucent trailing wake slightly behind the blade.
                    let wake_color = color.with_alpha(color.alpha() * 0.50);
                    let wake_mat = effect_mats.fading(&mut materials, wake_color, 1.0);
                    let wake_scale = Vec3::new(stats.reach * 0.96, 1.0, stats.reach * 0.96);
                    let wake_base_rot = tf.rotation * Quat::from_rotation_z(0.12 * side);
                    let wake_life = stats.active_secs * 1.35;
                    commands.spawn((
                        SlashVfx {
                            age: 0.0,
                            lifetime: wake_life,
                            base_scale: wake_scale,
                            color: wake_color,
                            motion: SwingVfxMotion::Slash {
                                base_rot: wake_base_rot,
                                start_yaw,
                                end_yaw,
                                sweep_duration: wake_life,
                            },
                        },
                        Mesh3d(mesh),
                        MeshMaterial3d(wake_mat),
                        Transform::from_translation(origin + Vec3::Y * 0.02)
                            .with_rotation(wake_base_rot * Quat::from_rotation_y(start_yaw))
                            .with_scale(wake_scale),
                        DespawnOnExit(PHASE),
                    ));

                    // Heavy weapons shed a few bright steel-air spark motes along the outer arc.
                    if heavy {
                        let spark_pos = origin
                            + tf.rotation * Vec3::new(0.25 * side, 0.05, -stats.reach * 0.85);
                        spawn_burst(
                            &mut commands,
                            &mut meshes,
                            &mut materials,
                            &mut effect_mats,
                            Burst {
                                center: spark_pos,
                                count: 4,
                                speed: 3.4,
                                size: 0.025,
                                color: brighter(Color::srgb(1.0, 0.90, 0.55), 3.0),
                                glowing: true,
                            },
                        );
                    }
                }
            }
            _ => {}
        }
    }
}

type SlashVfxRow<'w> = (
    Entity,
    &'w mut SlashVfx,
    &'w mut Transform,
    &'w mut MeshMaterial3d<StandardMaterial>,
);
type GlintVfxRow<'w> = (
    Entity,
    &'w mut GlintVfx,
    &'w mut Transform,
    &'w mut MeshMaterial3d<StandardMaterial>,
);
type ImpactRingVfxRow<'w> = (
    Entity,
    &'w mut ImpactRingVfx,
    &'w mut Transform,
    &'w mut MeshMaterial3d<StandardMaterial>,
);

fn step_swing_vfx(
    time: Res<Time>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut effect_mats: ResMut<EffectMaterials>,
    mut slashes: Query<SlashVfxRow>,
    mut glints: Query<GlintVfxRow, (Without<SlashVfx>, Without<ImpactRingVfx>)>,
    mut rings: Query<ImpactRingVfxRow, (Without<SlashVfx>, Without<GlintVfx>)>,
    mut commands: Commands,
) {
    let dt = time.delta_secs();
    for (entity, mut slash, mut tf, mut mat) in &mut slashes {
        slash.age += dt;
        if slash.age >= slash.lifetime {
            commands.entity(entity).despawn();
            continue;
        }
        let left = (1.0 - slash.age / slash.lifetime).clamp(0.0, 1.0);
        match slash.motion {
            SwingVfxMotion::Slash {
                base_rot,
                start_yaw,
                end_yaw,
                sweep_duration,
            } => {
                let sweep_t = (slash.age / sweep_duration.max(1e-4)).clamp(0.0, 1.0);
                let yaw = start_yaw + (end_yaw - start_yaw) * active_sweep_curve(sweep_t);
                tf.rotation = base_rot * Quat::from_rotation_y(yaw);
                let grow = 1.0 + (1.0 - left) * 0.04;
                tf.scale = slash.base_scale * Vec3::new(grow, 1.0, grow);
            }
            SwingVfxMotion::Thrust {
                max_length,
                sweep_duration,
            } => {
                let sweep_t = (slash.age / sweep_duration.max(1e-4)).clamp(0.0, 1.0);
                let length = max_length * (0.15 + 0.85 * active_sweep_curve(sweep_t));
                tf.scale = Vec3::new(1.0, 1.0, length);
            }
        }
        mat.0 = effect_mats.fading(&mut materials, slash.color, left);
    }

    for (entity, mut glint, mut tf, mut mat) in &mut glints {
        glint.age += dt;
        if glint.age >= glint.lifetime {
            commands.entity(entity).despawn();
            continue;
        }
        let p = (glint.age / glint.lifetime).clamp(0.0, 1.0);
        let pulse = (p * PI).sin();
        tf.scale = Vec3::splat((glint.max_scale * (0.35 + 0.65 * pulse)).max(0.02));
        mat.0 = effect_mats.fading(&mut materials, glint.color, (1.0 - p).max(0.05));
    }

    for (entity, mut ring, mut tf, mut mat) in &mut rings {
        ring.age += dt;
        if ring.age >= ring.lifetime {
            commands.entity(entity).despawn();
            continue;
        }
        let p = (ring.age / ring.lifetime).clamp(0.0, 1.0);
        let expand = 1.0 - (1.0 - p).powi(2);
        tf.scale = Vec3::splat((ring.max_scale * (0.20 + 0.80 * expand)).max(0.05));
        mat.0 = effect_mats.fading(&mut materials, ring.color, (1.0 - p).max(0.05));
    }
}
