//! Skiing's sounds: skis hissing and wind rushing past, jumps, landings, falls, boosts and bumps,
//! and the avalanche rumbling behind you, louder the closer it gets.
//!
//! Each peer plays them from what it sees (see [`moments`](super::moments)). Other skiers are
//! quieter the further they are from the camera.

use bevy::prelude::*;
use lightyear::prelude::input::native::InputMarker;
use lightyear::prelude::{LocalTimeline, PeerId};

use super::bumps::SkiersBumped;
use super::config::BOOST_SPEED;
use super::moments::{Moment, SkierMoment};
use super::movement::seconds_into_run;
use super::run::RunStatus;
use super::skier::{Skier, SkierState};
use super::slope::Course;
use super::{PHASE, SkiInput};
use smocka_shared::camera::GameplayCamera;
use smocka_shared::minigames::countdown::StartTick;
use smocka_shared::sound::{Sound, play_sound, play_varied_sound};

/// How loud each sound is up close.
const JUMP_VOLUME: f32 = 0.35;
const LAND_VOLUME: f32 = 0.5;
const CRASH_VOLUME: f32 = 0.75;
const BOOST_VOLUME: f32 = 0.45;
const BUMP_VOLUME: f32 = 0.7;
const FINISH_VOLUME: f32 = 0.5;
/// Your skis at top speed. In the air there's only wind.
const SKIS_VOLUME: f32 = 0.42;
const WIND_SHARE: f32 = 0.35;
const RUMBLE_VOLUME: f32 = 0.85;

/// How far from the camera other skiers can be heard, in metres.
const HEARD_FROM: f32 = 45.0;
/// How far from the camera the avalanche can be.
const RUMBLE_FROM: f32 = 130.0;
/// Bumps closing slower than this, in metres per second, are silent.
const BUMP_FROM: f32 = 1.5;
/// Bumps closing this fast are as loud as they get.
const BUMP_LOUDEST: f32 = 14.0;
/// How quickly loops get louder and quieter, per second.
const FADE_RATE: f32 = 9.0;
/// Changes smaller than this aren't worth passing on.
const SMALLEST_CHANGE: f32 = 0.004;

#[derive(Resource)]
struct SkiingSounds {
    jump: Handle<AudioSource>,
    land: Handle<AudioSource>,
    crash: Handle<AudioSource>,
    boost: Handle<AudioSource>,
    bump: Handle<AudioSource>,
    finish: Handle<AudioSource>,
    skis: Handle<AudioSource>,
    rumble: Handle<AudioSource>,
}

/// The sounds that play all the way down.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LoopKind {
    Skis,
    Rumble,
}

/// A sound that plays all the way down, as loud as what makes it.
#[derive(Component, Debug)]
struct Loop {
    kind: LoopKind,
    volume: f32,
}

/// Plays skiing's sounds on every peer.
pub(super) struct SkiingSoundsPlugin;

impl Plugin for SkiingSoundsPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Startup, load_sounds);
        app.add_systems(OnEnter(PHASE), start_loops);
        app.add_observer(play_moment);
        app.add_observer(play_bump);
        app.add_systems(Update, (play_finish, mix_loops).run_if(in_state(PHASE)));
    }
}

fn load_sounds(assets: Res<AssetServer>, mut commands: Commands) {
    let load = |name: &str| assets.load(format!("minigames/skiing/{name}.wav"));
    commands.insert_resource(SkiingSounds {
        jump: load("jump"),
        land: load("land"),
        crash: load("crash"),
        boost: load("boost"),
        bump: load("bump"),
        finish: load("finish"),
        skis: load("skis"),
        rumble: load("rumble"),
    });
}

fn start_loops(sounds: Res<SkiingSounds>, mut commands: Commands) {
    for (kind, sound) in [
        (LoopKind::Skis, &sounds.skis),
        (LoopKind::Rumble, &sounds.rumble),
    ] {
        commands.spawn((
            Loop { kind, volume: 0.0 },
            Sound::effect(0.0),
            AudioPlayer::new(sound.clone()),
            PlaybackSettings::LOOP,
            DespawnOnExit(PHASE),
        ));
    }
}

/// How well something `away` metres off is heard, from 0 to 1, if it can be from `reach`.
fn nearness(away: f32, reach: f32) -> f32 {
    (1.0 - away / reach).clamp(0.0, 1.0).powi(2)
}

type Ears<'w, 's> = Query<'w, 's, &'static Transform, With<GameplayCamera>>;

/// How well something at `place` is heard from the camera.
fn heard_at(ears: &Ears, place: Vec3) -> f32 {
    ears.single().map_or(0.0, |camera| {
        nearness(camera.translation.distance(place), HEARD_FROM)
    })
}

fn play_moment(
    moment: On<SkierMoment>,
    sounds: Option<Res<SkiingSounds>>,
    ears: Ears,
    mut commands: Commands,
) {
    let Some(sounds) = sounds else {
        return;
    };
    let heard = if moment.own {
        1.0
    } else {
        heard_at(&ears, moment.state.position)
    };
    if heard <= 0.0 {
        return;
    }
    let (sound, volume) = match moment.moment {
        Moment::Jumped => (&sounds.jump, JUMP_VOLUME),
        Moment::Landed(air) => (&sounds.land, LAND_VOLUME * (0.4 + 0.6 * air.min(1.0))),
        Moment::Crashed => (&sounds.crash, CRASH_VOLUME),
        Moment::Boosted => (&sounds.boost, BOOST_VOLUME),
        Moment::CleanLanding => (&sounds.boost, BOOST_VOLUME * 1.1),
        Moment::CrookedLanding => (&sounds.land, LAND_VOLUME * 0.9),
    };
    play_varied_sound(&mut commands, sound, volume * heard);
}

/// How loud a bump closing at `impact` is, if it's loud enough to hear.
fn bump_volume(impact: f32) -> Option<f32> {
    (impact >= BUMP_FROM).then(|| BUMP_VOLUME * (impact / BUMP_LOUDEST).min(1.0).sqrt())
}

fn play_bump(
    bumped: On<SkiersBumped>,
    sounds: Option<Res<SkiingSounds>>,
    own: Query<&Skier, With<InputMarker<SkiInput>>>,
    ears: Ears,
    mut commands: Commands,
) {
    let (Some(sounds), Some(volume)) = (sounds, bump_volume(bumped.impact)) else {
        return;
    };
    let yours = own.iter().any(|skier| bumped.skiers.contains(&skier.owner));
    let heard = if yours {
        1.0
    } else {
        heard_at(&ears, bumped.position)
    };
    if heard > 0.0 {
        play_varied_sound(&mut commands, &sounds.bump, volume * heard);
    }
}

/// A fanfare as you finish. `finished` is who already had one.
fn play_finish(
    own: Query<(&Skier, &RunStatus), With<InputMarker<SkiInput>>>,
    sounds: Res<SkiingSounds>,
    mut finished: Local<Option<PeerId>>,
    mut commands: Commands,
) {
    let now = own
        .single()
        .ok()
        .filter(|(_, status)| matches!(status, RunStatus::Finished { .. }))
        .map(|(skier, _)| skier.owner);
    if now.is_some() && *finished != now {
        play_sound(&mut commands, &sounds.finish, FINISH_VOLUME);
    }
    *finished = now;
}

/// How loud your skis are, going at `state`'s speed.
fn skis_volume(state: SkierState) -> f32 {
    let fast = (state.speed / BOOST_SPEED).clamp(0.0, 1.0);
    let share = if state.grounded { 1.0 } else { WIND_SHARE };
    SKIS_VOLUME * fast * share
}

/// Make each loop as loud as what makes it: your own skis, and the avalanche by how far it is from
/// the camera.
fn mix_loops(
    time: Res<Time>,
    fixed: Res<Time<Fixed>>,
    timeline: Res<LocalTimeline>,
    run: Option<Single<(&StartTick, &Course)>>,
    own: Query<(&SkierState, &RunStatus), With<InputMarker<SkiInput>>>,
    ears: Ears,
    mut loops: Query<(&mut Loop, &mut Sound)>,
) {
    let rumble = run.zip(ears.single().ok()).map_or(0.0, |(run, camera)| {
        let (start, course) = *run;
        let seconds = seconds_into_run(*start, timeline.tick(), fixed.timestep());
        let front = course.slope().avalanche_front(seconds);
        if seconds <= 0.0 || front >= course.slope().avalanche_front(f32::MAX) {
            // Not let loose yet, or come to rest.
            return 0.0;
        }
        RUMBLE_VOLUME * nearness((-camera.translation.z - front).abs(), RUMBLE_FROM)
    });
    let skis = own.single().map_or(0.0, |(state, status)| match status {
        RunStatus::Buried => 0.0,
        _ => skis_volume(*state),
    });
    let amount = 1.0 - (-FADE_RATE * time.delta_secs()).exp();
    for (mut playing, mut sound) in &mut loops {
        let target = match playing.kind {
            LoopKind::Skis => skis,
            LoopKind::Rumble => rumble,
        };
        let next = playing.volume.lerp(target, amount);
        if (next - playing.volume).abs() > SMALLEST_CHANGE * amount {
            playing.volume = next;
            sound.set_volume(next);
        }
    }
}

#[cfg(test)]
mod tests {
    use bevy::math::Vec3;

    use super::{BUMP_VOLUME, HEARD_FROM, bump_volume, nearness, skis_volume};
    use crate::skier::SkierState;

    #[test]
    fn things_are_quieter_further_away() {
        assert!((nearness(0.0, HEARD_FROM) - 1.0).abs() < 1e-6);
        assert!(nearness(10.0, HEARD_FROM) > nearness(20.0, HEARD_FROM));
        assert!(nearness(HEARD_FROM + 1.0, HEARD_FROM) <= 0.0);
    }

    #[test]
    fn harder_bumps_are_louder_and_nudges_are_silent() {
        assert_eq!(bump_volume(1.0), None);
        assert!(bump_volume(3.0) < bump_volume(10.0));
        assert_eq!(bump_volume(50.0), Some(BUMP_VOLUME));
    }

    #[test]
    fn skis_are_louder_the_faster_they_go_and_quiet_in_the_air() {
        let at = |speed, grounded| {
            skis_volume(SkierState {
                speed,
                grounded,
                ..SkierState::standing_at(Vec3::ZERO)
            })
        };
        assert!(at(0.0, true) <= 0.0);
        assert!(at(10.0, true) < at(25.0, true));
        assert!(at(25.0, false) < at(25.0, true));
    }
}
