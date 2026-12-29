//! Captures the lobby thumbnails of every 3D minigame (and every track or arena that has its own)
//! from the real game, without the HUD, then closes the game:
//! `cargo run -- --thumbnails=<folder>`. Only in development builds. `thumbnails.py` runs it and
//! resizes the captures to 480×270 in `assets/`.
//!
//! Each thumbnail uses a camera and a moment chosen to show what the minigame is about. Shootout
//! and Mimic are 2D and keep their thumbnails in `make_art.py`.

use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::time::Duration;

use bevy::app::RunFixedMainLoopSystems;
use bevy::audio::Volume;
use bevy::camera::CameraUpdateSystems;
use bevy::input::InputSystems;
use bevy::picking::PickingSystems;
use bevy::prelude::*;
use bevy::render::view::screenshot::{Screenshot, save_to_disk};
use bevy::render::{Render, RenderApp, RenderSystems};
use bevy::time::TimeSystems;
use bevy::window::PrimaryWindow;

use crate::app_state::AppState;
use crate::bots::{BotNamesInOrder, ChangeBots, MinigameBrainsPlugin};
use crate::camera::{GameplayCamera, UiCamera};
use crate::config::network::HOST_ADDR;
use crate::minigames::blend_in::errands::Errand;
use crate::minigames::countdown::has_started;
use crate::minigames::impact::ShakeCameras;
use crate::minigames::melee::arena::ArenaId as MeleeArena;
use crate::minigames::melee::loadout::{Loadout, PlayerMeleeLoadout};
use crate::minigames::minigolf::ball::{BallState, GolfBall};
use crate::minigames::minigolf::course::hole_layout;
use crate::minigames::minigolf::round::GolfMatch;
use crate::minigames::obstacle_course::runner::RunnerState;
use crate::minigames::racing::car::CarState;
use crate::minigames::racing::track::TrackId;
use crate::minigames::settings::{MinigameSettings, SettingId};
use crate::minigames::shooter3d::arena::ArenaId as Shooter3dArena;
use crate::minigames::skiing::skier::SkierState;
use crate::minigames::skiing::slope::Course as SkiCourse;
use crate::minigames::tabletop::FitViews;
use crate::minigames::world_bar::WorldBar;
use crate::minigames::{Minigame, melee, racing, shooter3d};
use crate::network::{HostSession, LanDiscoveryConfig, RelayConfig};
use crate::players::Player;
use crate::profile::LocalProfile;
use crate::session::{ReturnToLobby, SessionPhase, StartMinigame, VoteSkip};
use crate::shots::{
    ClockHeld, WaitingShaders, count_shaders, hold_clock, hold_water_and_wind, ignore_input,
    keep_window_out_of_the_way, set_clock_held,
};
use crate::updater::UpdateSettings;

/// Captured at 2× the final 480×270 lobby thumbnail size, then shrunk with Lanczos in Python.
const SIZE: UVec2 = UVec2::new(960, 540);
/// What the host player is called.
const NAME: &str = "Ada";
/// How many bots join (four players in all).
const BOTS: usize = 3;
/// How long the game warms up before starting captures.
const WARM_UP: Duration = Duration::from_secs(3);
/// How many shader-free frames in a row before snapping.
const CALM_FRAMES: u32 = 10;
/// Maximum real time to wait for any single step before giving up.
const PATIENCE: Duration = Duration::from_secs(30);

/// See the [module docs](self). Must be added after everything else, as it overrides settings.
pub struct ThumbnailsPlugin {
    /// Where to save raw captures (`<index>.png`) and `thumbnails.txt` mapping each capture to its
    /// target path under `assets/`. Must exist.
    pub folder: PathBuf,
    /// Capture only thumbnails whose asset path contains any of these substrings. Empty for all.
    pub only: Vec<String>,
}

impl Plugin for ThumbnailsPlugin {
    fn build(&self, app: &mut App) {
        let targets = selected_targets(&self.only);
        assert!(
            !targets.is_empty(),
            "no 3D thumbnail path matches {:?}",
            self.only
        );

        let manifest_path = self.folder.join("thumbnails.txt");
        let manifest: String = targets
            .iter()
            .enumerate()
            .map(|(i, target)| format!("{i:02}.png {}\n", target.asset))
            .collect();
        std::fs::write(&manifest_path, manifest).unwrap_or_else(|error| {
            panic!("can't write {}: {error}", manifest_path.display());
        });

        let steps = build_script(targets);
        let total = steps
            .iter()
            .filter(|step| matches!(step, Step::Capture(_)))
            .count();

        app.insert_resource(Script {
            steps: steps.into(),
            waited: Duration::ZERO,
            folder: self.folder.clone(),
            total,
            taken: 0,
        });
        app.init_resource::<ThumbnailStage>();
        app.init_resource::<ClockHeld>();

        app.insert_resource(LocalProfile { name: NAME.into() });
        app.insert_resource(BotNamesInOrder);
        app.insert_resource(RelayConfig::disabled());
        app.insert_resource(LanDiscoveryConfig::disabled());
        app.insert_resource(UpdateSettings {
            check_for_updates: false,
        });
        app.insert_resource(GlobalVolume::new(Volume::SILENT));

        // Let the host player play alongside the bots so all four players are in action.
        app.add_plugins(MinigameBrainsPlugin);

        let mut windows = app
            .world_mut()
            .query_filtered::<&mut Window, With<PrimaryWindow>>();
        for mut window in windows.iter_mut(app.world_mut()) {
            window.resizable = false;
            window.resolution.set_scale_factor_override(Some(1.0));
            window.resolution.set_physical_resolution(SIZE.x, SIZE.y);
        }

        app.add_systems(
            First,
            (
                hold_clock.after(TimeSystems),
                ignore_input.before(PickingSystems::Input),
            ),
        );
        app.add_systems(
            RunFixedMainLoop,
            hold_clock.in_set(RunFixedMainLoopSystems::AfterFixedMainLoop),
        );
        app.add_systems(PreUpdate, run_script.after(InputSystems));
        app.add_systems(
            PostUpdate,
            (
                keep_window_out_of_the_way,
                hold_water_and_wind,
                apply_thumbnail_stage
                    .after(ShakeCameras)
                    .after(FitViews)
                    .before(TransformSystems::Propagate)
                    .before(CameraUpdateSystems),
            ),
        );

        let waiting = WaitingShaders::default();
        app.insert_resource(waiting.clone());
        if let Some(render_app) = app.get_sub_app_mut(RenderApp) {
            render_app.insert_resource(waiting);
            render_app.add_systems(Render, count_shaders.in_set(RenderSystems::Cleanup));
        }
    }
}

/// Camera pose and vertical FOV (degrees) for a thumbnail.
#[derive(Clone, Copy)]
struct CameraShot {
    transform: Transform,
    fov_degrees: f32,
}

impl CameraShot {
    fn looking(eye: Vec3, target: Vec3, fov_degrees: f32) -> Self {
        Self {
            transform: Transform::from_translation(eye).looking_at(target, Vec3::Y),
            fov_degrees,
        }
    }
}

type CameraPicker = fn(&mut World) -> Option<CameraShot>;
type SceneSetup = fn(&mut World);

/// Specification for one 3D lobby thumbnail.
#[derive(Clone, Copy)]
struct Target {
    /// Relative path under `assets/`, matching [`Minigame::thumbnail`].
    asset: &'static str,
    game: Minigame,
    /// Optional setting to select a specific track or arena.
    setting: Option<(SettingId, u32)>,
    /// How long to let bots play after the countdown before snapping.
    play: Duration,
    /// Optional adjustment right as play starts (e.g. pick a scenic golf hole or varied loadouts).
    on_start: Option<SceneSetup>,
    /// Computes the camera pose for this thumbnail.
    camera: CameraPicker,
    /// Hide children of [`GameplayCamera`] (e.g. 3D Shooter's first-person view gun).
    hide_camera_children: bool,
}

/// Every 3D minigame thumbnail, in the order they're captured.
fn all_targets() -> Vec<Target> {
    let mut targets = vec![
        Target {
            asset: Minigame::TwoPlayerPong.info().thumbnail,
            game: Minigame::TwoPlayerPong,
            setting: None,
            play: Duration::from_millis(2000),
            on_start: None,
            camera: |_| {
                Some(CameraShot::looking(
                    Vec3::new(0.0, 14.5, 9.8),
                    Vec3::new(0.0, 0.0, 0.35),
                    39.0,
                ))
            },
            hide_camera_children: false,
        },
        Target {
            asset: Minigame::PongRoyale.info().thumbnail,
            game: Minigame::PongRoyale,
            setting: None,
            play: Duration::from_millis(1800),
            on_start: None,
            camera: |_| {
                Some(CameraShot::looking(
                    Vec3::new(3.2, 14.2, 10.2),
                    Vec3::new(0.0, 0.0, 0.25),
                    42.0,
                ))
            },
            hide_camera_children: false,
        },
        Target {
            asset: Minigame::CurveFever.info().thumbnail,
            game: Minigame::CurveFever,
            setting: None,
            play: Duration::from_millis(3600),
            on_start: None,
            camera: |_| {
                Some(CameraShot::looking(
                    Vec3::new(0.0, 14.5, 8.6),
                    Vec3::new(0.0, 0.0, 0.55),
                    41.0,
                ))
            },
            hide_camera_children: false,
        },
    ];

    for track in TrackId::ALL {
        let (play, camera): (Duration, CameraPicker) = match track {
            TrackId::FigureEight => (Duration::from_millis(2200), racing_figure_eight_camera),
            TrackId::Oval => (Duration::from_millis(2400), racing_oval_camera),
        };
        targets.push(Target {
            asset: track.layout().thumbnail,
            game: Minigame::Racing,
            setting: Some((racing::TRACK_SETTING, track as u32)),
            play,
            on_start: None,
            camera,
            hide_camera_children: false,
        });
    }

    targets.push(Target {
        asset: Minigame::Sumo.info().thumbnail,
        game: Minigame::Sumo,
        setting: None,
        play: Duration::from_millis(450),
        on_start: None,
        camera: |_| {
            Some(CameraShot::looking(
                Vec3::new(0.0, 12.2, 13.5),
                Vec3::new(0.0, 0.2, 0.3),
                43.0,
            ))
        },
        hide_camera_children: false,
    });

    for arena in Shooter3dArena::ALL {
        let camera: CameraPicker = match arena {
            Shooter3dArena::Courtyard => |_| {
                Some(CameraShot::looking(
                    Vec3::new(-18.5, 11.0, 14.5),
                    Vec3::new(1.5, 1.4, -1.5),
                    52.0,
                ))
            },
            Shooter3dArena::Bridge => |_| {
                Some(CameraShot::looking(
                    Vec3::new(-18.0, 10.5, 13.5),
                    Vec3::new(0.0, 1.8, -1.0),
                    52.0,
                ))
            },
            Shooter3dArena::Pillars => |_| {
                Some(CameraShot::looking(
                    Vec3::new(-18.5, 13.5, 14.0),
                    Vec3::new(0.5, 1.5, -1.5),
                    52.0,
                ))
            },
            Shooter3dArena::Pyramid => |_| {
                Some(CameraShot::looking(
                    Vec3::new(-18.5, 11.2, 14.5),
                    Vec3::new(0.0, 1.8, -1.0),
                    52.0,
                ))
            },
        };
        targets.push(Target {
            asset: arena.layout().thumbnail,
            game: Minigame::Shooter3d,
            setting: Some((shooter3d::ARENA_SETTING, arena as u32)),
            play: Duration::from_millis(3500),
            on_start: None,
            camera,
            hide_camera_children: true,
        });
    }

    targets.push(Target {
        asset: Minigame::Dodge.info().thumbnail,
        game: Minigame::Dodge,
        setting: None,
        play: Duration::from_millis(4000),
        on_start: None,
        camera: |_| {
            Some(CameraShot::looking(
                Vec3::new(0.0, 10.2, 13.6),
                Vec3::new(0.0, 0.3, 0.4),
                44.0,
            ))
        },
        hide_camera_children: false,
    });

    targets.push(Target {
        asset: Minigame::Skiing.info().thumbnail,
        game: Minigame::Skiing,
        setting: None,
        play: Duration::from_millis(4500),
        on_start: None,
        camera: skiing_camera,
        hide_camera_children: false,
    });

    for arena in MeleeArena::ALL {
        let camera: CameraPicker = match arena {
            MeleeArena::CastleYard => |_| {
                Some(CameraShot::looking(
                    Vec3::new(-4.5, 6.8, 12.8),
                    Vec3::new(0.0, 1.1, -1.5),
                    48.0,
                ))
            },
            MeleeArena::Colosseum => |_| {
                Some(CameraShot::looking(
                    Vec3::new(-2.8, 6.8, 13.0),
                    Vec3::new(0.0, 1.0, -1.5),
                    48.0,
                ))
            },
        };
        targets.push(Target {
            asset: arena.layout().thumbnail,
            game: Minigame::Melee,
            setting: Some((melee::ARENA_SETTING, arena as u32)),
            play: Duration::from_millis(2100),
            on_start: Some(assign_varied_melee_loadouts),
            camera,
            hide_camera_children: false,
        });
    }

    targets.push(Target {
        asset: Minigame::Minigolf.info().thumbnail,
        game: Minigame::Minigolf,
        setting: None,
        play: Duration::from_millis(2400),
        on_start: Some(switch_to_windmill_hole),
        camera: |_| {
            // Hole 3 ("Old Windmill"): fairway + balls + spinning windmill + ramp + cup flag.
            Some(CameraShot::looking(
                Vec3::new(4.2, 4.0, 7.2),
                Vec3::new(-0.3, 0.85, -2.2),
                48.0,
            ))
        },
        hide_camera_children: false,
    });

    targets.push(Target {
        asset: Minigame::ObstacleCourse.info().thumbnail,
        game: Minigame::ObstacleCourse,
        setting: None,
        play: Duration::from_millis(3000),
        on_start: None,
        camera: obstacle_course_camera,
        hide_camera_children: false,
    });

    targets.push(Target {
        asset: Minigame::BlendIn.info().thumbnail,
        game: Minigame::BlendIn,
        setting: None,
        play: Duration::from_millis(5000),
        on_start: Some(call_off_errands),
        camera: |_| {
            // Down among the crowd, with the fountain, a stall and the town hall behind them.
            Some(CameraShot::looking(
                Vec3::new(1.2, 4.0, 7.6),
                Vec3::new(-1.3, 0.9, -2.4),
                50.0,
            ))
        },
        hide_camera_children: false,
    });

    targets
}

/// So that nothing points at where the host player's is.
fn call_off_errands(world: &mut World) {
    let errands: Vec<Entity> = world
        .query_filtered::<Entity, With<Errand>>()
        .iter(world)
        .collect();
    for errand in errands {
        world.despawn(errand);
    }
}

fn selected_targets(only: &[String]) -> Vec<Target> {
    all_targets()
        .into_iter()
        .filter(|target| {
            only.is_empty() || only.iter().any(|part| target.asset.contains(part.as_str()))
        })
        .collect()
}

/// Racing world scale (matches `smocka_racing::visuals::WORLD_SCALE`).
const RACING_SCALE: f32 = 0.05;

fn car_pack_center(world: &mut World) -> Option<Vec3> {
    let mut sum = Vec3::ZERO;
    let mut count = 0u32;
    for state in world.query::<&CarState>().iter(world) {
        sum += Vec3::new(
            state.position.x * RACING_SCALE,
            0.0,
            -state.position.y * RACING_SCALE,
        );
        count += 1;
    }
    (count > 0).then(|| sum / count as f32)
}

fn racing_figure_eight_camera(world: &mut World) -> Option<CameraShot> {
    // Frame the cars racing past the start gantry toward the yellow box-junction crossing.
    let focus = car_pack_center(world).unwrap_or(Vec3::new(2.0, 0.0, 4.0));
    let target = focus.lerp(Vec3::new(3.5, 0.3, 4.0), 0.35) + Vec3::Y * 0.4;
    let eye = target + Vec3::new(7.5, 5.2, 7.8);
    Some(CameraShot::looking(eye, target, 46.0))
}

fn racing_oval_camera(world: &mut World) -> Option<CameraShot> {
    // Frame the cars surging past the start straight into the wide sweeping curve.
    let focus = car_pack_center(world).unwrap_or(Vec3::new(6.0, 0.0, 13.0));
    let target = focus + Vec3::new(1.0, 0.4, -0.5);
    let eye = target + Vec3::new(7.8, 5.4, 7.8);
    Some(CameraShot::looking(eye, target, 46.0))
}

fn skiing_camera(world: &mut World) -> Option<CameraShot> {
    let mut sum = Vec3::ZERO;
    let mut lead_down = 0.0f32;
    let mut count = 0u32;
    for state in world.query::<&SkierState>().iter(world) {
        sum += state.position;
        lead_down = lead_down.max(-state.position.z);
        count += 1;
    }
    if count == 0 {
        return None;
    }
    let center = sum / count as f32;
    // Look up the slope from just ahead of the pack so the skiers, pines and gates fill the frame.
    let cam_down = lead_down + 7.5;
    let cam_x = center.x + 2.2;
    let snow_y = world
        .query::<&SkiCourse>()
        .iter(world)
        .next()
        .map_or(center.y - 2.6, |course| course.snow(cam_x, cam_down));
    let eye = Vec3::new(cam_x, snow_y + 2.8, -cam_down);
    let target = center + Vec3::new(0.0, 1.2, 2.5);
    Some(CameraShot::looking(eye, target, 44.0))
}

fn obstacle_course_camera(world: &mut World) -> Option<CameraShot> {
    let mut sum = Vec3::ZERO;
    let mut count = 0u32;
    for state in world.query::<&RunnerState>().iter(world) {
        sum += state.position;
        count += 1;
    }
    if count == 0 {
        return None;
    }
    let center = sum / count as f32;
    // Elevated diagonal view showing the runners leaping across the floating gauntlet ahead.
    let eye = center + Vec3::new(6.8, 5.0, 7.2);
    let target = center + Vec3::new(-0.5, 0.8, -8.5);
    Some(CameraShot::looking(eye, target, 52.0))
}

/// Give each player a distinct starting melee loadout before the round spawns knights.
fn assign_varied_melee_loadouts(world: &mut World) {
    let mut players: Vec<(u32, Entity)> = world
        .query::<(Entity, &Player)>()
        .iter(world)
        .map(|(entity, player)| (player.number, entity))
        .collect();
    players.sort_by_key(|(number, _)| *number);
    for ((_, entity), loadout) in players.into_iter().zip(Loadout::ALL) {
        if let Some(mut pick) = world.get_mut::<PlayerMeleeLoadout>(entity) {
            pick.0 = loadout;
        }
    }
}

/// Switch the running Minigolf match to Hole 3 ("Old Windmill") and place all balls on its tee.
fn switch_to_windmill_hole(world: &mut World) {
    const WINDMILL_HOLE: u8 = 2;
    let hole = hole_layout(WINDMILL_HOLE);
    for mut golf_match in world.query::<&mut GolfMatch>().iter_mut(world) {
        golf_match.hole_index = WINDMILL_HOLE;
    }
    let mut balls: Vec<(u8, Entity)> = world
        .query::<(Entity, &GolfBall)>()
        .iter(world)
        .map(|(entity, ball)| (ball.color, entity))
        .collect();
    balls.sort_by_key(|(color, _)| *color);
    let offsets = [-0.42f32, -0.14, 0.14, 0.42];
    for ((_, entity), dx) in balls.into_iter().zip(offsets) {
        if let Some(mut state) = world.get_mut::<BallState>(entity) {
            let tee = hole.tee + Vec3::new(dx, 0.0, 0.0);
            *state = BallState::at_tee(WINDMILL_HOLE, tee, hole.tee_yaw);
        }
    }
}

/// Active HUD-hiding and camera override while capturing a thumbnail.
#[derive(Resource, Default)]
struct ThumbnailStage {
    hide_hud: bool,
    hide_camera_children: bool,
    camera: Option<CameraShot>,
}

fn apply_thumbnail_stage(
    stage: Res<ThumbnailStage>,
    mut ui_camera: Query<&mut Camera, (With<UiCamera>, Without<GameplayCamera>)>,
    mut world_bars: Query<&mut Visibility, With<WorldBar>>,
    mut gameplay_camera: Query<
        (&mut Transform, &mut Projection, Option<&Children>),
        With<GameplayCamera>,
    >,
    mut child_vis: Query<&mut Visibility, (Without<WorldBar>, Without<GameplayCamera>)>,
) {
    for mut ui in &mut ui_camera {
        let active = !stage.hide_hud;
        if ui.is_active != active {
            ui.is_active = active;
        }
    }
    if stage.hide_hud {
        for mut visibility in &mut world_bars {
            visibility.set_if_neq(Visibility::Hidden);
        }
    }
    let Some(shot) = stage.camera else {
        return;
    };
    for (mut transform, mut projection, children) in &mut gameplay_camera {
        *transform = shot.transform;
        if let Projection::Perspective(perspective) = projection.as_mut() {
            perspective.fov = shot.fov_degrees.to_radians();
        }
        if stage.hide_camera_children
            && let Some(children) = children
        {
            for child in children.iter() {
                if let Ok(mut visibility) = child_vis.get_mut(child) {
                    visibility.set_if_neq(Visibility::Hidden);
                }
            }
        }
    }
}

type Action = Box<dyn FnMut(&mut World) + Send + Sync>;
type Check = Box<dyn FnMut(&mut World) -> bool + Send + Sync>;

enum Step {
    Do(Action),
    Until(String, Check),
    Run(Duration),
    Capture(Capture),
}

struct Capture {
    file: String,
    asset: &'static str,
    camera: CameraPicker,
    hide_camera_children: bool,
    calm: u32,
    shot: Option<Entity>,
}

impl Step {
    fn run(action: impl FnMut(&mut World) + Send + Sync + 'static) -> Self {
        Self::Do(Box::new(action))
    }

    fn until_phase(phase: SessionPhase) -> Self {
        Self::Until(
            format!("{phase:?}"),
            Box::new(move |world| {
                world
                    .get_resource::<State<SessionPhase>>()
                    .is_some_and(|state| *state.get() == phase)
            }),
        )
    }
}

fn build_script(targets: Vec<Target>) -> Vec<Step> {
    let mut steps = vec![
        Step::Run(WARM_UP),
        Step::run(|world| {
            if let Err(error) = (HostSession { addr: HOST_ADDR }).apply(world) {
                error!("Can't host for thumbnails: {error}");
            }
        }),
        Step::Until(
            "hosting (is another game on this computer hosting already?)".into(),
            Box::new(|world| *world.resource::<State<AppState>>().get() == AppState::InSession),
        ),
        Step::until_phase(SessionPhase::Lobby),
    ];

    for bot in 1..=BOTS {
        steps.push(Step::run(|world| ChangeBots(1).apply(world)));
        steps.push(Step::Until(
            format!("bot {bot} to join"),
            Box::new(move |world| world.query::<&Player>().iter(world).len() == bot + 1),
        ));
    }

    for (index, target) in targets.into_iter().enumerate() {
        let game = target.game;
        if let Some((setting_id, value)) = target.setting {
            steps.push(Step::run(move |world| {
                world
                    .resource_mut::<MinigameSettings>()
                    .set(setting_id, value);
            }));
        }
        // Apply pre-start setup for loadouts that are read on entering Playing.
        if let Some(setup) = target.on_start
            && game == Minigame::Melee
        {
            steps.push(Step::run(setup));
        }
        steps.push(Step::run(move |world| StartMinigame(game).apply(world)));
        if game.info().max_players <= BOTS {
            steps.push(Step::until_phase(SessionPhase::NextMatch));
            steps.push(Step::run(|world| VoteSkip.apply(world)));
        }
        steps.push(Step::until_phase(SessionPhase::Playing(game)));
        steps.push(Step::Until(
            format!("{game:?}'s countdown to end"),
            Box::new(|world| world.run_system_cached(has_started).unwrap_or(false)),
        ));
        if let Some(setup) = target.on_start
            && game != Minigame::Melee
        {
            steps.push(Step::run(setup));
        }
        steps.push(Step::Run(target.play));
        steps.push(Step::Capture(Capture {
            file: format!("{index:02}.png"),
            asset: target.asset,
            camera: target.camera,
            hide_camera_children: target.hide_camera_children,
            calm: 0,
            shot: None,
        }));
        steps.push(Step::run(|world| {
            let mut stage = world.resource_mut::<ThumbnailStage>();
            stage.hide_hud = false;
            stage.hide_camera_children = false;
            stage.camera = None;
            ReturnToLobby.apply(world);
        }));
        steps.push(Step::until_phase(SessionPhase::Lobby));
    }

    steps
}

#[derive(Resource)]
struct Script {
    steps: VecDeque<Step>,
    waited: Duration,
    folder: PathBuf,
    total: usize,
    taken: usize,
}

fn run_script(world: &mut World) {
    world.resource_scope(|world, mut script: Mut<Script>| {
        let script = &mut *script;
        script.waited += world.resource::<Time<Real>>().delta();
        while let Some(step) = script.steps.front_mut() {
            let (done, waiting_for) = match step {
                Step::Do(action) => {
                    action(world);
                    (true, String::new())
                }
                Step::Until(what, check) => (check(world), what.clone()),
                Step::Run(left) => {
                    *left = left.saturating_sub(world.resource::<Time<Virtual>>().delta());
                    (left.is_zero(), "the clock".into())
                }
                Step::Capture(capture) => {
                    let path = script.folder.join(&capture.file);
                    let done = capture_thumbnail(world, capture, path);
                    if done {
                        script.taken += 1;
                        println!(
                            "Thumbnail {} of {}: {}",
                            script.taken, script.total, capture.asset
                        );
                    }
                    let waiting_for = if capture.shot.is_none() {
                        format!("shaders for {}", capture.asset)
                    } else {
                        format!("{} to be saved", capture.asset)
                    };
                    (done, waiting_for)
                }
            };
            world.flush();
            if done {
                script.steps.pop_front();
                script.waited = Duration::ZERO;
            } else {
                if script.waited > PATIENCE {
                    error!("Gave up taking thumbnails: waited too long for {waiting_for}");
                    script.steps.clear();
                    world.write_message(AppExit::error());
                }
                return;
            }
        }
        if script.taken == script.total {
            world.write_message(AppExit::Success);
        }
    });
}

fn capture_thumbnail(world: &mut World, capture: &mut Capture, path: PathBuf) -> bool {
    if let Some(shot) = capture.shot {
        let saved = world.get_entity(shot).is_err();
        if saved {
            set_clock_held(world, false);
        }
        return saved;
    }

    // Freeze the moment so the scene is crisp with no motion blur while waiting for shaders.
    if !world.resource::<ClockHeld>().0 {
        let camera = (capture.camera)(world);
        let mut stage = world.resource_mut::<ThumbnailStage>();
        stage.hide_hud = true;
        stage.hide_camera_children = capture.hide_camera_children;
        stage.camera = camera;
        set_clock_held(world, true);
    }

    if world.resource::<WaitingShaders>().0.load(Ordering::Relaxed) == 0 {
        capture.calm += 1;
    } else {
        capture.calm = 0;
    }
    if capture.calm >= CALM_FRAMES {
        let mut shot = world.spawn(Screenshot::primary_window());
        shot.observe(save_to_disk(path));
        capture.shot = Some(shot.id());
    }
    false
}

#[cfg(test)]
mod tests {
    use super::{all_targets, selected_targets};
    use crate::minigames::melee::arena::ArenaId as MeleeArena;
    use crate::minigames::racing::track::TrackId;
    use crate::minigames::shooter3d::arena::ArenaId as Shooter3dArena;
    use crate::minigames::{Minigame, register_all};

    #[test]
    fn every_3d_minigame_track_and_arena_thumbnail_is_included() {
        register_all();
        let assets: Vec<&str> = all_targets().into_iter().map(|t| t.asset).collect();

        for game in Minigame::ALL {
            let is_2d = matches!(game, Minigame::Shootout | Minigame::Mimic);
            let thumb = game.info().thumbnail;
            if is_2d {
                assert!(
                    !assets.contains(&thumb),
                    "2D minigame shouldn't be here: {thumb}"
                );
            } else {
                assert!(assets.contains(&thumb), "missing 3D thumbnail: {thumb}");
            }
        }
        for track in TrackId::ALL {
            assert!(assets.contains(&track.layout().thumbnail));
        }
        for arena in Shooter3dArena::ALL {
            assert!(assets.contains(&arena.layout().thumbnail));
        }
        for arena in MeleeArena::ALL {
            assert!(assets.contains(&arena.layout().thumbnail));
        }
    }

    #[test]
    fn every_thumbnail_path_is_unique() {
        register_all();
        let mut assets: Vec<&str> = all_targets().into_iter().map(|t| t.asset).collect();
        let count = assets.len();
        assets.sort_unstable();
        assets.dedup();
        assert_eq!(assets.len(), count);
    }

    #[test]
    fn only_filters_matching_thumbnails() {
        register_all();
        let racing = selected_targets(&["racing".into()]);
        assert_eq!(racing.len(), TrackId::ALL.len());
        let empty = selected_targets(&["no-such-game".into()]);
        assert!(empty.is_empty());
    }
}
