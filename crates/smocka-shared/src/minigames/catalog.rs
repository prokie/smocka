//! Which minigames there are, and what the session and the menus need to know about each.
//!
//! Shared code looks minigames up here instead of in their crates, which it doesn't know about:
//! each crate [registers](Minigame::register) its own minigame at startup.

use std::sync::OnceLock;

use bevy::prelude::*;
use lightyear::prelude::Controlled;
use lightyear::prelude::input::native::InputMarker;
use serde::{Deserialize, Serialize};

use super::settings::{Setting, SettingValues};
use crate::controls::ControlInfo;

/// A minigame the host can start from the lobby. This is also how peers name it to each other.
///
/// It's played in [`SessionPhase::Playing`](crate::session::SessionPhase::Playing). Adding a
/// minigame takes a variant here (and in [`ALL`](Self::ALL)), and a crate that
/// [registers](Self::register) it: see the game's `src/minigames.rs`.
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Minigame {
    /// Two-player Pong: the two lowest-numbered players play, everyone else watches.
    TwoPlayerPong,
    /// A top-down race for every player.
    Racing,
    /// A top-down shootout for every player: the last one standing wins.
    Shootout,
    /// Pong for up to eight in a shrinking polygon arena: each knockout removes a side; last one
    /// standing wins.
    PongRoyale,
    /// Bumper cars on a shrinking round platform: the last car on it wins.
    Sumo,
    /// Everyone hears a sound and records themselves copying it: the closest copies score most.
    Mimic,
    /// Steer a glowing trail with random gaps and power-ups; survive crashes to score points.
    CurveFever,
    /// First-person 3D paint-ball arena with respawns: most knockouts wins.
    Shooter3d,
    /// Jump lasers and run from cannonballs and bombs in 3D: the last one standing wins.
    Dodge,
    /// A 3D downhill race through a forest, ahead of an avalanche: first to the bottom wins.
    Skiing,
    /// Third-person 3D medieval fighting arena with swords, axes, spears and shields.
    Melee,
    /// Simultaneous 3D adventure miniature golf across handcrafted courses: fewest strokes wins.
    Minigolf,
    /// Simultaneous 3D floating sky-parkour obstacle gauntlet: first across the finish line wins.
    ObstacleCourse,
    /// Secret errands in a crowd of lookalikes: catch the other players, but never one of the
    /// townsfolk. First to enough points wins.
    BlendIn,
    /// Everyone holds a fortress against waves of monsters until dawn: who does the most for it wins.
    IcefallKeep,
}

/// What the session and the menus need to know about a minigame. Each minigame's crate has one,
/// called `INFO`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MinigameInfo {
    /// The name shown to players, for example on the lobby's start buttons.
    pub name: &'static str,
    /// One-line objective shown in the lobby preview, setup screen, and next-round screen.
    pub summary: &'static str,
    /// What to do, in two to four words, stamped over the arena during the countdown so everyone
    /// knows before play starts. It must hold whatever the settings are. Empty for a minigame
    /// without a countdown, such as [`Mimic`](Minigame::Mimic).
    pub goal: &'static str,
    /// Concise default controls summary shown on the setup and next-round screens.
    pub controls_hint: &'static str,
    /// The fewest players it can be started with.
    pub min_players: usize,
    /// The most players who can play it at once. With more in the session, the rest watch, or
    /// for a minigame that seats two, it's played as a
    /// [`Tournament`](crate::tournament::Tournament).
    pub max_players: usize,
    /// The picture on its tile in the lobby: a 16:9 image under `assets/`, made by
    /// `make_art.py`. A minigame whose look depends on its settings shows another picture
    /// once they're known: see [`Minigame::thumbnail`].
    pub thumbnail: &'static str,
    /// The folders under `assets/` with the models and pictures it uses. They're loaded on the
    /// screen before it: see [`asset_preload`](super::asset_preload).
    pub assets: &'static [&'static str],
    /// What the host can pick before it's played, in the order its settings screen shows them.
    /// The minigame names each with a [`SettingId`](super::settings::SettingId) const.
    pub settings: &'static [Setting],
    /// What players can bind controls to, in the order the Controls screen lists them. Each
    /// [`Verb`](crate::controls::Verb) at most once. Empty for a minigame played without
    /// controls, such as [`Mimic`](Minigame::Mimic).
    pub controls: &'static [ControlInfo],
}

impl Minigame {
    /// Every minigame, in the order the lobby offers them.
    pub const ALL: [Minigame; 15] = [
        Minigame::TwoPlayerPong,
        Minigame::Racing,
        Minigame::Shootout,
        Minigame::PongRoyale,
        Minigame::Sumo,
        Minigame::Mimic,
        Minigame::CurveFever,
        Minigame::Shooter3d,
        Minigame::Dodge,
        Minigame::Skiing,
        Minigame::Melee,
        Minigame::Minigolf,
        Minigame::ObstacleCourse,
        Minigame::BlendIn,
        Minigame::IcefallKeep,
    ];

    /// Fills in what [`info`](Self::info) and [`thumbnail`](Self::thumbnail) return for this
    /// minigame. Must run before anything calls those, so before any plugin is added.
    ///
    /// Only the first call does anything. Later ones are fine: each bot runs a whole copy of the
    /// game in the same process, which registers the same minigames again.
    pub fn register(self, info: MinigameInfo, thumbnail: fn(&SettingValues) -> &'static str) {
        REGISTRY[self as usize].get_or_init(|| Entry { info, thumbnail });
    }

    /// What the session and the menus need to know about this minigame. Panics if it isn't
    /// [registered](Self::register).
    pub fn info(self) -> MinigameInfo {
        self.entry().info
    }

    /// The picture on this minigame's lobby tile with `settings` picked, such as the picked
    /// track for racing or arena for the shooters. Otherwise its [`MinigameInfo::thumbnail`].
    /// Panics if it isn't [registered](Self::register).
    pub fn thumbnail(self, settings: &SettingValues) -> &'static str {
        (self.entry().thumbnail)(settings)
    }

    fn entry(self) -> &'static Entry {
        REGISTRY[self as usize].get().unwrap_or_else(|| {
            panic!("{self:?} isn't registered: call `minigames::register_all` at startup")
        })
    }
}

/// What a minigame [registered](Minigame::register).
struct Entry {
    info: MinigameInfo,
    thumbnail: fn(&SettingValues) -> &'static str,
}

/// A slot for each minigame, in the order of [`Minigame`]'s variants.
static REGISTRY: [OnceLock<Entry>; Minigame::ALL.len()] =
    [const { OnceLock::new() }; Minigame::ALL.len()];

/// Gives [`InputMarker<I>`] to any [`Controlled`] entity that also has `M`, so Lightyear buffers
/// this peer's input for it.
///
/// `Controlled` is used on entities across the app (lobby players, paddles, cars, gunners), so
/// each minigame adds `mark_controlled::<ItsMarker, ItsInput>` as an observer to react only to its
/// own.
pub fn mark_controlled<M: Component, I: Default + Send + Sync + 'static>(
    trigger: On<Add<Controlled>>,
    entities: Query<(), With<M>>,
    mut commands: Commands,
) {
    if entities.contains(trigger.entity) {
        commands
            .entity(trigger.entity)
            .insert(InputMarker::<I>::default());
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn mark_controlled_inserts_input_marker_only_for_matching_entities() {
        use bevy::prelude::*;
        use lightyear::prelude::Controlled;
        use lightyear::prelude::input::native::InputMarker;

        #[derive(Component)]
        struct Thing;
        #[derive(Component)]
        struct Other;
        #[derive(Default)]
        struct ThingInput;

        let mut world = World::new();
        world.add_observer(super::mark_controlled::<Thing, ThingInput>);

        let thing = world.spawn((Thing, Controlled)).id();
        let other = world.spawn((Other, Controlled)).id();
        assert!(world.get::<InputMarker<ThingInput>>(thing).is_some());
        assert!(world.get::<InputMarker<ThingInput>>(other).is_none());
    }
}
