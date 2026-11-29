//! Mimic: every player's attempt reaches the host and every other player, the attempt closer to
//! the clip wins, a player without a microphone scores nothing, and leaving abandons the game.
//! Players record with a [`CannedVoice`] in place of a microphone.

use std::f32::consts::TAU;
use std::time::Duration;

use lightyear::prelude::PeerId;
use smocka::minigames::Minigame;
use smocka::minigames::mimic::audio::VoiceClip;
use smocka::minigames::mimic::config::CLIPS;
use smocka::minigames::mimic::round::{
    HeardAttempts, MimicRound, MimicRules, MimicStage, load_clip,
};
use smocka::minigames::mimic::voice::{CannedVoice, VoiceInput};
use smocka::minigames::outcome::MinigameResult;
use smocka::party::PartyRules;
use smocka::session::SessionPhase;

use crate::common::{TestApp, connected_pair, update_until, update_until_within};

/// The police siren: two tones back and forth, easy to tell from a steady hum.
const CLIP: usize = 0;

fn fast_rules() -> MimicRules {
    MimicRules {
        listen_plays: 0,
        listen_gap: Duration::ZERO,
        lead_in: Duration::ZERO,
        ready: Duration::from_millis(100),
        record_override: Some(Duration::from_millis(200)),
        collect_timeout: Duration::from_secs(5),
        reveal: Duration::ZERO,
        playback_override: Some(Duration::ZERO),
        round_pause: Duration::from_millis(500),
        rounds_override: Some(1),
        clip_override: Some(CLIP),
    }
}

/// A steady hum at `hz`, nothing like the siren's back and forth.
fn hum(hz: f32) -> VoiceClip {
    let rate = 16_000;
    VoiceClip {
        rate,
        samples: (0..rate * 2)
            .map(|i| 0.4 * (TAU * hz * i as f32 / rate as f32).sin())
            .collect(),
    }
}

fn give_voice(app: &mut TestApp, clip: VoiceClip) {
    app.0
        .world_mut()
        .insert_resource(VoiceInput(Box::new(CannedVoice::new(clip))));
}

fn round(app: &mut TestApp) -> Option<MimicRound> {
    app.0
        .world_mut()
        .query::<&MimicRound>()
        .iter(app.0.world())
        .next()
        .cloned()
}

fn ids(app: &mut TestApp) -> (PeerId, PeerId) {
    let players = app.player_list();
    let host = players.iter().find(|p| p.is_host()).unwrap().id;
    let joiner = players.iter().find(|p| !p.is_host()).unwrap().id;
    (host, joiner)
}

/// Start Mimic with `host_voice` and `joiner_voice` (`None` for no microphone), and run until
/// every peer sees the round's scores.
fn play_until_scored(
    host_voice: Option<VoiceClip>,
    joiner_voice: Option<VoiceClip>,
) -> (TestApp, TestApp) {
    let (mut host, mut client, _) = connected_pair();
    *host.0.world_mut().resource_mut::<MimicRules>() = fast_rules();
    if let Some(voice) = host_voice {
        give_voice(&mut host, voice);
    }
    if let Some(voice) = joiner_voice {
        give_voice(&mut client, voice);
    }
    update_until(&mut [&mut host, &mut client], |apps| apps[0].players() == 2);
    host.start_minigame(Minigame::Mimic);
    update_until_within(
        &mut [&mut host, &mut client],
        Duration::from_secs(15),
        |apps| {
            apps.iter_mut()
                .all(|app| round(app).is_some_and(|r| r.stage == MimicStage::Summary))
        },
    );
    (host, client)
}

#[test]
fn parties_include_mimic_by_default() {
    assert!(PartyRules::default().games.contains(&Minigame::Mimic));
}

#[test]
fn the_closer_copy_wins_and_everyone_hears_every_attempt() {
    let siren = load_clip(&CLIPS[CLIP]).unwrap();
    let (mut host, mut client) = play_until_scored(Some(hum(600.0)), Some(siren));
    let (host_id, joiner_id) = ids(&mut host);

    for app in [&mut host, &mut client] {
        let round = round(app).unwrap();
        assert_eq!(round.clip, CLIP);
        assert_eq!(round.submitted.len(), 2);
        // Worst first: the hum, then the siren.
        let order: Vec<PeerId> = round.scores.iter().map(|s| s.player).collect();
        assert_eq!(order, [host_id, joiner_id]);
        let (hummed, copied) = (&round.scores[0], &round.scores[1]);
        assert!(copied.similarity.score >= 95, "{copied:?}");
        assert!(
            hummed.similarity.score + 40 <= copied.similarity.score,
            "{hummed:?}"
        );
        assert_eq!(
            round.totals.iter().map(|t| t.points).sum::<u32>(),
            hummed.similarity.score + copied.similarity.score
        );

        let heard = app.0.world().resource::<HeardAttempts>();
        assert!(heard.get(1, host_id).is_some());
        assert!(heard.get(1, joiner_id).is_some());
    }

    update_until(&mut [&mut host, &mut client], |apps| {
        apps.iter()
            .all(|app| app.phase() == Some(SessionPhase::Results))
    });
    for app in [&mut host, &mut client] {
        let result = app
            .0
            .world_mut()
            .query::<&MinigameResult>()
            .single(app.0.world())
            .unwrap();
        assert_eq!(result.placements[0].player, joiner_id);
        assert_eq!(result.placements[0].place, 1);
        assert_eq!(result.placements[1].player, host_id);
        assert_eq!(result.placements[1].place, 2);
    }
}

#[test]
fn a_player_without_a_microphone_scores_nothing() {
    let siren = load_clip(&CLIPS[CLIP]).unwrap();
    let (mut host, mut client) = play_until_scored(None, Some(siren));
    let (host_id, _) = ids(&mut host);
    for app in [&mut host, &mut client] {
        let round = round(app).unwrap();
        let host_score = round.scores.iter().find(|s| s.player == host_id).unwrap();
        assert_eq!(host_score.similarity.score, 0);
        assert_eq!(host_score.note, "no microphone");
    }
}

#[test]
fn mimic_is_abandoned_when_the_other_player_leaves() {
    let (mut host, mut client, _) = connected_pair();
    *host.0.world_mut().resource_mut::<MimicRules>() = MimicRules {
        ready: Duration::from_secs(30),
        ..fast_rules()
    };
    update_until(&mut [&mut host, &mut client], |apps| apps[0].players() == 2);
    host.start_minigame(Minigame::Mimic);
    update_until(&mut [&mut host, &mut client], |apps| {
        apps.iter_mut().all(|app| round(app).is_some())
    });
    client.leave();
    update_until(&mut [&mut host, &mut client], |apps| {
        apps[0].phase() == Some(SessionPhase::Lobby)
    });
}
