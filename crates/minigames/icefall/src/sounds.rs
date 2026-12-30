//! What the keep sounds like: every attack and blow, the gate, the Great Bell, the avalanche, and
//! the wind over the lake.

use bevy::prelude::*;
use lightyear::prelude::{Client, Connected, LocalId};

use super::PHASE;
use super::config::WAVES;
use super::foes::FoeKind;
use super::fortress::{BELL, GATE, HEARTFIRE};
use super::happenings::{Happened, Happening};
use super::heroes::HeroKind;
use super::missiles::MissileKind;
use super::visuals::{AttackSeen, Stomped, StrikeSeen};
use smocka_shared::players::local_peer_id;
use smocka_shared::sound::{
    Sound, play_sound, play_spatial_sound, play_varied_spatial_sound, spatial_sound_effect_at_speed,
};

#[derive(Resource)]
struct KeepSounds {
    bow: Handle<AudioSource>,
    spark: Handle<AudioSource>,
    sword: Handle<AudioSource>,
    bell_swing: Handle<AudioSource>,
    arrow_hit: Handle<AudioSource>,
    spark_burst: Handle<AudioSource>,
    slush: Handle<AudioSource>,
    ice_hit: Handle<AudioSource>,
    ice_break: Handle<AudioSource>,
    volley: Handle<AudioSource>,
    thunder: Handle<AudioSource>,
    rally: Handle<AudioSource>,
    toll: Handle<AudioSource>,
    hurt: Handle<AudioSource>,
    down: Handle<AudioSource>,
    up: Handle<AudioSource>,
    spit: Handle<AudioSource>,
    growl: Handle<AudioSource>,
    stomp: Handle<AudioSource>,
    slam: Handle<AudioSource>,
    gate_hit: Handle<AudioSource>,
    gate_break: Handle<AudioSource>,
    gate_mended: Handle<AudioSource>,
    heart_hit: Handle<AudioSource>,
    horn: Handle<AudioSource>,
    colossus: Handle<AudioSource>,
    bell_ready: Handle<AudioSource>,
    great_bell: Handle<AudioSource>,
    avalanche: Handle<AudioSource>,
    dawn: Handle<AudioSource>,
    fell: Handle<AudioSource>,
    wind: Handle<AudioSource>,
}

/// Loads Icefall Keep's sounds, and plays them as things happen.
pub struct KeepSoundsPlugin;

impl Plugin for KeepSoundsPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Startup, load_sounds);
        app.add_systems(OnEnter(PHASE), start_wind);
        app.add_observer(on_happening);
        app.add_observer(on_attack);
        app.add_observer(on_strike);
        app.add_observer(on_stomp);
    }
}

fn load_sounds(assets: Res<AssetServer>, mut commands: Commands) {
    let load = |name: &str| assets.load(format!("minigames/icefall/{name}.wav"));
    commands.insert_resource(KeepSounds {
        bow: load("bow"),
        spark: load("spark"),
        sword: load("sword"),
        bell_swing: load("bell_swing"),
        arrow_hit: load("arrow_hit"),
        spark_burst: load("spark_burst"),
        slush: load("slush"),
        ice_hit: load("ice_hit"),
        ice_break: load("ice_break"),
        volley: load("volley"),
        thunder: load("thunder"),
        rally: load("rally"),
        toll: load("toll"),
        hurt: load("hurt"),
        down: load("down"),
        up: load("up"),
        spit: load("spit"),
        growl: load("growl"),
        stomp: load("stomp"),
        slam: load("slam"),
        gate_hit: load("gate_hit"),
        gate_break: load("gate_break"),
        gate_mended: load("gate_mended"),
        heart_hit: load("heart_hit"),
        horn: load("horn"),
        colossus: load("colossus"),
        bell_ready: load("bell_ready"),
        great_bell: load("great_bell"),
        avalanche: load("avalanche"),
        dawn: load("dawn"),
        fell: load("fell"),
        wind: load("wind"),
    });
}

/// The wind blows for as long as the night lasts.
fn start_wind(sounds: Option<Res<KeepSounds>>, mut commands: Commands) {
    if let Some(sounds) = sounds {
        commands.spawn((
            AudioPlayer(sounds.wind.clone()),
            PlaybackSettings::LOOP,
            Sound::effect(0.30),
            DespawnOnExit(PHASE),
        ));
    }
}

fn on_attack(trigger: On<AttackSeen>, sounds: Option<Res<KeepSounds>>, mut commands: Commands) {
    let Some(sounds) = sounds else {
        return;
    };
    let event = trigger.event();
    let (sound, volume) = match event.kind {
        HeroKind::Kestrel => (&sounds.bow, 0.42),
        HeroKind::Tempest => (&sounds.spark, 0.42),
        HeroKind::Warden => (&sounds.sword, 0.40),
        HeroKind::Bellringer => (&sounds.bell_swing, 0.50),
    };
    play_varied_spatial_sound(&mut commands, sound, volume, event.at);
}

fn on_strike(trigger: On<StrikeSeen>, sounds: Option<Res<KeepSounds>>, mut commands: Commands) {
    let Some(sounds) = sounds else {
        return;
    };
    let StrikeSeen { kind, at } = *trigger.event();
    let (sound, volume, speed) = match kind {
        // There are too many of them to hear every bite.
        FoeKind::Nibbler => return,
        FoeKind::Spitter => (&sounds.spit, 0.45, 1.0),
        FoeKind::Brute => (&sounds.growl, 0.50, 1.0),
        FoeKind::Colossus => (&sounds.growl, 0.85, 0.55),
    };
    commands.spawn(spatial_sound_effect_at_speed(sound, volume, speed, at));
}

fn on_stomp(trigger: On<Stomped>, sounds: Option<Res<KeepSounds>>, mut commands: Commands) {
    if let Some(sounds) = sounds {
        let Stomped { at, heavy } = *trigger.event();
        let (volume, speed) = if heavy { (0.85, 0.75) } else { (0.22, 1.25) };
        let stomp = spatial_sound_effect_at_speed(&sounds.stomp, volume, speed, at);
        commands.spawn(stomp);
    }
}

fn on_happening(
    trigger: On<Happened>,
    you: Query<&LocalId, (With<Client>, With<Connected>)>,
    sounds: Option<Res<KeepSounds>>,
    mut commands: Commands,
) {
    let Some(sounds) = sounds else {
        return;
    };
    let you = local_peer_id(&you);
    let commands = &mut commands;
    match trigger.event().0 {
        Happening::FoeHurt {
            kind, at, killed, ..
        } => match (killed, kind) {
            (true, FoeKind::Colossus) => {
                commands.spawn(spatial_sound_effect_at_speed(
                    &sounds.ice_break,
                    1.0,
                    0.45,
                    at,
                ));
                play_sound(commands, &sounds.slam, 0.8);
            }
            (true, FoeKind::Brute) => {
                commands.spawn(spatial_sound_effect_at_speed(
                    &sounds.ice_break,
                    0.75,
                    0.7,
                    at,
                ));
            }
            (true, _) => play_varied_spatial_sound(commands, &sounds.ice_break, 0.50, at),
            (false, _) => play_varied_spatial_sound(commands, &sounds.ice_hit, 0.34, at),
        },
        Happening::HeroHurt { hero, at, .. } => {
            let volume = if Some(hero) == you { 0.55 } else { 0.28 };
            play_varied_spatial_sound(commands, &sounds.hurt, volume, at);
        }
        Happening::HeroDown { hero, at } => {
            if Some(hero) == you {
                play_sound(commands, &sounds.down, 0.70);
            } else {
                play_spatial_sound(commands, &sounds.down, 0.75, at);
            }
        }
        Happening::HeroUp { at, .. } => play_spatial_sound(commands, &sounds.up, 0.65, at),
        Happening::Burst { kind, at } => {
            let (sound, volume) = match kind {
                MissileKind::Arrow => (&sounds.arrow_hit, 0.32),
                MissileKind::Spark => (&sounds.spark_burst, 0.50),
                MissileKind::Slush => (&sounds.slush, 0.45),
            };
            play_varied_spatial_sound(commands, sound, volume, at);
        }
        Happening::Special { kind, at, .. } => {
            let (sound, volume) = match kind {
                HeroKind::Kestrel => (&sounds.volley, 0.65),
                HeroKind::Tempest => (&sounds.thunder, 0.95),
                HeroKind::Warden => (&sounds.rally, 0.75),
                HeroKind::Bellringer => (&sounds.toll, 0.90),
            };
            play_spatial_sound(commands, sound, volume, at);
        }
        Happening::Slam { at } => play_spatial_sound(commands, &sounds.slam, 1.0, at),
        Happening::GateHit => {
            play_varied_spatial_sound(commands, &sounds.gate_hit, 0.60, GATE.center());
        }
        Happening::GateBroke => play_sound(commands, &sounds.gate_break, 0.85),
        Happening::GateStands => play_sound(commands, &sounds.gate_mended, 0.60),
        Happening::HeartHit => {
            play_varied_spatial_sound(commands, &sounds.heart_hit, 0.75, HEARTFIRE);
        }
        Happening::Wave(wave) if wave >= WAVES => play_sound(commands, &sounds.colossus, 0.85),
        Happening::Wave(_) => play_sound(commands, &sounds.horn, 0.60),
        Happening::BellReady => play_sound(commands, &sounds.bell_ready, 0.55),
        Happening::BellRang { .. } => {
            play_sound(commands, &sounds.great_bell, 0.80);
            play_spatial_sound(commands, &sounds.great_bell, 0.60, BELL);
            play_sound(commands, &sounds.avalanche, 0.85);
        }
        Happening::Avalanche => {}
        Happening::Dawn => play_sound(commands, &sounds.dawn, 0.75),
        Happening::Fell => play_sound(commands, &sounds.fell, 0.80),
    }
}
