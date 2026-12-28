//! How loud things are, and how everything that makes a sound plays it.
//!
//! Every sound is spawned with a [`Sound`]: whether it's an effect or music, and how loud the game
//! wants it. The player's [`VolumeSettings`] scale that as the sound starts, and again whenever
//! they change, so turning a volume down also quietens a looping engine or music already playing.
//!
//! `--mute` silences everything for one run through Bevy's [`GlobalVolume`], leaving the saved
//! settings alone.

use std::ops::RangeInclusive;

use bevy::audio::{SpatialScale, Volume};
use bevy::prelude::*;
use rand::RngExt;
use serde::{Deserialize, Serialize};

/// Each volume goes from 0 (off) up to this many steps (full).
pub const VOLUME_STEPS: u8 = 10;

/// What a sound is, which decides which volume it follows besides the master volume.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SoundKind {
    /// Bounces, beeps, engines: anything the game does.
    Effect,
    Music,
}

/// One of the player's volumes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum VolumeControl {
    /// Every sound.
    Master,
    Effects,
    Music,
}

impl VolumeControl {
    pub const ALL: [VolumeControl; 3] = [
        VolumeControl::Master,
        VolumeControl::Effects,
        VolumeControl::Music,
    ];

    /// The name the Sound screen shows.
    pub fn name(self) -> &'static str {
        match self {
            VolumeControl::Master => "Master",
            VolumeControl::Effects => "Effects",
            VolumeControl::Music => "Music",
        }
    }
}

/// How loud this player wants things, each in steps from 0 to [`VOLUME_STEPS`]. Saved between
/// launches; like [`Controls`](crate::controls::Controls), only the main menu loads and saves it.
#[derive(Resource, Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
#[serde(default)]
pub struct VolumeSettings {
    pub master: u8,
    pub effects: u8,
    pub music: u8,
}

impl Default for VolumeSettings {
    fn default() -> Self {
        Self {
            master: VOLUME_STEPS,
            effects: VOLUME_STEPS,
            music: VOLUME_STEPS,
        }
    }
}

impl VolumeSettings {
    pub fn get(self, control: VolumeControl) -> u8 {
        match control {
            VolumeControl::Master => self.master,
            VolumeControl::Effects => self.effects,
            VolumeControl::Music => self.music,
        }
    }

    fn get_mut(&mut self, control: VolumeControl) -> &mut u8 {
        match control {
            VolumeControl::Master => &mut self.master,
            VolumeControl::Effects => &mut self.effects,
            VolumeControl::Music => &mut self.music,
        }
    }

    /// How loud a sound of `kind` plays, as a factor of the volume it was given: the master
    /// volume times its kind's. Each step is squared, so turning down by a step sounds about as
    /// big a change near the top as near the bottom.
    pub fn level(self, kind: SoundKind) -> f32 {
        let kind_volume = match kind {
            SoundKind::Effect => self.effects,
            SoundKind::Music => self.music,
        };
        loudness(self.master) * loudness(kind_volume)
    }

    /// These settings with every volume at most [`VOLUME_STEPS`], for settings read from a file
    /// someone may have edited.
    pub fn sanitized(self) -> Self {
        Self {
            master: self.master.min(VOLUME_STEPS),
            effects: self.effects.min(VOLUME_STEPS),
            music: self.music.min(VOLUME_STEPS),
        }
    }
}

/// The factor `steps` of volume stand for, from 0 to 1.
fn loudness(steps: u8) -> f32 {
    (f32::from(steps.min(VOLUME_STEPS)) / f32::from(VOLUME_STEPS)).powi(2)
}

/// A volume as the Sound screen shows it, e.g. "80%".
pub fn volume_label(steps: u8) -> String {
    format!("{}%", u32::from(steps) * 100 / u32::from(VOLUME_STEPS))
}

/// Command: change one of the player's volumes by `steps`, keeping it from 0 to [`VOLUME_STEPS`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ChangeVolume {
    pub control: VolumeControl,
    pub steps: i32,
}

impl Command for ChangeVolume {
    type Out = ();

    fn apply(self, world: &mut World) {
        let Some(mut settings) = world.get_resource_mut::<VolumeSettings>() else {
            error!("Can't change the volume: there are no volume settings");
            return;
        };
        let volume = settings.get_mut(self.control);
        let before = *volume;
        let after = i32::from(before)
            .saturating_add(self.steps)
            .clamp(0, i32::from(VOLUME_STEPS)) as u8;
        if after == before {
            debug!(
                "{} volume stays at {}",
                self.control.name(),
                volume_label(before)
            );
            return;
        }
        info!(
            "{} volume {} -> {}",
            self.control.name(),
            volume_label(before),
            volume_label(after)
        );
        *volume = after;
    }
}

/// Command: reset every volume back to its default.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ResetVolumeSettings;

impl Command for ResetVolumeSettings {
    type Out = ();

    fn apply(self, world: &mut World) {
        let Some(mut settings) = world.get_resource_mut::<VolumeSettings>() else {
            error!("Can't reset the volume: there are no volume settings");
            return;
        };
        if settings.set_if_neq(VolumeSettings::default()) {
            info!("Volume settings reset to defaults");
        }
    }
}

/// A sound playing (or about to), and how loud the game wants it, before the player's
/// [`VolumeSettings`]. Spawn it with an [`AudioPlayer`] and [`PlaybackSettings`]: the volume set
/// there is replaced.
#[derive(Component, Debug, Clone, Copy, PartialEq)]
#[require(PlaybackSettings)]
pub struct Sound {
    pub kind: SoundKind,
    /// 1 is as loud as the file.
    pub volume: f32,
}

impl Sound {
    pub fn effect(volume: f32) -> Self {
        Self {
            kind: SoundKind::Effect,
            volume,
        }
    }

    pub fn music(volume: f32) -> Self {
        Self {
            kind: SoundKind::Music,
            volume,
        }
    }

    /// Play it at `volume` from now on. For loops that get louder and quieter.
    pub fn set_volume(&mut self, volume: f32) {
        self.volume = volume;
    }
}

/// The speeds [`play_varied_sound`] picks from: up to 3% faster or slower, which raises or lowers
/// the pitch by about half a semitone. Enough that repeats don't sound identical, not enough to
/// sound out of tune.
pub const VARIED_SPEEDS: RangeInclusive<f32> = 0.97..=1.03;

/// Everything needed to play `sound` once as an effect at `volume` (1 is as loud as the file). The
/// entity despawns when it's done, so the sound carries on over a change of phase.
pub fn sound_effect(sound: &Handle<AudioSource>, volume: f32) -> impl Bundle {
    sound_effect_at_speed(sound, volume, 1.0)
}

/// [`sound_effect`], played `speed` times as fast, which also raises its pitch that much.
pub fn sound_effect_at_speed(sound: &Handle<AudioSource>, volume: f32, speed: f32) -> impl Bundle {
    (
        Sound::effect(volume),
        AudioPlayer::new(sound.clone()),
        PlaybackSettings::DESPAWN.with_speed(speed),
    )
}

/// Play `sound` once as an effect: see [`sound_effect`].
pub fn play_sound(commands: &mut Commands, sound: &Handle<AudioSource>, volume: f32) {
    commands.spawn(sound_effect(sound, volume));
}

/// Play `sound` like [`play_sound`], but at a random speed from [`VARIED_SPEEDS`], so its pitch
/// is a little different each time. For sounds heard over and over, like a ball bouncing, that
/// would otherwise sound mechanical. Leave tunes and beeps alone: they should stay in tune.
pub fn play_varied_sound(commands: &mut Commands, sound: &Handle<AudioSource>, volume: f32) {
    let speed = rand::rng().random_range(VARIED_SPEEDS);
    commands.spawn(sound_effect_at_speed(sound, volume, speed));
}

/// Attenuation scale applied to 3D spatial sound emitters, tuned for 25–45 m arenas.
pub const SPATIAL_AUDIO_SCALE: f32 = 1.0 / 6.0;

/// [`sound_effect_at_speed`] placed in 3D space so a camera's [`SpatialListener`] pans and
/// attenuates it by position.
pub fn spatial_sound_effect_at_speed(
    sound: &Handle<AudioSource>,
    volume: f32,
    speed: f32,
    position: Vec3,
) -> impl Bundle {
    (
        Sound::effect(volume),
        AudioPlayer::new(sound.clone()),
        PlaybackSettings::DESPAWN
            .with_speed(speed)
            .with_spatial(true)
            .with_spatial_scale(SpatialScale::new(SPATIAL_AUDIO_SCALE)),
        Transform::from_translation(position),
    )
}

/// Play `sound` once as a 3D spatial effect at `position`.
pub fn play_spatial_sound(
    commands: &mut Commands,
    sound: &Handle<AudioSource>,
    volume: f32,
    position: Vec3,
) {
    commands.spawn(spatial_sound_effect_at_speed(sound, volume, 1.0, position));
}

/// Play `sound` once as a 3D spatial effect at `position` with a slight random pitch variation.
pub fn play_varied_spatial_sound(
    commands: &mut Commands,
    sound: &Handle<AudioSource>,
    volume: f32,
    position: Vec3,
) {
    let speed = rand::rng().random_range(VARIED_SPEEDS);
    commands.spawn(spatial_sound_effect_at_speed(
        sound, volume, speed, position,
    ));
}

/// The music playing. There's at most one: [`PlayMusic`] replaces it, fading out the previous
/// track smoothly via [`FadingOutMusic`].
#[derive(Component, Debug)]
pub struct MusicTrack;

/// A previous [`MusicTrack`] currently fading out during a crossfade or [`StopMusic`].
#[derive(Component, Debug)]
pub struct FadingOutMusic;

/// Smooth volume fade on a music entity, multiplying its volume by [`Self::factor`].
#[derive(Component, Debug, Clone, Copy, PartialEq)]
pub struct MusicFade {
    elapsed: f32,
    duration: f32,
    from: f32,
    to: f32,
    despawn_at_end: bool,
}

impl MusicFade {
    /// Fade in from silent to full over `duration` seconds.
    pub fn fade_in(duration: f32) -> Self {
        Self {
            elapsed: 0.0,
            duration: duration.max(f32::EPSILON),
            from: 0.0,
            to: 1.0,
            despawn_at_end: false,
        }
    }

    /// Fade out from `from` (current factor) to silent over `duration` seconds, then despawn.
    pub fn fade_out_from(from: f32, duration: f32) -> Self {
        Self {
            elapsed: 0.0,
            duration: duration.max(f32::EPSILON),
            from: from.clamp(0.0, 1.0),
            to: 0.0,
            despawn_at_end: true,
        }
    }

    /// Current volume multiplier in `0.0..=1.0`.
    pub fn factor(&self) -> f32 {
        let t = (self.elapsed / self.duration).clamp(0.0, 1.0);
        // Smoothstep curve for natural perceptual crossfades.
        let smooth = t * t * (3.0 - 2.0 * t);
        self.from.lerp(self.to, smooth)
    }

    /// Whether the fade has reached its target.
    pub fn is_done(&self) -> bool {
        self.elapsed >= self.duration
    }
}

/// Smooth temporary volume multiplier for background music (e.g. dimmed while the `Esc` menu is
/// open or during a minigame countdown).
#[derive(Resource, Debug, Clone, Copy, PartialEq)]
pub struct MusicDuck {
    /// Desired multiplier in `0.0..=1.0`.
    pub target: f32,
    /// Current smoothed multiplier in `0.0..=1.0`.
    pub current: f32,
}

impl Default for MusicDuck {
    fn default() -> Self {
        Self {
            target: 1.0,
            current: 1.0,
        }
    }
}

/// How loud music plays, before the player's volumes.
const MUSIC_VOLUME: f32 = 0.5;
/// Crossfade duration when switching background music tracks, in seconds.
pub const MUSIC_CROSSFADE_SECS: f32 = 0.45;
/// Fade-out duration when stopping background music, in seconds.
pub const MUSIC_STOP_FADE_SECS: f32 = 0.30;
/// Exponential smoothing speed for [`MusicDuck::current`].
const MUSIC_DUCK_RATE: f32 = 8.0;

/// Transition all active [`MusicTrack`] entities into [`FadingOutMusic`] over `duration` seconds.
fn fade_out_active_tracks(world: &mut World, duration: f32) -> usize {
    let tracks: Vec<(Entity, f32)> = world
        .query_filtered::<(Entity, Option<&MusicFade>), With<MusicTrack>>()
        .iter(world)
        .map(|(entity, fade)| (entity, fade.map_or(1.0, MusicFade::factor)))
        .collect();
    let count = tracks.len();
    for (track, factor) in tracks {
        world
            .entity_mut(track)
            .remove::<MusicTrack>()
            .insert((FadingOutMusic, MusicFade::fade_out_from(factor, duration)));
    }
    count
}

/// Command: crossfade `.0` in as looping music, fading out any music already playing. Music isn't
/// tied to a screen or phase: it plays until [`StopMusic`] or the next [`PlayMusic`].
#[derive(Debug, Clone)]
pub struct PlayMusic(pub Handle<AudioSource>);

impl Command for PlayMusic {
    type Out = ();

    fn apply(self, world: &mut World) {
        let had_previous = fade_out_active_tracks(world, MUSIC_CROSSFADE_SECS) > 0;
        match self.0.path() {
            Some(path) => info!("Playing music: {path}"),
            None => info!("Playing music"),
        }
        let mut entity = world.spawn((
            MusicTrack,
            Sound::music(MUSIC_VOLUME),
            AudioPlayer::new(self.0),
            PlaybackSettings::LOOP,
        ));
        if had_previous {
            entity.insert(MusicFade::fade_in(MUSIC_CROSSFADE_SECS));
        }
    }
}

/// Command: smoothly fade out and stop the music, if any is playing.
#[derive(Debug, Clone, Copy)]
pub struct StopMusic;

impl Command for StopMusic {
    type Out = ();

    fn apply(self, world: &mut World) {
        if fade_out_active_tracks(world, MUSIC_STOP_FADE_SECS) > 0 {
            debug!("Stopping the music");
        }
    }
}

/// Keeps every [`Sound`] as loud as the player's [`VolumeSettings`] say, and smoothly crossfades
/// and ducks background music.
pub struct SoundPlugin;

impl Plugin for SoundPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<VolumeSettings>();
        app.init_resource::<MusicDuck>();
        app.add_observer(set_starting_volume);
        app.add_systems(
            Update,
            (advance_music_fades_and_duck, follow_volume_settings).chain(),
        );
    }
}

/// A new sound starts at its own volume scaled by the settings (and any initial music fade/duck).
/// Bevy also scales it by the [`GlobalVolume`] as it starts.
fn set_starting_volume(
    trigger: On<Add<Sound>>,
    settings: Res<VolumeSettings>,
    duck: Option<Res<MusicDuck>>,
    mut sounds: Query<(&Sound, Option<&MusicFade>, &mut PlaybackSettings)>,
) {
    if let Ok((sound, fade, mut playback)) = sounds.get_mut(trigger.entity) {
        let extra = if sound.kind == SoundKind::Music {
            let fade_factor = fade.map_or(1.0, MusicFade::factor);
            let duck_factor = duck.map_or(1.0, |d| d.current);
            fade_factor * duck_factor
        } else {
            1.0
        };
        playback.volume = Volume::Linear(sound.volume * settings.level(sound.kind) * extra);
    }
}

/// Advance active [`MusicFade`]s (despawning finished [`FadingOutMusic`] entities) and smoothly
/// approach [`MusicDuck::target`].
fn advance_music_fades_and_duck(
    time: Option<Res<Time<Real>>>,
    mut duck: ResMut<MusicDuck>,
    mut fades: Query<(Entity, &mut MusicFade)>,
    mut commands: Commands,
) {
    let dt = time.map_or(0.0, |t| t.delta_secs());
    if dt <= 0.0 {
        return;
    }
    let target = duck.target.clamp(0.0, 1.0);
    if (duck.current - target).abs() > 1e-4 {
        let alpha = 1.0 - (-MUSIC_DUCK_RATE * dt).exp();
        duck.current = duck.current.lerp(target, alpha);
        if (duck.current - target).abs() <= 1e-4 {
            duck.current = target;
        }
    }
    for (entity, mut fade) in &mut fades {
        fade.elapsed += dt;
        if fade.is_done() {
            if fade.despawn_at_end {
                commands.entity(entity).despawn();
            } else {
                commands.entity(entity).remove::<MusicFade>();
            }
        }
    }
}

type PlayingSounds<'w, 's> = Query<
    'w,
    's,
    (
        Ref<'static, Sound>,
        Option<Ref<'static, MusicFade>>,
        &'static mut AudioSink,
    ),
>;

/// When the settings change, or a sound's own volume / music fade / duck changes, update what's
/// already playing. Bevy only applies [`GlobalVolume`] as a sound starts, so it's applied here too.
fn follow_volume_settings(
    settings: Res<VolumeSettings>,
    duck: Res<MusicDuck>,
    global: Option<Res<GlobalVolume>>,
    mut playing: PlayingSounds,
    mut spatial_playing: Query<(Ref<Sound>, &mut SpatialAudioSink)>,
) {
    let global = global.map_or(1.0, |global| global.volume.to_linear());
    for (sound, fade, mut sink) in &mut playing {
        let fade_changed = fade.as_ref().is_some_and(DetectChanges::is_changed);
        let music_changed = sound.kind == SoundKind::Music && (duck.is_changed() || fade_changed);
        if !settings.is_changed() && !sound.is_changed() && !music_changed {
            continue;
        }
        let extra = if sound.kind == SoundKind::Music {
            fade.as_deref().map_or(1.0, MusicFade::factor) * duck.current
        } else {
            1.0
        };
        sink.set_volume(Volume::Linear(
            sound.volume * settings.level(sound.kind) * global * extra,
        ));
    }
    for (sound, mut sink) in &mut spatial_playing {
        if !settings.is_changed() && !sound.is_changed() {
            continue;
        }
        sink.set_volume(Volume::Linear(
            sound.volume * settings.level(sound.kind) * global,
        ));
    }
}

#[cfg(test)]
mod tests {
    use bevy::prelude::*;

    use super::{
        ChangeVolume, MusicTrack, PlayMusic, ResetVolumeSettings, Sound, SoundKind, SoundPlugin,
        StopMusic, VARIED_SPEEDS, VOLUME_STEPS, VolumeControl, VolumeSettings, play_varied_sound,
        sound_effect, volume_label,
    };

    #[test]
    fn full_volume_plays_sounds_as_given_and_zero_silences_them() {
        let full = VolumeSettings::default();
        assert_eq!(full.level(SoundKind::Effect), 1.0);
        assert_eq!(full.level(SoundKind::Music), 1.0);
        let no_music = VolumeSettings { music: 0, ..full };
        assert_eq!(no_music.level(SoundKind::Music), 0.0);
        assert_eq!(no_music.level(SoundKind::Effect), 1.0);
        let no_master = VolumeSettings { master: 0, ..full };
        assert_eq!(no_master.level(SoundKind::Effect), 0.0);
    }

    #[test]
    fn master_and_kind_volumes_multiply_and_lower_steps_are_quieter() {
        let half = VolumeSettings {
            master: VOLUME_STEPS / 2,
            effects: VOLUME_STEPS / 2,
            music: VOLUME_STEPS,
        };
        assert_eq!(half.level(SoundKind::Music), 0.25);
        assert_eq!(half.level(SoundKind::Effect), 0.0625);
        let levels: Vec<f32> = (0..=VOLUME_STEPS)
            .map(|effects| VolumeSettings { effects, ..half }.level(SoundKind::Effect))
            .collect();
        assert!(
            levels.windows(2).all(|pair| pair[0] < pair[1]),
            "{levels:?}"
        );
    }

    #[test]
    fn edited_settings_are_made_safe() {
        let edited = VolumeSettings {
            master: 200,
            effects: 3,
            music: VOLUME_STEPS + 1,
        };
        assert_eq!(
            edited.sanitized(),
            VolumeSettings {
                master: VOLUME_STEPS,
                effects: 3,
                music: VOLUME_STEPS,
            }
        );
    }

    #[test]
    fn settings_missing_from_the_file_get_their_defaults() {
        let settings: VolumeSettings = toml::from_str("music = 4").unwrap();
        assert_eq!(
            settings,
            VolumeSettings {
                music: 4,
                ..VolumeSettings::default()
            }
        );
    }

    #[test]
    fn volumes_show_as_percentages() {
        assert_eq!(volume_label(0), "0%");
        assert_eq!(volume_label(VOLUME_STEPS / 2), "50%");
        assert_eq!(volume_label(VOLUME_STEPS), "100%");
    }

    #[test]
    fn the_volume_changes_within_its_limits() {
        let mut world = World::new();
        world.insert_resource(VolumeSettings::default());
        let mut change = |control, steps| {
            world.commands().queue(ChangeVolume { control, steps });
            world.flush();
            *world.resource::<VolumeSettings>()
        };
        assert_eq!(change(VolumeControl::Effects, -3).effects, VOLUME_STEPS - 3);
        assert_eq!(change(VolumeControl::Effects, 1).effects, VOLUME_STEPS - 2);
        assert_eq!(change(VolumeControl::Music, -100).music, 0);
        assert_eq!(change(VolumeControl::Master, 100).master, VOLUME_STEPS);
        assert_eq!(change(VolumeControl::Master, 0).effects, VOLUME_STEPS - 2);
    }

    #[test]
    fn reset_volume_settings_restores_defaults() {
        let mut world = World::new();
        world.insert_resource(VolumeSettings {
            master: 3,
            effects: 0,
            music: 5,
        });
        world.commands().queue(ResetVolumeSettings);
        world.flush();
        assert_eq!(
            *world.resource::<VolumeSettings>(),
            VolumeSettings::default()
        );
    }

    fn app(settings: VolumeSettings) -> App {
        let mut app = App::new();
        app.add_plugins(SoundPlugin);
        app.insert_resource(settings);
        app
    }

    fn starting_volume(app: &mut App, entity: Entity) -> f32 {
        app.world()
            .get::<PlaybackSettings>(entity)
            .unwrap()
            .volume
            .to_linear()
    }

    #[test]
    fn a_sound_starts_at_its_volume_scaled_by_the_settings() {
        let mut app = app(VolumeSettings {
            master: VOLUME_STEPS,
            effects: VOLUME_STEPS / 2,
            music: 0,
        });
        let effect = app
            .world_mut()
            .spawn(sound_effect(&Handle::default(), 0.8))
            .id();
        assert!((starting_volume(&mut app, effect) - 0.2).abs() < 1e-6);
        let music = app
            .world_mut()
            .spawn((
                Sound::music(0.5),
                AudioPlayer::new(Handle::default()),
                PlaybackSettings::LOOP,
            ))
            .id();
        assert_eq!(starting_volume(&mut app, music), 0.0);
    }

    #[test]
    fn varied_sounds_play_at_a_different_speed_each_time_within_the_range() {
        let mut app = app(VolumeSettings::default());
        for _ in 0..50 {
            let mut commands = app.world_mut().commands();
            play_varied_sound(&mut commands, &Handle::default(), 1.0);
        }
        app.world_mut().flush();
        let speeds: Vec<f32> = app
            .world_mut()
            .query::<&PlaybackSettings>()
            .iter(app.world())
            .map(|playback| playback.speed)
            .collect();
        assert_eq!(speeds.len(), 50);
        assert!(speeds.iter().all(|speed| VARIED_SPEEDS.contains(speed)));
        // 50 random speeds bunched up in less than a sixth of the range would mean they aren't
        // random: that's about as likely as a 1 in 10^30 event.
        let spread = speeds.iter().copied().fold(f32::MIN, f32::max)
            - speeds.iter().copied().fold(f32::MAX, f32::min);
        assert!(spread > 0.01, "{speeds:?}");
    }

    #[test]
    fn new_music_replaces_the_old_and_stop_ends_it() {
        let mut app = app(VolumeSettings::default());
        let tracks = |app: &mut App| {
            app.world_mut()
                .query_filtered::<(), With<MusicTrack>>()
                .iter(app.world())
                .count()
        };
        app.world_mut()
            .commands()
            .queue(PlayMusic(Handle::default()));
        app.world_mut().flush();
        app.world_mut()
            .commands()
            .queue(PlayMusic(Handle::default()));
        app.world_mut().flush();
        assert_eq!(tracks(&mut app), 1);
        app.world_mut().commands().queue(StopMusic);
        app.world_mut().flush();
        assert_eq!(tracks(&mut app), 0);
    }

    #[test]
    fn spatial_sound_effect_sets_spatial_playback_and_position() {
        let mut world = World::new();
        let pos = Vec3::new(3.0, 1.0, -5.0);
        let entity = world
            .spawn(super::spatial_sound_effect_at_speed(
                &Handle::default(),
                0.5,
                1.1,
                pos,
            ))
            .id();
        let playback = world.get::<PlaybackSettings>(entity).unwrap();
        assert!(playback.spatial);
        let scale = playback.spatial_scale.expect("spatial scale is set");
        assert!((scale.0.x - super::SPATIAL_AUDIO_SCALE).abs() < 1e-6);
        assert!((playback.speed - 1.1).abs() < 1e-6);
        assert_eq!(world.get::<Transform>(entity).unwrap().translation, pos);
        assert_eq!(*world.get::<Sound>(entity).unwrap(), Sound::effect(0.5));
    }

    #[test]
    fn play_music_crossfades_and_despawns_old_track_when_finished() {
        use std::time::Duration;

        use super::{FadingOutMusic, MUSIC_CROSSFADE_SECS, MusicDuck, MusicFade};

        let mut app = app(VolumeSettings::default());
        app.init_resource::<Time<Real>>();

        app.world_mut()
            .commands()
            .queue(PlayMusic(Handle::default()));
        app.world_mut().flush();
        // First track starts immediately without a fade-in.
        assert_eq!(
            app.world_mut()
                .query_filtered::<(), With<MusicTrack>>()
                .iter(app.world())
                .count(),
            1
        );

        // Switching tracks marks the previous track as FadingOutMusic and fades the new one in.
        app.world_mut()
            .commands()
            .queue(PlayMusic(Handle::default()));
        app.world_mut().flush();
        assert_eq!(
            app.world_mut()
                .query_filtered::<(), With<MusicTrack>>()
                .iter(app.world())
                .count(),
            1
        );
        assert_eq!(
            app.world_mut()
                .query_filtered::<(), With<FadingOutMusic>>()
                .iter(app.world())
                .count(),
            1
        );
        assert_eq!(
            app.world_mut()
                .query_filtered::<(), (With<MusicTrack>, With<MusicFade>)>()
                .iter(app.world())
                .count(),
            1
        );

        // Advance time past the crossfade: old track despawns, new track clears its MusicFade.
        app.world_mut()
            .resource_mut::<Time<Real>>()
            .advance_by(Duration::from_secs_f32(MUSIC_CROSSFADE_SECS + 0.05));
        app.update();
        assert_eq!(
            app.world_mut()
                .query_filtered::<(), With<FadingOutMusic>>()
                .iter(app.world())
                .count(),
            0
        );
        assert_eq!(
            app.world_mut()
                .query_filtered::<(), (With<MusicTrack>, With<MusicFade>)>()
                .iter(app.world())
                .count(),
            0
        );

        // Ducking smoothly moves current toward target.
        app.world_mut().resource_mut::<MusicDuck>().target = 0.4;
        app.world_mut()
            .resource_mut::<Time<Real>>()
            .advance_by(Duration::from_secs_f32(0.15));
        app.update();
        let duck = *app.world().resource::<MusicDuck>();
        assert!(duck.current < 0.9 && duck.current > 0.4, "{duck:?}");
    }
}
