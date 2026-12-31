//! Local-only visuals for Dodge: one fixed camera over the whole arena, the platform, the
//! dodgers, and in `visuals/` the hazards, those at the cannons, the hearts to pick up, those knocked
//! out, the effects and the HUD.
//!
//! Hazards are drawn at the moment the dodgers this player cares about are drawn at (see
//! [`ViewClock`]), so what looks like a hit is one.

mod cannoneer_visuals;
mod effects;
mod hazard_visuals;
mod heart_visuals;
mod hud;
mod knockouts;

use std::f32::consts::FRAC_PI_2;

use bevy::ecs::system::SystemParam;
use bevy::light::NotShadowCaster;
use bevy::prelude::*;
use bevy::world_serialization::WorldAssetRoot;
use lightyear::prelude::input::native::InputMarker;
use lightyear::prelude::{
    Client, Connected, DisableReplicateHierarchy, Interpolated, InterpolationTimeline, LocalId,
    LocalTimeline, NetworkTimeline, Tick,
};

use super::PHASE;
use super::config::{
    ARENA_RADIUS, HUB_HEIGHT, HUB_RADIUS, LASER_HEIGHT, PLAYER_HEIGHT, PLAYER_RADIUS,
};
use super::dodge_input::DodgeInput;
use super::dodger::{Dodger, DodgerState, Hearts};
use super::sounds::DodgeSoundsPlugin;
use cannoneer_visuals::CannoneerVisualsPlugin;
use effects::EffectsPlugin;
pub use hazard_visuals::{BallBurst, BombExploded, CannonFired, LaserLit};
use hazard_visuals::{HazardVisualsPlugin, glowing};
use heart_visuals::HeartVisualsPlugin;
use hud::HudPlugin;
use knockouts::KnockoutsPlugin;
use smocka_shared::camera::{GameplayCamera, gameplay_camera_3d};
use smocka_shared::emotes::EmoteAnchor;
use smocka_shared::minigames::gltf_models::{TeamColorTint, load_glb_scene};
use smocka_shared::minigames::impact::{ShakyCamera, unfrozen};
use smocka_shared::minigames::lighting::{
    Glow, arena_shadows, color_grading, fill_light, sunlight,
};
use smocka_shared::minigames::smoothing::{Smoothed, remember_previous_tick, smoothed};
use smocka_shared::minigames::surface_grain::{SurfaceGrain, SurfaceGrainMaterial};
use smocka_shared::minigames::surroundings::Surroundings;
use smocka_shared::players::{local_peer_id, player_color};

const LASER_HUB_GLB: &str = "minigames/dodge/laser_hub.glb";
const RUNNER_GLB: &str = "minigames/dodge/runner.glb";

const BACKDROP_COLOR: Color = Color::srgb(0.08, 0.07, 0.15);
const FLOOR_COLOR: Color = Color::srgb(0.17, 0.19, 0.31);
const FLOOR_LINE_COLOR: Color = Color::srgb(0.28, 0.32, 0.48);
const SIDE_COLOR: Color = Color::srgb(0.12, 0.13, 0.22);
const RIM_COLOR: Color = Color::srgb(0.90, 0.64, 0.20);
const HUB_COLOR: Color = Color::srgb(0.22, 0.24, 0.38);
const VISOR_COLOR: Color = Color::srgb(0.11, 0.14, 0.20);

const AMBIENT_BRIGHTNESS: f32 = 320.0;
const SUN_COLOR: Color = Color::srgb(1.0, 0.97, 0.92);
const SUN_ILLUMINANCE: f32 = 9_000.0;
const SUN_FROM: Vec3 = Vec3::new(5.0, 24.0, 7.0);
/// On the side of things away from the sun.
const FILL_COLOR: Color = Color::srgb(0.46, 0.58, 1.0);
const FILL_ILLUMINANCE: f32 = 2_000.0;
const FILL_FROM: Vec3 = Vec3::new(-12.0, 9.0, 5.0);

/// What the cannons and the laser's hub reflect: cool light from overhead, over the dark shaft.
const SURROUNDINGS: Surroundings = Surroundings {
    sky: Color::srgb(0.52, 0.58, 0.84),
    horizon: Color::srgb(0.26, 0.25, 0.44),
    walls: SHAFT_COLOR,
    ground: Color::srgb(0.24, 0.26, 0.42),
    wall_height: 0.15,
    sun_glow: Color::linear_rgb(1.0, 0.94, 0.84),
    toward_sun: SUN_FROM,
};

/// What's brighter than this glows: a little more than anything in the sun.
const GLOW: Glow = Glow {
    above: 4.0,
    strength: 0.35,
};

/// The shaft under the platform: rings this wide (their radius) this far down, in metres.
const SHAFT_RINGS: [(f32, f32); 4] = [(13.0, -6.0), (15.0, -11.0), (17.0, -17.0), (19.0, -24.0)];
const SHAFT_COLOR: Color = Color::srgb(0.19, 0.19, 0.34);
/// It fades into the dark between these distances from the camera, in metres. Everything in the
/// arena is nearer.
const SHAFT_FADE: (f32, f32) = (29.0, 50.0);

/// Where the camera is and what it looks at: high enough to judge where everyone stands, low
/// enough to see them jump.
const CAMERA_EYE: Vec3 = Vec3::new(0.0, 13.5, 15.5);
const CAMERA_TARGET: Vec3 = Vec3::new(0.0, 0.0, 0.5);
/// How far a hard hit can shake it, in metres.
const CAMERA_SHAKE_REACH: f32 = 0.28;
/// How tall the view is, as the tangent of half its angle, on a 16:9 screen. Narrower screens see
/// more above and below, so the arena still fits. The player's field of view setting doesn't
/// apply: everyone sees the whole arena.
const VIEW_HALF_HEIGHT: f32 = 0.395;
const VIEW_ASPECT: f32 = 16.0 / 9.0;

/// How often a dodger that was just hit blinks, per second.
const BLINKS_PER_SECOND: f32 = 7.0;
/// How much a dodger stretches as it moves up or down, per metre per second.
const STRETCH: f32 = 0.018;
/// Height of things drawn flat on the floor: dodgers' shadows, and the floor's own lines under
/// them.
const SHADOW_HEIGHT: f32 = 0.03;
const LINE_HEIGHT: f32 = 0.01;

/// Lies a flat mesh, such as a circle, on the floor.
fn flat_on_floor() -> Quat {
    Quat::from_rotation_x(-FRAC_PI_2)
}

/// Turns something that points along `+x` to `angle`, in radians from `+x` towards `+z`.
fn pointing(angle: f32) -> Quat {
    Quat::from_rotation_y(-angle)
}

/// Local only: triggered as a dodger leaves the floor by jumping.
#[derive(Event, Debug, Clone, Copy, PartialEq)]
pub struct DodgerJumped {
    /// Whether it's this player's own.
    pub own: bool,
}

/// Draws the round and plays its sounds. Kept separate from [`DodgePlugin`](super::DodgePlugin) so
/// headless tests never touch rendering.
pub struct DodgeVisualsPlugin;

impl Plugin for DodgeVisualsPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            DodgeSoundsPlugin,
            EffectsPlugin,
            HazardVisualsPlugin,
            CannoneerVisualsPlugin,
            HeartVisualsPlugin,
            KnockoutsPlugin,
            HudPlugin,
        ));
        app.add_systems(OnEnter(PHASE), (spawn_camera_and_sun, spawn_arena));
        app.add_systems(
            FixedFirst,
            remember_previous_tick::<DodgerState>.run_if(in_state(PHASE)),
        );
        app.add_systems(
            Update,
            (
                fit_view,
                attach_dodger_visuals,
                draw_dodgers.run_if(unfrozen),
                notice_jumps,
            )
                .chain()
                .run_if(in_state(PHASE)),
        );
    }
}

/// The moment the hazards are drawn at.
///
/// A player's own dodger is drawn between its last two ticks (see
/// [`smoothing`](smocka_shared::minigames::smoothing)), as is everyone on the host. A joiner who
/// only watches, or fires a cannon, sees every dodger a little in the past, so sees the hazards
/// then too: otherwise a laser would pass through people before they jumped it.
#[derive(SystemParam)]
struct ViewClock<'w, 's> {
    timeline: Res<'w, LocalTimeline>,
    fixed: Res<'w, Time<Fixed>>,
    interpolation: Option<Res<'w, InterpolationTimeline>>,
    own: Query<'w, 's, (), (With<Dodger>, With<InputMarker<DodgeInput>>)>,
    interpolated: Query<'w, 's, (), (With<Dodger>, With<Interpolated>)>,
}

impl ViewClock<'_, '_> {
    /// How many seconds after tick `tick` the moment is. Negative before it.
    fn since(&self, tick: Tick) -> f32 {
        let watching = self.own.is_empty() && !self.interpolated.is_empty();
        let past = self
            .interpolation
            .as_deref()
            .filter(|interpolation| watching && interpolation.is_synced())
            .map(|interpolation| interpolation.now());
        let (now, overstep) = match past {
            Some(past) => (past.tick(), past.overstep().to_f32()),
            None => (self.timeline.tick() - 1, self.fixed.overstep_fraction()),
        };
        ((now - tick) as f32 + overstep) * self.fixed.timestep().as_secs_f32()
    }
}

fn spawn_camera_and_sun(mut commands: Commands) {
    commands.spawn((
        gameplay_camera_3d(PHASE),
        ShakyCamera::reaching(CAMERA_SHAKE_REACH),
        color_grading(-0.025, 1.08, 1.06),
        Projection::Perspective(PerspectiveProjection {
            fov: view_angle(VIEW_ASPECT),
            ..default()
        }),
        Camera {
            clear_color: ClearColorConfig::Custom(BACKDROP_COLOR),
            ..default()
        },
        AmbientLight {
            color: Color::srgb(0.86, 0.88, 1.0),
            brightness: AMBIENT_BRIGHTNESS,
            ..default()
        },
        SURROUNDINGS,
        DistanceFog {
            color: BACKDROP_COLOR,
            falloff: FogFalloff::Linear {
                start: SHAFT_FADE.0,
                end: SHAFT_FADE.1,
            },
            ..default()
        },
        GLOW,
        camera_at_rest(),
    ));
    commands.spawn((
        sunlight(SUN_COLOR, SUN_ILLUMINANCE, SUN_FROM, arena_shadows()),
        DespawnOnExit(PHASE),
    ));
    commands.spawn((
        fill_light(FILL_COLOR, FILL_ILLUMINANCE, FILL_FROM),
        DespawnOnExit(PHASE),
    ));
}

/// The camera when it isn't shaking.
fn camera_at_rest() -> Transform {
    Transform::from_translation(CAMERA_EYE).looking_at(CAMERA_TARGET, Vec3::Y)
}

/// The vertical angle of view that shows the whole arena on a screen `aspect` times as wide as
/// tall.
fn view_angle(aspect: f32) -> f32 {
    2.0 * (VIEW_HALF_HEIGHT * (VIEW_ASPECT / aspect).max(1.0)).atan()
}

/// Keep the whole arena in view as the window changes shape.
fn fit_view(mut cameras: Query<&mut Projection, With<GameplayCamera>>) {
    for mut projection in &mut cameras {
        let Projection::Perspective(perspective) = projection.as_ref() else {
            continue;
        };
        let angle = view_angle(perspective.aspect_ratio);
        if (perspective.fov - angle).abs() > 1e-4
            && let Projection::Perspective(perspective) = projection.as_mut()
        {
            perspective.fov = angle;
        }
    }
}

fn spawn_arena(
    mut commands: Commands,
    assets: Res<AssetServer>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut grain_materials: ResMut<Assets<SurfaceGrainMaterial>>,
) {
    let disc = |radius: f32, height: f32| {
        let cylinder = Cylinder::new(radius, height).mesh();
        cylinder.resolution(96).build()
    };
    let plain = |color: Color| StandardMaterial {
        base_color: color,
        perceptual_roughness: 0.8,
        ..default()
    };
    let [line, rim, hub] =
        [FLOOR_LINE_COLOR, RIM_COLOR, HUB_COLOR].map(|color| materials.add(plain(color)));
    // Its bumps are big, as the camera is far away.
    let [floor, side] = [FLOOR_COLOR, SIDE_COLOR].map(|color| {
        grain_materials.add(SurfaceGrainMaterial {
            base: plain(color),
            extension: SurfaceGrain::stone().with_relief(7.0, 0.16),
        })
    });
    commands.spawn((
        Mesh3d(meshes.add(disc(ARENA_RADIUS, 0.1))),
        MeshMaterial3d(floor),
        Transform::from_xyz(0.0, -0.05, 0.0),
        DespawnOnExit(PHASE),
    ));
    commands.spawn((
        Mesh3d(meshes.add(disc(ARENA_RADIUS + 0.2, 1.1))),
        MeshMaterial3d(side),
        Transform::from_xyz(0.0, -0.61, 0.0),
        DespawnOnExit(PHASE),
    ));

    let mut part = |mesh: Mesh, material: Handle<StandardMaterial>, transform: Transform| {
        commands.spawn((
            Mesh3d(meshes.add(mesh)),
            MeshMaterial3d(material),
            transform,
            DespawnOnExit(PHASE),
        ));
    };
    // Rings and spokes, to judge distances by.
    for radius in [3.2, 5.6] {
        part(
            Annulus::new(radius - 0.04, radius + 0.04)
                .mesh()
                .resolution(96)
                .build(),
            line.clone(),
            Transform::from_xyz(0.0, LINE_HEIGHT, 0.0).with_rotation(flat_on_floor()),
        );
    }
    let tube = |radius: f32, thickness: f32| {
        Torus {
            minor_radius: thickness,
            major_radius: radius,
        }
        .mesh()
        .minor_resolution(12)
        .major_resolution(96)
        .build()
    };
    part(
        tube(ARENA_RADIUS + 0.1, 0.13),
        rim.clone(),
        Transform::from_xyz(0.0, 0.05, 0.0),
    );
    let hub_glb = load_glb_scene(&assets, LASER_HUB_GLB);
    if hub_glb.is_none() {
        part(
            disc(HUB_RADIUS, HUB_HEIGHT),
            hub.clone(),
            Transform::from_xyz(0.0, HUB_HEIGHT * 0.5, 0.0),
        );
        part(
            Sphere::new(HUB_RADIUS * 0.8).mesh().uv(48, 24),
            hub,
            Transform::from_xyz(0.0, HUB_HEIGHT, 0.0).with_scale(Vec3::new(1.0, 0.45, 1.0)),
        );
        part(
            tube(HUB_RADIUS, 0.09),
            rim,
            Transform::from_xyz(0.0, HUB_HEIGHT, 0.0),
        );
        part(
            tube(HUB_RADIUS, 0.07),
            line,
            Transform::from_xyz(0.0, LASER_HEIGHT, 0.0),
        );
    }
    if let Some(scene) = hub_glb {
        commands.spawn((WorldAssetRoot(scene), DespawnOnExit(PHASE)));
    }

    let shaft = materials.add(StandardMaterial {
        base_color: SHAFT_COLOR,
        unlit: true,
        ..default()
    });
    for (radius, height) in SHAFT_RINGS {
        commands.spawn((
            Mesh3d(meshes.add(tube(radius, 0.09))),
            MeshMaterial3d(shaft.clone()),
            NotShadowCaster,
            Transform::from_xyz(0.0, height, 0.0),
            DespawnOnExit(PHASE),
        ));
    }
}

/// On a dodger once it has its figure.
#[derive(Component)]
struct DodgerVisual {
    /// The figure itself.
    body: Entity,
    /// The dark spot under it, which stays on the floor as it jumps.
    shadow: Entity,
    in_air: bool,
}

/// Give every new dodger its figure in its player's colour, a shadow on the floor, and a ring round
/// this player's own.
fn attach_dodger_visuals(
    mut commands: Commands,
    assets: Res<AssetServer>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    dodgers: Query<(Entity, &Dodger, &DodgerState), Without<DodgerVisual>>,
    local_client: Query<&LocalId, (With<Client>, With<Connected>)>,
) {
    for (entity, dodger, state) in &dodgers {
        let color = player_color(dodger.color);
        let body = commands
            .spawn((
                Transform::from_xyz(0.0, PLAYER_HEIGHT * 0.5, 0.0),
                Visibility::default(),
                DisableReplicateHierarchy,
            ))
            .id();
        insert_figure(
            &mut commands,
            &assets,
            &mut meshes,
            &mut materials,
            body,
            color,
        );
        let mut flat = |color: Color| materials.add(glowing(color));
        let shadow = commands
            .spawn((
                Mesh3d(meshes.add(Circle::new(PLAYER_RADIUS * 1.15))),
                MeshMaterial3d(flat(Color::srgba(0.01, 0.01, 0.04, 0.6))),
                NotShadowCaster,
                Transform::from_rotation(flat_on_floor()),
                DisableReplicateHierarchy,
            ))
            .id();
        if local_peer_id(&local_client) == Some(dodger.owner) {
            let ring = Annulus::new(PLAYER_RADIUS * 1.3, PLAYER_RADIUS * 1.6);
            commands.spawn((
                Mesh3d(meshes.add(ring.mesh().resolution(48).build())),
                MeshMaterial3d(flat(Color::WHITE)),
                NotShadowCaster,
                // The shadow's own height and flatness.
                Transform::default(),
                ChildOf(shadow),
            ));
        }
        commands
            .entity(entity)
            .insert((
                DodgerVisual {
                    body,
                    shadow,
                    in_air: false,
                },
                EmoteAnchor::head_3d(dodger.owner, PLAYER_HEIGHT + 1.3),
                Transform::from_translation(state.position),
                Visibility::default(),
            ))
            .add_children(&[body, shadow]);
    }
}

/// Give `body` a player's figure in `color`, with its middle at the origin: a Blender model, or a
/// capsule with a visor if it's missing.
fn insert_figure(
    commands: &mut Commands,
    assets: &AssetServer,
    meshes: &mut Assets<Mesh>,
    materials: &mut Assets<StandardMaterial>,
    body: Entity,
    color: Color,
) {
    let mut body = commands.entity(body);
    // The sun's shadow would fall beside the one on the floor, which shows where a dodger lands.
    if let Some(scene) = load_glb_scene(assets, RUNNER_GLB) {
        body.insert((
            WorldAssetRoot(scene),
            TeamColorTint::new(color).without_shadow(),
        ));
        return;
    }
    let mut material = |color: Color| {
        materials.add(StandardMaterial {
            base_color: color,
            perceptual_roughness: 0.6,
            ..default()
        })
    };
    let capsule = Capsule3d::new(PLAYER_RADIUS, PLAYER_HEIGHT - 2.0 * PLAYER_RADIUS);
    let visor = Cuboid::new(0.2, 0.2, 0.56);
    body.insert((
        Mesh3d(meshes.add(capsule)),
        MeshMaterial3d(material(color)),
        NotShadowCaster,
        children![(
            Mesh3d(meshes.add(visor)),
            MeshMaterial3d(material(VISOR_COLOR)),
            NotShadowCaster,
            Transform::from_xyz(PLAYER_RADIUS * 0.8, 0.32, 0.0),
        )],
    ));
}

/// Draw every dodger where it is, between ticks. One that was just hit blinks.
///
/// A joiner sees their own last hit before the host confirms that they're out. Until then their
/// dodger flies on as the hit threw it, for its knockout to take over from (see [`knockouts`]).
fn draw_dodgers(
    fixed: Res<Time<Fixed>>,
    time: Res<Time>,
    timeline: Res<LocalTimeline>,
    mut dodgers: Query<(Smoothed<DodgerState>, &Hearts, &DodgerVisual)>,
    mut parts: Query<(&mut Transform, &mut Visibility), Without<DodgerVisual>>,
) {
    let blinked_off = (time.elapsed_secs() * BLINKS_PER_SECOND).fract() > 0.6;
    for ((current, previous, mut transform), hearts, visual) in &mut dodgers {
        let state = smoothed(current, previous, fixed.overstep_fraction());
        transform.translation = state.position;
        transform.rotation = pointing(state.facing);
        if let Ok((mut body, mut visibility)) = parts.get_mut(visual.body) {
            let tall = 1.0 + (state.velocity.y.abs() * STRETCH).min(0.2);
            // As much thinner as it's taller.
            let wide = 1.0 / tall.sqrt();
            body.scale = Vec3::new(wide, tall, wide);
            let hidden = hearts.left > 0 && blinked_off && hearts.is_safe(timeline.tick());
            visibility.set_if_neq(if hidden {
                Visibility::Hidden
            } else {
                Visibility::Inherited
            });
        }
        if let Ok((mut shadow, _)) = parts.get_mut(visual.shadow) {
            shadow.translation.y = SHADOW_HEIGHT - state.position.y;
            shadow.scale = Vec3::splat(1.0 / (1.0 + 0.35 * state.position.y));
        }
    }
}

/// Trigger [`DodgerJumped`] as dodgers jump. Being thrown by a hit isn't jumping.
fn notice_jumps(
    timeline: Res<LocalTimeline>,
    mut dodgers: Query<(
        &DodgerState,
        &Hearts,
        &mut DodgerVisual,
        Has<InputMarker<DodgeInput>>,
    )>,
    mut commands: Commands,
) {
    for (state, hearts, mut visual, own) in &mut dodgers {
        let in_air = !state.on_ground();
        if visual.in_air == in_air {
            continue;
        }
        visual.in_air = in_air;
        if in_air && !hearts.is_safe(timeline.tick()) {
            commands.trigger(DodgerJumped { own });
        }
    }
}

#[cfg(test)]
mod tests {
    use std::f32::consts::{FRAC_PI_2, TAU};

    use bevy::math::{Vec2, Vec3};

    use super::{SHAFT_FADE, VIEW_ASPECT, camera_at_rest, pointing, view_angle};
    use crate::config::{ARENA_RADIUS, PLAYER_HEIGHT};
    use smocka_shared::minigames::lighting::ARENA_SHADOW_DISTANCE;

    #[test]
    fn the_whole_arena_is_in_view_on_any_screen() {
        let camera = camera_at_rest().to_matrix().inverse();
        // Everyone at the rim, from their feet to the top of a jump.
        let rim = (0..64).flat_map(|step| {
            let at = Vec2::from_angle(step as f32 * TAU / 64.0) * ARENA_RADIUS;
            [0.0, PLAYER_HEIGHT + 1.5].map(|height| Vec3::new(at.x, height, at.y))
        });
        let seen: Vec<Vec3> = rim.map(|point| camera.transform_point3(point)).collect();
        for at in &seen {
            assert!(-at.z < ARENA_SHADOW_DISTANCE, "{at} is too far for shadows");
            assert!(at.length() < SHAFT_FADE.0, "{at} fades like the shaft");
        }
        for aspect in [1.0, 4.0 / 3.0, VIEW_ASPECT, 21.0 / 9.0] {
            let half_height = (view_angle(aspect) * 0.5).tan();
            for at in &seen {
                let (x, y) = (at.x / -at.z, at.y / -at.z);
                assert!(y.abs() < half_height, "{at} at {aspect}");
                assert!(x.abs() < half_height * aspect, "{at} at {aspect}");
            }
        }
    }

    #[test]
    fn pointing_turns_from_x_towards_z() {
        let quarter = pointing(FRAC_PI_2) * Vec3::X;
        assert!(quarter.distance(Vec3::Z) < 1e-5);
    }
}
