//! Local-only 3D visuals for skiing. Everything is drawn from each skier's [`SkierState`], smoothed
//! between ticks into a [`Drawn`] once a frame ([`DrawSkiers`]), which what follows a skier
//! ([`FollowSkiers`]) then reads: the camera, their tracks and the HUD.

mod avalanche;
mod camera;
mod effects;
mod hud;
mod preload;
mod props;
mod scenery;
mod skier_model;
mod tracks;

use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use lightyear::prelude::LocalTimeline;
use lightyear::prelude::input::native::InputMarker;

use super::moments::MomentsPlugin;
use super::movement::seconds_into_run;
use super::skier::{Skier, SkierState};
use super::slope::Course;
use super::sounds::SkiingSoundsPlugin;
use super::{PHASE, SkiInput};
use smocka_shared::minigames::Minigame;
use smocka_shared::minigames::countdown::StartTick;
use smocka_shared::minigames::impact::{ShakeCameras, unfrozen};
use smocka_shared::minigames::shader_preload::PreloadShaders;
use smocka_shared::minigames::smoothing::{PreviousTick, remember_previous_tick, smoothed};

/// The skier this machine's player skis with: the one that takes its input.
pub(super) type Own = With<InputMarker<SkiInput>>;

/// How a skier is drawn this frame: between their last two ticks.
#[derive(Component, Debug, Clone, Copy)]
pub(super) struct Drawn(pub SkierState);

/// When every skier's [`Drawn`] and pose are worked out, in `PostUpdate`.
#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
struct DrawSkiers;

/// When what follows skiers does, in `PostUpdate`: right after [`DrawSkiers`].
#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
struct FollowSkiers;

/// The run being skied, and how far into it this frame is.
#[derive(SystemParam)]
struct Run<'w, 's> {
    timeline: Res<'w, LocalTimeline>,
    fixed: Res<'w, Time<Fixed>>,
    run: Option<Single<'w, 's, (&'static StartTick, &'static Course)>>,
}

impl Run<'_, '_> {
    /// `None` until it has arrived.
    fn course(&self) -> Option<&Course> {
        self.run.as_ref().map(|run| run.1)
    }

    /// Seconds since the start, as smooth as the skiers. Negative before it.
    fn seconds(&self) -> Option<f32> {
        let run = self.run.as_ref()?;
        let since_tick =
            (self.fixed.overstep_fraction() - 1.0) * self.fixed.timestep().as_secs_f32();
        let seconds = seconds_into_run(*run.0, self.timeline.tick(), self.fixed.timestep());
        Some(seconds + since_tick)
    }

    /// How far down the avalanche is. `None` without one, and before the start.
    fn avalanche_front(&self) -> Option<f32> {
        let seconds = self.seconds().filter(|seconds| *seconds > 0.0)?;
        let slope = self.course()?.slope();
        slope.avalanche.then(|| slope.avalanche_front(seconds))
    }
}

/// Local-only 3D visuals, HUD and sounds for skiing.
pub struct SkiingVisualsPlugin;

impl Plugin for SkiingVisualsPlugin {
    fn build(&self, app: &mut App) {
        app.configure_sets(
            PostUpdate,
            (DrawSkiers, FollowSkiers)
                .chain()
                .before(ShakeCameras)
                .before(TransformSystems::Propagate)
                .run_if(in_state(PHASE)),
        );
        app.add_plugins((
            MomentsPlugin,
            camera::SkiCameraPlugin,
            scenery::SceneryPlugin,
            skier_model::SkierModelPlugin,
            tracks::TracksPlugin,
            effects::EffectsPlugin,
            avalanche::AvalanchePlugin,
            hud::HudPlugin,
            SkiingSoundsPlugin,
        ));
        app.preload_shaders(Minigame::Skiing, preload::one_of_each);
        app.add_systems(
            FixedFirst,
            remember_previous_tick::<SkierState>.run_if(in_state(PHASE)),
        );
        app.add_systems(
            PostUpdate,
            smooth_skiers.in_set(DrawSkiers).run_if(unfrozen),
        );
    }
}

type SmoothedSkier = (
    Entity,
    &'static SkierState,
    Option<&'static PreviousTick<SkierState>>,
    Option<&'static mut Drawn>,
);

/// Work out how every skier is drawn this frame.
fn smooth_skiers(
    fixed: Res<Time<Fixed>>,
    mut skiers: Query<SmoothedSkier, With<Skier>>,
    mut commands: Commands,
) {
    for (entity, state, previous, drawn) in &mut skiers {
        let now = Drawn(smoothed(state, previous, fixed.overstep_fraction()));
        match drawn {
            Some(mut drawn) => *drawn = now,
            None => {
                commands.entity(entity).insert(now);
            }
        }
    }
}

/// How far a value goes towards its target in `dt` seconds, from 0 to 1, whatever the frame rate.
fn approach(rate: f32, dt: f32) -> f32 {
    1.0 - (-rate * dt).exp()
}
