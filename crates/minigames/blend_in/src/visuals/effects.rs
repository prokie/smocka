//! What happens on the square, made visible: the bell over a stop where someone ran their errand,
//! dust under a pounce, who knocked over whom, and the stars someone sees after knocking over one of
//! the townsfolk.

use std::f32::consts::TAU;

use bevy::light::NotShadowCaster;
use bevy::prelude::*;
use bevy::world_serialization::WorldAssetRoot;
use lightyear::prelude::input::native::InputMarker;
use lightyear::prelude::{Client, Connected, LocalId};

use super::markers::height_of;
use super::{above, facing};
use crate::PHASE;
use crate::blend_input::BlendInput;
use crate::config::{BLUNDER_POINTS, CATCH_POINTS, ERRAND_POINTS, FIGURE_HEIGHT};
use crate::errands::ErrandDone;
use crate::figure::{Doing, Figure, FigureState, Unmasked};
use crate::round::Scoreboard;
use crate::square::Stop;
use smocka_shared::minigames::bursts::{Bursts, PuffBurst, SparkSpray};
use smocka_shared::minigames::gltf_models::{TeamColorTint, load_glb_scene};
use smocka_shared::minigames::impact::{Impact, unfrozen};
use smocka_shared::minigames::model::Model;
use smocka_shared::players::{local_peer_id, player_color};
use smocka_shared::ui::callouts::{TextEffect, WorldPopupSpec, spawn_world_popup};

const BELL_COLOR: Color = Color::srgb(1.0, 0.84, 0.36);
const GAIN_COLOR: Color = Color::srgb(0.56, 1.0, 0.56);
const BLUNDER_COLOR: Color = Color::srgb(1.0, 0.52, 0.42);
const STAR_COLOR: Color = Color::linear_rgb(3.2, 1.7, 0.10);
const DUST_COLOR: Color = Color::srgba(0.86, 0.79, 0.68, 0.60);

/// How long a bell is out, in seconds, how far it swings, in radians, and how many times a second.
const BELL_LASTS: f32 = 2.0;
const BELL_SWING: f32 = 0.75;
const BELL_RATE: f32 = 2.2;
/// How large it is next to its model, so nobody misses it.
const BELL_SIZE: f32 = 2.1;

/// How many stars circle someone who's dazed, how far out, and how fast, in radians per second.
const STARS: usize = 4;
const STARS_OUT: f32 = 0.36;
const STARS_TURN: f32 = 4.5;

/// A bell rang: someone ran their errand at `stop`.
#[derive(Event, Debug, Clone, Copy)]
pub struct BellRang {
    pub stop: Stop,
}

/// This player ran their errand.
#[derive(Event, Debug, Clone, Copy)]
pub struct OwnErrandDone;

/// Someone pounced. `own` if it was this player.
#[derive(Event, Debug, Clone, Copy)]
pub struct Pounced {
    pub own: bool,
}

/// The bell over a stop: out of sight unless it rang less than [`BELL_LASTS`] seconds ago.
#[derive(Component)]
struct Bell {
    stop: Stop,
    rung: Option<f32>,
}

/// On a figure: what it was doing when it was last looked at.
#[derive(Component)]
struct WasDoing(Doing);

/// The stars round the head of whoever is dazed.
#[derive(Component)]
struct Stars {
    over: Entity,
}

#[derive(Resource)]
struct StarModel {
    mesh: Handle<Mesh>,
    material: Handle<StandardMaterial>,
}

/// Shows them.
pub(super) struct EffectsPlugin;

impl Plugin for EffectsPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(OnEnter(PHASE), (spawn_bells, make_star));
        app.add_systems(OnExit(PHASE), |mut commands: Commands| {
            commands.remove_resource::<StarModel>();
        });
        app.add_systems(
            Update,
            (
                swing_bells.run_if(unfrozen),
                watch_what_they_do,
                circle_stars,
                cheer_own_errand,
            )
                .run_if(in_state(PHASE)),
        );
        app.add_observer(ring_bell);
        app.add_observer(show_someone_knocked_over);
    }
}

fn spawn_bells(assets: Res<AssetServer>, mut commands: Commands) {
    let Some(scene) = load_glb_scene(&assets, "minigames/blend_in/bell.glb") else {
        return;
    };
    for stop in Stop::ALL {
        commands.spawn((
            Bell { stop, rung: None },
            WorldAssetRoot(scene.clone()),
            TeamColorTint::NONE.without_shadow(),
            Transform::from_translation(bell_place(stop)),
            Visibility::Hidden,
            DespawnOnExit(PHASE),
        ));
    }
}

/// Where a stop's bell hangs.
fn bell_place(stop: Stop) -> Vec3 {
    above(stop.landmark(), height_of(stop) + 1.6)
}

fn make_star(
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut commands: Commands,
) {
    let mut star = Model::default();
    // Two flat diamonds and a middle, which looks like a star from any side.
    for turn in [0.0, TAU / 4.0] {
        star.add(
            Cuboid::new(0.06, 0.23, 0.06),
            Color::WHITE,
            Transform::from_rotation(Quat::from_rotation_z(turn)),
        );
    }
    star.add(
        Cuboid::from_length(0.115),
        Color::WHITE,
        Transform::from_rotation(Quat::from_rotation_z(TAU / 8.0)),
    );
    commands.insert_resource(StarModel {
        mesh: meshes.add(star.build()),
        material: materials.add(StandardMaterial {
            base_color: STAR_COLOR,
            unlit: true,
            ..default()
        }),
    });
}

fn ring_bell(
    trigger: On<Add<ErrandDone>>,
    done: Query<&ErrandDone>,
    mut bells: Query<&mut Bell>,
    mut bursts: Bursts,
    mut commands: Commands,
) {
    let Ok(ErrandDone { stop }) = done.get(trigger.entity).copied() else {
        return;
    };
    for mut bell in &mut bells {
        if bell.stop == stop {
            bell.rung = Some(0.0);
        }
    }
    spawn_world_popup(
        &mut commands,
        PHASE,
        WorldPopupSpec::new("Ding!", bell_place(stop) + Vec3::Y * 0.4, BELL_COLOR)
            .with_font_size(18.0)
            .with_rise_speed(0.4)
            .with_effect(TextEffect::pop_wave()),
    );
    let at = bell_place(stop) - Vec3::Y * 0.6;
    bursts.sparks(
        at,
        BELL_COLOR,
        SparkSpray {
            count: 12,
            speed: 3.4,
            gravity: 7.0,
            lasts: 0.7,
        },
    );
    let (middle, radius) = stop.spot();
    bursts.ring(
        above(middle, 0.05),
        BELL_COLOR.with_alpha(0.75),
        (radius * 0.5, radius * 1.25),
        0.6,
    );
    commands.trigger(BellRang { stop });
}

fn swing_bells(time: Res<Time>, mut bells: Query<(&mut Bell, &mut Transform, &mut Visibility)>) {
    for (mut bell, mut transform, mut visibility) in &mut bells {
        let Some(age) = bell.rung else {
            continue;
        };
        let age = age + time.delta_secs();
        if age >= BELL_LASTS {
            bell.rung = None;
            visibility.set_if_neq(Visibility::Hidden);
            continue;
        }
        bell.rung = Some(age);
        visibility.set_if_neq(Visibility::Inherited);
        let (size, swing) = bell_pose(age);
        transform.scale = Vec3::splat(size * BELL_SIZE);
        transform.rotation = Quat::from_rotation_z(swing);
    }
}

/// How large a bell is `age` seconds after it was rung, from 0 to 1 and a little over as it pops up,
/// and how far it has swung.
fn bell_pose(age: f32) -> (f32, f32) {
    let up = (age / 0.18).min(1.0);
    let over = 1.0 + 0.25 * (up * std::f32::consts::PI).sin();
    let down = ((BELL_LASTS - age) / 0.22).clamp(0.0, 1.0);
    let calm = (1.0 - age / BELL_LASTS).max(0.0);
    let swing = (age * BELL_RATE * TAU).sin() * BELL_SWING * calm;
    (up * over * down, swing)
}

type Watched<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static FigureState,
        Option<&'static mut WasDoing>,
        Has<InputMarker<BlendInput>>,
    ),
    With<Figure>,
>;

/// Raise dust when someone pounces, and show stars when someone is dazed.
fn watch_what_they_do(
    mut figures: Watched,
    star: Option<Res<StarModel>>,
    mut bursts: Bursts,
    mut commands: Commands,
) {
    for (entity, state, was, own) in &mut figures {
        let Some(mut was) = was else {
            commands.entity(entity).insert(WasDoing(state.doing));
            continue;
        };
        let before = was.0;
        if before == state.doing {
            continue;
        }
        was.0 = state.doing;
        let begins = |is: fn(&Doing) -> bool| is(&state.doing) && !is(&before);
        if begins(|doing| matches!(doing, Doing::Pouncing { .. })) {
            bursts.puffs(
                above(state.position, 0.12),
                DUST_COLOR,
                PuffBurst {
                    count: 9,
                    speed: 2.3,
                    spread_y: 0.8,
                    drag: 3.5,
                    lift: 0.3,
                    scale: (0.22, 0.60),
                    lasts: 0.55,
                },
            );
            commands.trigger(Pounced { own });
        }
        if begins(|doing| matches!(doing, Doing::Dazed { .. }))
            && let Some(star) = &star
        {
            commands
                .spawn((
                    Stars { over: entity },
                    Transform::from_translation(above(state.position, FIGURE_HEIGHT + 0.22)),
                    Visibility::default(),
                    DespawnOnExit(PHASE),
                ))
                .with_children(|stars| {
                    for index in 0..STARS {
                        let way = Vec2::from_angle(index as f32 * TAU / STARS as f32);
                        stars.spawn((
                            Mesh3d(star.mesh.clone()),
                            MeshMaterial3d(star.material.clone()),
                            NotShadowCaster,
                            Transform::from_translation(above(way * STARS_OUT, 0.0))
                                .with_rotation(facing(way)),
                        ));
                    }
                });
        }
    }
}

/// Keep the stars going round whoever sees them, as long as they do.
fn circle_stars(
    time: Res<Time>,
    figures: Query<(&FigureState, &Transform), Without<Stars>>,
    mut stars: Query<(Entity, &Stars, &mut Transform)>,
    mut commands: Commands,
) {
    for (entity, over, mut transform) in &mut stars {
        match figures.get(over.over) {
            Ok((state, figure)) if matches!(state.doing, Doing::Dazed { .. }) => {
                let now = time.elapsed_secs();
                transform.translation = figure.translation
                    + Vec3::Y * (FIGURE_HEIGHT + 0.22 + 0.04 * (now * 6.0).sin());
                transform.rotation = Quat::from_rotation_y(now * STARS_TURN % TAU);
            }
            _ => commands.entity(entity).despawn(),
        }
    }
}

/// Tell this player when they've run an errand. Only they see it: it's over their own head.
fn cheer_own_errand(
    boards: Query<&Scoreboard, Changed<Scoreboard>>,
    local_client: Query<&LocalId, (With<Client>, With<Connected>)>,
    own: Query<&FigureState, With<InputMarker<BlendInput>>>,
    mut before: Local<u32>,
    mut commands: Commands,
) {
    let Some(board) = boards.iter().next() else {
        return;
    };
    let errands = local_peer_id(&local_client)
        .and_then(|local| board.entry(local))
        .map_or(0, |entry| entry.errands);
    let ran_one = errands > *before;
    // Back to none as the next round starts.
    *before = errands;
    if !ran_one {
        return;
    }
    if let Some(state) = own.iter().next() {
        spawn_world_popup(
            &mut commands,
            PHASE,
            WorldPopupSpec::new(
                format!("+{ERRAND_POINTS}"),
                above(state.position, FIGURE_HEIGHT + 0.9),
                GAIN_COLOR,
            )
            .with_font_size(26.0)
            .with_effect(TextEffect::pop_wave()),
        );
    }
    commands.trigger(OwnErrandDone);
}

/// Show how hard someone was knocked over, and what it got whoever did it.
fn show_someone_knocked_over(
    trigger: On<Add<Unmasked>>,
    figures: Query<(&FigureState, &Unmasked)>,
    local_client: Query<&LocalId, (With<Client>, With<Connected>)>,
    mut impact: ResMut<Impact>,
    mut bursts: Bursts,
    mut commands: Commands,
) {
    let Ok((state, unmasked)) = figures.get(trigger.entity) else {
        return;
    };
    let local = local_peer_id(&local_client);
    let involved = Some(unmasked.by.player) == local
        || unmasked
            .was
            .as_ref()
            .is_some_and(|was| Some(was.player) == local);
    let chest = above(state.position, FIGURE_HEIGHT * 0.6);
    let (points, color) = if unmasked.was.is_some() {
        (format!("+{CATCH_POINTS}"), GAIN_COLOR)
    } else {
        (format!("-{BLUNDER_POINTS}"), BLUNDER_COLOR)
    };
    if let Some(was) = &unmasked.was {
        impact.knockout(if involved { 0.65 } else { 0.35 });
        bursts.light(chest, Color::linear_rgb(5.0, 4.2, 2.6), (0.3, 1.3), 0.18);
        bursts.confetti(chest, 26, 5.0, Some(player_color(was.color)));
    } else {
        impact.hitstop(0.05, if involved { 0.40 } else { 0.18 });
        bursts.light(chest, Color::linear_rgb(3.5, 2.6, 2.0), (0.2, 0.9), 0.15);
    }
    spawn_world_popup(
        &mut commands,
        PHASE,
        WorldPopupSpec::new(points, above(state.position, FIGURE_HEIGHT + 1.7), color)
            .with_font_size(24.0)
            .with_effect(TextEffect::pop_wave()),
    );
}

#[cfg(test)]
mod tests {
    use super::{BELL_LASTS, bell_pose};

    #[test]
    fn a_bell_pops_up_swings_and_goes_away() {
        assert!(bell_pose(0.0).0.abs() < 1e-6);
        assert!((bell_pose(1.0).0 - 1.0).abs() < 1e-3);
        assert!(bell_pose(BELL_LASTS).0.abs() < 1e-6);
        assert!((0..20).any(|step| bell_pose(step as f32 * 0.05).1 > 0.4));
        assert!((0..20).any(|step| bell_pose(step as f32 * 0.05).1 < -0.4));
    }
}
