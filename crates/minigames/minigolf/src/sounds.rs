//! Local-only sound effects for Adventure Minigolf, triggered by observing replicated [`BallState`]
//! transitions on every peer.

use bevy::prelude::*;
use lightyear::prelude::input::native::InputMarker;

use super::PHASE;
use super::ball::{BallPhase, BallState, GolfBall};
use super::course::{SurfaceKind, hole_layout};
use super::minigolf_input::MinigolfInput;
use super::round::GolfMatch;
use smocka_shared::sound::play_sound;

const PUTT_SOUND: &str = "minigames/minigolf/putt.wav";
const BOUNCE_SOUND: &str = "minigames/minigolf/bounce.wav";
const BUMPER_SOUND: &str = "minigames/minigolf/bumper.wav";
const SPLASH_SOUND: &str = "minigames/minigolf/splash.wav";
const CUP_SOUND: &str = "minigames/minigolf/cup.wav";
const BOOST_SOUND: &str = "minigames/minigolf/boost.wav";
const HOLE_IN_ONE_SOUND: &str = "minigames/minigolf/hole_in_one.wav";

/// Local-only audio handles loaded at startup.
#[derive(Resource)]
struct MinigolfSounds {
    putt: Handle<AudioSource>,
    bounce: Handle<AudioSource>,
    bumper: Handle<AudioSource>,
    splash: Handle<AudioSource>,
    cup: Handle<AudioSource>,
    boost: Handle<AudioSource>,
    hole_in_one: Handle<AudioSource>,
}

/// Local-only event triggered whenever a peer observes a ball hit, bounce, splash, or sink
/// (consumed by both audio and particle effects).
#[derive(Event, Debug, Clone, Copy)]
pub enum BallCue {
    Putt {
        position: Vec3,
        speed: f32,
        own: bool,
    },
    Bounce {
        position: Vec3,
        strength: f32,
        bumper: bool,
        own: bool,
    },
    Boost {
        position: Vec3,
        own: bool,
    },
    Splash {
        position: Vec3,
        own: bool,
    },
    Sunk {
        position: Vec3,
        strokes: u8,
        color: u8,
        own: bool,
    },
}

#[derive(Component, Debug, Clone, Copy)]
struct SeenBall {
    phase: BallPhase,
    strokes: u8,
    hole: u8,
    velocity: Vec3,
    boost_cooldown: f32,
    bounce_cooldown: f32,
}

/// Loads Adventure Minigolf WAVs and emits [`BallCue`]s from replicated [`BallState`] changes.
pub struct MinigolfSoundsPlugin;

impl Plugin for MinigolfSoundsPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Startup, load_sounds);
        app.add_systems(Update, detect_ball_cues.run_if(in_state(PHASE)));
        app.add_observer(play_ball_cue_sound);
    }
}

fn load_sounds(assets: Res<AssetServer>, mut commands: Commands) {
    commands.insert_resource(MinigolfSounds {
        putt: assets.load(PUTT_SOUND),
        bounce: assets.load(BOUNCE_SOUND),
        bumper: assets.load(BUMPER_SOUND),
        splash: assets.load(SPLASH_SOUND),
        cup: assets.load(CUP_SOUND),
        boost: assets.load(BOOST_SOUND),
        hole_in_one: assets.load(HOLE_IN_ONE_SOUND),
    });
}

type WatchedBalls<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static GolfBall,
        &'static BallState,
        Has<InputMarker<MinigolfInput>>,
        Option<&'static mut SeenBall>,
    ),
>;

fn detect_ball_cues(
    time: Res<Time>,
    golf_match: Option<Single<&GolfMatch>>,
    mut balls: WatchedBalls,
    mut commands: Commands,
) {
    let dt = time.delta_secs();
    let hole = golf_match.map(|m| hole_layout(m.hole_index));

    for (entity, ball, state, own, seen) in &mut balls {
        let Some(mut seen) = seen else {
            commands.entity(entity).insert(SeenBall {
                phase: state.phase,
                strokes: state.strokes,
                hole: state.hole,
                velocity: state.velocity,
                boost_cooldown: 0.0,
                bounce_cooldown: 0.0,
            });
            continue;
        };

        seen.boost_cooldown = (seen.boost_cooldown - dt).max(0.0);
        seen.bounce_cooldown = (seen.bounce_cooldown - dt).max(0.0);

        if seen.hole != state.hole {
            seen.hole = state.hole;
            seen.phase = state.phase;
            seen.strokes = state.strokes;
            seen.velocity = state.velocity;
            continue;
        }

        // Putt launch.
        if state.strokes > seen.strokes
            && matches!(seen.phase, BallPhase::Aiming { .. })
            && matches!(state.phase, BallPhase::Rolling { .. })
        {
            commands.trigger(BallCue::Putt {
                position: state.position,
                speed: state.velocity.length(),
                own,
            });
        }

        // Splash into water / OOB.
        if !matches!(seen.phase, BallPhase::OutOfBounds { .. })
            && matches!(state.phase, BallPhase::OutOfBounds { .. })
        {
            commands.trigger(BallCue::Splash {
                position: state.position,
                own,
            });
        }

        // Sunk in cup.
        if !matches!(seen.phase, BallPhase::Sunk) && matches!(state.phase, BallPhase::Sunk) {
            commands.trigger(BallCue::Sunk {
                position: state.position,
                strokes: state.strokes,
                color: ball.color,
                own,
            });
        }

        // Sharp wall/bumper bounce or boost pad acceleration while rolling.
        if matches!(seen.phase, BallPhase::Rolling { .. })
            && matches!(state.phase, BallPhase::Rolling { .. })
        {
            let dv = (state.velocity - seen.velocity).xz().length();
            if dv > 1.8 && seen.bounce_cooldown <= 0.0 {
                let near_bumper = hole.is_some_and(|h| {
                    h.bumpers.iter().any(|b| {
                        Vec2::new(state.position.x - b.base.x, state.position.z - b.base.z).length()
                            < b.radius + 0.45
                    })
                });
                commands.trigger(BallCue::Bounce {
                    position: state.position,
                    strength: dv,
                    bumper: near_bumper,
                    own,
                });
                seen.bounce_cooldown = 0.08;
            }
            if seen.boost_cooldown <= 0.0
                && let Some(h) = hole
                && let Some((surf, _)) =
                    h.surface_below(state.position.x, state.position.z, state.position.y)
                && surf.kind == SurfaceKind::Boost
            {
                commands.trigger(BallCue::Boost {
                    position: state.position,
                    own,
                });
                seen.boost_cooldown = 0.45;
            }
        }

        seen.phase = state.phase;
        seen.strokes = state.strokes;
        seen.velocity = state.velocity;
    }
}

fn play_ball_cue_sound(
    trigger: On<BallCue>,
    sounds: Option<Res<MinigolfSounds>>,
    mut commands: Commands,
) {
    let Some(sounds) = sounds else {
        return;
    };
    let cue = *trigger.event();
    let atten = |own: bool| if own { 1.0 } else { 0.45 };
    match cue {
        BallCue::Putt { speed, own, .. } => {
            let vol = (0.30 + (speed / 14.0).clamp(0.0, 1.0) * 0.40) * atten(own);
            play_sound(&mut commands, &sounds.putt, vol);
        }
        BallCue::Bounce {
            strength,
            bumper,
            own,
            ..
        } => {
            let vol = (0.20 + (strength / 10.0).clamp(0.0, 1.0) * 0.42) * atten(own);
            let handle = if bumper {
                &sounds.bumper
            } else {
                &sounds.bounce
            };
            play_sound(&mut commands, handle, vol);
        }
        BallCue::Boost { own, .. } => {
            play_sound(&mut commands, &sounds.boost, 0.48 * atten(own));
        }
        BallCue::Splash { own, .. } => {
            play_sound(&mut commands, &sounds.splash, 0.55 * atten(own));
        }
        BallCue::Sunk { strokes, own, .. } => {
            let handle = if strokes == 1 {
                &sounds.hole_in_one
            } else {
                &sounds.cup
            };
            play_sound(&mut commands, handle, 0.65 * atten(own));
        }
    }
}
