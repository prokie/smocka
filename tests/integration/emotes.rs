//! Quick emotes: both the host and joiners can send emotes, everyone in the session receives them
//! with the sender's real name and colour, and rapid presses are rate-limited.

use std::time::Duration;

use bevy::prelude::*;
use smocka::emotes::{Emote, EmoteReceived, LOCAL_EMOTE_COOLDOWN, SendEmote};

use crate::common::{TestApp, connected_pair, update_for, update_until};

#[derive(Resource, Default)]
struct SeenEmotes(Vec<EmoteReceived>);

fn record_emotes(app: &mut TestApp) {
    app.0.init_resource::<SeenEmotes>();
    app.0
        .add_observer(|trigger: On<EmoteReceived>, mut seen: ResMut<SeenEmotes>| {
            seen.0.push(trigger.event().clone());
        });
}

fn seen(app: &TestApp) -> &[EmoteReceived] {
    &app.0.world().resource::<SeenEmotes>().0
}

#[test]
fn host_and_joiner_emotes_reach_every_peer_with_cooldown() {
    let (mut host, mut client, _) = connected_pair();
    record_emotes(&mut host);
    record_emotes(&mut client);
    update_until(&mut [&mut host, &mut client], |apps| apps[0].players() == 2);

    // Host sends Haha: both host and joiner observe it with the host's Player 1 identity.
    host.0.world_mut().commands().queue(SendEmote(Emote::Haha));
    update_until(&mut [&mut host, &mut client], |apps| {
        apps.iter().all(|app| seen(app).len() == 1)
    });
    for app in [&host, &client] {
        let received = &seen(app)[0];
        assert_eq!(received.emote, Emote::Haha);
        assert_eq!(received.name, "Player 1");
    }

    // Immediate second emote from the host is dropped by the cooldown.
    host.0.world_mut().commands().queue(SendEmote(Emote::Salt));
    update_for(&mut [&mut host, &mut client], Duration::from_millis(120));
    assert_eq!(seen(&host).len(), 1);
    assert_eq!(seen(&client).len(), 1);

    // Joiner sends Nice: both host and joiner receive it with the joiner's Player 2 identity.
    client
        .0
        .world_mut()
        .commands()
        .queue(SendEmote(Emote::Nice));
    update_until(&mut [&mut host, &mut client], |apps| {
        apps.iter().all(|app| seen(app).len() == 2)
    });
    for app in [&host, &client] {
        let received = &seen(app)[1];
        assert_eq!(received.emote, Emote::Nice);
        assert_eq!(received.name, "Player 2");
        assert_ne!(received.player, seen(app)[0].player);
    }

    // Once the cooldown elapses, the host can emote again.
    update_for(
        &mut [&mut host, &mut client],
        LOCAL_EMOTE_COOLDOWN + Duration::from_millis(50),
    );
    host.0.world_mut().commands().queue(SendEmote(Emote::Whoa));
    update_until(&mut [&mut host, &mut client], |apps| {
        apps.iter().all(|app| seen(app).len() == 3)
    });
    assert_eq!(seen(&host)[2].emote, Emote::Whoa);
    assert_eq!(seen(&client)[2].emote, Emote::Whoa);
}
