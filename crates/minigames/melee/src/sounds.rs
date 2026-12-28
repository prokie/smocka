//! Local sound effects for Medieval Melee: swings, hits, shield blocks, parries, shield breaks,
//! pickups and knockouts.

use bevy::prelude::*;

use super::body::Fighter;
use super::combat::{HitKind, MeleeCombatFeedback, SwingStarted};
use super::pickups::LocalPickupTaken;
use super::wizard::{LocalWizardSpell, SpellKind, SpellPhase};
use smocka_shared::sound::{
    play_sound, play_spatial_sound, play_varied_spatial_sound, spatial_sound_effect_at_speed,
};

#[derive(Resource)]
struct MeleeSounds {
    swing: Handle<AudioSource>,
    hit: Handle<AudioSource>,
    block: Handle<AudioSource>,
    parry: Handle<AudioSource>,
    shield_break: Handle<AudioSource>,
    pickup: Handle<AudioSource>,
    knockout: Handle<AudioSource>,
}

/// Loads Medieval Melee sound effects and plays them on combat and pickup events.
pub struct MeleeSoundsPlugin;

impl Plugin for MeleeSoundsPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Startup, load_sounds);
        app.add_observer(on_swing);
        app.add_observer(on_combat_feedback);
        app.add_observer(on_pickup);
        app.add_observer(on_wizard_spell);
    }
}

fn load_sounds(assets: Res<AssetServer>, mut commands: Commands) {
    commands.insert_resource(MeleeSounds {
        swing: assets.load("minigames/melee/swing.wav"),
        hit: assets.load("minigames/melee/hit.wav"),
        block: assets.load("minigames/melee/block.wav"),
        parry: assets.load("minigames/melee/parry.wav"),
        shield_break: assets.load("minigames/melee/shield_break.wav"),
        pickup: assets.load("minigames/melee/pickup.wav"),
        knockout: assets.load("minigames/melee/knockout.wav"),
    });
}

fn on_swing(
    trigger: On<SwingStarted>,
    fighters: Query<(&Fighter, &Transform)>,
    sounds: Option<Res<MeleeSounds>>,
    mut commands: Commands,
) {
    let Some(sounds) = sounds else {
        return;
    };
    if let Some((_, tf)) = fighters
        .iter()
        .find(|(fighter, _)| fighter.owner == trigger.fighter)
    {
        play_varied_spatial_sound(&mut commands, &sounds.swing, 0.35, tf.translation);
    } else {
        play_sound(&mut commands, &sounds.swing, 0.35);
    }
}

fn on_combat_feedback(
    trigger: On<MeleeCombatFeedback>,
    sounds: Option<Res<MeleeSounds>>,
    mut commands: Commands,
) {
    let Some(sounds) = sounds else {
        return;
    };
    let event = trigger.event().0;
    let (handle, vol) = match event.kind {
        HitKind::Clean => (&sounds.hit, 0.55),
        HitKind::Blocked => (&sounds.block, 0.50),
        HitKind::Parried => (&sounds.parry, 0.65),
        HitKind::ShieldBroken => (&sounds.shield_break, 0.70),
        HitKind::KnockedOut => (&sounds.knockout, 0.75),
    };
    if event.kind == HitKind::KnockedOut {
        play_spatial_sound(&mut commands, handle, vol, event.position);
    } else {
        play_varied_spatial_sound(&mut commands, handle, vol, event.position);
    }
}

fn on_pickup(
    trigger: On<LocalPickupTaken>,
    sounds: Option<Res<MeleeSounds>>,
    mut commands: Commands,
) {
    if let Some(sounds) = sounds {
        play_spatial_sound(
            &mut commands,
            &sounds.pickup,
            0.45,
            trigger.event().0.position,
        );
    }
}

fn on_wizard_spell(
    trigger: On<LocalWizardSpell>,
    sounds: Option<Res<MeleeSounds>>,
    mut commands: Commands,
) {
    let Some(sounds) = sounds else {
        return;
    };
    let event = trigger.event().0;
    match (event.kind, event.phase) {
        (SpellKind::Meteor, SpellPhase::Cast) => {
            commands.spawn(spatial_sound_effect_at_speed(
                &sounds.swing,
                0.70,
                0.42,
                event.target,
            ));
        }
        (SpellKind::Meteor, SpellPhase::Impact) => {
            commands.spawn(spatial_sound_effect_at_speed(
                &sounds.knockout,
                0.95,
                0.55,
                event.target,
            ));
            commands.spawn(spatial_sound_effect_at_speed(
                &sounds.shield_break,
                0.80,
                0.62,
                event.target,
            ));
        }
        (SpellKind::Vortex, SpellPhase::Cast) => {
            commands.spawn(spatial_sound_effect_at_speed(
                &sounds.pickup,
                0.75,
                0.55,
                event.target,
            ));
            commands.spawn(spatial_sound_effect_at_speed(
                &sounds.parry,
                0.60,
                0.48,
                event.target,
            ));
        }
        (SpellKind::Vortex, SpellPhase::Impact) => {
            commands.spawn(spatial_sound_effect_at_speed(
                &sounds.shield_break,
                0.80,
                0.72,
                event.target,
            ));
        }
        (SpellKind::Frostquake, SpellPhase::Cast) => {
            commands.spawn(spatial_sound_effect_at_speed(
                &sounds.parry,
                0.75,
                1.35,
                event.target,
            ));
        }
        (SpellKind::Frostquake, SpellPhase::Impact) => {
            commands.spawn(spatial_sound_effect_at_speed(
                &sounds.shield_break,
                0.85,
                0.90,
                event.target,
            ));
            commands.spawn(spatial_sound_effect_at_speed(
                &sounds.knockout,
                0.75,
                0.72,
                event.target,
            ));
        }
    }
}
