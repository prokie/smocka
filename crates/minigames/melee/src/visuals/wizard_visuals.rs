//! Local-only 3D visuals for Fallen Wizards and their world-shaking spells:
//! - Floating wizard avatars (`.glb` robes, arms, staff and spellbook, and a turning rune circle).
//! - Live arcane targeting reticle on the arena floor for the local wizard.
//! - Interactive courtyard props (barrels, crates, loose stone blocks) that physically explode
//!   skyward, orbit inside gravity vortices, bounce off arena walls, and crash back down.
//! - World-movement terrain eruptions: heaving arena stone slabs for Meteors, towering jagged
//!   glacial crystal spires for Frostquakes, roaring tornado funnels for Vortices, sky meteors,
//!   lightning pillars, shockwave domes, flash lights, slowed-fighter frost rings, and camera shake.

use std::f32::consts::{PI, TAU};

use avian3d::prelude::SpatialQuery;
use bevy::light::NotShadowCaster;
use bevy::prelude::*;
use lightyear::prelude::input::native::InputMarker;
use lightyear::prelude::{LocalTimeline, Tick};
use rand::RngExt;

use crate::PHASE;
use crate::arena::ArenaId;
use crate::body::{CombatState, Fighter, FighterState, Health};
use crate::config::{
    ARENA_HALF_X, ARENA_HALF_Z, FROSTQUAKE_IMPACT_DELAY_SECS, FROSTQUAKE_RADIUS,
    METEOR_IMPACT_DELAY_SECS, METEOR_RADIUS, VORTEX_DURATION_SECS, VORTEX_RADIUS,
};
use crate::melee_input::{LookAngles, MeleeInput};
use crate::visuals::knights::{FOREARM_LEN, UPPER_ARM_LEN, place_limb, solve_two_bone_ik};
use crate::wizard::{LocalWizardSpell, SpellKind, SpellPhase, WizardState, resolve_spell_target};
use smocka_shared::camera::GameplayCamera;
use smocka_shared::minigames::bursts::spawn_flash_light;
use smocka_shared::minigames::effect_materials::EffectMaterials;
use smocka_shared::minigames::gltf_models::{TeamColorTint, attach_glb_or_mesh};
use smocka_shared::minigames::impact::{Impact, unfrozen};
use smocka_shared::minigames::lighting::brighter;
use smocka_shared::minigames::model::Model;
use smocka_shared::players::player_color;

const METEOR_COLOR: Color = Color::srgb(1.0, 0.42, 0.10);
const METEOR_CORE_COLOR: Color = Color::srgb(1.0, 0.86, 0.36);
const VORTEX_COLOR: Color = Color::srgb(0.66, 0.30, 1.0);
const VORTEX_ACCENT: Color = Color::srgb(0.32, 0.86, 1.0);
const FROST_COLOR: Color = Color::srgb(0.30, 0.88, 1.0);
const FROST_CORE_COLOR: Color = Color::srgb(0.82, 0.97, 1.0);

const PROP_GRAVITY: f32 = 19.5;
const PROP_BOUNCE: f32 = 0.42;
const PROP_FRICTION: f32 = 0.78;
const PROP_WALL_MARGIN: f32 = 0.6;
const CAST_ANIM_SECS: f32 = 0.35;

// These match the models: see `tools/make_wizard_models.py`.
/// The right shoulder. The left one is its mirror image.
const WIZARD_SHOULDER: Vec3 = Vec3::new(0.25, 0.24, -0.02);
/// How far up the staff its crystal is.
const ORB_HEIGHT: f32 = 0.90;
const ORB_SIZE: Vec3 = Vec3::new(0.105, 0.135, 0.105);
const ORB_COLOR: Color = Color::srgb(0.78, 0.48, 1.0);
/// Just below the boots.
const HALO_Y: f32 = -0.95;

/// The models a wizard is put together from.
#[derive(Clone, Copy)]
enum WizardPart {
    /// Everything that doesn't move by itself, from the hat to the boots.
    Body,
    /// From the shoulder along `-Z` to the elbow, for either side.
    UpperArm,
    /// From the elbow along `-Z` to a fist round something upright, for either side.
    Forearm,
    /// Along `+Y`, held at its origin.
    Staff,
    /// Open, with its pages up and its reader towards `+Z`.
    Tome,
    /// The rune circle below its feet.
    Halo,
}

impl WizardPart {
    const fn glb_path(self) -> &'static str {
        match self {
            Self::Body => "minigames/melee/wizard.glb",
            Self::UpperArm => "minigames/melee/wizard_upper_arm.glb",
            Self::Forearm => "minigames/melee/wizard_forearm.glb",
            Self::Staff => "minigames/melee/wizard_staff.glb",
            Self::Tome => "minigames/melee/wizard_tome.glb",
            Self::Halo => "minigames/melee/wizard_halo.glb",
        }
    }

    /// A plain version in simple shapes, for when the `.glb` is missing.
    fn fallback(self, color: Color) -> Model {
        const DARK: Color = Color::srgb(0.17, 0.14, 0.33);
        const GOLD: Color = Color::srgb(0.86, 0.68, 0.24);
        const WOOD: Color = Color::srgb(0.36, 0.22, 0.12);
        const PAPER: Color = Color::srgb(0.93, 0.86, 0.69);
        let mut m = Model::default();
        match self {
            Self::Body => {
                m.add(
                    Cone::new(0.44, 1.32),
                    color,
                    Transform::from_xyz(0.0, -0.10, 0.0),
                );
                m.add(Sphere::new(0.24), DARK, Transform::from_xyz(0.0, 0.52, 0.0));
                m.add(
                    Cylinder::new(0.45, 0.05),
                    color,
                    Transform::from_xyz(0.0, 0.70, 0.0),
                );
                m.add(
                    Cone::new(0.27, 0.68),
                    color,
                    Transform::from_xyz(0.0, 1.04, 0.0),
                );
            }
            Self::UpperArm => m.add_stick(Vec3::ZERO, Vec3::NEG_Z * UPPER_ARM_LEN, 0.07, color),
            Self::Forearm => m.add_stick(Vec3::ZERO, Vec3::NEG_Z * FOREARM_LEN, 0.06, color),
            Self::Staff => m.add_stick(Vec3::NEG_Y * 0.8, Vec3::Y * 0.8, 0.03, WOOD),
            Self::Tome => m.add(Cuboid::new(0.34, 0.04, 0.24), PAPER, Transform::IDENTITY),
            Self::Halo => m.add(Torus::new(0.71, 0.75), GOLD, Transform::IDENTITY),
        }
        m
    }
}

/// Floating 3D wizard avatar synced to an eliminated [`Fighter`]'s [`WizardState`].
#[derive(Component)]
struct WizardAvatar {
    target: Entity,
    halo: Entity,
    staff: Entity,
    tome: Entity,
    /// The right one, then the left.
    arms: [WizardArm; 2],
    orb: Entity,
    orb_mat: Handle<StandardMaterial>,
    last_cast: Option<Tick>,
    cast_flash: f32,
    cast_color: Color,
    ascended: bool,
}

/// A sleeve in two halves, the lower one with the hand.
struct WizardArm {
    /// `1.0` for the right one, `-1.0` for the left.
    side: f32,
    upper: Entity,
    forearm: Entity,
}

/// Arcane ground targeting ring shown only to the local player while in wizard form.
#[derive(Component)]
struct WizardReticle {
    inner_ring: Entity,
}

/// Loose courtyard prop (barrel, crate, stone rubble) that physically reacts to wizard spells.
#[derive(Component)]
struct ArenaProp {
    velocity: Vec3,
    angular_vel: Vec3,
    half_height: f32,
    home: Vec3,
    idle_secs: f32,
}

/// Temporary flying boulder/ember/ice shard spawned by spell detonations.
#[derive(Component)]
struct SpellDebris {
    velocity: Vec3,
    angular_vel: Vec3,
    age: f32,
    lifetime: f32,
    gravity: f32,
    base_scale: Vec3,
}

/// Heaving stone floor slab ripped out of the arena floor by a Meteor blast.
#[derive(Component)]
struct HeavingSlab {
    base_pos: Vec3,
    outward_dir: Vec3,
    delay: f32,
    age: f32,
    duration: f32,
    peak_lift: f32,
    peak_tilt: f32,
    base_yaw: f32,
}

/// Jagged glacial crystal spire erupting out of the ground during Frostquake.
#[derive(Component)]
struct FrostSpire {
    base_pos: Vec3,
    tilt_rot: Quat,
    delay: f32,
    age: f32,
    duration: f32,
    max_scale: Vec3,
}

/// Sky-falling blazing meteor projectile heading toward `target`.
#[derive(Component)]
struct FallingMeteor {
    start: Vec3,
    target: Vec3,
    age: f32,
    duration: f32,
    ember_timer: f32,
}

/// Expanding translucent shockwave dome or ground ring.
#[derive(Component)]
struct ExpandingWave {
    age: f32,
    duration: f32,
    start_scale: Vec3,
    end_scale: Vec3,
    base_color: Color,
    spin_speed: f32,
}

/// Sky-to-ground arcane beam or lightning pillar.
#[derive(Component)]
struct SkyBeam {
    age: f32,
    duration: f32,
    base_radius: f32,
    base_color: Color,
}

/// Ongoing swirling Gravity Vortex cyclone visual & physics puller for props.
#[derive(Component)]
struct VisualVortex {
    center: Vec3,
    age: f32,
    duration: f32,
    rings: Vec<Entity>,
    core: Entity,
    rumble_timer: f32,
}

/// Glowing frost aura ring around a living fighter currently slowed by a wizard spell.
#[derive(Component)]
struct SlowAura(Entity);

/// Cached primitive meshes for wizard spells and auras so casts and meteor trails reuse handles
/// instead of allocating new GPU mesh assets every frame or cast.
#[derive(Resource)]
struct WizardVfxMeshes {
    meteor_outer: Handle<Mesh>,
    meteor_core: Handle<Mesh>,
    vortex_core: Handle<Mesh>,
    vortex_rings: [Handle<Mesh>; 5],
    slab: Handle<Mesh>,
    frost_spire: Handle<Mesh>,
    wave_ring: Handle<Mesh>,
    wave_dome: Handle<Mesh>,
    sky_beam: Handle<Mesh>,
    debris_cube: Handle<Mesh>,
    slow_aura: Handle<Mesh>,
}

fn init_wizard_vfx_meshes(mut meshes: ResMut<Assets<Mesh>>, mut commands: Commands) {
    let vortex_rings = std::array::from_fn(|i| {
        let frac = i as f32 / 4.0;
        let radius = 1.4 + frac * (VORTEX_RADIUS * 0.78);
        meshes.add(
            Torus::new(0.08 + frac * 0.04, radius)
                .mesh()
                .minor_resolution(8)
                .major_resolution(32),
        )
    });
    commands.insert_resource(WizardVfxMeshes {
        meteor_outer: meshes.add(Sphere::new(0.90).mesh().ico(1).expect("valid icosphere")),
        meteor_core: meshes.add(Sphere::new(0.55).mesh().ico(1).expect("valid icosphere")),
        vortex_core: meshes.add(Cylinder::new(0.65, 9.5).mesh().resolution(16)),
        vortex_rings,
        slab: meshes.add(Cuboid::new(1.55, 0.42, 1.55)),
        frost_spire: meshes.add(Cone::new(0.55, 2.8)),
        wave_ring: meshes.add(
            Torus::new(0.08, 1.0)
                .mesh()
                .minor_resolution(8)
                .major_resolution(32),
        ),
        wave_dome: meshes.add(Sphere::new(1.0).mesh().ico(2).expect("valid icosphere")),
        sky_beam: meshes.add(Cylinder::new(1.0, 28.0).mesh().resolution(12)),
        debris_cube: meshes.add(Cuboid::from_size(Vec3::ONE)),
        slow_aura: meshes.add(Torus::new(0.05, 0.72)),
    });
}

pub(super) struct WizardVisualsPlugin;

impl Plugin for WizardVisualsPlugin {
    fn build(&self, app: &mut App) {
        app.add_observer(on_wizard_spell_vfx);
        app.add_systems(OnEnter(PHASE), (init_wizard_vfx_meshes, spawn_reticle));
        app.add_systems(OnExit(PHASE), |mut commands: Commands| {
            commands.remove_resource::<WizardVfxMeshes>();
        });
        app.add_systems(
            Update,
            (
                spawn_arena_props,
                spawn_missing_wizard_avatars,
                sync_wizard_avatars,
                sync_reticle,
                sync_slow_auras,
                step_arena_props,
                step_spell_debris,
                step_heaving_slabs,
                step_frost_spires,
                step_falling_meteors,
                step_expanding_waves,
                step_sky_beams,
                step_visual_vortices,
            )
                .run_if(unfrozen)
                .run_if(in_state(PHASE)),
        );
    }
}

/// Scatter loose barrels, crates, and stone rubble around the arena courtyard for spells to fling.
fn spawn_arena_props(
    arena: Option<Single<&ArenaId, Added<ArenaId>>>,
    existing: Query<Entity, With<ArenaProp>>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut commands: Commands,
) {
    let Some(arena) = arena else {
        return;
    };
    for e in &existing {
        commands.entity(e).despawn();
    }

    let layout = arena.layout();
    let wood_mat = materials.add(StandardMaterial {
        base_color: Color::srgb(0.42, 0.27, 0.15),
        perceptual_roughness: 0.88,
        ..default()
    });
    let crate_mat = materials.add(StandardMaterial {
        base_color: Color::srgb(0.54, 0.38, 0.22),
        perceptual_roughness: 0.85,
        ..default()
    });
    let stone_mat = materials.add(StandardMaterial {
        base_color: if layout.sand_floor {
            Color::srgb(0.70, 0.58, 0.40)
        } else {
            Color::srgb(0.48, 0.46, 0.44)
        },
        perceptual_roughness: 0.92,
        ..default()
    });

    let barrel_mesh = meshes.add(Cylinder::new(0.28, 0.76).mesh().resolution(10));
    let crate_mesh = meshes.add(Cuboid::new(0.62, 0.62, 0.62));
    let boulder_mesh = meshes.add(Sphere::new(0.32).mesh().ico(0).unwrap());
    let plank_mesh = meshes.add(Cuboid::new(1.15, 0.10, 0.24));

    // Deterministic ring of props scattered across open courtyard spaces (away from spawn spots).
    let spots: [(f32, f32, usize); 28] = [
        (-13.2, -13.2, 0),
        (-12.3, -13.6, 1),
        (13.2, -13.2, 0),
        (12.4, -12.6, 2),
        (-13.2, 13.2, 1),
        (-12.4, 12.6, 3),
        (13.2, 13.2, 0),
        (12.6, 12.2, 1),
        (-13.8, -4.5, 2),
        (-13.6, 4.5, 0),
        (13.8, -4.5, 1),
        (13.6, 4.5, 2),
        (-4.8, -13.8, 0),
        (4.8, -13.8, 1),
        (-4.8, 13.8, 2),
        (4.8, 13.8, 0),
        (-6.2, -5.8, 2),
        (6.2, -5.8, 3),
        (-6.2, 5.8, 1),
        (6.2, 5.8, 2),
        (-10.5, -1.8, 3),
        (10.5, 1.8, 0),
        (-1.8, -10.5, 2),
        (1.8, 10.5, 1),
        (-5.2, 0.0, 2),
        (5.2, 0.0, 2),
        (0.0, -5.2, 3),
        (0.0, 5.2, 3),
    ];

    for (idx, (x, z, kind)) in spots.into_iter().enumerate() {
        let (mesh, mat, half_h) = match kind % 4 {
            0 => (barrel_mesh.clone(), wood_mat.clone(), 0.38),
            1 => (crate_mesh.clone(), crate_mat.clone(), 0.31),
            2 => (boulder_mesh.clone(), stone_mat.clone(), 0.28),
            _ => (plank_mesh.clone(), wood_mat.clone(), 0.06),
        };
        let home = Vec3::new(x, half_h, z);
        let yaw = (idx as f32) * 1.13;
        commands.spawn((
            ArenaProp {
                velocity: Vec3::ZERO,
                angular_vel: Vec3::ZERO,
                half_height: half_h,
                home,
                idle_secs: 0.0,
            },
            Mesh3d(mesh),
            MeshMaterial3d(mat),
            Transform::from_translation(home).with_rotation(Quat::from_rotation_y(yaw)),
            DespawnOnExit(PHASE),
        ));
    }
}

fn spawn_reticle(
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut commands: Commands,
) {
    let outer_mat = materials.add(StandardMaterial {
        base_color: brighter(Color::srgba(0.84, 0.56, 1.0, 0.85), 4.5),
        unlit: true,
        alpha_mode: AlphaMode::Blend,
        ..default()
    });
    let inner_mat = materials.add(StandardMaterial {
        base_color: brighter(Color::srgba(1.0, 0.88, 0.42, 0.90), 5.5),
        unlit: true,
        alpha_mode: AlphaMode::Blend,
        ..default()
    });
    let outer_mesh = meshes.add(
        Torus::new(1.36, 1.45)
            .mesh()
            .minor_resolution(8)
            .major_resolution(32),
    );
    let inner_mesh = meshes.add(
        Torus::new(0.48, 0.55)
            .mesh()
            .minor_resolution(8)
            .major_resolution(24),
    );

    let inner = commands
        .spawn((
            Mesh3d(inner_mesh),
            MeshMaterial3d(inner_mat),
            NotShadowCaster,
            Transform::from_xyz(0.0, 0.06, 0.0),
        ))
        .id();

    commands
        .spawn((
            WizardReticle { inner_ring: inner },
            Mesh3d(outer_mesh),
            MeshMaterial3d(outer_mat),
            NotShadowCaster,
            Transform::from_xyz(0.0, 0.12, 0.0),
            Visibility::Hidden,
            DespawnOnExit(PHASE),
        ))
        .add_child(inner);
}

fn spawn_missing_wizard_avatars(
    assets: Res<AssetServer>,
    fighters: Query<(Entity, &Fighter)>,
    existing: Query<&WizardAvatar>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut commands: Commands,
) {
    for (entity, fighter) in &fighters {
        if existing.iter().any(|a| a.target == entity) {
            continue;
        }
        let color = player_color(fighter.color);
        let tint = TeamColorTint::new(color);
        let fallback_mat = materials.add(StandardMaterial {
            perceptual_roughness: 0.6,
            ..default()
        });
        let orb_mat = materials.add(StandardMaterial {
            base_color: brighter(ORB_COLOR, 7.0),
            unlit: true,
            ..default()
        });

        let root = commands
            .spawn((
                Transform::default(),
                Visibility::Hidden,
                DespawnOnExit(PHASE),
            ))
            .id();
        let mut attach = |part: WizardPart, tint: TeamColorTint, at: Transform| {
            let model = commands
                .spawn((at, Visibility::Inherited, ChildOf(root)))
                .id();
            attach_glb_or_mesh(
                &mut commands,
                &assets,
                model,
                part.glb_path(),
                tint,
                || meshes.add(part.fallback(color).build()),
                fallback_mat.clone(),
            );
            model
        };

        attach(WizardPart::Body, tint, Transform::IDENTITY);
        let halo = attach(
            WizardPart::Halo,
            tint.without_shadow(),
            Transform::from_xyz(0.0, HALO_Y, 0.0),
        );
        let (staff_pose, tome_pose) = held_items(0.0, 0.0);
        let staff = attach(WizardPart::Staff, tint, staff_pose);
        let tome = attach(WizardPart::Tome, tint, tome_pose);
        let arms = [1.0, -1.0].map(|side| WizardArm {
            side,
            upper: attach(WizardPart::UpperArm, tint, Transform::IDENTITY),
            forearm: attach(WizardPart::Forearm, tint, Transform::IDENTITY),
        });

        // The crystal between the staff's claws isn't part of its model, as it lights up in the colour
        // of each spell.
        let orb = commands
            .spawn((
                Mesh3d(meshes.add(Sphere::new(1.0).mesh().ico(0).unwrap())),
                MeshMaterial3d(orb_mat.clone()),
                NotShadowCaster,
                orb_pose(staff_pose, 0.0, 0.0),
                ChildOf(root),
            ))
            .id();

        commands.entity(root).insert(WizardAvatar {
            target: entity,
            halo,
            staff,
            tome,
            arms,
            orb,
            orb_mat,
            last_cast: None,
            cast_flash: 0.0,
            cast_color: VORTEX_COLOR,
            ascended: false,
        });
    }
}

/// Where the wizard holds its staff and has its spellbook, at rest (`cast` is 0) up to the middle of
/// casting a spell (1).
fn held_items(cast: f32, elapsed: f32) -> (Transform, Transform) {
    let staff = Transform::from_xyz(0.46 - cast * 0.08, 0.10 + cast * 0.16, -0.26 - cast * 0.18)
        .with_rotation(Quat::from_rotation_x(-0.35 - cast * 0.85));
    let hover = (elapsed * 1.9).sin() * 0.02;
    let tome = Transform::from_xyz(-0.34, 0.07 + hover + cast * 0.12, -0.36)
        .with_rotation(Quat::from_rotation_x(0.50));
    (staff, tome)
}

/// Where the right hand grips `staff`, and the left one is under `tome`.
fn hand_targets(staff: Transform, tome: Transform) -> [Vec3; 2] {
    [
        staff.transform_point(Vec3::Y * 0.04),
        tome.transform_point(Vec3::NEG_Y * 0.06),
    ]
}

/// The crystal, slowly turning at the top of `staff`. It swells during a cast, within the claws.
fn orb_pose(staff: Transform, cast: f32, elapsed: f32) -> Transform {
    Transform {
        translation: staff.transform_point(Vec3::Y * ORB_HEIGHT),
        rotation: staff.rotation * Quat::from_rotation_y(elapsed * 1.5),
        scale: ORB_SIZE * (1.0 + cast * 0.45 + 0.06 * (elapsed * 6.0).sin()),
    }
}

#[allow(clippy::too_many_arguments)]
fn sync_wizard_avatars(
    time: Res<Time>,
    look: Res<LookAngles>,
    fighters: Query<(
        &Health,
        &FighterState,
        &WizardState,
        Has<InputMarker<MeleeInput>>,
    )>,
    mut avatars: Query<(&mut WizardAvatar, &mut Transform, &mut Visibility)>,
    mut parts: Query<&mut Transform, Without<WizardAvatar>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    vfx_meshes: Option<Res<WizardVfxMeshes>>,
    mut effect_mats: ResMut<EffectMaterials>,
    mut commands: Commands,
) {
    let dt = time.delta_secs();
    let elapsed = time.elapsed_secs();

    for (mut avatar, mut tf, mut vis) in &mut avatars {
        let Ok((health, state, wizard, own)) = fighters.get(avatar.target) else {
            *vis = Visibility::Hidden;
            continue;
        };
        if health.is_alive() || !wizard.active {
            *vis = Visibility::Hidden;
            avatar.ascended = false;
            continue;
        }
        *vis = Visibility::Visible;

        // First frame of ascension: spawn a dramatic purple-gold arcane ascension ring!
        if !avatar.ascended {
            avatar.ascended = true;
            if let Some(vfx_meshes) = vfx_meshes.as_deref() {
                spawn_wave(
                    &mut commands,
                    vfx_meshes,
                    &mut materials,
                    wizard.position,
                    Vec3::splat(0.4),
                    Vec3::new(3.2, 0.6, 3.2),
                    VORTEX_COLOR,
                    0.65,
                    4.0,
                    true,
                );
            }
            spawn_flash_light(
                &mut commands,
                PHASE,
                wizard.position,
                VORTEX_COLOR,
                25_000.0,
                14.0,
                0.35,
            );
        }

        if wizard.last_cast_tick != avatar.last_cast && wizard.last_cast_tick.is_some() {
            avatar.last_cast = wizard.last_cast_tick;
            avatar.cast_flash = CAST_ANIM_SECS;
            avatar.cast_color = spell_color(wizard.last_cast_spell);
            // Burst of arcane sparks right off the wizard's staff!
            if let Some(vfx_meshes) = vfx_meshes.as_deref() {
                spawn_debris_burst(
                    &mut commands,
                    vfx_meshes,
                    &mut materials,
                    &mut effect_mats,
                    wizard.position + Vec3::Y * 0.4,
                    10,
                    5.5,
                    0.10,
                    avatar.cast_color,
                    true,
                    0.45,
                    4.0,
                );
            }
        }
        avatar.cast_flash = (avatar.cast_flash - dt).max(0.0);

        let bob = (elapsed * 2.8).sin() * 0.16;
        let yaw = if own && look.initialized {
            look.yaw
        } else {
            state.yaw
        };
        tf.translation = wizard.position + Vec3::Y * bob;
        tf.rotation = Quat::from_rotation_y(yaw);

        if let Ok(mut halo_tf) = parts.get_mut(avatar.halo) {
            halo_tf.rotation = Quat::from_rotation_y(elapsed * 2.6);
            halo_tf.scale = Vec3::splat(1.0 + 0.08 * (elapsed * 4.0).sin());
        }

        let cast_t = if avatar.cast_flash > 0.0 {
            ((avatar.cast_flash / CAST_ANIM_SECS) * PI).sin()
        } else {
            0.0
        };
        let (staff_pose, tome_pose) = held_items(cast_t, elapsed);
        for (part, pose) in [
            (avatar.staff, staff_pose),
            (avatar.tome, tome_pose),
            (avatar.orb, orb_pose(staff_pose, cast_t, elapsed)),
        ] {
            if let Ok(mut part_tf) = parts.get_mut(part) {
                *part_tf = pose;
            }
        }
        for (arm, target) in avatar.arms.iter().zip(hand_targets(staff_pose, tome_pose)) {
            let mirror = Vec3::new(arm.side, 1.0, 1.0);
            let shoulder = WIZARD_SHOULDER * mirror;
            let (elbow, hand) = solve_two_bone_ik(
                shoulder,
                target,
                Vec3::new(0.85, -0.45, 0.35) * mirror,
                UPPER_ARM_LEN,
                FOREARM_LEN,
            );
            if let Ok(mut upper_tf) = parts.get_mut(arm.upper) {
                place_limb(&mut upper_tf, shoulder, elbow, Vec3::Y);
            }
            if let Ok(mut forearm_tf) = parts.get_mut(arm.forearm) {
                place_limb(&mut forearm_tf, elbow, hand, Vec3::Y);
            }
        }
        if let Some(mut mat) = materials.get_mut(&avatar.orb_mat) {
            let color = if cast_t > 0.05 {
                avatar.cast_color
            } else {
                ORB_COLOR
            };
            mat.base_color = brighter(color, 7.0 + cast_t * 6.0);
        }
    }
}

fn sync_reticle(
    time: Res<Time>,
    look: Res<LookAngles>,
    spatial_query: SpatialQuery,
    own_wizard: Query<(&Health, &FighterState, &WizardState), With<InputMarker<MeleeInput>>>,
    mut reticle: Query<(&WizardReticle, &mut Transform, &mut Visibility)>,
    mut children_tf: Query<&mut Transform, Without<WizardReticle>>,
) {
    let elapsed = time.elapsed_secs();
    let active = own_wizard
        .iter()
        .find(|(h, _, w)| !h.is_alive() && w.active);

    for (ret, mut tf, mut vis) in &mut reticle {
        let Some((_, state, wizard)) = active else {
            *vis = Visibility::Hidden;
            continue;
        };
        let (yaw, pitch) = if look.initialized {
            (look.yaw, look.pitch)
        } else {
            (state.yaw, state.pitch)
        };
        let target = resolve_spell_target(wizard.position, yaw, pitch, &spatial_query);
        *vis = Visibility::Visible;
        tf.translation = target + Vec3::Y * 0.10;
        tf.rotation = Quat::from_rotation_y(elapsed * 1.4);
        tf.scale = Vec3::splat(1.0 + 0.07 * (elapsed * 5.0).sin());
        if let Ok(mut inner_tf) = children_tf.get_mut(ret.inner_ring) {
            inner_tf.rotation = Quat::from_rotation_y(-elapsed * 3.0);
        }
    }
}

fn sync_slow_auras(
    time: Res<Time>,
    timeline: Res<LocalTimeline>,
    fighters: Query<(Entity, &Health, &CombatState, &Transform), With<Fighter>>,
    mut auras: Query<(Entity, &SlowAura, &mut Transform, &mut Visibility), Without<Fighter>>,
    vfx_meshes: Option<Res<WizardVfxMeshes>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut commands: Commands,
) {
    let Some(vfx_meshes) = vfx_meshes else {
        return;
    };
    let tick = timeline.tick();
    let elapsed = time.elapsed_secs();

    for (entity, health, combat, tf) in &fighters {
        let slowed = health.is_alive() && combat.is_slowed(tick);
        let existing = auras.iter_mut().find(|(_, aura, ..)| aura.0 == entity);
        if slowed {
            if let Some((_, _, mut aura_tf, mut vis)) = existing {
                *vis = Visibility::Visible;
                aura_tf.translation = tf.translation - Vec3::Y * 0.78;
                aura_tf.rotation = Quat::from_rotation_y(elapsed * 3.2);
                aura_tf.scale = Vec3::splat(1.0 + 0.08 * (elapsed * 6.0).sin());
            } else {
                let mat = materials.add(StandardMaterial {
                    base_color: brighter(FROST_COLOR, 4.5),
                    unlit: true,
                    alpha_mode: AlphaMode::Blend,
                    ..default()
                });
                commands.spawn((
                    SlowAura(entity),
                    Mesh3d(vfx_meshes.slow_aura.clone()),
                    MeshMaterial3d(mat),
                    NotShadowCaster,
                    Transform::from_translation(tf.translation - Vec3::Y * 0.78),
                    DespawnOnExit(PHASE),
                ));
            }
        } else if let Some((_, _, _, mut vis)) = existing {
            *vis = Visibility::Hidden;
        }
    }
}

fn spell_color(kind: SpellKind) -> Color {
    match kind {
        SpellKind::Meteor => METEOR_COLOR,
        SpellKind::Vortex => VORTEX_COLOR,
        SpellKind::Frostquake => FROST_COLOR,
    }
}

#[allow(clippy::too_many_arguments)]
fn on_wizard_spell_vfx(
    trigger: On<LocalWizardSpell>,
    arena: Option<Single<&ArenaId>>,
    camera: Query<&Transform, With<GameplayCamera>>,
    mut props: Query<(&Transform, &mut ArenaProp), Without<GameplayCamera>>,
    mut impact: ResMut<Impact>,
    vfx_meshes: Option<Res<WizardVfxMeshes>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut effect_mats: ResMut<EffectMaterials>,
    mut commands: Commands,
) {
    let Some(vfx_meshes) = vfx_meshes else {
        return;
    };
    let event = trigger.event().0;
    let cam_pos = camera.iter().next().map_or(Vec3::ZERO, |tf| tf.translation);
    let dist_to_cam = cam_pos.distance(event.target);
    let shake_scale = (1.0 - (dist_to_cam / 38.0)).clamp(0.40, 1.0);
    let sand_floor = arena.is_some_and(|a| a.layout().sand_floor);
    let slab_color = if sand_floor {
        Color::srgb(0.74, 0.62, 0.42)
    } else {
        Color::srgb(0.46, 0.44, 0.42)
    };

    match (event.kind, event.phase) {
        (SpellKind::Meteor, SpellPhase::Cast) => {
            // Blazing meteor hurtling down from the sky!
            let start = event.target + Vec3::new(5.5, 25.0, -4.5);
            let meteor_mat = materials.add(StandardMaterial {
                base_color: brighter(METEOR_COLOR, 7.5),
                unlit: true,
                ..default()
            });
            let core_mat = materials.add(StandardMaterial {
                base_color: brighter(METEOR_CORE_COLOR, 9.0),
                unlit: true,
                ..default()
            });
            let meteor = commands
                .spawn((
                    FallingMeteor {
                        start,
                        target: event.target,
                        age: 0.0,
                        duration: METEOR_IMPACT_DELAY_SECS,
                        ember_timer: 0.0,
                    },
                    Mesh3d(vfx_meshes.meteor_outer.clone()),
                    MeshMaterial3d(meteor_mat),
                    NotShadowCaster,
                    Transform::from_translation(start),
                    DespawnOnExit(PHASE),
                ))
                .id();
            commands.spawn((
                Mesh3d(vfx_meshes.meteor_core.clone()),
                MeshMaterial3d(core_mat),
                NotShadowCaster,
                Transform::default(),
                ChildOf(meteor),
            ));

            // Glowing expanding telegraph ring + sky beacon on the landing zone.
            spawn_wave(
                &mut commands,
                &vfx_meshes,
                &mut materials,
                event.target + Vec3::Y * 0.08,
                Vec3::new(0.8, 0.4, 0.8),
                Vec3::new(METEOR_RADIUS, 0.4, METEOR_RADIUS),
                METEOR_COLOR,
                METEOR_IMPACT_DELAY_SECS,
                3.2,
                true,
            );
            spawn_sky_beam(
                &mut commands,
                &vfx_meshes,
                &mut materials,
                event.target,
                0.35,
                METEOR_COLOR,
                METEOR_IMPACT_DELAY_SECS,
            );
            impact.shake(0.28 * shake_scale);
        }

        (SpellKind::Meteor, SpellPhase::Impact) => {
            // HUGE earth-shattering meteor impact!
            impact.shake(0.95 * shake_scale);
            spawn_flash_light(
                &mut commands,
                PHASE,
                event.target + Vec3::Y * 1.8,
                METEOR_COLOR,
                68_000.0,
                28.0,
                0.42,
            );

            // Expanding fiery shockwave dome + 3 concentric ground shock rings!
            spawn_wave(
                &mut commands,
                &vfx_meshes,
                &mut materials,
                event.target + Vec3::Y * 0.2,
                Vec3::splat(0.6),
                Vec3::splat(METEOR_RADIUS * 1.25),
                METEOR_COLOR,
                0.52,
                0.0,
                false,
            );
            for (i, (end_r, dur, col)) in [
                (METEOR_RADIUS * 1.4, 0.45, METEOR_CORE_COLOR),
                (METEOR_RADIUS * 1.85, 0.65, METEOR_COLOR),
                (METEOR_RADIUS * 2.2, 0.85, VORTEX_COLOR),
            ]
            .into_iter()
            .enumerate()
            {
                spawn_wave(
                    &mut commands,
                    &vfx_meshes,
                    &mut materials,
                    event.target + Vec3::Y * (0.12 + i as f32 * 0.08),
                    Vec3::new(0.8, 0.5, 0.8),
                    Vec3::new(end_r, 0.2, end_r),
                    col,
                    dur,
                    2.5 * (if i % 2 == 0 { 1.0 } else { -1.0 }),
                    true,
                );
            }

            // World-movement heaving stone floor slabs erupting in two staggered rings!
            spawn_heaving_slabs(
                &mut commands,
                &vfx_meshes,
                &mut materials,
                event.target,
                slab_color,
                METEOR_COLOR,
            );

            // Fiery rubble & molten boulder shower bouncing across the courtyard!
            spawn_debris_burst(
                &mut commands,
                &vfx_meshes,
                &mut materials,
                &mut effect_mats,
                event.target + Vec3::Y * 0.4,
                22,
                14.5,
                0.24,
                slab_color,
                false,
                1.4,
                19.0,
            );
            spawn_debris_burst(
                &mut commands,
                &vfx_meshes,
                &mut materials,
                &mut effect_mats,
                event.target + Vec3::Y * 0.6,
                20,
                16.0,
                0.15,
                METEOR_CORE_COLOR,
                true,
                0.85,
                11.0,
            );

            // Blast every nearby courtyard barrel/crate/boulder skyward!
            blast_arena_props(&mut props, event.target, 13.5, 16.5, 16.0);
        }

        (SpellKind::Vortex, SpellPhase::Cast) => {
            impact.shake(0.45 * shake_scale);
            spawn_flash_light(
                &mut commands,
                PHASE,
                event.target + Vec3::Y * 2.5,
                VORTEX_COLOR,
                46_000.0,
                22.0,
                VORTEX_DURATION_SECS,
            );

            let ring_mat = materials.add(StandardMaterial {
                base_color: brighter(VORTEX_COLOR, 4.8),
                unlit: true,
                alpha_mode: AlphaMode::Blend,
                ..default()
            });
            let accent_mat = materials.add(StandardMaterial {
                base_color: brighter(VORTEX_ACCENT, 5.2),
                unlit: true,
                alpha_mode: AlphaMode::Blend,
                ..default()
            });
            let core_mat = materials.add(StandardMaterial {
                base_color: brighter(Color::srgba(0.55, 0.22, 0.95, 0.55), 3.6),
                unlit: true,
                alpha_mode: AlphaMode::Blend,
                ..default()
            });

            let core = commands
                .spawn((
                    Mesh3d(vfx_meshes.vortex_core.clone()),
                    MeshMaterial3d(core_mat),
                    NotShadowCaster,
                    Transform::from_translation(event.target + Vec3::Y * 4.75),
                    DespawnOnExit(PHASE),
                ))
                .id();

            let mut rings = Vec::new();
            for (i, ring_mesh) in vfx_meshes.vortex_rings.iter().enumerate() {
                let frac = i as f32 / 4.0;
                let y = 0.25 + frac * 6.2;
                let ring = commands
                    .spawn((
                        Mesh3d(ring_mesh.clone()),
                        MeshMaterial3d(if i % 2 == 0 {
                            ring_mat.clone()
                        } else {
                            accent_mat.clone()
                        }),
                        NotShadowCaster,
                        Transform::from_translation(event.target + Vec3::Y * y),
                        DespawnOnExit(PHASE),
                    ))
                    .id();
                rings.push(ring);
            }

            commands.spawn((
                VisualVortex {
                    center: event.target,
                    age: 0.0,
                    duration: VORTEX_DURATION_SECS,
                    rings,
                    core,
                    rumble_timer: 0.0,
                },
                DespawnOnExit(PHASE),
            ));

            // Rip loose boulders immediately into the air!
            spawn_debris_burst(
                &mut commands,
                &vfx_meshes,
                &mut materials,
                &mut effect_mats,
                event.target + Vec3::Y * 0.5,
                18,
                8.5,
                0.22,
                slab_color,
                false,
                1.8,
                6.0,
            );
        }

        (SpellKind::Vortex, SpellPhase::Impact) => {
            // Vortex collapse thunderclap: fling everything outward across the arena!
            impact.shake(0.75 * shake_scale);
            spawn_flash_light(
                &mut commands,
                PHASE,
                event.target + Vec3::Y * 2.0,
                VORTEX_ACCENT,
                52_000.0,
                24.0,
                0.35,
            );
            spawn_wave(
                &mut commands,
                &vfx_meshes,
                &mut materials,
                event.target + Vec3::Y * 0.5,
                Vec3::splat(1.0),
                Vec3::splat(VORTEX_RADIUS * 1.35),
                VORTEX_COLOR,
                0.48,
                0.0,
                false,
            );
            spawn_debris_burst(
                &mut commands,
                &vfx_meshes,
                &mut materials,
                &mut effect_mats,
                event.target + Vec3::Y * 1.5,
                22,
                15.0,
                0.16,
                VORTEX_ACCENT,
                true,
                0.75,
                9.0,
            );
            blast_arena_props(&mut props, event.target, 14.0, 18.0, 12.0);
        }

        (SpellKind::Frostquake, SpellPhase::Cast) => {
            // Blinding sky-to-ground glacial lightning strike!
            spawn_sky_beam(
                &mut commands,
                &vfx_meshes,
                &mut materials,
                event.target,
                0.65,
                FROST_CORE_COLOR,
                0.42,
            );
            spawn_wave(
                &mut commands,
                &vfx_meshes,
                &mut materials,
                event.target + Vec3::Y * 0.1,
                Vec3::new(0.6, 0.3, 0.6),
                Vec3::new(FROSTQUAKE_RADIUS, 0.3, FROSTQUAKE_RADIUS),
                FROST_COLOR,
                FROSTQUAKE_IMPACT_DELAY_SECS + 0.25,
                -4.5,
                true,
            );
            impact.shake(0.40 * shake_scale);
        }

        (SpellKind::Frostquake, SpellPhase::Impact) => {
            // Giant jagged glacial spires erupting out of the courtyard!
            impact.shake(0.86 * shake_scale);
            spawn_flash_light(
                &mut commands,
                PHASE,
                event.target + Vec3::Y * 1.5,
                FROST_COLOR,
                58_000.0,
                26.0,
                0.45,
            );
            spawn_frost_spires(&mut commands, &vfx_meshes, &mut materials, event.target);
            spawn_wave(
                &mut commands,
                &vfx_meshes,
                &mut materials,
                event.target + Vec3::Y * 0.15,
                Vec3::splat(0.5),
                Vec3::splat(FROSTQUAKE_RADIUS * 1.15),
                FROST_COLOR,
                0.50,
                0.0,
                false,
            );
            spawn_wave(
                &mut commands,
                &vfx_meshes,
                &mut materials,
                event.target + Vec3::Y * 0.12,
                Vec3::new(1.0, 0.3, 1.0),
                Vec3::new(FROSTQUAKE_RADIUS * 1.65, 0.2, FROSTQUAKE_RADIUS * 1.65),
                FROST_CORE_COLOR,
                0.62,
                3.0,
                true,
            );
            spawn_debris_burst(
                &mut commands,
                &vfx_meshes,
                &mut materials,
                &mut effect_mats,
                event.target + Vec3::Y * 0.5,
                24,
                13.5,
                0.18,
                FROST_CORE_COLOR,
                true,
                1.0,
                15.0,
            );
            blast_arena_props(&mut props, event.target, 12.0, 13.5, 11.5);
        }
    }
}

fn blast_arena_props(
    props: &mut Query<(&Transform, &mut ArenaProp), Without<GameplayCamera>>,
    center: Vec3,
    radius: f32,
    horiz_power: f32,
    up_power: f32,
) {
    let mut rng = rand::rng();
    for (tf, mut prop) in props.iter_mut() {
        let diff = tf.translation - center;
        let dist = diff.with_y(0.0).length();
        if dist > radius {
            continue;
        }
        let falloff = (1.0 - dist / radius).clamp(0.35, 1.0);
        let dir = diff.with_y(0.0).try_normalize().unwrap_or_else(|| {
            Vec3::new(
                rng.random_range(-1.0..1.0),
                0.0,
                rng.random_range(-1.0..1.0),
            )
            .normalize_or(Vec3::X)
        });
        prop.velocity += dir * (horiz_power * falloff * rng.random_range(0.75..1.25))
            + Vec3::Y * (up_power * falloff * rng.random_range(0.70..1.25));
        prop.angular_vel = Vec3::new(
            rng.random_range(-10.0..10.0),
            rng.random_range(-10.0..10.0),
            rng.random_range(-10.0..10.0),
        );
        prop.idle_secs = 0.0;
    }
}

fn spawn_heaving_slabs(
    commands: &mut Commands,
    vfx_meshes: &WizardVfxMeshes,
    materials: &mut Assets<StandardMaterial>,
    center: Vec3,
    stone_color: Color,
    glow_color: Color,
) {
    let slab_mesh = vfx_meshes.slab.clone();
    let slab_mat = materials.add(StandardMaterial {
        base_color: stone_color,
        emissive: LinearRgba::from(glow_color) * 0.55,
        perceptual_roughness: 0.85,
        ..default()
    });

    // Two concentric rings of heaving floor slabs (inner 5, outer 7).
    for (ring_idx, (count, radius, lift, tilt, delay_base)) in [
        (5usize, 2.3_f32, 1.65_f32, 0.95_f32, 0.0_f32),
        (7usize, 4.4_f32, 1.15_f32, 0.65_f32, 0.10_f32),
    ]
    .into_iter()
    .enumerate()
    {
        for i in 0..count {
            let angle = (i as f32 / count as f32) * TAU + ring_idx as f32 * 0.42;
            let outward = Vec3::new(angle.cos(), 0.0, angle.sin());
            let base = Vec3::new(
                (center.x + outward.x * radius).clamp(-ARENA_HALF_X + 1.0, ARENA_HALF_X - 1.0),
                center.y - 0.24,
                (center.z + outward.z * radius).clamp(-ARENA_HALF_Z + 1.0, ARENA_HALF_Z - 1.0),
            );
            commands.spawn((
                HeavingSlab {
                    base_pos: base,
                    outward_dir: outward,
                    delay: delay_base + (i % 3) as f32 * 0.03,
                    age: 0.0,
                    duration: 1.05,
                    peak_lift: lift,
                    peak_tilt: tilt,
                    base_yaw: -angle,
                },
                Mesh3d(slab_mesh.clone()),
                MeshMaterial3d(slab_mat.clone()),
                Transform::from_translation(base),
                DespawnOnExit(PHASE),
            ));
        }
    }
}

fn spawn_frost_spires(
    commands: &mut Commands,
    vfx_meshes: &WizardVfxMeshes,
    materials: &mut Assets<StandardMaterial>,
    center: Vec3,
) {
    let spire_mesh = vfx_meshes.frost_spire.clone();
    let spire_mat = materials.add(StandardMaterial {
        base_color: brighter(FROST_COLOR, 2.4),
        emissive: LinearRgba::from(FROST_CORE_COLOR) * 1.4,
        perceptual_roughness: 0.15,
        metallic: 0.15,
        ..default()
    });
    let mut rng = rand::rng();
    let count = 14usize;
    for i in 0..count {
        let angle = (i as f32 / count as f32) * TAU;
        let ring_r = if i % 2 == 0 {
            rng.random_range(1.6..3.2)
        } else {
            rng.random_range(3.8..5.6)
        };
        let outward = Vec3::new(angle.cos(), 0.0, angle.sin());
        let base = Vec3::new(
            (center.x + outward.x * ring_r).clamp(-ARENA_HALF_X + 0.8, ARENA_HALF_X - 0.8),
            center.y,
            (center.z + outward.z * ring_r).clamp(-ARENA_HALF_Z + 0.8, ARENA_HALF_Z - 0.8),
        );
        let tangent = Vec3::new(-outward.z, 0.0, outward.x);
        let tilt = Quat::from_axis_angle(tangent, rng.random_range(0.22..0.52))
            * Quat::from_rotation_y(rng.random_range(0.0..TAU));
        let height_scale = rng.random_range(0.75..1.35);
        let width_scale = rng.random_range(0.75..1.15);
        commands.spawn((
            FrostSpire {
                base_pos: base,
                tilt_rot: tilt,
                delay: (ring_r / FROSTQUAKE_RADIUS) * 0.18,
                age: 0.0,
                duration: 2.3,
                max_scale: Vec3::new(width_scale, height_scale, width_scale),
            },
            Mesh3d(spire_mesh.clone()),
            MeshMaterial3d(spire_mat.clone()),
            Transform::from_translation(base).with_scale(Vec3::splat(0.01)),
            DespawnOnExit(PHASE),
        ));
    }
}

#[allow(clippy::too_many_arguments)]
fn spawn_wave(
    commands: &mut Commands,
    vfx_meshes: &WizardVfxMeshes,
    materials: &mut Assets<StandardMaterial>,
    position: Vec3,
    start_scale: Vec3,
    end_scale: Vec3,
    color: Color,
    duration: f32,
    spin_speed: f32,
    is_ring: bool,
) {
    let mesh = if is_ring {
        vfx_meshes.wave_ring.clone()
    } else {
        vfx_meshes.wave_dome.clone()
    };
    let mat = materials.add(StandardMaterial {
        base_color: brighter(color.with_alpha(0.65), 4.2),
        unlit: true,
        alpha_mode: AlphaMode::Blend,
        cull_mode: None,
        ..default()
    });
    commands.spawn((
        ExpandingWave {
            age: 0.0,
            duration,
            start_scale,
            end_scale,
            base_color: color,
            spin_speed,
        },
        Mesh3d(mesh),
        MeshMaterial3d(mat),
        NotShadowCaster,
        Transform::from_translation(position).with_scale(start_scale),
        DespawnOnExit(PHASE),
    ));
}

fn spawn_sky_beam(
    commands: &mut Commands,
    vfx_meshes: &WizardVfxMeshes,
    materials: &mut Assets<StandardMaterial>,
    target: Vec3,
    radius: f32,
    color: Color,
    duration: f32,
) {
    let beam_h = 28.0;
    let mat = materials.add(StandardMaterial {
        base_color: brighter(color.with_alpha(0.82), 7.0),
        unlit: true,
        alpha_mode: AlphaMode::Blend,
        ..default()
    });
    commands.spawn((
        SkyBeam {
            age: 0.0,
            duration,
            base_radius: radius,
            base_color: color,
        },
        Mesh3d(vfx_meshes.sky_beam.clone()),
        MeshMaterial3d(mat),
        NotShadowCaster,
        Transform::from_translation(target + Vec3::Y * (beam_h * 0.5))
            .with_scale(Vec3::new(radius, 1.0, radius)),
        DespawnOnExit(PHASE),
    ));
}

#[allow(clippy::too_many_arguments)]
fn spawn_debris_burst(
    commands: &mut Commands,
    vfx_meshes: &WizardVfxMeshes,
    materials: &mut Assets<StandardMaterial>,
    effect_mats: &mut EffectMaterials,
    center: Vec3,
    count: usize,
    speed: f32,
    size: f32,
    color: Color,
    glowing: bool,
    lifetime: f32,
    gravity: f32,
) {
    let mut rng = rand::rng();
    let mesh = vfx_meshes.debris_cube.clone();
    let mat = if glowing {
        effect_mats.glowing(materials, brighter(color, 5.5))
    } else {
        effect_mats.lit(materials, color, 0.85)
    };
    for _ in 0..count {
        let dir = Vec3::new(
            rng.random_range(-1.0..1.0),
            rng.random_range(0.35..1.45),
            rng.random_range(-1.0..1.0),
        )
        .normalize_or(Vec3::Y);
        let scale = Vec3::new(
            rng.random_range(0.6..1.5),
            rng.random_range(0.6..1.5),
            rng.random_range(0.6..1.5),
        ) * size;
        commands.spawn((
            SpellDebris {
                velocity: dir * speed * rng.random_range(0.55..1.30),
                angular_vel: Vec3::new(
                    rng.random_range(-12.0..12.0),
                    rng.random_range(-12.0..12.0),
                    rng.random_range(-12.0..12.0),
                ),
                age: 0.0,
                lifetime: lifetime * rng.random_range(0.70..1.25),
                gravity,
                base_scale: scale,
            },
            Mesh3d(mesh.clone()),
            MeshMaterial3d(mat.clone()),
            Transform::from_translation(center).with_scale(scale),
            DespawnOnExit(PHASE),
        ));
    }
}

fn step_arena_props(
    time: Res<Time>,
    vortices: Query<&VisualVortex>,
    mut props: Query<(&mut ArenaProp, &mut Transform)>,
) {
    let dt = time.delta_secs();
    let max_x = ARENA_HALF_X - PROP_WALL_MARGIN;
    let max_z = ARENA_HALF_Z - PROP_WALL_MARGIN;

    for (mut prop, mut tf) in &mut props {
        // Active gravity vortices tear nearby props into a towering spinning cyclone!
        let mut in_vortex = false;
        for vortex in &vortices {
            let to_center = (vortex.center - tf.translation).with_y(0.0);
            let dist = to_center.length();
            if dist < VORTEX_RADIUS * 1.75 {
                in_vortex = true;
                let inward = to_center.try_normalize().unwrap_or(Vec3::X);
                let tangent = Vec3::new(-inward.z, 0.0, inward.x);
                let desired_radius = 2.0 + (tf.translation.y * 0.35).min(3.5);
                let radial_push = (dist - desired_radius) * 5.5;
                let lift = (6.2 - tf.translation.y).clamp(-2.0, 12.0);
                let target_vel = inward * radial_push + tangent * 12.0 + Vec3::Y * lift;
                prop.velocity = prop.velocity.lerp(target_vel, (dt * 6.0).min(1.0));
                prop.angular_vel += Vec3::new(2.0, 5.0, 3.0) * dt;
                prop.idle_secs = 0.0;
            }
        }

        if !in_vortex && (tf.translation.y > prop.half_height + 0.01 || prop.velocity.y > 0.01) {
            prop.velocity.y -= PROP_GRAVITY * dt;
        }

        if prop.velocity.length_squared() > 1e-4 {
            tf.translation += prop.velocity * dt;
            tf.rotation *= Quat::from_scaled_axis(prop.angular_vel * dt);
            prop.idle_secs = 0.0;

            // Floor bounce + friction.
            if tf.translation.y < prop.half_height {
                tf.translation.y = prop.half_height;
                if prop.velocity.y < -1.2 {
                    prop.velocity.y = -prop.velocity.y * PROP_BOUNCE;
                } else {
                    prop.velocity.y = 0.0;
                }
                prop.velocity.x *= PROP_FRICTION;
                prop.velocity.z *= PROP_FRICTION;
                prop.angular_vel *= 0.72;
            }
            // Outer arena wall bounce so props never escape into the void.
            if tf.translation.x.abs() > max_x {
                tf.translation.x = tf.translation.x.clamp(-max_x, max_x);
                prop.velocity.x = -prop.velocity.x * 0.55;
            }
            if tf.translation.z.abs() > max_z {
                tf.translation.z = tf.translation.z.clamp(-max_z, max_z);
                prop.velocity.z = -prop.velocity.z * 0.55;
            }

            if !in_vortex
                && tf.translation.y <= prop.half_height + 0.02
                && prop.velocity.length_squared() < 0.08
            {
                prop.velocity = Vec3::ZERO;
                prop.angular_vel = Vec3::ZERO;
            }
        } else {
            prop.idle_secs += dt;
            // Gently drift settled props back toward their home scatter if knocked into corners.
            if prop.idle_secs > 18.0 && tf.translation.distance(prop.home) > 12.0 {
                tf.translation = prop.home;
                tf.rotation = Quat::IDENTITY;
                prop.idle_secs = 0.0;
            }
        }
    }
}

fn step_spell_debris(
    time: Res<Time>,
    mut debris: Query<(Entity, &mut SpellDebris, &mut Transform)>,
    mut commands: Commands,
) {
    let dt = time.delta_secs();
    for (entity, mut d, mut tf) in &mut debris {
        d.age += dt;
        if d.age >= d.lifetime {
            commands.entity(entity).despawn();
            continue;
        }
        d.velocity.y -= d.gravity * dt;
        tf.translation += d.velocity * dt;
        tf.rotation *= Quat::from_scaled_axis(d.angular_vel * dt);
        if tf.translation.y < 0.12 {
            tf.translation.y = 0.12;
            d.velocity.y = d.velocity.y.abs() * 0.40;
            d.velocity.x *= 0.75;
            d.velocity.z *= 0.75;
        }
        let remain = (1.0 - d.age / d.lifetime).clamp(0.0, 1.0);
        tf.scale = d.base_scale * remain.sqrt();
    }
}

fn step_heaving_slabs(
    time: Res<Time>,
    mut slabs: Query<(Entity, &mut HeavingSlab, &mut Transform)>,
    mut commands: Commands,
) {
    let dt = time.delta_secs();
    for (entity, mut slab, mut tf) in &mut slabs {
        slab.age += dt;
        let active_age = slab.age - slab.delay;
        if active_age < 0.0 {
            continue;
        }
        if active_age >= slab.duration {
            commands.entity(entity).despawn();
            continue;
        }
        let u = (active_age / slab.duration).clamp(0.0, 1.0);
        // Fast explosive heave up, brief dramatic hang, then heavy slam back into the ground.
        let heave = if u < 0.25 {
            let t = u / 0.25;
            1.0 - (1.0 - t).powi(3)
        } else {
            let t = (u - 0.25) / 0.75;
            1.0 - t * t
        };
        tf.translation =
            slab.base_pos + Vec3::Y * (heave * slab.peak_lift) + slab.outward_dir * (heave * 0.35);
        let tilt_axis = Vec3::new(-slab.outward_dir.z, 0.0, slab.outward_dir.x);
        tf.rotation = Quat::from_axis_angle(tilt_axis, heave * slab.peak_tilt)
            * Quat::from_rotation_y(slab.base_yaw);
    }
}

fn step_frost_spires(
    time: Res<Time>,
    mut spires: Query<(Entity, &mut FrostSpire, &mut Transform)>,
    mut commands: Commands,
) {
    let dt = time.delta_secs();
    for (entity, mut spire, mut tf) in &mut spires {
        spire.age += dt;
        let active = spire.age - spire.delay;
        if active < 0.0 {
            continue;
        }
        if active >= spire.duration {
            commands.entity(entity).despawn();
            continue;
        }
        let u = (active / spire.duration).clamp(0.0, 1.0);
        let growth = if u < 0.12 {
            let t = u / 0.12;
            1.0 - (1.0 - t).powi(3)
        } else if u > 0.78 {
            ((1.0 - u) / 0.22).clamp(0.0, 1.0)
        } else {
            1.0
        };
        let scale = spire.max_scale * growth.max(0.01);
        tf.scale = scale;
        tf.rotation = spire.tilt_rot;
        tf.translation = spire.base_pos + Vec3::Y * (1.25 * scale.y);
    }
}

fn step_falling_meteors(
    time: Res<Time>,
    mut meteors: Query<(Entity, &mut FallingMeteor, &mut Transform)>,
    vfx_meshes: Option<Res<WizardVfxMeshes>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut effect_mats: ResMut<EffectMaterials>,
    mut commands: Commands,
) {
    let dt = time.delta_secs();
    for (entity, mut meteor, mut tf) in &mut meteors {
        meteor.age += dt;
        if meteor.age >= meteor.duration {
            commands.entity(entity).despawn();
            continue;
        }
        let t = (meteor.age / meteor.duration).clamp(0.0, 1.0);
        // Accelerate dramatically as it slams toward the ground.
        let eased = t * t;
        tf.translation = meteor.start.lerp(meteor.target + Vec3::Y * 0.4, eased);
        tf.rotation *= Quat::from_euler(EulerRot::XYZ, dt * 8.0, dt * 6.0, dt * 5.0);

        meteor.ember_timer -= dt;
        if meteor.ember_timer <= 0.0 {
            meteor.ember_timer = 0.04;
            if let Some(vfx_meshes) = vfx_meshes.as_deref() {
                spawn_debris_burst(
                    &mut commands,
                    vfx_meshes,
                    &mut materials,
                    &mut effect_mats,
                    tf.translation,
                    3,
                    4.0,
                    0.16,
                    METEOR_CORE_COLOR,
                    true,
                    0.32,
                    2.0,
                );
            }
        }
    }
}

fn step_expanding_waves(
    time: Res<Time>,
    mut waves: Query<(
        Entity,
        &mut ExpandingWave,
        &mut Transform,
        &MeshMaterial3d<StandardMaterial>,
    )>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut commands: Commands,
) {
    let dt = time.delta_secs();
    for (entity, mut wave, mut tf, mat_handle) in &mut waves {
        wave.age += dt;
        if wave.age >= wave.duration {
            commands.entity(entity).despawn();
            continue;
        }
        let u = (wave.age / wave.duration).clamp(0.0, 1.0);
        let ease = 1.0 - (1.0 - u).powi(3);
        tf.scale = wave.start_scale.lerp(wave.end_scale, ease);
        if wave.spin_speed.abs() > 1e-3 {
            tf.rotation *= Quat::from_rotation_y(wave.spin_speed * dt);
        }
        if let Some(mut mat) = materials.get_mut(&mat_handle.0) {
            let alpha = (1.0 - u).powi(2) * 0.72;
            mat.base_color = brighter(wave.base_color.with_alpha(alpha), 4.2);
        }
    }
}

fn step_sky_beams(
    time: Res<Time>,
    mut beams: Query<(
        Entity,
        &mut SkyBeam,
        &mut Transform,
        &MeshMaterial3d<StandardMaterial>,
    )>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut commands: Commands,
) {
    let dt = time.delta_secs();
    for (entity, mut beam, mut tf, mat_handle) in &mut beams {
        beam.age += dt;
        if beam.age >= beam.duration {
            commands.entity(entity).despawn();
            continue;
        }
        let u = (beam.age / beam.duration).clamp(0.0, 1.0);
        let r = beam.base_radius * (1.0 - u * 0.75);
        tf.scale = Vec3::new(r, 1.0, r);
        if let Some(mut mat) = materials.get_mut(&mat_handle.0) {
            mat.base_color = brighter(beam.base_color.with_alpha((1.0 - u) * 0.85), 7.0);
        }
    }
}

fn step_visual_vortices(
    time: Res<Time>,
    camera: Query<&Transform, With<GameplayCamera>>,
    mut impact: ResMut<Impact>,
    mut vortices: Query<(Entity, &mut VisualVortex)>,
    mut transforms: Query<&mut Transform, Without<GameplayCamera>>,
    mut commands: Commands,
) {
    let dt = time.delta_secs();
    let elapsed = time.elapsed_secs();
    let cam_pos = camera.iter().next().map_or(Vec3::ZERO, |tf| tf.translation);

    for (entity, mut vortex) in &mut vortices {
        vortex.age += dt;
        if vortex.age >= vortex.duration {
            commands.entity(vortex.core).despawn();
            for ring in &vortex.rings {
                commands.entity(*ring).despawn();
            }
            commands.entity(entity).despawn();
            continue;
        }
        let u = (vortex.age / vortex.duration).clamp(0.0, 1.0);
        let envelope = if u < 0.12 {
            u / 0.12
        } else if u > 0.88 {
            (1.0 - u) / 0.12
        } else {
            1.0
        };

        if let Ok(mut core_tf) = transforms.get_mut(vortex.core) {
            core_tf.rotation = Quat::from_rotation_y(elapsed * 7.0);
            let pulse = (0.85 + 0.25 * (elapsed * 11.0).sin()) * envelope.max(0.05);
            core_tf.scale = Vec3::new(pulse, envelope.max(0.05), pulse);
        }

        for (i, &ring_entity) in vortex.rings.iter().enumerate() {
            if let Ok(mut ring_tf) = transforms.get_mut(ring_entity) {
                let frac = i as f32 / 4.0;
                let spin = if i % 2 == 0 { 5.5 } else { -4.5 };
                let bob = (elapsed * 4.5 + i as f32 * 1.1).sin() * 0.45;
                ring_tf.translation = vortex.center + Vec3::Y * (0.35 + frac * 6.0 + bob);
                ring_tf.rotation = Quat::from_rotation_y(elapsed * spin)
                    * Quat::from_rotation_x(0.14 * (elapsed * 3.0 + i as f32).sin());
                ring_tf.scale = Vec3::splat(envelope.max(0.05));
            }
        }

        // Subtle continuous tectonic rumble while near the roaring cyclone!
        vortex.rumble_timer -= dt;
        if vortex.rumble_timer <= 0.0 {
            vortex.rumble_timer = 0.22;
            let dist = cam_pos.distance(vortex.center);
            if dist < 24.0 {
                let strength = (1.0 - dist / 24.0) * 0.34;
                impact.shake(strength);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wizards_hands_reach_what_they_hold() {
        let reach = UPPER_ARM_LEN + FOREARM_LEN - 0.005;
        for step in 0..=20 {
            let cast = step as f32 / 20.0;
            for elapsed in [0.0, 0.8, 2.5] {
                let (staff, tome) = held_items(cast, elapsed);
                let [right, left] = hand_targets(staff, tome);
                let left_shoulder = WIZARD_SHOULDER * Vec3::new(-1.0, 1.0, 1.0);
                assert!(right.distance(WIZARD_SHOULDER) < reach, "staff at {cast}");
                assert!(left.distance(left_shoulder) < reach, "book at {cast}");
            }
        }
    }
}
