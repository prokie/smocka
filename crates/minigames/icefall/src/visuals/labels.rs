//! What floats over heads: friends' names and health, how close someone knocked out is to getting
//! up, the health of whatever takes more than a few blows, and arrows at the edge of the screen to
//! what needs help.

use avian3d::physics_transform::PhysicsTransformSystems;
use bevy::prelude::*;

use crate::PHASE;
use crate::body::{Hero, Vitals};
use crate::config::PLAYER_HEIGHT;
use crate::foes::{Foe, FoeHealth, FoeKind, FoeState};
use crate::fortress::{BELL, GATE, GATE_HEIGHT, HEARTFIRE};
use crate::happenings::{Happened, Happening};
use crate::hazards::{Hazard, HazardKind};
use crate::round::Siege;
use crate::spectate::Watched;
use smocka_shared::camera::GameplayCamera;
use smocka_shared::emotes::EmoteAnchor;
use smocka_shared::minigames::world_bar::{
    WorldBar, WorldBarMaterial, WorldBarMesh, health_bar_color, spawn_world_bar,
};
use smocka_shared::players::player_color;
use smocka_shared::ui::hud::HUD_SHADOW;
use smocka_shared::ui::scale::{WorldLabelPlacement, place_world_label};
use smocka_shared::ui::waypoints::{OffscreenWaypoint, ProjectWaypoints, spawn_waypoint};

const REVIVAL_COLOR: Color = Color::srgb(0.45, 0.95, 1.0);
const FROST_COLOR: Color = Color::srgb(0.40, 0.80, 1.0);
const CROWN_COLOR: Color = Color::srgb(1.0, 0.78, 0.36);
/// A Chanter's own colour, for it to stand out: the others are only half as bad without it.
const SONG_COLOR: Color = Color::srgb(0.80, 0.50, 1.0);
/// How long a warning about the gate or the Heartfire points to it, in seconds.
const WARNING_SECS: f32 = 3.0;

#[derive(Component)]
struct NameTag(Entity);

#[derive(Component, Clone, Copy)]
enum Bar {
    Hero(Entity),
    Foe(Entity),
}

#[derive(Component, Clone, Copy, PartialEq)]
enum Pointer {
    Friend(Entity),
    Gate,
    Heartfire,
    Bell,
    Pit(Entity),
}

/// How much longer the arrows to the gate and the Heartfire are shown, in seconds.
#[derive(Resource, Default)]
struct Warnings {
    gate: f32,
    heartfire: f32,
}

pub(super) struct LabelsPlugin;

impl Plugin for LabelsPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Warnings>();
        app.add_systems(OnEnter(PHASE), point_things_out);
        app.add_observer(warn);
        app.add_systems(
            Update,
            (label_heroes, label_foes, label_pits, anchor_emotes).run_if(in_state(PHASE)),
        );
        app.add_systems(
            PostUpdate,
            (
                (place_bars, point_to_help.before(ProjectWaypoints))
                    .after(PhysicsTransformSystems::PositionToTransform)
                    .before(TransformSystems::Propagate),
                place_names.after(TransformSystems::Propagate),
            )
                .run_if(in_state(PHASE)),
        );
    }
}

fn warn(trigger: On<Happened>, mut warnings: ResMut<Warnings>) {
    match trigger.event().0 {
        Happening::GateHit | Happening::GateBroke => warnings.gate = WARNING_SECS,
        Happening::HeartHit => warnings.heartfire = WARNING_SECS,
        _ => {}
    }
}

fn point_things_out(mut warnings: ResMut<Warnings>, mut commands: Commands) {
    *warnings = Warnings::default();
    for (pointer, label, color) in [
        (Pointer::Gate, "GATE", Color::srgb(1.0, 0.62, 0.30)),
        (
            Pointer::Heartfire,
            "HEARTFIRE",
            Color::srgb(1.0, 0.42, 0.26),
        ),
        (Pointer::Bell, "RING THE BELL", Color::srgb(1.0, 0.86, 0.42)),
    ] {
        let waypoint = OffscreenWaypoint::new(label, color).with_distance();
        let entity = spawn_waypoint(&mut commands, PHASE, waypoint);
        commands.entity(entity).insert(pointer);
    }
}

fn label_heroes(
    heroes: Query<(Entity, &Hero), Added<Hero>>,
    mesh: Option<Res<WorldBarMesh>>,
    mut materials: Option<ResMut<Assets<WorldBarMaterial>>>,
    mut commands: Commands,
) {
    for (entity, hero) in &heroes {
        let color = player_color(hero.color);
        commands.spawn((
            NameTag(entity),
            Text::new(hero.name.clone()),
            TextFont::from_font_size(14.0),
            TextColor(color),
            HUD_SHADOW,
            Node {
                position_type: PositionType::Absolute,
                ..default()
            },
            Visibility::Hidden,
            DespawnOnExit(PHASE),
        ));
        let waypoint = OffscreenWaypoint::new(hero.name.clone(), color).with_distance();
        let waypoint = spawn_waypoint(&mut commands, PHASE, waypoint);
        commands.entity(waypoint).insert(Pointer::Friend(entity));
        if let (Some(mesh), Some(materials)) = (mesh.as_deref(), materials.as_deref_mut()) {
            let bar = WorldBar::new(Vec2::new(0.86, 0.10), health_bar_color(1.0));
            let bar = spawn_world_bar(&mut commands, mesh, materials, bar, Vec3::ZERO, PHASE);
            commands.entity(bar).insert(Bar::Hero(entity));
        }
    }
}

/// An arrow to where something digs its way into the keep.
fn label_pits(hazards: Query<(Entity, &Hazard), Added<Hazard>>, mut commands: Commands) {
    for (entity, hazard) in &hazards {
        if hazard.kind == HazardKind::Pit {
            let waypoint = OffscreenWaypoint::new("DIGGING", Color::srgb(1.0, 0.45, 0.25));
            let waypoint = spawn_waypoint(&mut commands, PHASE, waypoint.with_distance());
            commands.entity(waypoint).insert(Pointer::Pit(entity));
        }
    }
}

/// Small ones go down too fast for it to matter, and the Colossus has the top of the screen.
fn label_foes(
    foes: Query<(Entity, &Foe), Added<Foe>>,
    mesh: Option<Res<WorldBarMesh>>,
    mut materials: Option<ResMut<Assets<WorldBarMaterial>>>,
    mut commands: Commands,
) {
    let (Some(mesh), Some(materials)) = (mesh, materials.as_deref_mut()) else {
        return;
    };
    for (entity, foe) in &foes {
        let tough = matches!(
            foe.kind,
            FoeKind::Brute | FoeKind::Spitter | FoeKind::Chanter | FoeKind::Rumbler
        );
        if tough || foe.champion {
            let wide = foe.stats().radius * 1.5;
            let color = match foe.kind {
                _ if foe.champion => CROWN_COLOR,
                FoeKind::Chanter => SONG_COLOR,
                _ => FROST_COLOR,
            };
            let bar = WorldBar::new(Vec2::new(wide, 0.10), color);
            let bar = spawn_world_bar(&mut commands, &mesh, materials, bar, Vec3::ZERO, PHASE);
            commands.entity(bar).insert(Bar::Foe(entity));
        }
    }
}

fn anchor_emotes(heroes: Query<(Entity, &Hero), Added<Hero>>, mut commands: Commands) {
    for (entity, hero) in &heroes {
        commands
            .entity(entity)
            .insert(EmoteAnchor::head_3d(hero.owner, PLAYER_HEIGHT + 0.45));
    }
}

fn place_bars(
    watched: Res<Watched>,
    heroes: Query<(&Hero, &Vitals, &Transform), Without<Bar>>,
    foes: Query<(&Foe, &FoeHealth, &FoeState)>,
    mut bars: Query<(Entity, &Bar, &mut WorldBar, &mut Transform, &mut Visibility)>,
    mut commands: Commands,
) {
    for (entity, kind, mut bar, mut place, mut visibility) in &mut bars {
        let shown = match *kind {
            Bar::Hero(hero) => {
                let Ok((hero, vitals, at)) = heroes.get(hero) else {
                    commands.entity(entity).despawn();
                    continue;
                };
                if vitals.is_up() {
                    let share = vitals.health / vitals.max;
                    bar.set_fill(share);
                    bar.fill_color = health_bar_color(share);
                    place.translation = at.translation + Vec3::Y * (PLAYER_HEIGHT * 0.5 + 0.42);
                    Some(hero.owner) != watched.0
                } else {
                    bar.reset_fill(vitals.revival);
                    bar.fill_color = REVIVAL_COLOR;
                    place.translation = at.translation + Vec3::Y * 0.35;
                    vitals.revival > 0.0
                }
            }
            Bar::Foe(foe) => {
                let Ok((foe, health, state)) = foes.get(foe) else {
                    commands.entity(entity).despawn();
                    continue;
                };
                bar.set_fill(health.0 / foe.max_health);
                let crown = if foe.champion { 0.55 } else { 0.0 };
                let up = foe.stats().height + 0.45 + crown;
                place.translation = state.position + Vec3::Y * up;
                health.0 < foe.max_health
            }
        };
        visibility.set_if_neq(if shown {
            Visibility::Inherited
        } else {
            Visibility::Hidden
        });
    }
}

#[allow(clippy::too_many_arguments)]
fn point_to_help(
    time: Res<Time>,
    watched: Res<Watched>,
    siege: Option<Single<&Siege>>,
    heroes: Query<(&Hero, &Vitals, &Transform)>,
    hazards: Query<&Hazard>,
    mut warnings: ResMut<Warnings>,
    mut pointers: Query<(Entity, &Pointer, &mut OffscreenWaypoint)>,
    mut commands: Commands,
) {
    let dt = time.delta_secs();
    warnings.gate = (warnings.gate - dt).max(0.0);
    warnings.heartfire = (warnings.heartfire - dt).max(0.0);
    let siege = siege.as_deref().copied();
    for (entity, pointer, mut waypoint) in &mut pointers {
        let (at, enabled) = match *pointer {
            Pointer::Friend(friend) => {
                let Ok((hero, vitals, at)) = heroes.get(friend) else {
                    commands.entity(entity).despawn();
                    continue;
                };
                let down = !vitals.is_up() && Some(hero.owner) != watched.0;
                (at.translation, down)
            }
            Pointer::Gate => {
                let gone = siege.is_some_and(|siege| siege.gate_broken);
                let at = GATE.center().with_y(GATE_HEIGHT * 0.6);
                (at, gone || warnings.gate > 0.0)
            }
            Pointer::Heartfire => (HEARTFIRE + Vec3::Y * 2.0, warnings.heartfire > 0.0),
            Pointer::Bell => {
                let ready = siege.is_some_and(|siege| siege.bell >= 1.0);
                (BELL + Vec3::Y * 3.0, ready)
            }
            Pointer::Pit(pit) => {
                let Ok(hazard) = hazards.get(pit) else {
                    commands.entity(entity).despawn();
                    continue;
                };
                (hazard.at + Vec3::Y, true)
            }
        };
        waypoint.world_pos = at;
        if waypoint.enabled != enabled {
            waypoint.enabled = enabled;
        }
    }
}

fn place_names(
    watched: Res<Watched>,
    heroes: Query<(&Hero, &Vitals, &GlobalTransform)>,
    cameras: Query<(&Camera, &GlobalTransform), With<GameplayCamera>>,
    scale: Res<UiScale>,
    mut tags: Query<(Entity, &NameTag, &mut Text, &mut Node, &mut Visibility)>,
    mut commands: Commands,
) {
    let camera = cameras.iter().next();
    for (entity, NameTag(hero), mut text, mut node, mut visibility) in &mut tags {
        let Ok((hero, vitals, at)) = heroes.get(*hero) else {
            commands.entity(entity).despawn();
            continue;
        };
        let Some((camera, camera_at)) = camera.filter(|_| Some(hero.owner) != watched.0) else {
            visibility.set_if_neq(Visibility::Hidden);
            continue;
        };
        let (up, label) = if vitals.is_up() {
            (PLAYER_HEIGHT * 0.5 + 0.62, hero.name.clone())
        } else {
            (0.55, format!("{} is down!", hero.name))
        };
        if text.0 != label {
            text.0 = label;
        }
        let placement = WorldLabelPlacement {
            world_pos: at.translation() + Vec3::Y * up,
            offset: Vec2::new(-28.0, -16.0),
            max_distance: None,
        };
        place_world_label(
            camera,
            camera_at,
            &scale,
            placement,
            &mut node,
            &mut visibility,
            None,
        );
    }
}
