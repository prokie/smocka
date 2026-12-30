//! Making hits feel heavy: a shaking camera, and a freeze of a few frames when someone is knocked
//! out. Any minigame's visuals can ask [`Impact`] for either.
//!
//! It's all local to each peer: nothing is sent, and the simulation never stops. A freeze only
//! holds what's drawn, by skipping the systems that draw and animate ([`unfrozen`]), and then
//! the picture catches up.
//!
//! A camera that sees through a player's eyes turns instead of moving
//! ([`ShakyCamera::turning`]), as moving could take it into a wall.

use std::time::Duration;

use bevy::camera::CameraUpdateSystems;
use bevy::input::gamepad::{GamepadRumbleIntensity, GamepadRumbleRequest};
use bevy::post_process::effect_stack::{ChromaticAberration, Vignette};
use bevy::prelude::*;
use bevy::time::TimeSystems;

use crate::camera::VignetteBase;
use crate::controls::InputDevice;
use crate::session::{SessionPhase, WinningMoment};

/// How long a knockout holds the picture, in seconds: 3 frames at 60 Hz.
const FREEZE_SECONDS: f32 = 0.05;
/// How much a shake dies down per second.
const SHAKE_DECAY: f32 = 3.0;
/// How quickly a directional camera kick settles back to neutral (per second).
const KICK_DECAY: f32 = 5.5;
/// Multiplier from [`ShakyCamera::turn`] to peak directional kick rotation.
const KICK_TURN_SCALE: f32 = 1.4;
/// Peak RGB-split chromatic aberration intensity on a knockout, and how fast it decays per second.
const KNOCKOUT_CHROMATIC: f32 = 0.018;
const CHROMATIC_DECAY: f32 = 4.5;
/// Extra [`Vignette`] intensity layered over [`VignetteBase`] at peak knockout impact.
const IMPACT_VIGNETTE_BOOST: f32 = 0.25;
/// Shake intensity above which a heavy hit also triggers a subtle chromatic aberration pulse.
const HEAVY_SHAKE_THRESHOLD: f32 = 0.5;

/// How far a 2D camera moves at a shake of 1, in world units.
const REACH_2D: f32 = 7.0;

/// A ball hit back slower than this share of its top speed doesn't shake the camera.
const FAST_HIT_FROM: f32 = 0.6;
/// How much the slowest and fastest of the hits that do shake it, do.
const FAST_HIT_SHAKE: (f32, f32) = (0.3, 0.6);

/// Minimum shake intensity that triggers a controller rumble pulse.
const RUMBLE_MIN_SHAKE: f32 = 0.15;

/// Virtual time scale during the initial slow-mo beat of a [`WinningMoment`].
const VICTORY_SLOW_SCALE: f32 = 0.32;
/// Real-time seconds held at [`VICTORY_SLOW_SCALE`] before easing back to normal speed.
const VICTORY_SLOW_HOLD_SECS: f32 = 0.45;
/// Real-time seconds to ramp from [`VICTORY_SLOW_SCALE`] back to `1.0`.
const VICTORY_SLOW_RAMP_SECS: f32 = 0.30;
/// Real-time seconds for the camera punch-in to reach full zoom.
const VICTORY_PUNCH_IN_SECS: f32 = 0.24;
/// Share of vertical FOV trimmed at full victory punch-in on 3D perspective cameras.
const VICTORY_PERSPECTIVE_ZOOM: f32 = 0.14;
/// Share of ortho scale trimmed at full victory punch-in on 2D orthographic cameras.
const VICTORY_ORTHO_ZOOM: f32 = 0.10;
/// Extra vignette intensity at full victory punch-in.
const VICTORY_VIGNETTE_BOOST: f32 = 0.10;

/// Local virtual time scale `elapsed` real seconds into a [`WinningMoment`]: slows briefly on the
/// decisive hit/finish, then eases smoothly back to `1.0`.
pub fn victory_time_scale(elapsed: f32) -> f32 {
    if elapsed <= VICTORY_SLOW_HOLD_SECS {
        return VICTORY_SLOW_SCALE;
    }
    let ramp = ((elapsed - VICTORY_SLOW_HOLD_SECS) / VICTORY_SLOW_RAMP_SECS).clamp(0.0, 1.0);
    let smooth = ramp * ramp * (3.0 - 2.0 * ramp);
    VICTORY_SLOW_SCALE + (1.0 - VICTORY_SLOW_SCALE) * smooth
}

/// Normalized camera punch-in amount (`0.0..=1.0`) `elapsed` real seconds into a [`WinningMoment`].
pub fn victory_punch_in(elapsed: f32) -> f32 {
    let t = (elapsed / VICTORY_PUNCH_IN_SECS).clamp(0.0, 1.0);
    1.0 - (1.0 - t).powi(3)
}

/// Local visual state tracking the slow-mo and camera punch-in during a [`WinningMoment`].
#[derive(Resource, Debug, Default, Clone, Copy, PartialEq)]
struct VictoryMomentVisual {
    active: bool,
    elapsed: f32,
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct RumblePulse {
    strength: f32,
    knockout: bool,
}

/// What this peer's screen is feeling right now.
#[derive(Resource, Debug, Default, Clone, Copy, PartialEq)]
pub struct Impact {
    /// How much the camera shakes, from 0 to 1. It moves by the square, so small ones stay small.
    shake: f32,
    /// Directional world-space camera kick impulse (length in `0.0..=1.0`), decaying smoothly back
    /// to zero so incoming and landed hits read cleanly by direction.
    kick: Vec3,
    /// How long the picture still stands still, in seconds.
    freeze: f32,
    /// Current chromatic aberration pulse intensity on 3D gameplay cameras.
    chromatic: f32,
    /// Pending controller rumble pulse for the current frame.
    rumble: Option<RumblePulse>,
}

impl Impact {
    /// Shake the camera at least this much, from 0 to 1.
    pub fn shake(&mut self, amount: f32) {
        let clamped = amount.clamp(0.0, 1.0);
        self.shake = self.shake.max(clamped);
        if clamped > HEAVY_SHAKE_THRESHOLD {
            self.chromatic = self
                .chromatic
                .max((clamped - HEAVY_SHAKE_THRESHOLD) * 0.016);
        }
        if clamped >= RUMBLE_MIN_SHAKE {
            self.rumble = Some(match self.rumble {
                Some(prev) => RumblePulse {
                    strength: prev.strength.max(clamped),
                    knockout: prev.knockout,
                },
                None => RumblePulse {
                    strength: clamped,
                    knockout: false,
                },
            });
        }
    }

    /// Apply a directional world-space camera kick along `world_direction` with intensity `amount`
    /// (`0.0..=1.0`). Turns 3D cameras away from incoming blows (pitching back on frontal hits and
    /// banking away from side hits) and nudges 2D cameras along the impact.
    pub fn kick(&mut self, world_direction: Vec3, amount: f32) {
        let clamped = amount.clamp(0.0, 1.0);
        if clamped <= 0.0 {
            return;
        }
        let Some(dir) = world_direction.try_normalize() else {
            return;
        };
        let impulse = dir * clamped;
        let combined = self.kick + impulse;
        self.kick = combined.clamp_length_max(self.kick.length().max(clamped).min(1.0));
    }

    /// Brief hitstop freeze for weighty melee hits/parries, then shake without full knockout flash.
    pub fn hitstop(&mut self, freeze_secs: f32, shake: f32) {
        self.freeze = self.freeze.max(freeze_secs.clamp(0.0, 0.1));
        self.shake(shake);
    }

    /// Someone was knocked out: hold the picture for a moment, then shake at least this much.
    pub fn knockout(&mut self, shake: f32) {
        self.freeze = FREEZE_SECONDS;
        self.shake(shake);
        self.chromatic = self.chromatic.max(KNOCKOUT_CHROMATIC);
        let strength = self
            .rumble
            .map_or(shake.clamp(0.0, 1.0), |prev| {
                prev.strength.max(shake.clamp(0.0, 1.0))
            })
            .max(0.75);
        self.rumble = Some(RumblePulse {
            strength,
            knockout: true,
        });
    }

    /// Whether the picture is standing still.
    pub fn is_frozen(self) -> bool {
        self.freeze > 0.0
    }

    /// Current chromatic aberration intensity to apply to 3D cameras (silent while frozen).
    fn chromatic_intensity(self) -> f32 {
        if self.is_frozen() {
            0.0
        } else {
            self.chromatic
        }
    }

    /// `dt` seconds later. A shake, directional kick, and chromatic pulse wait for a freeze to end.
    fn fade(&mut self, dt: f32) {
        if self.is_frozen() {
            self.freeze = (self.freeze - dt).max(0.0);
        } else {
            self.shake = (self.shake - SHAKE_DECAY * dt).max(0.0);
            self.kick = self.kick.move_towards(Vec3::ZERO, KICK_DECAY * dt);
            self.chromatic = (self.chromatic - CHROMATIC_DECAY * dt * KNOCKOUT_CHROMATIC).max(0.0);
        }
    }

    /// Current eased world-space directional kick impulse (silent while frozen).
    fn kick_impulse(self) -> Vec3 {
        if self.is_frozen() {
            Vec3::ZERO
        } else {
            self.kick * self.kick.length()
        }
    }

    /// How far off its place the camera is at `time` (in seconds), as a share of its reach: to the
    /// side and up. The third is how far it tips over, which only one that turns does.
    fn sway(self, time: f32) -> Vec3 {
        if self.is_frozen() {
            return Vec3::ZERO;
        }
        // Unrelated speeds, so they never line up into a visible circle.
        let sway = [(71.0, 0.0), (57.0, 1.0), (43.0, 2.1)]
            .map(|(speed, start)| (time * speed + start).sin());
        Vec3::from_array(sway) * self.shake * self.shake
    }
}

/// Run condition: the picture isn't standing still after a knockout. For systems that draw or
/// animate what's in a minigame's world.
pub fn unfrozen(impact: Option<Res<Impact>>) -> bool {
    !impact.is_some_and(|impact| impact.is_frozen())
}

/// How much a ball going `speed` shakes the camera as a paddle hits it back, if it's fast enough
/// to, given the fastest it can go.
pub fn fast_hit_shake(speed: f32, max_speed: f32) -> Option<f32> {
    let share = speed / max_speed;
    let (least, most) = FAST_HIT_SHAKE;
    (share >= FAST_HIT_FROM).then(|| {
        let above = (share - FAST_HIT_FROM) / (1.0 - FAST_HIT_FROM);
        least.lerp(most, above.clamp(0.0, 1.0))
    })
}

/// A gameplay camera that [`Impact`] shakes.
///
/// It's only off its place while a frame is drawn: [`ImpactPlugin`] puts it back before the next
/// one, so systems that move the camera never see the shake.
#[derive(Component, Debug)]
pub struct ShakyCamera {
    /// How far it moves at a shake of 1, in world units.
    reach: f32,
    /// How far it turns at a shake of 1, in radians.
    turn: f32,
    /// Its place, while it's off it.
    place: Option<Transform>,
    offset: Vec3,
    /// Perspective FOV saved before a [`WinningMoment`] punch-in, restored in `First`.
    saved_fov: Option<f32>,
    /// Orthographic scale saved before a [`WinningMoment`] punch-in, restored in `First`.
    saved_ortho_scale: Option<f32>,
}

impl ShakyCamera {
    /// A camera that moves `reach` world units at a shake of 1.
    pub fn reaching(reach: f32) -> Self {
        Self {
            reach,
            turn: 0.0,
            place: None,
            offset: Vec3::ZERO,
            saved_fov: None,
            saved_ortho_scale: None,
        }
    }

    /// A camera that stays where it is, and turns `turn` radians at a shake of 1.
    pub fn turning(turn: f32) -> Self {
        Self {
            turn,
            ..Self::reaching(0.0)
        }
    }

    /// For a [`gameplay_camera_2d`](crate::camera::gameplay_camera_2d) that shows about as much as
    /// the virtual screen. Give what fills the screen a [`shake_margin`].
    pub fn in_2d() -> Self {
        Self::reaching(REACH_2D)
    }

    /// How far off its place the camera was in the last frame drawn, which is what its
    /// `GlobalTransform` still includes.
    pub fn offset(&self) -> Vec3 {
        self.offset
    }
}

/// A slightly larger copy of an arena that fills the screen, as a child behind it, so a shake
/// doesn't show the emptiness past its edges. The image's edges must be plain.
pub fn shake_margin(image: Handle<Image>, arena_size: Vec2) -> impl Bundle {
    (
        Sprite {
            custom_size: Some(arena_size + 2.0 * REACH_2D),
            ..Sprite::from_image(image)
        },
        Transform::from_xyz(0.0, 0.0, -0.01),
    )
}

/// When [`ShakyCamera`]s are shaken, in `PostUpdate`: systems that move one run before this.
#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
pub struct ShakeCameras;

/// Convert an impact pulse into a controller rumble duration and motor intensity.
pub fn impact_rumble(strength: f32, knockout: bool) -> (Duration, GamepadRumbleIntensity) {
    let s = strength.clamp(0.0, 1.0);
    if knockout {
        (
            Duration::from_millis(240),
            GamepadRumbleIntensity {
                strong_motor: (s * 0.95).clamp(0.4, 1.0),
                weak_motor: (s * 0.75).clamp(0.3, 1.0),
            },
        )
    } else {
        (
            Duration::from_millis(80 + (s * 100.0) as u64),
            GamepadRumbleIntensity {
                strong_motor: (s * 0.65).clamp(0.0, 1.0),
                weak_motor: (s * 0.90).clamp(0.0, 1.0),
            },
        )
    }
}

/// Shakes the cameras and fades each [`Impact`]. For peers that draw the minigames.
pub struct ImpactPlugin;

impl Plugin for ImpactPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Impact>();
        app.init_resource::<VictoryMomentVisual>();
        app.add_message::<GamepadRumbleRequest>();
        app.add_systems(
            First,
            (
                steady_cameras,
                fade_impact.after(TimeSystems),
                drive_victory_moment.after(TimeSystems),
            ),
        );
        app.add_systems(
            PostUpdate,
            (
                shake_cameras
                    .in_set(ShakeCameras)
                    .before(TransformSystems::Propagate)
                    // What's culled goes by the punched-in projection, so what's drawn has to too.
                    .before(CameraUpdateSystems),
                apply_chromatic_aberration,
                apply_vignette,
                send_impact_rumble,
            ),
        );
    }
}

/// Drive local slow-mo and punch-in progress from [`WinningMoment`] while a minigame is active,
/// always restoring `Time<Virtual>` speed to `1.0` once the moment ends.
fn drive_victory_moment(
    real_time: Option<Res<Time<Real>>>,
    virtual_time: Option<ResMut<Time<Virtual>>>,
    phase: Option<Res<State<SessionPhase>>>,
    moment: Option<Single<&WinningMoment>>,
    mut visual: ResMut<VictoryMomentVisual>,
) {
    let in_moment = moment.is_some_and(|moment| moment.0)
        && phase.is_some_and(|phase| phase.get().is_minigame());
    if in_moment {
        if !visual.active {
            visual.active = true;
            visual.elapsed = 0.0;
        } else if let Some(real) = real_time {
            visual.elapsed += real.delta_secs();
        }
        if let Some(mut vtime) = virtual_time {
            vtime.set_relative_speed(victory_time_scale(visual.elapsed));
        }
    } else if visual.active {
        visual.active = false;
        visual.elapsed = 0.0;
        if let Some(mut vtime) = virtual_time {
            vtime.set_relative_speed(1.0);
        }
    }
}

fn send_impact_rumble(
    mut impact: ResMut<Impact>,
    device: Option<Res<InputDevice>>,
    gamepads: Query<Entity, With<Gamepad>>,
    mut rumble: MessageWriter<GamepadRumbleRequest>,
) {
    let Some(pulse) = impact.rumble.take() else {
        return;
    };
    if !device.is_some_and(|device| *device == InputDevice::Gamepad) {
        return;
    }
    let (duration, intensity) = impact_rumble(pulse.strength, pulse.knockout);
    for gamepad in &gamepads {
        rumble.write(GamepadRumbleRequest::Add {
            gamepad,
            duration,
            intensity,
        });
    }
}

fn fade_impact(time: Res<Time>, mut impact: ResMut<Impact>) {
    if *impact != Impact::default() {
        impact.fade(time.delta_secs());
    }
}

fn shake_cameras(
    time: Res<Time>,
    impact: Res<Impact>,
    visual: Res<VictoryMomentVisual>,
    mut cameras: Query<(&mut Transform, &mut ShakyCamera, Option<&mut Projection>)>,
) {
    let sway = impact.sway(time.elapsed_secs());
    let kick = impact.kick_impulse();
    let punch = if visual.active {
        victory_punch_in(visual.elapsed)
    } else {
        0.0
    };
    for (mut transform, mut camera, projection) in &mut cameras {
        let local_kick = transform.rotation.inverse() * kick;
        let offset = transform.rotation
            * ((sway + Vec3::new(local_kick.x, local_kick.y, 0.0)) * camera.reach).with_z(0.0);
        if sway != Vec3::ZERO || kick != Vec3::ZERO {
            camera.place = Some(*transform);
            transform.translation += offset;
            let turn = sway * camera.turn;
            let kick_turn = camera.turn * KICK_TURN_SCALE;
            // +local_kick.z = pushed backward (frontal hit) -> pitch up; +local_kick.x = pushed
            // right (hit from left) -> roll clockwise and nudge yaw right.
            let yaw = turn.x - local_kick.x * kick_turn * 0.45;
            let pitch = turn.y + local_kick.z * kick_turn;
            let roll = turn.z - local_kick.x * kick_turn * 1.4;
            transform.rotation *= Quat::from_euler(EulerRot::YXZ, yaw, pitch, roll);
        }
        if offset != camera.offset {
            camera.offset = offset;
        }
        if punch > 0.0
            && let Some(mut projection) = projection
        {
            match projection.as_mut() {
                Projection::Perspective(persp) => {
                    camera.saved_fov = Some(persp.fov);
                    persp.fov *= 1.0 - VICTORY_PERSPECTIVE_ZOOM * punch;
                }
                Projection::Orthographic(ortho) => {
                    camera.saved_ortho_scale = Some(ortho.scale);
                    ortho.scale *= 1.0 - VICTORY_ORTHO_ZOOM * punch;
                }
                Projection::Custom(_) => {}
            }
        }
    }
}

/// Put every camera back where it was before it was shaken or punched in.
fn steady_cameras(mut cameras: Query<(&mut Transform, &mut ShakyCamera, Option<&mut Projection>)>) {
    for (mut transform, mut camera, projection) in &mut cameras {
        if camera.place.is_some()
            && let Some(place) = camera.place.take()
        {
            *transform = place;
        }
        if let Some(mut projection) = projection {
            match projection.as_mut() {
                Projection::Perspective(persp) => {
                    if let Some(fov) = camera.saved_fov.take() {
                        persp.fov = fov;
                    }
                }
                Projection::Orthographic(ortho) => {
                    if let Some(scale) = camera.saved_ortho_scale.take() {
                        ortho.scale = scale;
                    }
                }
                Projection::Custom(_) => {}
            }
        }
    }
}

/// Drive [`ChromaticAberration::intensity`] on 3D gameplay cameras from [`Impact`].
fn apply_chromatic_aberration(impact: Res<Impact>, mut cameras: Query<&mut ChromaticAberration>) {
    let target = impact.chromatic_intensity();
    for mut aberration in &mut cameras {
        if (aberration.intensity - target).abs() > 1e-5 {
            aberration.intensity = target;
        }
    }
}

/// Drive [`Vignette`] on 3D gameplay cameras from each camera's [`VignetteBase`] plus any
/// temporary [`Impact`] pulse or [`WinningMoment`] framing.
fn apply_vignette(
    impact: Res<Impact>,
    visual: Res<VictoryMomentVisual>,
    mut cameras: Query<(&mut Vignette, Option<&VignetteBase>)>,
) {
    let impact_boost = (impact.chromatic_intensity() / KNOCKOUT_CHROMATIC) * IMPACT_VIGNETTE_BOOST;
    let victory_boost = if visual.active {
        VICTORY_VIGNETTE_BOOST * victory_punch_in(visual.elapsed)
    } else {
        0.0
    };
    let boost = impact_boost + victory_boost;
    for (mut vignette, base) in &mut cameras {
        let base = base.copied().unwrap_or_default();
        let target = (base.intensity + boost).clamp(0.0, 1.0);
        if (vignette.intensity - target).abs() > 1e-5 {
            vignette.intensity = target;
        }
        if vignette.color != base.color {
            vignette.color = base.color;
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use bevy::prelude::*;
    use bevy::time::TimeUpdateStrategy;

    use super::{FREEZE_SECONDS, Impact, ImpactPlugin, ShakyCamera, fast_hit_shake, unfrozen};
    use crate::controls::InputDevice;

    const FRAME: Duration = Duration::from_millis(16);
    const PLACE: Vec3 = Vec3::new(3.0, -2.0, 10.0);

    fn app_with_camera() -> (App, Entity) {
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, TransformPlugin, ImpactPlugin));
        app.insert_resource(TimeUpdateStrategy::ManualDuration(FRAME));
        let camera = app
            .world_mut()
            .spawn((
                Transform::from_translation(PLACE),
                ShakyCamera::reaching(1.0),
            ))
            .id();
        app.update();
        (app, camera)
    }

    fn drawn_at(app: &App, camera: Entity) -> Vec3 {
        app.world()
            .get::<GlobalTransform>(camera)
            .unwrap()
            .translation()
    }

    #[test]
    fn a_shake_dies_down_and_leaves_the_camera_exactly_in_its_place() {
        let (mut app, camera) = app_with_camera();
        assert_eq!(drawn_at(&app, camera), PLACE);

        app.world_mut().resource_mut::<Impact>().shake(0.8);
        let mut furthest: f32 = 0.0;
        for _ in 0..60 {
            app.update();
            let offset = drawn_at(&app, camera) - PLACE;
            furthest = furthest.max(offset.length());
            let reported = app.world().get::<ShakyCamera>(camera).unwrap().offset();
            assert!(reported.distance(offset) < 1e-5, "{reported} {offset}");
        }
        assert!((0.1..=1.0).contains(&furthest), "{furthest}");
        assert_eq!(drawn_at(&app, camera), PLACE);
        assert_eq!(*app.world().resource::<Impact>(), Impact::default());
    }

    #[test]
    fn a_camera_in_someones_head_turns_a_little_and_never_moves() {
        const TURN: f32 = 0.05;
        let (mut app, camera) = app_with_camera();
        let looking = Quat::from_euler(EulerRot::YXZ, 0.8, -0.3, 0.0);
        app.world_mut().entity_mut(camera).insert((
            Transform::from_translation(PLACE).with_rotation(looking),
            ShakyCamera::turning(TURN),
        ));
        app.world_mut().resource_mut::<Impact>().shake(1.0);
        let mut furthest: f32 = 0.0;
        for _ in 0..60 {
            app.update();
            assert_eq!(drawn_at(&app, camera), PLACE);
            let drawn = app.world().get::<GlobalTransform>(camera).unwrap();
            furthest = furthest.max(drawn.rotation().angle_between(looking));
        }
        assert!((0.2 * TURN..2.0 * TURN).contains(&furthest), "{furthest}");
        let rotation = app.world().get::<Transform>(camera).unwrap().rotation;
        assert_eq!(rotation, looking);
    }

    #[test]
    fn systems_that_move_the_camera_never_see_the_shake() {
        let (mut app, camera) = app_with_camera();
        app.add_systems(Update, |cameras: Query<&Transform, With<ShakyCamera>>| {
            for camera in &cameras {
                assert_eq!(camera.translation, PLACE);
            }
        });
        app.world_mut().resource_mut::<Impact>().shake(1.0);
        app.update();
        assert_ne!(drawn_at(&app, camera), PLACE);
        for _ in 0..5 {
            app.update();
        }
    }

    #[test]
    fn a_knockout_holds_the_picture_for_a_few_frames_and_then_shakes() {
        #[derive(Resource, Default)]
        struct Drawn(usize);

        let (mut app, camera) = app_with_camera();
        app.init_resource::<Drawn>();
        app.add_systems(
            Update,
            (|mut drawn: ResMut<Drawn>| drawn.0 += 1).run_if(unfrozen),
        );
        app.world_mut().resource_mut::<Impact>().knockout(0.5);
        // The frame the knockout is in, and two more.
        for _ in 0..3 {
            app.update();
            assert_eq!(app.world().resource::<Drawn>().0, 0);
            assert_eq!(drawn_at(&app, camera), PLACE);
        }
        app.update();
        assert_eq!(app.world().resource::<Drawn>().0, 1);
        assert_ne!(drawn_at(&app, camera), PLACE);
        assert!(FREEZE_SECONDS < 4.0 * FRAME.as_secs_f32());
    }

    #[test]
    fn a_weaker_shake_doesnt_calm_a_stronger_one() {
        let mut impact = Impact::default();
        impact.shake(0.7);
        impact.shake(0.2);
        assert!((impact.shake - 0.7).abs() < 1e-5);
        assert!((impact.freeze - 0.0).abs() < 1e-5);
    }

    #[test]
    fn impact_sends_rumble_when_using_gamepad_and_stays_silent_on_keyboard() {
        use bevy::input::gamepad::GamepadRumbleRequest;

        let (mut app, _) = app_with_camera();
        app.world_mut().spawn(Gamepad::default());
        app.insert_resource(InputDevice::KeyboardMouse);

        app.world_mut().resource_mut::<Impact>().shake(0.6);
        app.update();
        assert_eq!(
            app.world()
                .resource::<Messages<GamepadRumbleRequest>>()
                .len(),
            0
        );

        app.insert_resource(InputDevice::Gamepad);
        app.world_mut().resource_mut::<Impact>().shake(0.6);
        app.update();
        assert_eq!(
            app.world()
                .resource::<Messages<GamepadRumbleRequest>>()
                .len(),
            1
        );
    }

    #[test]
    fn knockout_produces_stronger_longer_rumble_than_normal_shake() {
        let (normal_dur, normal_int) = super::impact_rumble(0.5, false);
        let (ko_dur, ko_int) = super::impact_rumble(0.75, true);
        assert!(ko_dur > normal_dur);
        assert!(ko_int.strong_motor > normal_int.strong_motor);
    }

    #[test]
    fn only_fast_hits_shake_and_faster_ones_more() {
        assert_eq!(fast_hit_shake(200.0, 600.0), None);
        let fast = fast_hit_shake(400.0, 600.0).unwrap();
        let fastest = fast_hit_shake(600.0, 600.0).unwrap();
        assert!(0.0 < fast && fast < fastest && fastest < 1.0);
        // A measured speed can come out a little over the top.
        assert_eq!(fast_hit_shake(700.0, 600.0), Some(fastest));
    }

    #[test]
    fn chromatic_aberration_pulses_on_knockouts_and_heavy_hits_then_decays() {
        use bevy::post_process::effect_stack::ChromaticAberration;

        let (mut app, camera) = app_with_camera();
        app.world_mut()
            .entity_mut(camera)
            .insert(ChromaticAberration {
                intensity: 0.0,
                ..default()
            });

        // Light shake does not trigger chromatic aberration.
        app.world_mut().resource_mut::<Impact>().shake(0.3);
        app.update();
        assert!(
            app.world()
                .get::<ChromaticAberration>(camera)
                .unwrap()
                .intensity
                < 1e-6
        );

        // Heavy shake triggers a subtle pulse and decays back to zero.
        app.world_mut().resource_mut::<Impact>().shake(0.9);
        app.update();
        let heavy = app
            .world()
            .get::<ChromaticAberration>(camera)
            .unwrap()
            .intensity;
        assert!(heavy > 0.002, "expected heavy hit pulse, got {heavy}");
        for _ in 0..30 {
            app.update();
        }
        assert!(
            app.world()
                .get::<ChromaticAberration>(camera)
                .unwrap()
                .intensity
                < 1e-6
        );

        // Knockout holds intensity at 0 during hitstop freeze, then pulses strongly and decays.
        app.world_mut().resource_mut::<Impact>().knockout(0.6);
        app.update();
        assert!(
            app.world()
                .get::<ChromaticAberration>(camera)
                .unwrap()
                .intensity
                < 1e-6
        );
        for _ in 0..3 {
            app.update();
        }
        let ko = app
            .world()
            .get::<ChromaticAberration>(camera)
            .unwrap()
            .intensity;
        assert!(
            ko > heavy,
            "expected knockout pulse > heavy ({ko} vs {heavy})"
        );
        for _ in 0..30 {
            app.update();
        }
        assert!(
            app.world()
                .get::<ChromaticAberration>(camera)
                .unwrap()
                .intensity
                < 1e-6
        );
    }

    #[test]
    fn vignette_pulses_above_base_on_impacts_and_preserves_custom_tint() {
        use bevy::post_process::effect_stack::Vignette;

        use super::IMPACT_VIGNETTE_BOOST;
        use crate::camera::{BASE_VIGNETTE_INTENSITY, VignetteBase, default_vignette};

        let (mut app, camera) = app_with_camera();
        app.world_mut()
            .entity_mut(camera)
            .insert((default_vignette(), VignetteBase::DEFAULT));

        // Rest state keeps default intensity and black tint.
        app.update();
        let rest = app.world().get::<Vignette>(camera).unwrap();
        assert!((rest.intensity - BASE_VIGNETTE_INTENSITY).abs() < 1e-5);
        assert_eq!(rest.color, Color::BLACK);

        // Custom base tint and intensity are copied onto Vignette.
        let custom_color = Color::srgb(0.2, 0.02, 0.01);
        let custom_base = VignetteBase {
            intensity: 0.45,
            color: custom_color,
        };
        app.world_mut().entity_mut(camera).insert(custom_base);
        app.update();
        let tinted = app.world().get::<Vignette>(camera).unwrap();
        assert!((tinted.intensity - custom_base.intensity).abs() < 1e-5);
        assert_eq!(tinted.color, custom_color);

        // Knockout holds at base intensity during hitstop freeze, then boosts and decays back.
        app.world_mut().resource_mut::<Impact>().knockout(0.6);
        app.update();
        let frozen = app.world().get::<Vignette>(camera).unwrap();
        assert!((frozen.intensity - custom_base.intensity).abs() < 1e-5);
        assert_eq!(frozen.color, custom_color);

        for _ in 0..3 {
            app.update();
        }
        let ko = app.world().get::<Vignette>(camera).unwrap();
        assert!(
            ko.intensity > custom_base.intensity + 0.05
                && ko.intensity <= custom_base.intensity + IMPACT_VIGNETTE_BOOST + 1e-5,
            "expected boosted intensity, got {}",
            ko.intensity
        );
        assert_eq!(ko.color, custom_color);

        for _ in 0..30 {
            app.update();
        }
        let recovered = app.world().get::<Vignette>(camera).unwrap();
        assert!((recovered.intensity - custom_base.intensity).abs() < 1e-5);
        assert_eq!(recovered.color, custom_color);
    }

    #[test]
    fn hitstop_freezes_briefly_then_shakes_without_knockout_chromatic() {
        use bevy::post_process::effect_stack::ChromaticAberration;

        let (mut app, camera) = app_with_camera();
        app.world_mut()
            .entity_mut(camera)
            .insert(ChromaticAberration {
                intensity: 0.0,
                ..default()
            });

        app.world_mut().resource_mut::<Impact>().hitstop(0.03, 0.35);
        app.update();
        assert!(app.world().resource::<Impact>().is_frozen());
        assert_eq!(drawn_at(&app, camera), PLACE);

        // After 2 frames (~32 ms), freeze ends and camera shakes without knockout chromatic spike.
        app.update();
        app.update();
        assert!(!app.world().resource::<Impact>().is_frozen());
        assert_ne!(drawn_at(&app, camera), PLACE);
        assert!(
            app.world()
                .get::<ChromaticAberration>(camera)
                .unwrap()
                .intensity
                < 1e-6
        );
    }

    #[test]
    fn directional_kick_turns_camera_predictably_and_restores_cleanly() {
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, TransformPlugin, ImpactPlugin));
        app.insert_resource(TimeUpdateStrategy::ManualDuration(FRAME));
        let camera = app
            .world_mut()
            .spawn((Transform::IDENTITY, ShakyCamera::turning(0.1)))
            .id();
        app.update();

        // Hit pushing backward (+Z, i.e. hit from the front) pitches the camera upward (+Y).
        app.world_mut().resource_mut::<Impact>().kick(Vec3::Z, 0.8);
        app.update();
        let forward = app.world().get::<Transform>(camera).unwrap().rotation * Vec3::NEG_Z;
        assert!(forward.y > 0.01, "frontal hit should pitch up: {forward}");

        // Hit pushing right (+X, i.e. hit from the left) rolls the camera's up vector rightward (+X).
        app.world_mut().resource_mut::<Impact>().kick = Vec3::ZERO;
        app.world_mut().resource_mut::<Impact>().kick(Vec3::X, 0.8);
        app.update();
        let up = app.world().get::<Transform>(camera).unwrap().rotation * Vec3::Y;
        assert!(
            up.x > 0.01,
            "left-side hit should roll camera rightward: {up}"
        );

        // Once faded, camera returns exactly to identity.
        for _ in 0..30 {
            app.update();
        }
        assert_eq!(*app.world().resource::<Impact>(), Impact::default());
        assert_eq!(
            *app.world().get::<Transform>(camera).unwrap(),
            Transform::IDENTITY
        );
    }

    #[test]
    fn victory_curves_slow_down_then_recover_and_punch_in_smoothly() {
        use super::{
            VICTORY_PUNCH_IN_SECS, VICTORY_SLOW_HOLD_SECS, VICTORY_SLOW_RAMP_SECS,
            VICTORY_SLOW_SCALE, victory_punch_in, victory_time_scale,
        };

        assert!((victory_time_scale(0.0) - VICTORY_SLOW_SCALE).abs() < 1e-6);
        assert!((victory_time_scale(VICTORY_SLOW_HOLD_SECS) - VICTORY_SLOW_SCALE).abs() < 1e-6);
        let mid = victory_time_scale(VICTORY_SLOW_HOLD_SECS + VICTORY_SLOW_RAMP_SECS * 0.5);
        assert!(mid > VICTORY_SLOW_SCALE && mid < 1.0, "got {mid}");
        assert!(
            (victory_time_scale(VICTORY_SLOW_HOLD_SECS + VICTORY_SLOW_RAMP_SECS) - 1.0).abs()
                < 1e-6
        );

        assert!((victory_punch_in(0.0) - 0.0).abs() < 1e-6);
        let half = victory_punch_in(VICTORY_PUNCH_IN_SECS * 0.5);
        assert!(half > 0.5 && half < 1.0, "got {half}");
        assert!((victory_punch_in(VICTORY_PUNCH_IN_SECS) - 1.0).abs() < 1e-6);
    }

    #[test]
    fn winning_moment_slows_virtual_time_and_punches_in_camera_then_restores() {
        use super::{VICTORY_ORTHO_ZOOM, VICTORY_PERSPECTIVE_ZOOM, VICTORY_SLOW_SCALE};
        use crate::minigames::Minigame;
        use crate::session::{SessionPhase, WinningMoment};
        use bevy::time::TimeUpdateStrategy;

        let mut app = App::new();
        app.add_plugins((MinimalPlugins, ImpactPlugin));
        app.insert_resource(TimeUpdateStrategy::ManualDuration(Duration::from_millis(
            100,
        )));
        app.insert_resource(State::new(SessionPhase::Playing(Minigame::Sumo)));

        let base_fov = 1.0_f32;
        let base_ortho = 2.0_f32;
        let cam3d = app
            .world_mut()
            .spawn((
                ShakyCamera::reaching(1.0),
                Transform::default(),
                Projection::Perspective(PerspectiveProjection {
                    fov: base_fov,
                    ..default()
                }),
            ))
            .id();
        let cam2d = app
            .world_mut()
            .spawn((
                ShakyCamera::in_2d(),
                Transform::default(),
                Projection::Orthographic(OrthographicProjection {
                    scale: base_ortho,
                    ..OrthographicProjection::default_2d()
                }),
            ))
            .id();
        let moment = app.world_mut().spawn(WinningMoment(true)).id();

        // First frame enters the moment (elapsed = 0.0); second frame advances 0.1 s.
        app.update();
        app.update();
        assert!(
            (app.world().resource::<Time<Virtual>>().relative_speed() - VICTORY_SLOW_SCALE).abs()
                < 1e-5
        );
        let Projection::Perspective(p) = app.world().get::<Projection>(cam3d).unwrap() else {
            panic!("expected perspective");
        };
        assert!(p.fov < base_fov && p.fov >= base_fov * (1.0 - VICTORY_PERSPECTIVE_ZOOM) - 1e-5);
        let Projection::Orthographic(o) = app.world().get::<Projection>(cam2d).unwrap() else {
            panic!("expected orthographic");
        };
        assert!(o.scale < base_ortho && o.scale >= base_ortho * (1.0 - VICTORY_ORTHO_ZOOM) - 1e-5);

        // Ending the winning moment restores time speed and both projections cleanly.
        app.world_mut().get_mut::<WinningMoment>(moment).unwrap().0 = false;
        app.update();
        assert!((app.world().resource::<Time<Virtual>>().relative_speed() - 1.0).abs() < 1e-5);
        let Projection::Perspective(p) = app.world().get::<Projection>(cam3d).unwrap() else {
            panic!("expected perspective");
        };
        assert!((p.fov - base_fov).abs() < 1e-5);
        let Projection::Orthographic(o) = app.world().get::<Projection>(cam2d).unwrap() else {
            panic!("expected orthographic");
        };
        assert!((o.scale - base_ortho).abs() < 1e-5);
    }
}
