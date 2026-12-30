//! Icefall Keep's hero picker on the setup screen: a card for each hero, and the picked one turning
//! on a stand of ice and snow in this player's colour, with what they're good at.

use std::f32::consts::{PI, TAU};

use bevy::picking::Pickable;
use bevy::prelude::*;
use lightyear::prelude::{Client, Connected, LocalId};

use super::preview::{
    PreviewStage, badge_visibility, card_grid, choice_border, choice_card, portrait_node,
    preview_layer, showcase_panel, spawn_portrait_camera, stat_row, title_row,
};
use crate::menu::MenuButton;
use crate::menu::widgets::{HINT_COLOR, ROW_FONT_SIZE, label, text_slot_width};
use crate::minigames::Minigame;
use crate::minigames::gltf_models::{TeamColorTint, load_glb_scene};
use crate::minigames::icefall::heroes::{Attack, HeroKind, PlayerHero};
use crate::minigames::icefall::visuals::hero_model;
use crate::minigames::model::Model;
use crate::players::{Player, local_peer_id, player_color};
use crate::session::SessionPhase;

const PHASE: SessionPhase = SessionPhase::Setup(Minigame::IcefallKeep);
/// Models have their middle at the origin, this far above their soles.
const SOLES: f32 = 0.9;
const TURNS_PER_SEC: f32 = 0.55 / TAU;

const HEALTH_COLOR: Color = Color::srgb(0.42, 0.88, 0.50);
const DAMAGE_COLOR: Color = Color::srgb(0.92, 0.36, 0.30);
const REACH_COLOR: Color = Color::srgb(0.38, 0.78, 1.0);
const SPEED_COLOR: Color = Color::srgb(0.96, 0.78, 0.28);

/// A card that picks this hero.
#[derive(Component, Debug, Clone, Copy)]
pub(super) struct HeroCard(pub HeroKind);

/// The pill on the picked hero's card.
#[derive(Component, Debug, Clone, Copy)]
pub(super) struct HeroBadge(HeroKind);

#[derive(Component)]
pub(super) struct HeroPortrait;

/// A text of the panel beside the portrait.
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum HeroText {
    Name,
    Special,
}

/// A bar of the panel beside the portrait.
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum HeroBar {
    Health,
    Damage,
    Reach,
    Speed,
}

/// What the picked hero stands on. Turns.
#[derive(Component)]
pub(super) struct Turntable {
    shown: Option<(HeroKind, u8)>,
    /// Extra speed right after another hero was picked, in radians a second.
    flourish: f32,
    yaw: f32,
    /// Every hero's model, so that they're there at once when they're picked.
    _models: Vec<Handle<bevy::world_serialization::WorldAsset>>,
}

/// Whether everyone picks a hero on `game`'s setup screen.
pub fn has_hero_pick(game: Minigame) -> bool {
    game == Minigame::IcefallKeep
}

/// Width reserved for a hero's name at the end of a player's row, so picking another never shifts
/// the screen's columns.
pub(super) fn hero_slot_width() -> f32 {
    let longest = HeroKind::ALL.iter().map(|hero| hero.name().chars().count());
    text_slot_width(longest.max().unwrap_or(0), ROW_FONT_SIZE)
}

/// How full `bar` is for `hero`, from 0 to 1.
fn rating(hero: HeroKind, bar: HeroBar) -> f32 {
    let stats = hero.stats();
    let share = match bar {
        HeroBar::Health => stats.health / 190.0,
        HeroBar::Damage => stats.damage / stats.attack_secs / 74.0,
        HeroBar::Reach => match stats.attack {
            Attack::Shot { speed, .. } => 0.5 + speed / 92.0,
            Attack::Swing { reach, .. } => reach / 13.0,
        },
        HeroBar::Speed => (stats.speed - 0.80) / 0.28,
    };
    share.clamp(0.1, 1.0)
}

fn special_line(hero: HeroKind) -> String {
    format!("{}: {}", hero.special_name(), hero.special_summary())
}

/// Spawn the picked hero's panel and everyone to pick from into the setup screen's right column.
pub(super) fn spawn_hero_picker(right: Entity, commands: &mut Commands) {
    let first = HeroKind::default();
    let column = |gap: f32| Node {
        flex_direction: FlexDirection::Column,
        flex_grow: 1.0,
        row_gap: px(gap),
        ..default()
    };
    commands.entity(right).with_children(|right| {
        right.spawn(showcase_panel()).with_children(|panel| {
            panel.spawn((HeroPortrait, portrait_node()));
            panel
                .spawn((column(8.0), Pickable::IGNORE))
                .with_children(|info| {
                    info.spawn(title_row(HeroText::Name, first.name(), "YOUR HERO"));
                    info.spawn((
                        HeroText::Special,
                        label(special_line(first), 13.0, Color::srgb(0.84, 0.87, 0.94)),
                        // Some take two lines, and what's below shouldn't move.
                        Node {
                            min_height: px(32),
                            ..default()
                        },
                        Pickable::IGNORE,
                    ));
                    info.spawn((column(6.0), Pickable::IGNORE))
                        .with_children(|bars| {
                            for (title, bar, color) in [
                                ("Health", HeroBar::Health, HEALTH_COLOR),
                                ("Damage", HeroBar::Damage, DAMAGE_COLOR),
                                ("Reach", HeroBar::Reach, REACH_COLOR),
                                ("Speed", HeroBar::Speed, SPEED_COLOR),
                            ] {
                                bars.spawn(stat_row(title, bar, color, rating(first, bar)));
                            }
                        });
                });
        });
        right.spawn(label("Choose your hero", 18.0, HINT_COLOR));
        right.spawn(card_grid()).with_children(|grid| {
            for hero in HeroKind::ALL {
                let button = MenuButton::PickHero(hero);
                let card = choice_card(button, HeroBadge(hero), hero.name(), hero.summary());
                grid.spawn((HeroCard(hero), card));
            }
        });
    });
}

/// A round slab of pale stone in a ring of ice, with snow blown over it.
fn stand() -> Model {
    let mut model = Model::default();
    let at = |x: f32, y: f32, z: f32| Transform::from_xyz(x, y, z);
    let stone = Color::srgb(0.62, 0.66, 0.74);
    let ice = Color::srgb(0.42, 0.74, 0.96);
    let snow = Color::srgb(0.93, 0.96, 1.0);
    let round = |radius: f32, height: f32, sides: u32| {
        Cylinder::new(radius, height).mesh().resolution(sides)
    };
    model.add(round(0.86, 0.14, 28), stone, at(0.0, -0.08, 0.0));
    model.add(round(0.98, 0.10, 28), ice, at(0.0, -0.17, 0.0));
    model.add(round(0.74, 0.03, 28), snow, at(0.0, -0.005, 0.0));
    for i in 0..9 {
        let turn = Quat::from_rotation_y(i as f32 / 9.0 * TAU);
        let height = 0.16 + 0.13 * (i as f32 * 2.4).sin().abs();
        let place = at(0.0, height / 2.0 - 0.16, 0.0)
            .with_translation(turn * Vec3::X * 0.93 + Vec3::Y * (height / 2.0 - 0.16))
            .with_rotation(turn * Quat::from_rotation_z(-0.22));
        model.add(Cone::new(0.06, height).mesh().resolution(5), ice, place);
    }
    model
}

/// Spawn the stand, its light and the camera on it. Does nothing in tests without anything to draw
/// with.
pub(super) fn spawn_hero_stage(
    assets: Res<AssetServer>,
    mut images: Option<ResMut<Assets<Image>>>,
    mut meshes: Option<ResMut<Assets<Mesh>>>,
    mut materials: Option<ResMut<Assets<StandardMaterial>>>,
    mut portraits: Query<&mut ImageNode, With<HeroPortrait>>,
    mut commands: Commands,
) {
    let (Some(images), Some(meshes), Some(materials)) = (
        images.as_deref_mut(),
        meshes.as_deref_mut(),
        materials.as_deref_mut(),
    ) else {
        return;
    };
    let picture = spawn_portrait_camera(PHASE, 1.35, 0.90, images, &mut commands);
    for mut portrait in &mut portraits {
        portrait.image = picture.clone();
    }
    let layer = preview_layer();
    let light = |color: Color, illuminance: f32, from: Vec3| {
        (
            DirectionalLight {
                color,
                illuminance,
                shadow_maps_enabled: false,
                ..default()
            },
            Transform::from_translation(from).looking_at(Vec3::Y * 0.8, Vec3::Y),
            preview_layer(),
        )
    };
    commands.spawn((
        PreviewStage,
        DespawnOnExit(PHASE),
        Transform::default(),
        Visibility::default(),
        layer.clone(),
        children![
            // A brazier's glow from the front, and the moon behind.
            light(
                Color::srgb(1.0, 0.84, 0.66),
                11_000.0,
                Vec3::new(3.0, 4.0, 4.0)
            ),
            light(
                Color::srgb(0.46, 0.68, 1.0),
                9_000.0,
                Vec3::new(-3.5, 3.0, -3.0)
            ),
            (
                Turntable {
                    shown: None,
                    flourish: 0.0,
                    yaw: 0.45,
                    _models: HeroKind::ALL
                        .iter()
                        .filter_map(|hero| load_glb_scene(&assets, hero_model(*hero)))
                        .collect(),
                },
                Mesh3d(meshes.add(stand().build())),
                MeshMaterial3d(materials.add(StandardMaterial {
                    perceptual_roughness: 0.55,
                    ..default()
                })),
                Transform::default(),
                Visibility::default(),
                layer,
            ),
        ],
    ));
}

/// Show who this player picked on the cards and beside the portrait.
pub(super) fn update_hero_cards(
    players: Query<(&Player, &PlayerHero)>,
    clients: Query<&LocalId, (With<Client>, With<Connected>)>,
    mut cards: Query<(&HeroCard, &mut BorderColor)>,
    mut badges: Query<(&HeroBadge, &mut Visibility)>,
    mut texts: Query<(&HeroText, &mut Text)>,
    mut bars: Query<(&HeroBar, &mut Node)>,
) {
    let you = local_peer_id(&clients);
    let picked = players
        .iter()
        .find(|(player, _)| Some(player.id) == you)
        .map_or_else(HeroKind::default, |(_, hero)| hero.0);
    for (HeroCard(hero), mut border) in &mut cards {
        border.set_if_neq(choice_border(*hero == picked));
    }
    for (HeroBadge(hero), mut visibility) in &mut badges {
        visibility.set_if_neq(badge_visibility(*hero == picked));
    }
    for (kind, mut text) in &mut texts {
        let says = match kind {
            HeroText::Name => picked.name().into(),
            HeroText::Special => special_line(picked),
        };
        if text.0 != says {
            text.0 = says;
        }
    }
    for (bar, mut node) in &mut bars {
        let width = percent((rating(picked, *bar) * 100.0).round());
        if node.width != width {
            node.width = width;
        }
    }
}

/// Turn the picked hero, and swap them for another as soon as this player picks one.
pub(super) fn turn_hero(
    time: Res<Time<Real>>,
    assets: Res<AssetServer>,
    players: Query<(&Player, &PlayerHero)>,
    clients: Query<&LocalId, (With<Client>, With<Connected>)>,
    mut stands: Query<(Entity, &mut Turntable, &mut Transform)>,
    mut commands: Commands,
) {
    let you = local_peer_id(&clients);
    let dt = time.delta_secs();
    for (entity, mut stand, mut place) in &mut stands {
        let picked = players
            .iter()
            .find(|(player, _)| Some(player.id) == you)
            .map(|(player, hero)| (hero.0, player.color));
        if let Some((hero, color)) = picked
            && stand.shown != picked
        {
            if stand.shown.is_some() {
                stand.flourish = 4.2;
            }
            stand.shown = picked;
            commands.entity(entity).despawn_children();
            if let Some(scene) = load_glb_scene(&assets, hero_model(hero)) {
                commands.entity(entity).with_child((
                    WorldAssetRoot(scene),
                    TeamColorTint::new(player_color(color)),
                    // They look towards -Z, and the camera is at +Z.
                    Transform::from_xyz(0.0, SOLES, 0.0).with_rotation(Quat::from_rotation_y(PI)),
                    Visibility::default(),
                    preview_layer(),
                ));
            }
        }
        stand.flourish *= (-5.5 * dt).exp();
        stand.yaw += (TURNS_PER_SEC * TAU + stand.flourish) * dt;
        place.rotation = Quat::from_rotation_y(stand.yaw);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_hero_is_best_at_something_and_no_bar_is_empty() {
        let bars = [
            HeroBar::Health,
            HeroBar::Damage,
            HeroBar::Reach,
            HeroBar::Speed,
        ];
        for bar in bars {
            for hero in HeroKind::ALL {
                assert!((0.1..=1.0).contains(&rating(hero, bar)), "{hero:?} {bar:?}");
            }
            let mut ratings = HeroKind::ALL.map(|hero| rating(hero, bar));
            ratings.sort_by(f32::total_cmp);
            assert!(ratings[3] - ratings[0] > 0.1, "{bar:?} says nothing");
        }
    }
}
