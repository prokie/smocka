//! Live 3D rotating knight preview and stat breakdown on Medieval Melee's setup screen, so players
//! immediately see the armor, weapon, and shield of the loadout they select.

use bevy::ecs::system::SystemParam;
use bevy::picking::Pickable;
use bevy::prelude::*;
use lightyear::prelude::{Client, Connected, LocalId};

use super::preview::{
    PreviewStage, portrait_node, preview_layer, showcase_panel, spawn_portrait_camera, stat_row,
    title_row,
};
use super::teams::melee_teams_enabled;
use crate::menu::widgets::label;
use crate::minigames::Minigame;
use crate::minigames::gltf_models::{
    MaterialFinish, TeamColorTint, attach_glb_or_mesh, clear_model,
};
use crate::minigames::melee::loadout::{
    Loadout, PlayerMeleeLoadout, PlayerMeleeTeam, ShieldKind, WeaponKind,
};
use crate::minigames::melee::preview_weapons::{
    KNIGHT_GLB_PATH, KNIGHT_LEG_GLB_PATH, shield_glb_path, shield_model, weapon_glb_path,
    weapon_model,
};
use crate::minigames::model::Model;
use crate::minigames::settings::PublishedSettings;
use crate::players::{Player, local_peer_id, player_color};
use crate::session::SessionPhase;

const DAMAGE_BAR_COLOR: Color = Color::srgb(0.92, 0.36, 0.30);
const REACH_BAR_COLOR: Color = Color::srgb(0.38, 0.78, 1.0);
const SPEED_BAR_COLOR: Color = Color::srgb(0.42, 0.88, 0.50);
const GUARD_BAR_COLOR: Color = Color::srgb(0.96, 0.78, 0.28);

/// Rotating preview knight rig synced to the local player's selected [`Loadout`] and tint color.
#[derive(Component)]
pub(super) struct MeleePreviewKnight {
    torso_slot: Entity,
    left_leg_slot: Entity,
    right_leg_slot: Entity,
    weapon_slot: Entity,
    shield_slot: Entity,
    shown_loadout: Option<Loadout>,
    shown_color: Option<Color>,
    yaw: f32,
    spin_boost: f32,
    fallback_mat: Handle<StandardMaterial>,
}

/// UI image node displaying the live 3D render target texture.
#[derive(Component)]
pub(super) struct MeleePreviewViewport;

/// Title text showing the currently selected loadout name in the showcase panel.
#[derive(Component)]
pub(super) struct MeleePreviewTitle;

/// Gear text showing the equipped weapon and shield names.
#[derive(Component)]
pub(super) struct MeleePreviewGear;

/// One normalized stat bar in the selected loadout showcase panel.
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum MeleeStatBar {
    Damage,
    Reach,
    Speed,
    Guard,
}

/// Normalized `0.0..=1.0` stat ratings for a [`Loadout`], displayed as bars in the setup showcase.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct LoadoutRatings {
    pub damage: f32,
    pub reach: f32,
    pub speed: f32,
    pub guard: f32,
}

impl LoadoutRatings {
    pub fn for_loadout(loadout: Loadout) -> Self {
        let stats = loadout.weapon().stats();
        let damage = (stats.damage as f32 / 44.0).clamp(0.15, 1.0);
        let reach = ((stats.reach - 1.4) / 2.0).clamp(0.15, 1.0);
        // Faster swing cadence + loadout speed multiplier -> higher speed rating.
        let cadence = (0.62 / stats.total_secs().max(0.4)).clamp(0.35, 1.0);
        let speed = (cadence * 0.70 + (loadout.speed_multiplier() - 0.85) * 1.4).clamp(0.18, 1.0);
        let guard = match loadout.shield() {
            Some(shield) => {
                let hp_share = shield.max_hp() as f32 / 110.0;
                let parry_bonus = (shield.parry_window_secs() - 0.12) * 2.2;
                (hp_share * 0.72 + parry_bonus).clamp(0.25, 1.0)
            }
            None => 0.12,
        };
        Self {
            damage,
            reach,
            speed,
            guard,
        }
    }
}

/// Human-readable equipped gear line for `loadout`, e.g. `"Spear  ·  Buckler"`.
pub(super) fn loadout_gear_line(loadout: Loadout) -> String {
    match loadout.shield() {
        Some(shield) => format!("{}  ·  {}", loadout.weapon().name(), shield.name()),
        None => format!("{}  ·  Two-handed", loadout.weapon().name()),
    }
}

/// Spawn the selected-loadout showcase panel (3D knight preview viewport + gear & stat bars) into
/// the Medieval Melee setup screen's right column.
pub(super) fn spawn_melee_preview_panel(parent: Entity, commands: &mut Commands) {
    let panel = commands.spawn(showcase_panel()).id();
    let viewport = commands.spawn((MeleePreviewViewport, portrait_node())).id();

    let info = commands
        .spawn((
            Node {
                flex_direction: FlexDirection::Column,
                flex_grow: 1.0,
                row_gap: px(8),
                ..default()
            },
            Pickable::IGNORE,
        ))
        .id();

    let header = commands
        .spawn(title_row(
            MeleePreviewTitle,
            Loadout::default().name(),
            "EQUIPPED",
        ))
        .id();

    let gear = commands
        .spawn((
            MeleePreviewGear,
            label(
                loadout_gear_line(Loadout::default()),
                14.0,
                Color::srgb(0.84, 0.87, 0.94),
            ),
            Pickable::IGNORE,
        ))
        .id();

    let stats_col = commands
        .spawn((
            Node {
                flex_direction: FlexDirection::Column,
                width: percent(100),
                row_gap: px(6),
                margin: UiRect::top(px(4)),
                ..default()
            },
            Pickable::IGNORE,
        ))
        .id();

    let initial = LoadoutRatings::for_loadout(Loadout::default());
    for (title, bar_kind, color, value) in [
        (
            "Damage",
            MeleeStatBar::Damage,
            DAMAGE_BAR_COLOR,
            initial.damage,
        ),
        ("Reach", MeleeStatBar::Reach, REACH_BAR_COLOR, initial.reach),
        ("Speed", MeleeStatBar::Speed, SPEED_BAR_COLOR, initial.speed),
        ("Guard", MeleeStatBar::Guard, GUARD_BAR_COLOR, initial.guard),
    ] {
        let row = commands.spawn(stat_row(title, bar_kind, color, value)).id();
        commands.entity(stats_col).add_child(row);
    }

    commands
        .entity(info)
        .add_children(&[header, gear, stats_col]);
    commands.entity(panel).add_children(&[viewport, info]);
    commands.entity(parent).add_child(panel);
}

/// Spawn the offscreen 3D camera, lights, pedestal, and knight preview rig when entering
/// [`SessionPhase::Setup(Minigame::Melee)`]. Skips cleanly in headless test worlds without render
/// asset stores.
pub(super) fn spawn_melee_preview_stage(
    mut images: Option<ResMut<Assets<Image>>>,
    mut meshes: Option<ResMut<Assets<Mesh>>>,
    mut materials: Option<ResMut<Assets<StandardMaterial>>>,
    mut viewports: Query<&mut ImageNode, With<MeleePreviewViewport>>,
    mut commands: Commands,
) {
    let (Some(images), Some(meshes), Some(materials)) = (
        images.as_deref_mut(),
        meshes.as_deref_mut(),
        materials.as_deref_mut(),
    ) else {
        return;
    };

    let layer = preview_layer();
    let phase = SessionPhase::Setup(Minigame::Melee);
    let portrait = spawn_portrait_camera(phase, 1.30, 0.88, images, &mut commands);
    for mut node in &mut viewports {
        node.image = portrait.clone();
    }

    let root = commands
        .spawn((
            PreviewStage,
            DespawnOnExit(phase),
            Transform::default(),
            Visibility::default(),
            layer.clone(),
        ))
        .id();

    let pedestal_mat = materials.add(StandardMaterial {
        base_color: Color::srgb(0.32, 0.31, 0.34),
        perceptual_roughness: 0.78,
        ..default()
    });
    let rim_mat = materials.add(StandardMaterial {
        base_color: Color::srgb(0.84, 0.66, 0.24),
        metallic: 0.5,
        perceptual_roughness: 0.35,
        ..default()
    });
    let fallback_mat = materials.add(StandardMaterial {
        base_color: Color::WHITE,
        perceptual_roughness: 0.45,
        metallic: 0.35,
        ..default()
    });

    commands.entity(root).with_children(|stage| {
        // Warm key light + cool rim light scoped strictly to the preview layer.
        stage.spawn((
            DirectionalLight {
                color: Color::srgb(1.0, 0.92, 0.80),
                illuminance: 13_000.0,
                shadow_maps_enabled: false,
                ..default()
            },
            Transform::from_xyz(3.0, 5.0, 4.0).looking_at(Vec3::Y * 0.8, Vec3::Y),
            layer.clone(),
        ));
        stage.spawn((
            DirectionalLight {
                color: Color::srgb(0.48, 0.66, 1.0),
                illuminance: 5_000.0,
                shadow_maps_enabled: false,
                ..default()
            },
            Transform::from_xyz(-3.5, 2.5, -3.0).looking_at(Vec3::Y * 0.8, Vec3::Y),
            layer.clone(),
        ));

        // Stone pedestal with golden trim ring under the knight's boots.
        stage.spawn((
            Mesh3d(meshes.add(Cylinder::new(0.82, 0.16).mesh().resolution(24))),
            MeshMaterial3d(pedestal_mat),
            Transform::from_xyz(0.0, -0.08, 0.0),
            layer.clone(),
        ));
        stage.spawn((
            Mesh3d(
                meshes.add(
                    Torus::new(0.025, 0.82)
                        .mesh()
                        .minor_resolution(8)
                        .major_resolution(32),
                ),
            ),
            MeshMaterial3d(rim_mat),
            Transform::from_xyz(0.0, 0.01, 0.0),
            layer.clone(),
        ));
    });

    // Articulated knight showcase rig standing on y = 0.0 (torso center at y = 0.90).
    let knight_root = commands
        .spawn((
            Transform::from_xyz(0.0, 0.90, 0.0).with_rotation(Quat::from_rotation_y(0.45)),
            Visibility::default(),
            layer.clone(),
            ChildOf(root),
        ))
        .id();

    let torso_slot = commands
        .spawn((
            Transform::default(),
            Visibility::default(),
            layer.clone(),
            ChildOf(knight_root),
        ))
        .id();
    let left_leg_slot = commands
        .spawn((
            Transform::from_xyz(-0.15, -0.18, 0.0),
            Visibility::default(),
            layer.clone(),
            ChildOf(knight_root),
        ))
        .id();
    let right_leg_slot = commands
        .spawn((
            Transform::from_xyz(0.15, -0.18, 0.0),
            Visibility::default(),
            layer.clone(),
            ChildOf(knight_root),
        ))
        .id();
    let weapon_slot = commands
        .spawn((
            Transform::from_xyz(0.44, 0.06, -0.22).with_rotation(Quat::from_rotation_x(-0.42)),
            Visibility::default(),
            layer.clone(),
            ChildOf(knight_root),
        ))
        .id();
    let shield_slot = commands
        .spawn((
            Transform::from_xyz(-0.42, 0.08, -0.22).with_rotation(Quat::from_rotation_y(0.32)),
            Visibility::default(),
            layer,
            ChildOf(knight_root),
        ))
        .id();

    commands.entity(knight_root).insert(MeleePreviewKnight {
        torso_slot,
        left_leg_slot,
        right_leg_slot,
        weapon_slot,
        shield_slot,
        shown_loadout: None,
        shown_color: None,
        yaw: 0.45,
        spin_boost: 0.0,
        fallback_mat,
    });
}

fn fallback_torso_model(color: Color) -> Model {
    let mut m = Model::default();
    let steel = Color::srgb(0.68, 0.72, 0.78);
    let gold = Color::srgb(0.86, 0.68, 0.24);
    m.add(
        Cuboid::new(0.54, 0.72, 0.38),
        color,
        Transform::from_xyz(0.0, 0.02, 0.0),
    );
    m.add(
        Cuboid::new(0.58, 0.44, 0.40),
        steel,
        Transform::from_xyz(0.0, 0.18, 0.0),
    );
    m.add(
        Cylinder::new(0.18, 0.32).mesh().resolution(12),
        steel,
        Transform::from_xyz(0.0, 0.56, 0.0),
    );
    m.add(
        Cuboid::new(0.10, 0.28, 0.40),
        gold,
        Transform::from_xyz(0.0, 0.74, 0.04),
    );
    m.shade(-0.5, 0.9);
    m
}

fn fallback_leg_model() -> Model {
    let mut m = Model::default();
    let steel = Color::srgb(0.56, 0.60, 0.66);
    m.add(
        Cylinder::new(0.09, 0.68).mesh().resolution(10),
        steel,
        Transform::from_xyz(0.0, -0.36, 0.0),
    );
    m.shade(-0.7, 0.0);
    m
}

/// Weapon pose offsets tailored per weapon so long spears, heavy axes, swords, and maces all frame
/// cleanly inside the preview portrait.
fn preview_weapon_transform(weapon: WeaponKind) -> Transform {
    match weapon {
        WeaponKind::Longsword | WeaponKind::Greatsword => Transform::from_xyz(0.44, 0.02, -0.22)
            .with_rotation(Quat::from_euler(EulerRot::YXZ, -0.12, -0.38, -0.16)),
        WeaponKind::BattleAxe => Transform::from_xyz(0.36, -0.14, -0.28)
            .with_rotation(Quat::from_euler(EulerRot::YXZ, -0.20, -0.30, 0.24)),
        WeaponKind::Spear | WeaponKind::Halberd => Transform::from_xyz(0.46, -0.42, -0.16)
            .with_rotation(Quat::from_euler(EulerRot::YXZ, 0.0, -0.18, -0.14)),
        WeaponKind::Mace => Transform::from_xyz(0.44, 0.06, -0.22).with_rotation(Quat::from_euler(
            EulerRot::YXZ,
            -0.10,
            -0.45,
            -0.18,
        )),
    }
}

fn preview_shield_transform(shield: ShieldKind) -> Transform {
    match shield {
        ShieldKind::Buckler => {
            Transform::from_xyz(-0.42, 0.12, -0.24).with_rotation(Quat::from_rotation_y(0.42))
        }
        ShieldKind::Heater | ShieldKind::Tower => Transform::from_xyz(-0.42, 0.06, -0.22)
            .with_rotation(Quat::from_rotation_y(0.32) * Quat::from_rotation_x(0.06)),
    }
}

#[derive(SystemParam)]
pub(super) struct PreviewUi<'w, 's> {
    titles: Query<'w, 's, &'static mut Text, (With<MeleePreviewTitle>, Without<MeleePreviewGear>)>,
    gears: Query<'w, 's, &'static mut Text, (With<MeleePreviewGear>, Without<MeleePreviewTitle>)>,
    bars: Query<'w, 's, (&'static MeleeStatBar, &'static mut Node)>,
}

/// Keep the selected loadout showcase text, stat bars, and 3D rotating preview knight synced with
/// the local player's current [`Loadout`] and player/team color.
#[allow(clippy::too_many_arguments)]
pub(super) fn update_melee_preview(
    time: Option<Res<Time<Real>>>,
    settings: Option<Single<&PublishedSettings>>,
    players: Query<(
        &Player,
        Option<&PlayerMeleeLoadout>,
        Option<&PlayerMeleeTeam>,
    )>,
    clients: Query<&LocalId, (With<Client>, With<Connected>)>,
    assets: Option<Res<AssetServer>>,
    mut meshes: Option<ResMut<Assets<Mesh>>>,
    mut ui: PreviewUi,
    mut knights: Query<(&mut MeleePreviewKnight, &mut Transform)>,
    mut slot_tfs: Query<&mut Transform, Without<MeleePreviewKnight>>,
    mut commands: Commands,
) {
    let you = local_peer_id(&clients);
    let me = you.and_then(|you| players.iter().find(|(p, ..)| p.id == you));
    let picked = me.and_then(|(_, l, _)| l.map(|l| l.0)).unwrap_or_default();
    let teams_on = melee_teams_enabled(settings.as_deref().copied());
    let tint_color =
        if teams_on && let Some(team) = me.and_then(|(_, _, t)| t.and_then(|t| t.0.team())) {
            team.color()
        } else {
            me.map_or(player_color(0), |(p, ..)| player_color(p.color))
        };

    // Update showcase UI text and stat bars (works in both real runs and headless tests).
    let title = picked.name();
    for mut text in &mut ui.titles {
        if text.0 != title {
            text.0 = title.into();
        }
    }
    let gear_str = loadout_gear_line(picked);
    for mut text in &mut ui.gears {
        if text.0 != gear_str {
            text.0.clone_from(&gear_str);
        }
    }
    let ratings = LoadoutRatings::for_loadout(picked);
    for (&bar, mut node) in &mut ui.bars {
        let frac = match bar {
            MeleeStatBar::Damage => ratings.damage,
            MeleeStatBar::Reach => ratings.reach,
            MeleeStatBar::Speed => ratings.speed,
            MeleeStatBar::Guard => ratings.guard,
        };
        let target = percent((frac * 100.0).round());
        if node.width != target {
            node.width = target;
        }
    }

    // Update and gently animate the 3D knight showcase rig.
    let dt = time.as_deref().map_or(0.0, Time::delta_secs);
    let elapsed = time.as_deref().map_or(0.0, Time::elapsed_secs);
    let layer = preview_layer();

    for (mut knight, mut root_tf) in &mut knights {
        let changed_loadout = knight.shown_loadout != Some(picked);
        let changed_color = knight.shown_color != Some(tint_color);
        if (changed_loadout || changed_color)
            && let (Some(assets), Some(meshes)) = (assets.as_deref(), meshes.as_deref_mut())
        {
            let tint = TeamColorTint::new(tint_color).with_finish(MaterialFinish::PolishedMetal);
            if changed_color || knight.shown_loadout.is_none() {
                attach_glb_or_mesh(
                    &mut commands,
                    assets,
                    knight.torso_slot,
                    KNIGHT_GLB_PATH,
                    tint,
                    || meshes.add(fallback_torso_model(tint_color).build()),
                    knight.fallback_mat.clone(),
                );
                commands.entity(knight.torso_slot).insert(layer.clone());
                for leg_slot in [knight.left_leg_slot, knight.right_leg_slot] {
                    attach_glb_or_mesh(
                        &mut commands,
                        assets,
                        leg_slot,
                        KNIGHT_LEG_GLB_PATH,
                        tint,
                        || meshes.add(fallback_leg_model().build()),
                        knight.fallback_mat.clone(),
                    );
                    commands.entity(leg_slot).insert(layer.clone());
                }
            }

            let weapon = picked.weapon();
            attach_glb_or_mesh(
                &mut commands,
                assets,
                knight.weapon_slot,
                weapon_glb_path(weapon),
                tint,
                || meshes.add(weapon_model(weapon).build()),
                knight.fallback_mat.clone(),
            );
            commands.entity(knight.weapon_slot).insert(layer.clone());
            if let Ok(mut w_tf) = slot_tfs.get_mut(knight.weapon_slot) {
                *w_tf = preview_weapon_transform(weapon);
            }

            if let Some(shield) = picked.shield() {
                attach_glb_or_mesh(
                    &mut commands,
                    assets,
                    knight.shield_slot,
                    shield_glb_path(shield),
                    tint,
                    || meshes.add(shield_model(shield, tint_color).build()),
                    knight.fallback_mat.clone(),
                );
                commands.entity(knight.shield_slot).insert(layer.clone());
                if let Ok(mut s_tf) = slot_tfs.get_mut(knight.shield_slot) {
                    *s_tf = preview_shield_transform(shield);
                }
            } else {
                clear_model(&mut commands, knight.shield_slot);
            }

            if knight.shown_loadout.is_some() && changed_loadout {
                // Brief triumphant spin flourish when swapping loadouts!
                knight.spin_boost = 4.2;
            }
            knight.shown_loadout = Some(picked);
            knight.shown_color = Some(tint_color);
        }

        // Smooth continuous turntable rotation + subtle idle breath.
        knight.spin_boost *= (-5.5 * dt).exp();
        knight.yaw += (0.55 + knight.spin_boost) * dt;
        // Knight faces -Z in local space; offset by π so it starts facing the portrait camera (+Z).
        root_tf.rotation = Quat::from_rotation_y(std::f32::consts::PI + knight.yaw);
        root_tf.translation.y = 0.90 + (elapsed * 2.2).sin() * 0.025;
    }
}
