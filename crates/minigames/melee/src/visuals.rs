//! Local-only 3D visuals and HUD for Medieval Melee: third-person orbit camera, cursor grab,
//! lighting, procedural/Blender weapons & shields, knights, tumbling knockouts, flickering braziers,
//! fire ring, spark/splinter bursts, and combat HUD.

mod arena_mesh;
mod effects;
mod hud;
mod knights;
mod knockouts;
pub mod weapons;
mod wizard;

use avian3d::physics_transform::PhysicsTransformSystems;
use avian3d::prelude::{SpatialQuery, SpatialQueryFilter};
use bevy::prelude::*;
use bevy::window::{CursorOptions, PrimaryWindow};
use lightyear::prelude::input::native::InputMarker;
use lightyear::prelude::{Client, Connected, LocalId};

use super::PHASE;
use super::arena::{ArenaId, MeleeLayer};
use super::body::{Fighter, FighterState, Health, look_rotation};
use super::config::{ARENA_HALF_X, ARENA_HALF_Z};
use super::melee_input::{LookAngles, MeleeInput};
use super::sounds::MeleeSoundsPlugin;
use super::spectate::Watched;
use super::wizard::{WizardState, wizard_aim_origin};
use super::zone::FireRing;
use arena_mesh::ArenaVisualsPlugin;
use effects::EffectsPlugin;
use hud::HudPlugin;
use knights::KnightsPlugin;
use knockouts::KnockoutsPlugin;
use smocka_shared::camera::{
    BASE_VIGNETTE_INTENSITY, GameplayCamera, PlayerFov, VignetteBase, apply_cursor_grab,
    gameplay_camera_3d, release_cursor,
};
use smocka_shared::display::DisplaySettings;
use smocka_shared::minigames::impact::{ShakeCameras, ShakyCamera};
use smocka_shared::minigames::lighting::{
    Glow, OpenSky, arena_shadows, color_grading, fill_light, sunlight,
};
use smocka_shared::minigames::scroll_zoom::{ScrollZoom, scroll_zoom};
use smocka_shared::minigames::sky::{HorizonLayer, SkyClouds, SkyDome};
use smocka_shared::minigames::surroundings::{Surroundings, SurroundingsSystems};
use smocka_shared::players::local_peer_id;
use smocka_shared::ui::MenuOverlay;
use wizard::WizardVisualsPlugin;

const SKY_COLOR: Color = Color::srgb(0.32, 0.48, 0.76);
const HAZE_COLOR: Color = Color::srgb(0.55, 0.45, 0.38);
const SUN_COLOR: Color = Color::srgb(1.0, 0.88, 0.72);
const SUN_ILLUMINANCE: f32 = 12_000.0;
const FILL_COLOR: Color = Color::srgb(0.52, 0.62, 0.82);
const FILL_ILLUMINANCE: f32 = 2_400.0;
const AMBIENT_BRIGHTNESS: f32 = 420.0;
const TOWARD_SUN: Vec3 = Vec3::new(16.0, 26.0, 12.0);

/// Distant medieval highlands and rolling dusk foothills encircling the arena beyond its walls.
const HORIZON_LAYERS: &[HorizonLayer] = &[
    HorizonLayer {
        distance: 410.0,
        max_height: 98.0,
        feet_y: -18.0,
        lit_color: Color::srgb(0.38, 0.36, 0.48),
        shade_color: Color::srgb(0.24, 0.23, 0.34),
        haziness: 0.40,
        sharp_peaks: true,
    },
    HorizonLayer {
        distance: 265.0,
        max_height: 36.0,
        feet_y: -12.0,
        lit_color: Color::srgb(0.28, 0.32, 0.24),
        shade_color: Color::srgb(0.17, 0.20, 0.18),
        haziness: 0.22,
        sharp_peaks: false,
    },
];

/// Warm golden-hour sky dome (for standard quality), highland horizon ridges, and drifting clouds.
const SKY_DOME: SkyDome = SkyDome {
    zenith: Color::srgb(0.14, 0.28, 0.62),
    mid_sky: Color::srgb(0.32, 0.48, 0.76),
    horizon: Color::srgb(0.88, 0.76, 0.62),
    ground: Color::srgb(0.24, 0.20, 0.19),
    sun_color: SUN_COLOR,
    toward_sun: TOWARD_SUN,
    brightness: 1.42,
    horizon_seed: 0x4D45_4C45_0001,
    horizon_layers: HORIZON_LAYERS,
    clouds: Some(SkyClouds {
        count: 28,
        distance: (280.0, 365.0),
        elevation: (0.28, 0.63),
        top_color: Color::srgb(1.0, 0.93, 0.82),
        shade_color: Color::srgb(0.56, 0.52, 0.64),
        drift_rad_per_sec: 0.004,
        seed: 0x4D45_4C45_0002,
    }),
};

/// What the armour in the Castle Yard reflects: hazy evening sky over dark walls and sunlit stone.
const CASTLE_YARD_SURROUNDINGS: Surroundings = Surroundings {
    sky: Color::srgb(0.40, 0.55, 0.80),
    horizon: Color::srgb(0.88, 0.80, 0.72),
    walls: Color::srgb(0.36, 0.31, 0.28),
    ground: Color::srgb(0.64, 0.56, 0.47),
    // The walls as seen from the middle of the yard.
    wall_height: 0.28,
    sun_glow: Color::linear_rgb(1.4, 1.1, 0.7),
    toward_sun: TOWARD_SUN,
};
/// The same around the Colosseum, which has sand for a floor.
const COLOSSEUM_SURROUNDINGS: Surroundings = Surroundings {
    ground: Color::srgb(0.80, 0.68, 0.47),
    ..CASTLE_YARD_SURROUNDINGS
};

const GLOW: Glow = Glow {
    above: 2.2,
    strength: 0.45,
};
const SHAKE_ANGLE: f32 = 3.0_f32.to_radians();
const CAMERA_PIVOT_Y: f32 = 0.72;
/// How far behind a knight the camera is until the player zooms, and how near and far they can.
const CAMERA_DISTANCE: f32 = 4.6;
const NEAREST_ZOOM: f32 = 2.0;
const FARTHEST_ZOOM: f32 = 9.0;
const CAMERA_SHOULDER_X: f32 = 0.35;
const CAMERA_WALL_MARGIN: f32 = 0.35;
const CAMERA_MIN_DISTANCE: f32 = 0.85;
/// How far behind a wizard it is until then. Zooming moves it as many times closer or further away.
const WIZARD_CAMERA_DISTANCE: f32 = 4.3;
const WIZARD_VIGNETTE_COLOR: Color = Color::srgb(0.08, 0.02, 0.16);
const WAITING_VIEW: Vec3 = Vec3::new(-ARENA_HALF_X + 2.0, 8.5, -ARENA_HALF_Z + 2.0);
/// Health fraction below which the screen edges pulse crimson.
const LOW_HEALTH_VIGNETTE_SHARE: f32 = 0.35;
/// Deep sRGB tint values for danger vignettes (converted directly into linear HDR space).
const LOW_HEALTH_VIGNETTE_COLOR: (f32, f32, f32) = (0.18, 0.01, 0.01);
const FIRE_RING_VIGNETTE_COLOR: Color = Color::srgb(0.28, 0.05, 0.005);

/// How far behind their knight this player likes the camera.
#[derive(Resource, Deref, DerefMut)]
struct Zoom(ScrollZoom);

/// Local-only visuals, sound and HUD for Medieval Melee.
pub struct MeleeVisualsPlugin;

impl Plugin for MeleeVisualsPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            MeleeSoundsPlugin,
            ArenaVisualsPlugin,
            KnightsPlugin,
            KnockoutsPlugin,
            EffectsPlugin,
            HudPlugin,
            WizardVisualsPlugin,
        ));
        app.insert_resource(Zoom(ScrollZoom::new(
            CAMERA_DISTANCE,
            NEAREST_ZOOM,
            FARTHEST_ZOOM,
        )));
        app.add_systems(OnEnter(PHASE), spawn_camera);
        app.add_systems(OnExit(PHASE), release_cursor);
        app.add_systems(
            Update,
            (
                update_cursor_grab,
                scroll_zoom::<Zoom>,
                update_danger_vignette,
                surround_camera.before(SurroundingsSystems),
            )
                .run_if(in_state(PHASE)),
        );
        app.add_systems(
            PostUpdate,
            sync_camera
                .after(PhysicsTransformSystems::PositionToTransform)
                .before(ShakeCameras)
                .run_if(in_state(PHASE)),
        );
    }
}

fn spawn_camera(display: Option<Res<DisplaySettings>>, mut commands: Commands) {
    let fov = display.map(|d| *d).unwrap_or_default().fov_radians();
    commands.spawn((
        gameplay_camera_3d(PHASE),
        PlayerFov,
        ShakyCamera::turning(SHAKE_ANGLE),
        GLOW,
        OpenSky,
        SKY_DOME,
        color_grading(0.045, 1.06, 1.06),
        Projection::Perspective(PerspectiveProjection {
            fov,
            near: 0.05,
            ..default()
        }),
        Camera {
            clear_color: ClearColorConfig::Custom(SKY_COLOR),
            ..default()
        },
        DistanceFog {
            color: HAZE_COLOR,
            falloff: FogFalloff::Linear {
                start: 22.0,
                end: 78.0,
            },
            ..default()
        },
        AmbientLight {
            color: Color::srgb(0.95, 0.88, 0.80),
            brightness: AMBIENT_BRIGHTNESS,
            ..default()
        },
        Transform::from_translation(WAITING_VIEW).looking_at(Vec3::ZERO, Vec3::Y),
    ));
    commands.spawn((
        sunlight(SUN_COLOR, SUN_ILLUMINANCE, TOWARD_SUN, arena_shadows()),
        DespawnOnExit(PHASE),
    ));
    commands.spawn((
        fill_light(FILL_COLOR, FILL_ILLUMINANCE, Vec3::new(-14.0, 12.0, -10.0)),
        DespawnOnExit(PHASE),
    ));
}

const fn surroundings(arena: ArenaId) -> Surroundings {
    match arena {
        ArenaId::CastleYard => CASTLE_YARD_SURROUNDINGS,
        ArenaId::Colosseum => COLOSSEUM_SURROUNDINGS,
    }
}

/// Give the camera the [`Surroundings`] of the arena being played. The host knows it before the
/// camera first draws, but joiners may only hear of it some frames later.
fn surround_camera(
    arena: Single<&ArenaId>,
    cameras: Query<(Entity, Option<&Surroundings>), With<GameplayCamera>>,
    mut commands: Commands,
) {
    let wanted = surroundings(**arena);
    for (camera, current) in &cameras {
        if current != Some(&wanted) {
            commands.entity(camera).insert(wanted);
        }
    }
}

/// Desired resting [`VignetteBase`] for the local fighter's health and fire-ring state.
fn melee_danger_vignette(
    health: Option<Health>,
    outside_ring: bool,
    elapsed_secs: f32,
) -> VignetteBase {
    let Some(health) = health else {
        return VignetteBase::DEFAULT;
    };
    if !health.is_alive() {
        let shimmer = 0.5 + 0.5 * (elapsed_secs * 2.2).sin();
        return VignetteBase {
            intensity: BASE_VIGNETTE_INTENSITY + 0.08 + 0.04 * shimmer,
            color: WIZARD_VIGNETTE_COLOR,
        };
    }
    if health.max == 0 {
        return VignetteBase::DEFAULT;
    }
    let pulse = 0.5 + 0.5 * (elapsed_secs * 5.0).sin();
    if outside_ring {
        return VignetteBase {
            intensity: 0.56 + 0.14 * pulse,
            color: FIRE_RING_VIGNETTE_COLOR,
        };
    }
    let hp_ratio = health.remaining as f32 / health.max as f32;
    if hp_ratio < LOW_HEALTH_VIGNETTE_SHARE {
        let severity =
            ((LOW_HEALTH_VIGNETTE_SHARE - hp_ratio) / LOW_HEALTH_VIGNETTE_SHARE).clamp(0.0, 1.0);
        let (r, g, b) = LOW_HEALTH_VIGNETTE_COLOR;
        return VignetteBase {
            intensity: BASE_VIGNETTE_INTENSITY + severity * (0.24 + 0.10 * pulse),
            color: Color::srgb(r * severity, g * severity, b * severity),
        };
    }
    VignetteBase::DEFAULT
}

fn update_danger_vignette(
    time: Res<Time>,
    ring: Option<Single<&FireRing>>,
    own_player: Query<(&Health, &Transform), With<InputMarker<MeleeInput>>>,
    mut cameras: Query<&mut VignetteBase, With<GameplayCamera>>,
) {
    let local = own_player.iter().next();
    let health = local.map(|(h, _)| *h);
    let outside_ring = local.is_some_and(|(_, tf)| {
        ring.as_ref()
            .is_some_and(|r| r.active && !r.contains(tf.translation))
    });
    let wanted = melee_danger_vignette(health, outside_ring, time.elapsed_secs());
    for mut base in &mut cameras {
        if (base.intensity - wanted.intensity).abs() > 1e-5 || base.color != wanted.color {
            *base = wanted;
        }
    }
}

fn update_cursor_grab(
    mut window: Option<Single<(&Window, &mut CursorOptions), With<PrimaryWindow>>>,
    overlays: Query<(), MenuOverlay>,
    own_player: Query<&Health, With<InputMarker<MeleeInput>>>,
) {
    let Some((window, cursor)) = window.as_deref_mut() else {
        return;
    };
    // Both living knights and eliminated participants (floating wizards) use mouse look.
    let should_grab = window.focused && overlays.is_empty() && !own_player.is_empty();
    apply_cursor_grab(cursor, should_grab);
}

type CameraFighterRow<'w> = (
    &'w Fighter,
    &'w FighterState,
    &'w Health,
    &'w WizardState,
    &'w Transform,
    Has<InputMarker<MeleeInput>>,
);

/// How far back along `way` from `from` the camera goes to be `wanted` away. Zooming out further
/// than `usual` doesn't take it over the arena's walls, where what's around them is in the way.
fn room_inside(from: Vec3, way: Vec3, usual: f32, wanted: f32) -> f32 {
    let to_edge = |from: f32, way: f32, half: f32| {
        if way.abs() < 1e-4 {
            f32::INFINITY
        } else {
            (half.copysign(way) - from) / way
        }
    };
    let room = to_edge(from.x, way.x, ARENA_HALF_X - CAMERA_WALL_MARGIN).min(to_edge(
        from.z,
        way.z,
        ARENA_HALF_Z - CAMERA_WALL_MARGIN,
    ));
    wanted.min(room.max(usual))
}

/// `zoom` is how far the camera would be behind a knight.
fn wizard_camera_pose(wizard_pos: Vec3, yaw: f32, pitch: f32, zoom: f32) -> (Vec3, Quat) {
    let rot = look_rotation(yaw, pitch);
    let from = wizard_aim_origin(wizard_pos, yaw);
    let back = rot * Vec3::Z;
    let wanted = WIZARD_CAMERA_DISTANCE * zoom / CAMERA_DISTANCE;
    let mut pos = from + back * room_inside(from, back, WIZARD_CAMERA_DISTANCE, wanted);
    pos.y = pos.y.max(1.4);
    (pos, rot)
}

/// Where the camera behind a knight turns around them, and how far it is from there with nothing in
/// the way.
fn third_person_offset(fighter_pos: Vec3, rot: Quat, zoom: f32) -> (Vec3, Vec3) {
    let pivot = fighter_pos + Vec3::Y * CAMERA_PIVOT_Y;
    let distance = room_inside(pivot, rot * Vec3::Z, CAMERA_DISTANCE, zoom);
    (pivot, rot * Vec3::new(CAMERA_SHOULDER_X, 0.0, distance))
}

fn third_person_camera_pose(
    fighter_pos: Vec3,
    yaw: f32,
    pitch: f32,
    zoom: f32,
    hit_distance: Option<f32>,
) -> (Vec3, Quat) {
    let rot = look_rotation(yaw, pitch);
    let (pivot, offset) = third_person_offset(fighter_pos, rot, zoom);
    let desired_len = offset.length();
    let len = hit_distance.map_or(desired_len, |d| {
        (d - CAMERA_WALL_MARGIN).clamp(CAMERA_MIN_DISTANCE, desired_len)
    });
    let pos = pivot + (offset / desired_len) * len;
    (pos, rot)
}

#[allow(clippy::too_many_arguments)]
fn sync_camera(
    mut look: ResMut<LookAngles>,
    zoom: Res<Zoom>,
    watched: Res<Watched>,
    spatial_query: SpatialQuery,
    local_client: Query<&LocalId, (With<Client>, With<Connected>)>,
    fighters: Query<CameraFighterRow>,
    mut was_wizard: Local<bool>,
    mut camera: Single<&mut Transform, (With<GameplayCamera>, Without<Fighter>)>,
) {
    let you = local_peer_id(&local_client);

    // Eliminated participants ascend into floating wizard form with an aerial third-person view.
    if let Some((_, state, _, wizard, _, _)) = fighters
        .iter()
        .find(|(_, _, h, w, _, own)| *own && !h.is_alive() && w.active)
    {
        if !*was_wizard {
            *was_wizard = true;
            let initial_pitch = look.pitch.min(-32.0_f32.to_radians());
            let initial_yaw = if look.initialized {
                look.yaw
            } else {
                state.yaw
            };
            look.yaw = initial_yaw;
            look.pitch = super::body::clamp_wizard_pitch(initial_pitch);
            look.initialized = true;
        }
        let (yaw, pitch) = if look.initialized {
            (look.yaw, look.pitch)
        } else {
            (state.yaw, state.pitch)
        };
        let (pos, rot) = wizard_camera_pose(wizard.position, yaw, pitch, zoom.distance());
        camera.translation = pos;
        camera.rotation = rot;
        return;
    }
    *was_wizard = false;

    let own_alive = you.is_some_and(|you| {
        fighters
            .iter()
            .any(|(f, _, h, ..)| f.owner == you && h.is_alive())
    });

    if let Some((_, state, _, _, tf, _)) = fighters
        .iter()
        .find(|(f, _, h, _, _, own)| h.is_alive() && watched.sees_through(f, *own, own_alive))
    {
        let (yaw, pitch) = if own_alive && look.initialized {
            (look.yaw, look.pitch)
        } else {
            (state.yaw, state.pitch)
        };
        let rot = look_rotation(yaw, pitch);
        let zoom = zoom.distance();
        let (pivot, offset) = third_person_offset(tf.translation, rot, zoom);
        let max_dist = offset.length();
        let hit_distance = Dir3::new(offset / max_dist).ok().and_then(|dir| {
            let filter = SpatialQueryFilter::from_mask(MeleeLayer::Arena);
            spatial_query
                .cast_ray(pivot, dir, max_dist, true, &filter)
                .map(|hit| hit.distance)
        });
        let (pos, rot) = third_person_camera_pose(tf.translation, yaw, pitch, zoom, hit_distance);
        camera.translation = pos;
        camera.rotation = rot;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wizard::wizard_aim_at;

    #[test]
    fn third_person_camera_orbits_and_clamps_to_walls() {
        let fighter = Vec3::new(0.0, 0.9, 0.0);
        let pitch = -16.0_f32.to_radians();
        let (pos, _) = third_person_camera_pose(fighter, 0.0, pitch, CAMERA_DISTANCE, None);
        let pivot = fighter + Vec3::Y * CAMERA_PIVOT_Y;

        assert!(pos.z > fighter.z + 3.5, "expected camera behind fighter");
        assert!(pos.x > fighter.x, "expected slight right-shoulder offset");
        assert!(pos.y > pivot.y, "negative pitch should elevate camera");

        // Wall hit pulls the camera forward by CAMERA_WALL_MARGIN.
        let (clamped, _) =
            third_person_camera_pose(fighter, 0.0, pitch, CAMERA_DISTANCE, Some(2.0));
        let clamped_dist = (clamped - pivot).length();
        assert!((clamped_dist - (2.0 - CAMERA_WALL_MARGIN)).abs() < 1e-4);

        // Very close wall still respects CAMERA_MIN_DISTANCE.
        let (min_clamped, _) =
            third_person_camera_pose(fighter, 0.0, pitch, CAMERA_DISTANCE, Some(0.2));
        let min_dist = (min_clamped - pivot).length();
        assert!((min_dist - CAMERA_MIN_DISTANCE).abs() < 1e-4);
    }

    #[test]
    fn wizards_see_what_they_aim_at_past_themselves() {
        let wizard = Vec3::new(2.0, 6.5, -3.0);
        for target in [
            Vec3::new(2.0, 0.0, -14.0),
            Vec3::new(-7.0, 0.0, 1.0),
            Vec3::new(5.0, 0.0, -3.0),
        ] {
            let (yaw, pitch) = wizard_aim_at(wizard, target);
            for zoom in [NEAREST_ZOOM, CAMERA_DISTANCE, FARTHEST_ZOOM] {
                let (camera, rot) = wizard_camera_pose(wizard, yaw, pitch, zoom);
                let sight = rot * Vec3::NEG_Z;
                let missed_by = (target - camera).reject_from(sight).length();
                assert!(missed_by < 0.01, "not in the crosshair: {missed_by}");
                // The staff reaches about 0.65 m to the right.
                let to_side = (rot.inverse() * (wizard - camera)).x;
                assert!(to_side < -0.9, "in the way: {to_side}");
            }
        }
    }

    #[test]
    fn zooming_out_doesnt_take_the_camera_over_the_walls() {
        let pitch = -40.0_f32.to_radians();
        let behind = |z: f32, zoom: f32| {
            let fighter = Vec3::new(0.0, 0.9, z);
            let (pos, _) = third_person_camera_pose(fighter, 0.0, pitch, zoom, None);
            pos.z
        };
        // In the middle there's room.
        assert!(behind(0.0, FARTHEST_ZOOM) > behind(0.0, CAMERA_DISTANCE) + 3.0);
        assert!(behind(0.0, NEAREST_ZOOM) < behind(0.0, CAMERA_DISTANCE) - 1.0);
        // Halfway to the wall it goes as far as that, and right in front of it no further than ever.
        assert!(behind(10.0, FARTHEST_ZOOM) < ARENA_HALF_Z);
        assert!(behind(10.0, FARTHEST_ZOOM) > behind(10.0, CAMERA_DISTANCE));
        let usual = behind(ARENA_HALF_Z - 1.0, CAMERA_DISTANCE);
        assert!((behind(ARENA_HALF_Z - 1.0, FARTHEST_ZOOM) - usual).abs() < 1e-4);
    }

    #[test]
    fn the_arena_being_played_surrounds_the_camera() {
        let mut world = World::new();
        let camera = world.spawn(GameplayCamera).id();
        let mut schedule = Schedule::default();
        schedule.add_systems(surround_camera);

        // The arena isn't known yet.
        schedule.run(&mut world);
        assert!(world.get::<Surroundings>(camera).is_none());

        let arena = world.spawn(ArenaId::CastleYard).id();
        schedule.run(&mut world);
        assert_eq!(
            world.get::<Surroundings>(camera),
            Some(&CASTLE_YARD_SURROUNDINGS)
        );

        world.entity_mut(arena).insert(ArenaId::Colosseum);
        schedule.run(&mut world);
        assert_eq!(
            world.get::<Surroundings>(camera),
            Some(&COLOSSEUM_SURROUNDINGS)
        );
    }

    fn run_grab(focused: bool, fighter_health: Option<Health>) -> CursorOptions {
        let mut world = World::new();
        let win = world
            .spawn((
                Window {
                    focused,
                    ..default()
                },
                CursorOptions::default(),
                PrimaryWindow,
            ))
            .id();
        if let Some(health) = fighter_health {
            world.spawn((health, InputMarker::<MeleeInput>::default()));
        }
        let mut schedule = Schedule::default();
        schedule.add_systems(update_cursor_grab);
        schedule.run(&mut world);
        world.get::<CursorOptions>(win).unwrap().clone()
    }

    #[test]
    fn grabs_cursor_for_living_fighters_and_fallen_wizards_only_when_focused() {
        use bevy::window::CursorGrabMode;

        let grabbed = run_grab(true, Some(Health::full(100)));
        assert_eq!(grabbed.grab_mode, CursorGrabMode::Locked);
        assert!(!grabbed.visible);

        let unfocused = run_grab(false, Some(Health::full(100)));
        assert_eq!(unfocused.grab_mode, CursorGrabMode::None);
        assert!(unfocused.visible);

        // Eliminated participants become floating wizards and keep mouse look to aim spells.
        let wizard = run_grab(
            true,
            Some(Health {
                remaining: 0,
                max: 100,
            }),
        );
        assert_eq!(wizard.grab_mode, CursorGrabMode::Locked);
        assert!(!wizard.visible);

        // Late-joining spectators (no fighter entity) keep cursor free.
        let no_fighter = run_grab(true, None);
        assert_eq!(no_fighter.grab_mode, CursorGrabMode::None);
        assert!(no_fighter.visible);
    }

    #[test]
    fn danger_vignette_reacts_to_low_health_fire_ring_and_wizard_mode() {
        assert_eq!(
            melee_danger_vignette(None, false, 0.0),
            VignetteBase::DEFAULT
        );
        let wizard = melee_danger_vignette(
            Some(Health {
                remaining: 0,
                max: 100,
            }),
            true,
            0.0,
        );
        assert_eq!(wizard.color, WIZARD_VIGNETTE_COLOR);
        assert!(wizard.intensity > BASE_VIGNETTE_INTENSITY);
        assert_eq!(
            melee_danger_vignette(
                Some(Health {
                    remaining: 80,
                    max: 100,
                }),
                false,
                0.0,
            ),
            VignetteBase::DEFAULT
        );

        let low = melee_danger_vignette(
            Some(Health {
                remaining: 15,
                max: 100,
            }),
            false,
            0.0,
        );
        assert!(low.intensity > BASE_VIGNETTE_INTENSITY);
        let low_rgb = low.color.to_srgba();
        assert!(low_rgb.red > low_rgb.green);

        let fire = melee_danger_vignette(Some(Health::full(100)), true, 0.0);
        assert_eq!(fire.color, FIRE_RING_VIGNETTE_COLOR);
        assert!(fire.intensity >= 0.56);
    }
}
