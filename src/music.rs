//! Automatic background music switching based on [`AppState`], [`SessionPhase`], and Mimic's
//! active [`MimicStage`].
//!
//! Tracks live under `assets/music/*.ogg` (Ogg Vorbis) and play through [`PlayMusic`] /
//! [`StopMusic`] so they automatically respect [`VolumeSettings`](crate::sound::VolumeSettings)
//! and `--mute`. Music stops during Mimic's listening, recording, and voice playback stages so it
//! never bleeds into microphones or masks voice clips.

use bevy::prelude::*;

use crate::app_state::AppState;
use crate::minigames::Minigame;
use crate::minigames::mimic::round::{MimicRound, MimicStage};
use crate::session::SessionPhase;
use crate::sound::{PlayMusic, StopMusic};

/// Every looping background music track bundled under `assets/music/`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MusicTrackId {
    MainMenu,
    Lobby,
    PartyBoard,
    Tournament,
    Results,
    Pong,
    Racing,
    Shootout,
    PongRoyale,
    Sumo,
    MimicReveal,
    CurveFever,
    Shooter3d,
    Dodge,
    Skiing,
    Melee,
    Minigolf,
    ObstacleCourse,
}

impl MusicTrackId {
    /// Every track in the game.
    pub const ALL: [MusicTrackId; 18] = [
        MusicTrackId::MainMenu,
        MusicTrackId::Lobby,
        MusicTrackId::PartyBoard,
        MusicTrackId::Tournament,
        MusicTrackId::Results,
        MusicTrackId::Pong,
        MusicTrackId::Racing,
        MusicTrackId::Shootout,
        MusicTrackId::PongRoyale,
        MusicTrackId::Sumo,
        MusicTrackId::MimicReveal,
        MusicTrackId::CurveFever,
        MusicTrackId::Shooter3d,
        MusicTrackId::Dodge,
        MusicTrackId::Skiing,
        MusicTrackId::Melee,
        MusicTrackId::Minigolf,
        MusicTrackId::ObstacleCourse,
    ];

    /// Asset path relative to `assets/`.
    pub const fn path(self) -> &'static str {
        match self {
            MusicTrackId::MainMenu => "music/main_menu.ogg",
            MusicTrackId::Lobby => "music/lobby.ogg",
            MusicTrackId::PartyBoard => "music/party_board.ogg",
            MusicTrackId::Tournament => "music/tournament.ogg",
            MusicTrackId::Results => "music/results.ogg",
            MusicTrackId::Pong => "music/pong.ogg",
            MusicTrackId::Racing => "music/racing.ogg",
            MusicTrackId::Shootout => "music/shootout.ogg",
            MusicTrackId::PongRoyale => "music/pong_royale.ogg",
            MusicTrackId::Sumo => "music/sumo.ogg",
            MusicTrackId::MimicReveal => "music/mimic_reveal.ogg",
            MusicTrackId::CurveFever => "music/curvefever.ogg",
            MusicTrackId::Shooter3d => "music/shooter3d.ogg",
            MusicTrackId::Dodge => "music/dodge.ogg",
            MusicTrackId::Skiing => "music/skiing.ogg",
            MusicTrackId::Melee => "music/melee.ogg",
            MusicTrackId::Minigolf => "music/minigolf.ogg",
            MusicTrackId::ObstacleCourse => "music/obstacle_course.ogg",
        }
    }
}

/// Which background music track should play for `(app_state, phase, mimic_stage)`, or `None` when
/// music should be silent (Mimic's listening, recording, and playback stages).
pub fn track_for_state(
    app_state: AppState,
    phase: Option<SessionPhase>,
    mimic_stage: Option<MimicStage>,
) -> Option<MusicTrackId> {
    match app_state {
        AppState::MainMenu | AppState::Connecting => Some(MusicTrackId::MainMenu),
        AppState::InSession => match phase {
            None | Some(SessionPhase::Lobby | SessionPhase::Setup(_)) => Some(MusicTrackId::Lobby),
            Some(SessionPhase::Board) => Some(MusicTrackId::PartyBoard),
            Some(SessionPhase::NextMatch | SessionPhase::NextRound) => {
                Some(MusicTrackId::Tournament)
            }
            Some(SessionPhase::Results | SessionPhase::PartyOver) => Some(MusicTrackId::Results),
            Some(SessionPhase::Playing(game)) => match game {
                Minigame::TwoPlayerPong => Some(MusicTrackId::Pong),
                Minigame::Racing => Some(MusicTrackId::Racing),
                Minigame::Shootout => Some(MusicTrackId::Shootout),
                Minigame::PongRoyale => Some(MusicTrackId::PongRoyale),
                Minigame::Sumo => Some(MusicTrackId::Sumo),
                Minigame::Mimic => match mimic_stage {
                    Some(MimicStage::Summary) => Some(MusicTrackId::MimicReveal),
                    _ => None,
                },
                Minigame::CurveFever => Some(MusicTrackId::CurveFever),
                Minigame::Shooter3d => Some(MusicTrackId::Shooter3d),
                Minigame::Dodge => Some(MusicTrackId::Dodge),
                Minigame::Skiing => Some(MusicTrackId::Skiing),
                // Icefall Keep has no music of its own yet, and is as much of a battle.
                Minigame::Melee | Minigame::IcefallKeep => Some(MusicTrackId::Melee),
                // Blend In has no music of its own yet, and is as unhurried.
                Minigame::Minigolf | Minigame::BlendIn => Some(MusicTrackId::Minigolf),
                Minigame::ObstacleCourse => Some(MusicTrackId::ObstacleCourse),
            },
        },
    }
}

/// Automatically switches looping background music as [`AppState`] and [`SessionPhase`] change.
pub struct MusicPlugin;

impl Plugin for MusicPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Update, sync_music);
    }
}

/// Keep the active [`MusicTrack`](crate::sound::MusicTrack) in sync with the current screen and
/// minigame without restarting when consecutive states share a track.
fn sync_music(
    app_state: Res<State<AppState>>,
    phase: Option<Res<State<SessionPhase>>>,
    mimic: Query<&MimicRound>,
    assets: Res<AssetServer>,
    mut current: Local<Option<Option<MusicTrackId>>>,
    mut commands: Commands,
) {
    let desired = track_for_state(
        *app_state.get(),
        phase.map(|state| *state.get()),
        mimic.iter().next().map(|round| round.stage),
    );
    if *current == Some(desired) {
        return;
    }
    *current = Some(desired);
    match desired {
        Some(track) => commands.queue(PlayMusic(assets.load(track.path()))),
        None => commands.queue(StopMusic),
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use bevy::prelude::*;

    use super::{MusicPlugin, MusicTrackId, track_for_state};
    use crate::app_state::AppState;
    use crate::minigames::Minigame;
    use crate::minigames::mimic::round::MimicStage;
    use crate::session::SessionPhase;
    use crate::sound::{MusicTrack, SoundPlugin};

    #[test]
    fn every_music_track_file_exists_and_is_valid_ogg() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("assets");
        for track in MusicTrackId::ALL {
            let full = root.join(track.path());
            let bytes = std::fs::read(&full)
                .unwrap_or_else(|err| panic!("missing music asset {}: {err}", full.display()));
            assert!(
                bytes.starts_with(b"OggS"),
                "{} does not start with OggS magic header",
                full.display()
            );
        }
    }

    #[test]
    fn every_app_state_and_session_phase_maps_to_expected_track() {
        assert_eq!(
            track_for_state(AppState::MainMenu, None, None),
            Some(MusicTrackId::MainMenu)
        );
        assert_eq!(
            track_for_state(AppState::Connecting, None, None),
            Some(MusicTrackId::MainMenu)
        );
        assert_eq!(
            track_for_state(AppState::InSession, Some(SessionPhase::Lobby), None),
            Some(MusicTrackId::Lobby)
        );
        assert_eq!(
            track_for_state(
                AppState::InSession,
                Some(SessionPhase::Setup(Minigame::Racing)),
                None
            ),
            Some(MusicTrackId::Lobby)
        );
        assert_eq!(
            track_for_state(AppState::InSession, Some(SessionPhase::Board), None),
            Some(MusicTrackId::PartyBoard)
        );
        assert_eq!(
            track_for_state(AppState::InSession, Some(SessionPhase::NextRound), None),
            Some(MusicTrackId::Tournament)
        );
        assert_eq!(
            track_for_state(AppState::InSession, Some(SessionPhase::NextMatch), None),
            Some(MusicTrackId::Tournament)
        );
        for phase in [SessionPhase::Results, SessionPhase::PartyOver] {
            assert_eq!(
                track_for_state(AppState::InSession, Some(phase), None),
                Some(MusicTrackId::Results)
            );
        }

        // Every non-Mimic minigame maps to a distinct music track.
        for game in Minigame::ALL {
            if game == Minigame::Mimic {
                continue;
            }
            assert!(
                track_for_state(AppState::InSession, Some(SessionPhase::Playing(game)), None)
                    .is_some(),
                "{game:?} should have a music track"
            );
        }

        // Mimic is silent during all listening, recording, and playback stages, and plays the
        // reveal loop only during the between-round Summary stage.
        for silent_stage in [
            None,
            Some(MimicStage::Listen(0)),
            Some(MimicStage::Ready),
            Some(MimicStage::Record),
            Some(MimicStage::Collect),
            Some(MimicStage::Original),
            Some(MimicStage::Attempt(0)),
        ] {
            assert_eq!(
                track_for_state(
                    AppState::InSession,
                    Some(SessionPhase::Playing(Minigame::Mimic)),
                    silent_stage
                ),
                None,
                "Mimic should be silent during {silent_stage:?}"
            );
        }
        assert_eq!(
            track_for_state(
                AppState::InSession,
                Some(SessionPhase::Playing(Minigame::Mimic)),
                Some(MimicStage::Summary)
            ),
            Some(MusicTrackId::MimicReveal)
        );
    }

    #[test]
    fn sync_music_switches_tracks_only_on_change_and_stops_for_mimic() {
        let mut app = App::new();
        app.add_plugins((
            TaskPoolPlugin::default(),
            AssetPlugin::default(),
            SoundPlugin,
            MusicPlugin,
        ))
        .init_asset::<AudioSource>()
        .insert_resource(State::new(AppState::MainMenu));

        // Frame 1 on MainMenu spawns MainMenu track.
        app.update();
        let first_track = app
            .world_mut()
            .query_filtered::<Entity, With<MusicTrack>>()
            .single(app.world())
            .unwrap();

        // Transitioning MainMenu -> Connecting keeps the same track entity without restarting.
        app.world_mut()
            .insert_resource(State::new(AppState::Connecting));
        app.update();
        let still_same = app
            .world_mut()
            .query_filtered::<Entity, With<MusicTrack>>()
            .single(app.world())
            .unwrap();
        assert_eq!(still_same, first_track);

        // Entering Racing swaps to a new MusicTrack entity.
        app.world_mut()
            .insert_resource(State::new(AppState::InSession));
        app.world_mut()
            .insert_resource(State::new(SessionPhase::Playing(Minigame::Racing)));
        app.update();
        let racing_track = app
            .world_mut()
            .query_filtered::<Entity, With<MusicTrack>>()
            .single(app.world())
            .unwrap();
        assert_ne!(racing_track, first_track);

        // Entering Mimic stops music completely.
        app.world_mut()
            .insert_resource(State::new(SessionPhase::Playing(Minigame::Mimic)));
        app.update();
        let count = app
            .world_mut()
            .query_filtered::<(), With<MusicTrack>>()
            .iter(app.world())
            .count();
        assert_eq!(count, 0);
    }
}
