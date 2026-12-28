//! Local-only sound effects and cue detection for Obstacle Course, driven from replicated
//! [`RunnerState`] and [`RunStatus`] transitions.

use bevy::prelude::*;
use lightyear::prelude::input::native::InputMarker;

use super::PHASE;
use super::course_input::CourseInput;
use super::run::RunStatus;
use super::runner::{Runner, RunnerState};
use smocka_shared::sound::play_sound;

const JUMP_SOUND: &str = "minigames/obstacle_course/jump.wav";
const DIVE_SOUND: &str = "minigames/obstacle_course/dive.wav";
const BOUNCE_SOUND: &str = "minigames/obstacle_course/bounce.wav";
const HIT_SOUND: &str = "minigames/obstacle_course/hit.wav";
const CHECKPOINT_SOUND: &str = "minigames/obstacle_course/checkpoint.wav";
const RESPAWN_SOUND: &str = "minigames/obstacle_course/respawn.wav";
const FINISH_SOUND: &str = "minigames/obstacle_course/finish.wav";

#[derive(Resource)]
struct ObstacleSounds {
    jump: Handle<AudioSource>,
    dive: Handle<AudioSource>,
    bounce: Handle<AudioSource>,
    hit: Handle<AudioSource>,
    checkpoint: Handle<AudioSource>,
    respawn: Handle<AudioSource>,
    finish: Handle<AudioSource>,
}

/// Local-only event emitted whenever a peer observes a jump, dive, bounce, hit, checkpoint,
/// respawn, or finish (consumed by both audio and particle effects).
#[derive(Event, Debug, Clone, Copy)]
pub enum RunnerCue {
    Jumped {
        position: Vec3,
        own: bool,
    },
    Dived {
        position: Vec3,
        own: bool,
    },
    Bounced {
        position: Vec3,
        own: bool,
    },
    Hit {
        position: Vec3,
        own: bool,
    },
    Checkpoint {
        position: Vec3,
        own: bool,
    },
    Respawned {
        position: Vec3,
        own: bool,
    },
    Finished {
        position: Vec3,
        place: u32,
        millis: u32,
        color: u8,
        own: bool,
    },
}

#[derive(Component, Debug, Clone, Copy)]
struct SeenRunner {
    grounded: bool,
    vy: f32,
    dive_timer: f32,
    stumble: f32,
    checkpoint: u8,
    life: u16,
    finished: bool,
}

/// Loads Obstacle Course WAVs and triggers [`RunnerCue`]s from replicated runner updates.
pub struct ObstacleSoundsPlugin;

impl Plugin for ObstacleSoundsPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Startup, load_sounds);
        app.add_systems(Update, detect_runner_cues.run_if(in_state(PHASE)));
        app.add_observer(play_runner_cue_sound);
    }
}

fn load_sounds(assets: Res<AssetServer>, mut commands: Commands) {
    commands.insert_resource(ObstacleSounds {
        jump: assets.load(JUMP_SOUND),
        dive: assets.load(DIVE_SOUND),
        bounce: assets.load(BOUNCE_SOUND),
        hit: assets.load(HIT_SOUND),
        checkpoint: assets.load(CHECKPOINT_SOUND),
        respawn: assets.load(RESPAWN_SOUND),
        finish: assets.load(FINISH_SOUND),
    });
}

type WatchedRunners<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static Runner,
        &'static RunnerState,
        &'static RunStatus,
        Has<InputMarker<CourseInput>>,
        Option<&'static mut SeenRunner>,
    ),
>;

fn detect_runner_cues(mut runners: WatchedRunners, mut commands: Commands) {
    for (entity, runner, state, status, own, seen) in &mut runners {
        let finished = matches!(status, RunStatus::Finished { .. });
        let Some(mut seen) = seen else {
            commands.entity(entity).insert(SeenRunner {
                grounded: state.grounded,
                vy: state.velocity.y,
                dive_timer: state.dive_timer,
                stumble: state.stumble,
                checkpoint: state.checkpoint,
                life: state.life,
                finished,
            });
            continue;
        };

        if state.life != seen.life {
            commands.trigger(RunnerCue::Respawned {
                position: state.position,
                own,
            });
        } else {
            if state.checkpoint > seen.checkpoint {
                commands.trigger(RunnerCue::Checkpoint {
                    position: state.position,
                    own,
                });
            }
            if state.velocity.y > 12.2 && seen.vy <= 12.2 {
                commands.trigger(RunnerCue::Bounced {
                    position: state.position,
                    own,
                });
            } else if seen.grounded && !state.grounded && state.velocity.y > 7.0 {
                commands.trigger(RunnerCue::Jumped {
                    position: state.position,
                    own,
                });
            }
            if state.dive_timer > seen.dive_timer + 0.08 {
                commands.trigger(RunnerCue::Dived {
                    position: state.position,
                    own,
                });
            }
            if state.stumble > seen.stumble + 0.12 {
                commands.trigger(RunnerCue::Hit {
                    position: state.position,
                    own,
                });
            }
        }

        if finished
            && !seen.finished
            && let RunStatus::Finished { place, millis } = *status
        {
            commands.trigger(RunnerCue::Finished {
                position: state.position,
                place,
                millis,
                color: runner.color,
                own,
            });
        }

        seen.grounded = state.grounded;
        seen.vy = state.velocity.y;
        seen.dive_timer = state.dive_timer;
        seen.stumble = state.stumble;
        seen.checkpoint = state.checkpoint;
        seen.life = state.life;
        seen.finished = finished;
    }
}

fn play_runner_cue_sound(
    trigger: On<RunnerCue>,
    sounds: Option<Res<ObstacleSounds>>,
    mut commands: Commands,
) {
    let Some(sounds) = sounds else {
        return;
    };
    let cue = *trigger.event();
    let atten = |own: bool| if own { 1.0 } else { 0.35 };
    match cue {
        RunnerCue::Jumped { own, .. } => {
            play_sound(&mut commands, &sounds.jump, 0.42 * atten(own));
        }
        RunnerCue::Dived { own, .. } => {
            play_sound(&mut commands, &sounds.dive, 0.48 * atten(own));
        }
        RunnerCue::Bounced { own, .. } => {
            play_sound(&mut commands, &sounds.bounce, 0.56 * atten(own));
        }
        RunnerCue::Hit { own, .. } => {
            play_sound(&mut commands, &sounds.hit, 0.58 * atten(own));
        }
        RunnerCue::Checkpoint { own, .. } => {
            if own {
                play_sound(&mut commands, &sounds.checkpoint, 0.55);
            }
        }
        RunnerCue::Respawned { own, .. } => {
            if own {
                play_sound(&mut commands, &sounds.respawn, 0.50);
            }
        }
        RunnerCue::Finished { own, .. } => {
            play_sound(&mut commands, &sounds.finish, 0.65 * atten(own));
        }
    }
}
