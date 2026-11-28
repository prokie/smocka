//! Local-only visuals for Sumo: the temple-pit backdrop, floating dohyō platform with a pulsing
//! shrink halo, custom armored Sumo rammer rigs (tinted hull + untinted steel plow trim), Ram Dash
//! twin exhaust jets, plow glow and charge bars, name labels, bump impact sparks, clay slide dust,
//! a `"RING SHRINKING!"` banner, a multi-round HUD, and a spinning fall-off effect on ring-outs.

use bevy::prelude::*;
use lightyear::prelude::DisableReplicateHierarchy;

use super::PHASE;
use super::bumps::SumoCarsBumped;
use super::car::{SumoCar, SumoCarDashed, SumoCarEliminated, SumoCarState};
use super::config::{CAR_LENGTH, CAR_WIDTH, DASH_SPEED, INITIAL_RADIUS, MAX_SPEED};
use super::round::SumoPlatform;
use super::sounds::SumoSoundsPlugin;
use crate::camera::gameplay_camera_2d;
use crate::config::display::{ART_SCALE, VIEW_HEIGHT, VIEW_WIDTH};
use crate::config::network::TICK_RATE;
use crate::minigames::smoothing::{PreviousTick, Smoothed, remember_previous_tick, smoothed};
use crate::players::player_color;

const BACKDROP_IMAGE: &str = "minigames/sumo/backdrop.png";
const PLATFORM_IMAGE: &str = "minigames/sumo/platform.png";
const DANGER_RING_IMAGE: &str = "minigames/sumo/danger_ring.png";
const RAMMER_IMAGE: &str = "minigames/sumo/rammer.png";
const RAMMER_TRIM_IMAGE: &str = "minigames/sumo/rammer_trim.png";
const DASH_BURST_IMAGE: &str = "minigames/sumo/dash_burst.png";
const PLOW_GLOW_IMAGE: &str = "minigames/sumo/plow_glow.png";
const SPARK_IMAGE: &str = "minigames/sumo/spark.png";
const DUST_IMAGE: &str = "minigames/sumo/dust.png";

const BACKDROP_Z: f32 = 0.0;
const FALLING_CAR_Z: f32 = 0.4;
const PLATFORM_SHADOW_Z: f32 = 0.8;
const DANGER_RING_Z: f32 = 0.9;
const PLATFORM_Z: f32 = 1.0;
const DUST_Z: f32 = 1.5;
const CAR_Z: f32 = 2.0;
const DASH_BURST_OFFSET: Vec3 = Vec3::new(-CAR_LENGTH / 2.0 - 4.8, 0.0, -0.05);
const DASH_BURST_SIZE: Vec2 = Vec2::new(12.0, 10.0);
const RAMMER_TRIM_OFFSET_Z: f32 = 0.05;
const PLOW_GLOW_OFFSET_Z: f32 = 0.1;
const SPARK_Z: f32 = 2.6;
const LABEL_Z: f32 = 3.0;

/// Ratio between `danger_ring.png` and `platform.png` canvas sizes (see `tools/make_art.py`).
const DANGER_RING_RATIO: f32 = (INITIAL_RADIUS + 14.0) / INITIAL_RADIUS;
const PLATFORM_SHADOW_OFFSET: Vec2 = Vec2::new(0.0, -5.5);
const PLATFORM_SHADOW_COLOR: Color = Color::srgba(0.02, 0.02, 0.05, 0.55);
const DANGER_RING_PULSE_SPEED: f32 = 7.0;

/// A car moved further than this in one tick was teleported back to its spawn for the next round.
const CAR_RESET_STEP: f32 = 2.0 * DASH_SPEED / TICK_RATE as f32;

const NAME_FONT_SIZE: f32 = 9.0;
const NAME_OFFSET_Y: f32 = 16.5;
const CHARGE_BAR_OFFSET_Y: f32 = 10.5;
const CHARGE_BAR_WIDTH: f32 = 13.0;
const CHARGE_BAR_HEIGHT: f32 = 2.0;
const CHARGE_BAR_BACK_COLOR: Color = Color::srgba(0.08, 0.09, 0.14, 0.82);
const CHARGE_BAR_READY_COLOR: Color = Color::srgb(1.0, 0.86, 0.32);
const CHARGE_BAR_CHARGING_COLOR: Color = Color::srgb(0.62, 0.66, 0.76);
const CHARGE_BAR_ACTIVE_COLOR: Color = Color::srgb(1.0, 0.52, 0.2);

const DASH_FLICKER: f32 = 0.22;
const DASH_FLICKER_HZ: f32 = 14.0;

const SHRINK_BANNER_SECONDS: f32 = 2.5;
const SHRINK_BANNER_FONT_SIZE: f32 = 32.0;
const SHRINK_BANNER_TOP_MARGIN: f32 = 20.0;
const SHRINK_BANNER_COLOR: Color = Color::srgba(1.0, 0.45, 0.25, 0.95);
const ROUND_NOTE_FONT_SIZE: f32 = 34.0;
const ROUND_NOTE_TOP_MARGIN: f32 = 58.0;
const ROUND_NOTE_COLOR: Color = Color::srgba(1.0, 0.88, 0.35, 0.98);
const HUD_MARGIN: f32 = 16.0;
const ROUND_HUD_FONT_SIZE: f32 = 22.0;
const SCORE_HUD_FONT_SIZE: f32 = 16.0;
const FALL_DURATION: f32 = 0.65;
const FALL_SPIN_SPEED: f32 = 10.0;

const SPARK_MIN_IMPACT: f32 = 24.0;
const SPARK_BASE_SIZE: f32 = 12.0;
const SPARK_DURATION: f32 = 0.22;

const DUST_MIN_SLIDE: f32 = 42.0;
const DUST_COOLDOWN_SECS: f32 = 0.06;
const DUST_BASE_SIZE: f32 = 7.5;
const DUST_DURATION: f32 = 0.32;

#[derive(Component)]
struct PlatformSprite;

#[derive(Component)]
struct PlatformShadowSprite;

#[derive(Component)]
struct DangerRingSprite;

#[derive(Component)]
struct DashBurstSprite;

#[derive(Component)]
struct PlowGlowSprite;

#[derive(Component)]
struct CarOverlay {
    car: Entity,
    charge_fill: Entity,
}

#[derive(Component)]
struct DashChargeFill;

#[derive(Component)]
struct DustCooldown(Timer);

#[derive(Component)]
struct ShrinkBanner {
    announced: bool,
    timer: Timer,
}

#[derive(Component)]
struct RoundBanner;

#[derive(Component)]
struct RoundHud;

#[derive(Component)]
struct ScoresHud;

#[derive(Component)]
struct FallingCar {
    timer: Timer,
    base_color: Color,
    spin: f32,
    trim: Entity,
}

#[derive(Component)]
struct FallingCarTrim;

#[derive(Component)]
struct BumpSpark {
    timer: Timer,
    peak_scale: f32,
    spin: f32,
}

#[derive(Component)]
struct DustPuff {
    timer: Timer,
    velocity: Vec2,
}

/// Local-only sprites, HUD and sounds for Sumo.
pub struct SumoVisualsPlugin;

impl Plugin for SumoVisualsPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(SumoSoundsPlugin);
        app.add_systems(
            OnEnter(PHASE),
            (
                spawn_camera,
                spawn_arena,
                spawn_shrink_banner,
                spawn_round_hud,
            ),
        );
        app.add_observer(add_car_sprite);
        app.add_observer(spawn_falling_car);
        app.add_observer(spawn_bump_spark);
        app.add_observer(spawn_dash_dust);
        app.add_systems(
            FixedFirst,
            remember_previous_tick::<SumoCarState>.run_if(in_state(PHASE)),
        );
        app.add_systems(
            Update,
            (
                sync_platform_visuals,
                update_dash_effects,
                update_shrink_banner,
                update_round_hud,
                animate_falling_cars,
                animate_bump_sparks,
                spawn_slide_dust,
                animate_dust_puffs,
            )
                .run_if(in_state(PHASE)),
        );
        app.add_systems(
            PostUpdate,
            (sync_car_transform, sync_car_overlays)
                .chain()
                .before(TransformSystems::Propagate)
                .run_if(in_state(PHASE)),
        );
    }
}

fn spawn_camera(mut commands: Commands) {
    debug!("Spawning the Sumo camera");
    commands.spawn(gameplay_camera_2d(PHASE, VIEW_WIDTH, VIEW_HEIGHT));
}

fn spawn_arena(assets: Res<AssetServer>, mut commands: Commands) {
    let platform_image = assets.load(PLATFORM_IMAGE);
    commands.spawn((
        DespawnOnExit(PHASE),
        Sprite {
            custom_size: Some(Vec2::new(VIEW_WIDTH, VIEW_HEIGHT)),
            ..Sprite::from_image(assets.load(BACKDROP_IMAGE))
        },
        Transform::from_xyz(0.0, 0.0, BACKDROP_Z),
    ));
    commands.spawn((
        PlatformShadowSprite,
        DespawnOnExit(PHASE),
        Sprite {
            color: PLATFORM_SHADOW_COLOR,
            custom_size: Some(Vec2::splat(2.0 * INITIAL_RADIUS)),
            ..Sprite::from_image(platform_image.clone())
        },
        Transform::from_xyz(
            PLATFORM_SHADOW_OFFSET.x,
            PLATFORM_SHADOW_OFFSET.y,
            PLATFORM_SHADOW_Z,
        ),
    ));
    commands.spawn((
        DangerRingSprite,
        DespawnOnExit(PHASE),
        Visibility::Hidden,
        Sprite {
            custom_size: Some(Vec2::splat(2.0 * INITIAL_RADIUS * DANGER_RING_RATIO)),
            ..Sprite::from_image(assets.load(DANGER_RING_IMAGE))
        },
        Transform::from_xyz(0.0, 0.0, DANGER_RING_Z),
    ));
    commands.spawn((
        PlatformSprite,
        DespawnOnExit(PHASE),
        Sprite {
            custom_size: Some(Vec2::splat(2.0 * INITIAL_RADIUS)),
            ..Sprite::from_image(platform_image)
        },
        Transform::from_xyz(0.0, 0.0, PLATFORM_Z),
    ));
}

fn spawn_shrink_banner(mut commands: Commands) {
    commands.spawn((
        ShrinkBanner {
            announced: false,
            timer: Timer::from_seconds(SHRINK_BANNER_SECONDS, TimerMode::Once),
        },
        DespawnOnExit(PHASE),
        Visibility::Hidden,
        Text::new("RING SHRINKING!"),
        TextFont {
            font_size: FontSize::Px(SHRINK_BANNER_FONT_SIZE),
            ..default()
        },
        TextColor(SHRINK_BANNER_COLOR),
        Node {
            position_type: PositionType::Absolute,
            top: px(SHRINK_BANNER_TOP_MARGIN),
            width: percent(100.0),
            justify_content: JustifyContent::Center,
            ..default()
        },
        TextLayout::justify(Justify::Center),
    ));
}

fn spawn_round_hud(mut commands: Commands) {
    commands
        .spawn((
            DespawnOnExit(PHASE),
            Node {
                position_type: PositionType::Absolute,
                top: px(HUD_MARGIN),
                left: px(HUD_MARGIN),
                flex_direction: FlexDirection::Column,
                row_gap: px(4.0),
                ..default()
            },
        ))
        .with_children(|column| {
            column.spawn((
                RoundHud,
                Text::new(""),
                TextFont {
                    font_size: FontSize::Px(ROUND_HUD_FONT_SIZE),
                    ..default()
                },
                TextColor(Color::WHITE),
            ));
            column.spawn((
                ScoresHud,
                Text::new(""),
                TextFont {
                    font_size: FontSize::Px(SCORE_HUD_FONT_SIZE),
                    ..default()
                },
                TextColor(Color::srgba(0.9, 0.9, 0.95, 0.85)),
            ));
        });

    commands.spawn((
        RoundBanner,
        DespawnOnExit(PHASE),
        Visibility::Hidden,
        Text::new(""),
        TextFont {
            font_size: FontSize::Px(ROUND_NOTE_FONT_SIZE),
            ..default()
        },
        TextColor(ROUND_NOTE_COLOR),
        Node {
            position_type: PositionType::Absolute,
            top: px(ROUND_NOTE_TOP_MARGIN),
            width: percent(100.0),
            justify_content: JustifyContent::Center,
            ..default()
        },
        TextLayout::justify(Justify::Center),
    ));
}

fn add_car_sprite(
    trigger: On<Add<SumoCar>>,
    cars: Query<(&SumoCar, &SumoCarState)>,
    assets: Res<AssetServer>,
    mut commands: Commands,
) {
    let Ok((car, state)) = cars.get(trigger.entity) else {
        return;
    };
    let color = player_color(car.color);
    let rammer_size = Vec2::new(CAR_LENGTH, CAR_WIDTH);
    let mut dust_timer = Timer::from_seconds(DUST_COOLDOWN_SECS, TimerMode::Once);
    dust_timer.set_elapsed(dust_timer.duration());

    commands
        .entity(trigger.entity)
        .insert((
            Sprite {
                color,
                custom_size: Some(rammer_size),
                ..Sprite::from_image(assets.load(RAMMER_IMAGE))
            },
            Transform::from_xyz(state.position.x, state.position.y, CAR_Z)
                .with_rotation(Quat::from_rotation_z(state.heading)),
            DustCooldown(dust_timer),
        ))
        .with_children(|parent| {
            parent.spawn((
                DisableReplicateHierarchy,
                Sprite {
                    custom_size: Some(rammer_size),
                    ..Sprite::from_image(assets.load(RAMMER_TRIM_IMAGE))
                },
                Transform::from_xyz(0.0, 0.0, RAMMER_TRIM_OFFSET_Z),
            ));
            parent.spawn((
                DashBurstSprite,
                DisableReplicateHierarchy,
                Visibility::Hidden,
                Sprite {
                    custom_size: Some(DASH_BURST_SIZE),
                    ..Sprite::from_image(assets.load(DASH_BURST_IMAGE))
                },
                Transform::from_translation(DASH_BURST_OFFSET),
            ));
            parent.spawn((
                PlowGlowSprite,
                DisableReplicateHierarchy,
                Visibility::Hidden,
                Sprite {
                    custom_size: Some(rammer_size),
                    ..Sprite::from_image(assets.load(PLOW_GLOW_IMAGE))
                },
                Transform::from_xyz(0.0, 0.0, PLOW_GLOW_OFFSET_Z),
            ));
        });

    let charge_fill = commands
        .spawn((
            DashChargeFill,
            Sprite::from_color(
                CHARGE_BAR_READY_COLOR,
                Vec2::new(CHARGE_BAR_WIDTH, CHARGE_BAR_HEIGHT),
            ),
            Transform::from_xyz(0.0, CHARGE_BAR_OFFSET_Y, 0.05),
        ))
        .id();

    commands
        .spawn((
            CarOverlay {
                car: trigger.entity,
                charge_fill,
            },
            DespawnOnExit(PHASE),
            Transform::from_xyz(state.position.x, state.position.y, LABEL_Z),
            Visibility::Inherited,
        ))
        .add_child(charge_fill)
        .with_children(|overlay| {
            overlay.spawn((
                Sprite::from_color(
                    CHARGE_BAR_BACK_COLOR,
                    Vec2::new(CHARGE_BAR_WIDTH + 1.4, CHARGE_BAR_HEIGHT + 1.2),
                ),
                Transform::from_xyz(0.0, CHARGE_BAR_OFFSET_Y, 0.0),
            ));
            overlay.spawn((
                Text2d::new(car.name.clone()),
                TextFont {
                    font_size: FontSize::Px(NAME_FONT_SIZE * ART_SCALE),
                    ..default()
                },
                TextLayout::justify(Justify::Center),
                TextColor(color),
                Transform::from_xyz(0.0, NAME_OFFSET_Y, 0.1)
                    .with_scale(Vec3::splat(1.0 / ART_SCALE)),
            ));
        });
}

fn shown_car_state(
    state: SumoCarState,
    previous: Option<&PreviousTick<SumoCarState>>,
    overstep: f32,
) -> SumoCarState {
    let previous = previous
        .filter(|PreviousTick(prev)| prev.position.distance(state.position) <= CAR_RESET_STEP);
    smoothed(&state, previous, overstep)
}

fn sync_car_transform(
    time: Res<Time<Fixed>>,
    mut cars: Query<Smoothed<SumoCarState>, With<SumoCar>>,
) {
    for (state, previous, mut transform) in &mut cars {
        let shown = shown_car_state(*state, previous, time.overstep_fraction());
        transform.translation.x = shown.position.x;
        transform.translation.y = shown.position.y;
        transform.rotation = Quat::from_rotation_z(shown.heading);
    }
}

type OverlayParts = (Entity, &'static CarOverlay, &'static mut Transform);
type ChargeFillParts = (&'static mut Sprite, &'static mut Transform);
type ChargeFillFilter = (With<DashChargeFill>, Without<SumoCar>, Without<CarOverlay>);

fn sync_car_overlays(
    cars: Query<(&Transform, &SumoCarState), With<SumoCar>>,
    mut overlays: Query<OverlayParts, (Without<SumoCar>, Without<DashChargeFill>)>,
    mut fills: Query<ChargeFillParts, ChargeFillFilter>,
    mut commands: Commands,
) {
    for (entity, overlay, mut transform) in &mut overlays {
        let Ok((car_transform, state)) = cars.get(overlay.car) else {
            commands.entity(entity).despawn();
            continue;
        };
        transform.translation.x = car_transform.translation.x;
        transform.translation.y = car_transform.translation.y;

        if let Ok((mut fill_sprite, mut fill_transform)) = fills.get_mut(overlay.charge_fill) {
            let fraction = if state.is_dashing() {
                1.0
            } else {
                state.dash_charge()
            };
            let fill_width = (CHARGE_BAR_WIDTH * fraction).max(0.0);
            fill_sprite.custom_size = Some(Vec2::new(fill_width, CHARGE_BAR_HEIGHT));
            fill_sprite.color = if state.is_dashing() {
                CHARGE_BAR_ACTIVE_COLOR
            } else if state.dash_cooldown <= 0.0 {
                CHARGE_BAR_READY_COLOR
            } else {
                CHARGE_BAR_CHARGING_COLOR
            };
            fill_transform.translation.x = -0.5 * (CHARGE_BAR_WIDTH - fill_width);
        }
    }
}

type DashBurstParts = (
    &'static ChildOf,
    &'static mut Visibility,
    &'static mut Transform,
);
type PlowGlowParts = (&'static ChildOf, &'static mut Visibility);

fn update_dash_effects(
    time: Res<Time>,
    cars: Query<&SumoCarState, With<SumoCar>>,
    mut bursts: Query<DashBurstParts, (With<DashBurstSprite>, Without<PlowGlowSprite>)>,
    mut glows: Query<PlowGlowParts, (With<PlowGlowSprite>, Without<DashBurstSprite>)>,
) {
    let flicker =
        1.0 + DASH_FLICKER * (time.elapsed_secs() * DASH_FLICKER_HZ * std::f32::consts::TAU).sin();
    for (parent, mut vis, mut transform) in &mut bursts {
        let dashing = cars
            .get(parent.parent())
            .is_ok_and(|state| state.is_dashing());
        vis.set_if_neq(if dashing {
            Visibility::Inherited
        } else {
            Visibility::Hidden
        });
        transform.scale.x = flicker;
    }
    for (parent, mut vis) in &mut glows {
        let dashing = cars
            .get(parent.parent())
            .is_ok_and(|state| state.is_dashing());
        vis.set_if_neq(if dashing {
            Visibility::Inherited
        } else {
            Visibility::Hidden
        });
    }
}

type PlatformFilter = (
    With<PlatformSprite>,
    Without<PlatformShadowSprite>,
    Without<DangerRingSprite>,
);
type ShadowFilter = (
    With<PlatformShadowSprite>,
    Without<PlatformSprite>,
    Without<DangerRingSprite>,
);
type DangerRingParts = (&'static mut Sprite, &'static mut Visibility);
type DangerRingFilter = (
    With<DangerRingSprite>,
    Without<PlatformSprite>,
    Without<PlatformShadowSprite>,
);

fn sync_platform_visuals(
    time: Res<Time>,
    platform: Option<Single<&SumoPlatform>>,
    mut sprite: Single<&mut Sprite, PlatformFilter>,
    mut shadow: Single<&mut Sprite, ShadowFilter>,
    mut danger_ring: Single<DangerRingParts, DangerRingFilter>,
) {
    let Some(platform) = platform else {
        return;
    };
    let diameter = Vec2::splat(2.0 * platform.radius);
    sprite.custom_size = Some(diameter);
    shadow.custom_size = Some(diameter);

    if platform.shrinking {
        danger_ring.1.set_if_neq(Visibility::Inherited);
        let pulse = 0.5 + 0.5 * (time.elapsed_secs() * DANGER_RING_PULSE_SPEED).sin();
        let ring_scale = DANGER_RING_RATIO + 0.02 * pulse;
        danger_ring.0.custom_size = Some(diameter * ring_scale);
        danger_ring.0.color = Color::srgba(1.0, 1.0, 1.0, 0.45 + 0.5 * pulse);
    } else {
        danger_ring.1.set_if_neq(Visibility::Hidden);
    }
}

type BannerParts = (&'static mut ShrinkBanner, &'static mut Visibility);

fn update_shrink_banner(
    time: Res<Time>,
    platform: Option<Single<&SumoPlatform>>,
    mut banner: Single<BannerParts>,
) {
    let shrinking = platform.is_some_and(|platform| platform.shrinking);
    if !shrinking {
        banner.0.announced = false;
        banner.1.set_if_neq(Visibility::Hidden);
        return;
    }
    if !banner.0.announced {
        banner.0.announced = true;
        banner.0.timer.reset();
        banner.1.set_if_neq(Visibility::Inherited);
    }
    if !banner.0.timer.is_finished() {
        banner.0.timer.tick(time.delta());
        if banner.0.timer.is_finished() {
            banner.1.set_if_neq(Visibility::Hidden);
        }
    }
}

type RoundBannerParts = (&'static mut Text, &'static mut Visibility);
type RoundHudFilter = (With<RoundHud>, Without<ScoresHud>, Without<RoundBanner>);
type ScoresHudFilter = (With<ScoresHud>, Without<RoundHud>, Without<RoundBanner>);
type RoundBannerFilter = (With<RoundBanner>, Without<RoundHud>, Without<ScoresHud>);

fn update_round_hud(
    platform: Option<Single<&SumoPlatform>>,
    mut round_text: Single<&mut Text, RoundHudFilter>,
    mut scores_text: Single<&mut Text, ScoresHudFilter>,
    mut banner: Single<RoundBannerParts, RoundBannerFilter>,
) {
    let Some(platform) = platform else {
        return;
    };
    let round_label = if platform.total_rounds > 1 {
        format!("Round {} / {}", platform.round, platform.total_rounds)
    } else {
        String::new()
    };
    if round_text.0 != round_label {
        round_text.0 = round_label;
    }

    let scores_label = if platform.total_rounds > 1 {
        platform
            .scores
            .iter()
            .map(|entry| format!("{}: {}", entry.name, entry.wins))
            .collect::<Vec<_>>()
            .join("\n")
    } else {
        String::new()
    };
    if scores_text.0 != scores_label {
        scores_text.0 = scores_label;
    }

    match &platform.round_note {
        Some(note) => {
            if banner.0.0 != *note {
                banner.0.0.clone_from(note);
            }
            banner.1.set_if_neq(Visibility::Inherited);
        }
        None => {
            banner.1.set_if_neq(Visibility::Hidden);
        }
    }
}

fn spawn_falling_car(
    trigger: On<SumoCarEliminated>,
    assets: Res<AssetServer>,
    mut commands: Commands,
) {
    let base_color = player_color(trigger.color);
    let rammer_size = Vec2::new(CAR_LENGTH, CAR_WIDTH);
    let spin = if trigger.position.x >= 0.0 {
        -FALL_SPIN_SPEED
    } else {
        FALL_SPIN_SPEED
    };
    let trim = commands
        .spawn((
            FallingCarTrim,
            Sprite {
                custom_size: Some(rammer_size),
                ..Sprite::from_image(assets.load(RAMMER_TRIM_IMAGE))
            },
            Transform::from_xyz(0.0, 0.0, RAMMER_TRIM_OFFSET_Z),
        ))
        .id();
    commands
        .spawn((
            FallingCar {
                timer: Timer::from_seconds(FALL_DURATION, TimerMode::Once),
                base_color,
                spin,
                trim,
            },
            DespawnOnExit(PHASE),
            Sprite {
                color: base_color,
                custom_size: Some(rammer_size),
                ..Sprite::from_image(assets.load(RAMMER_IMAGE))
            },
            Transform::from_xyz(trigger.position.x, trigger.position.y, FALLING_CAR_Z)
                .with_rotation(Quat::from_rotation_z(trigger.heading)),
        ))
        .add_child(trim);
}

type FallingCarParts = (
    Entity,
    &'static mut FallingCar,
    &'static mut Transform,
    &'static mut Sprite,
);

fn animate_falling_cars(
    time: Res<Time>,
    mut falling: Query<FallingCarParts, Without<FallingCarTrim>>,
    mut trim_sprites: Query<&mut Sprite, With<FallingCarTrim>>,
    mut commands: Commands,
) {
    let dt = time.delta_secs();
    for (entity, mut car, mut transform, mut sprite) in &mut falling {
        car.timer.tick(time.delta());
        if car.timer.is_finished() {
            commands.entity(entity).despawn();
            continue;
        }
        let progress = car.timer.fraction();
        let remaining = (1.0 - progress).max(0.0);
        transform.scale = Vec3::splat(0.2 + 0.8 * remaining);
        transform.rotate_z(car.spin * dt);
        sprite.color = car.base_color.with_alpha(remaining);
        if let Ok(mut trim) = trim_sprites.get_mut(car.trim) {
            trim.color = Color::WHITE.with_alpha(remaining);
        }
    }
}

fn spawn_bump_spark(trigger: On<SumoCarsBumped>, assets: Res<AssetServer>, mut commands: Commands) {
    if trigger.impact < SPARK_MIN_IMPACT {
        return;
    }
    let intensity = (trigger.impact / (1.5 * MAX_SPEED)).clamp(0.45, 1.45);
    let angle =
        (trigger.position.x * 0.37 + trigger.position.y * 0.71).rem_euclid(std::f32::consts::TAU);
    commands.spawn((
        BumpSpark {
            timer: Timer::from_seconds(SPARK_DURATION, TimerMode::Once),
            peak_scale: intensity,
            spin: if trigger.position.x >= 0.0 { 4.5 } else { -4.5 },
        },
        DespawnOnExit(PHASE),
        Sprite {
            custom_size: Some(Vec2::splat(SPARK_BASE_SIZE)),
            ..Sprite::from_image(assets.load(SPARK_IMAGE))
        },
        Transform::from_xyz(trigger.position.x, trigger.position.y, SPARK_Z)
            .with_rotation(Quat::from_rotation_z(angle))
            .with_scale(Vec3::splat(0.35 * intensity)),
    ));
}

type BumpSparkParts = (
    Entity,
    &'static mut BumpSpark,
    &'static mut Transform,
    &'static mut Sprite,
);

fn animate_bump_sparks(time: Res<Time>, mut sparks: Query<BumpSparkParts>, mut commands: Commands) {
    let dt = time.delta_secs();
    for (entity, mut spark, mut transform, mut sprite) in &mut sparks {
        spark.timer.tick(time.delta());
        if spark.timer.is_finished() {
            commands.entity(entity).despawn();
            continue;
        }
        let t = spark.timer.fraction();
        let scale = spark.peak_scale * (0.45 + 0.85 * (1.0 - (1.0 - t) * (1.0 - t)));
        transform.scale = Vec3::splat(scale);
        transform.rotate_z(spark.spin * dt);
        sprite.color = Color::WHITE.with_alpha((1.0 - t).max(0.0));
    }
}

fn spawn_dash_dust(trigger: On<SumoCarDashed>, assets: Res<AssetServer>, mut commands: Commands) {
    let forward = Vec2::from_angle(trigger.heading);
    let side = forward.perp();
    let image = assets.load(DUST_IMAGE);
    for lateral in [-2.6_f32, 0.0, 2.6] {
        let origin = trigger.position - forward * (CAR_LENGTH * 0.55) + side * lateral;
        commands.spawn((
            DustPuff {
                timer: Timer::from_seconds(DUST_DURATION, TimerMode::Once),
                velocity: -forward * 48.0 + side * (lateral * 8.0),
            },
            DespawnOnExit(PHASE),
            Sprite {
                color: Color::WHITE.with_alpha(0.85),
                custom_size: Some(Vec2::splat(DUST_BASE_SIZE * 1.15)),
                ..Sprite::from_image(image.clone())
            },
            Transform::from_xyz(origin.x, origin.y, DUST_Z)
                .with_rotation(Quat::from_rotation_z(trigger.heading)),
        ));
    }
}

fn spawn_slide_dust(
    time: Res<Time>,
    assets: Res<AssetServer>,
    mut cars: Query<(&SumoCarState, &mut DustCooldown), With<SumoCar>>,
    mut commands: Commands,
) {
    for (state, mut cooldown) in &mut cars {
        cooldown.0.tick(time.delta());
        let slide_speed = state.slide.length();
        if slide_speed < DUST_MIN_SLIDE || !cooldown.0.is_finished() {
            continue;
        }
        cooldown.0.reset();
        let slide_dir = state.slide / slide_speed;
        let offset = -slide_dir * (CAR_WIDTH * 0.45);
        commands.spawn((
            DustPuff {
                timer: Timer::from_seconds(DUST_DURATION, TimerMode::Once),
                velocity: -slide_dir * (slide_speed * 0.14),
            },
            DespawnOnExit(PHASE),
            Sprite {
                color: Color::WHITE.with_alpha(0.72),
                custom_size: Some(Vec2::splat(DUST_BASE_SIZE)),
                ..Sprite::from_image(assets.load(DUST_IMAGE))
            },
            Transform::from_xyz(
                state.position.x + offset.x,
                state.position.y + offset.y,
                DUST_Z,
            )
            .with_rotation(Quat::from_rotation_z(state.heading)),
        ));
    }
}

type DustPuffParts = (
    Entity,
    &'static mut DustPuff,
    &'static mut Transform,
    &'static mut Sprite,
);

fn animate_dust_puffs(time: Res<Time>, mut puffs: Query<DustPuffParts>, mut commands: Commands) {
    let dt = time.delta_secs();
    for (entity, mut puff, mut transform, mut sprite) in &mut puffs {
        puff.timer.tick(time.delta());
        if puff.timer.is_finished() {
            commands.entity(entity).despawn();
            continue;
        }
        let t = puff.timer.fraction();
        transform.translation.x += puff.velocity.x * dt;
        transform.translation.y += puff.velocity.y * dt;
        transform.scale = Vec3::splat(0.75 + 0.85 * t);
        sprite.color = Color::WHITE.with_alpha(0.72 * (1.0 - t).max(0.0));
    }
}
