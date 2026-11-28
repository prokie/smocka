//! Local-only visuals for Sumo: the abyss backdrop, the shrinking round platform, player cars with
//! name labels, a `"RING SHRINKING!"` banner, a multi-round HUD, and a spinning fall-off effect on
//! ring-outs.

use bevy::prelude::*;

use super::PHASE;
use super::car::{SumoCar, SumoCarEliminated, SumoCarState};
use super::config::{CAR_LENGTH, CAR_WIDTH, INITIAL_RADIUS, MAX_SPEED};
use super::round::SumoPlatform;
use super::sounds::SumoSoundsPlugin;
use crate::camera::gameplay_camera_2d;
use crate::config::display::{ART_SCALE, VIEW_HEIGHT, VIEW_WIDTH};
use crate::config::network::TICK_RATE;
use crate::minigames::smoothing::{PreviousTick, Smoothed, remember_previous_tick, smoothed};
use crate::players::player_color;

const BACKDROP_IMAGE: &str = "minigames/sumo/backdrop.png";
const PLATFORM_IMAGE: &str = "minigames/sumo/platform.png";
const CAR_IMAGE: &str = "minigames/racing/car.png";

const BACKDROP_Z: f32 = 0.0;
const FALLING_CAR_Z: f32 = 0.5;
const PLATFORM_Z: f32 = 1.0;
const CAR_Z: f32 = 2.0;
const LABEL_Z: f32 = 3.0;

/// A car moved further than this in one tick was teleported back to its spawn for the next round.
const CAR_RESET_STEP: f32 = 2.0 * MAX_SPEED / TICK_RATE as f32;

const NAME_FONT_SIZE: f32 = 9.0;
const NAME_OFFSET_Y: f32 = 14.0;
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

#[derive(Component)]
struct PlatformSprite;

#[derive(Component)]
struct CarNameLabel {
    car: Entity,
}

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
        app.add_systems(
            FixedFirst,
            remember_previous_tick::<SumoCarState>.run_if(in_state(PHASE)),
        );
        app.add_systems(
            Update,
            (
                sync_platform_sprite,
                update_shrink_banner,
                update_round_hud,
                animate_falling_cars,
            )
                .run_if(in_state(PHASE)),
        );
        app.add_systems(
            PostUpdate,
            (sync_car_transform, sync_name_labels)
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
    commands.spawn((
        DespawnOnExit(PHASE),
        Sprite {
            custom_size: Some(Vec2::new(VIEW_WIDTH, VIEW_HEIGHT)),
            ..Sprite::from_image(assets.load(BACKDROP_IMAGE))
        },
        Transform::from_xyz(0.0, 0.0, BACKDROP_Z),
    ));
    commands.spawn((
        PlatformSprite,
        DespawnOnExit(PHASE),
        Sprite {
            custom_size: Some(Vec2::splat(2.0 * INITIAL_RADIUS)),
            ..Sprite::from_image(assets.load(PLATFORM_IMAGE))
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
    commands.entity(trigger.entity).insert((
        Sprite {
            color,
            custom_size: Some(Vec2::new(CAR_LENGTH, CAR_WIDTH)),
            ..Sprite::from_image(assets.load(CAR_IMAGE))
        },
        Transform::from_xyz(state.position.x, state.position.y, CAR_Z)
            .with_rotation(Quat::from_rotation_z(state.heading)),
    ));
    commands.spawn((
        CarNameLabel {
            car: trigger.entity,
        },
        DespawnOnExit(PHASE),
        Text2d::new(car.name.clone()),
        TextFont {
            font_size: FontSize::Px(NAME_FONT_SIZE * ART_SCALE),
            ..default()
        },
        TextLayout::justify(Justify::Center),
        TextColor(color),
        Transform::from_xyz(state.position.x, state.position.y + NAME_OFFSET_Y, LABEL_Z)
            .with_scale(Vec3::splat(1.0 / ART_SCALE)),
    ));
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

type LabelParts = (Entity, &'static CarNameLabel, &'static mut Transform);

fn sync_name_labels(
    cars: Query<&Transform, With<SumoCar>>,
    mut labels: Query<LabelParts, Without<SumoCar>>,
    mut commands: Commands,
) {
    for (entity, label, mut transform) in &mut labels {
        let Ok(car_transform) = cars.get(label.car) else {
            commands.entity(entity).despawn();
            continue;
        };
        transform.translation.x = car_transform.translation.x;
        transform.translation.y = car_transform.translation.y + NAME_OFFSET_Y;
    }
}

fn sync_platform_sprite(
    platform: Option<Single<&SumoPlatform>>,
    mut sprite: Single<&mut Sprite, With<PlatformSprite>>,
) {
    let Some(platform) = platform else {
        return;
    };
    sprite.custom_size = Some(Vec2::splat(2.0 * platform.radius));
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
    let spin = if trigger.position.x >= 0.0 {
        -FALL_SPIN_SPEED
    } else {
        FALL_SPIN_SPEED
    };
    commands.spawn((
        FallingCar {
            timer: Timer::from_seconds(FALL_DURATION, TimerMode::Once),
            base_color,
            spin,
        },
        DespawnOnExit(PHASE),
        Sprite {
            color: base_color,
            custom_size: Some(Vec2::new(CAR_LENGTH, CAR_WIDTH)),
            ..Sprite::from_image(assets.load(CAR_IMAGE))
        },
        Transform::from_xyz(trigger.position.x, trigger.position.y, FALLING_CAR_Z)
            .with_rotation(Quat::from_rotation_z(trigger.heading)),
    ));
}

type FallingCarParts = (
    Entity,
    &'static mut FallingCar,
    &'static mut Transform,
    &'static mut Sprite,
);

fn animate_falling_cars(
    time: Res<Time>,
    mut falling: Query<FallingCarParts>,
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
    }
}
