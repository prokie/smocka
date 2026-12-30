//! The heads of Curve Fever's curves: glowing balls that light up the floor, with an arrow where
//! they're going, a ring round them while a power-up works on them, and their player's name at
//! the start of a round.

use std::f32::consts::FRAC_PI_2;

use bevy::light::NotShadowCaster;
use bevy::prelude::*;
use lightyear::prelude::{DisableReplicateHierarchy, LocalTimeline, Tick};

use super::{CaptionText, fade_caption, spawn_caption};
use crate::PHASE;
use crate::config::HEAD_RADIUS;
use crate::curve::{CurveAlive, CurveEffects, CurveHead, CurveState, SNAP_DISTANCE};
use smocka_shared::emotes::EmoteAnchor;
use smocka_shared::minigames::countdown::StartTick;
use smocka_shared::minigames::effect_materials::EffectMaterials;
use smocka_shared::minigames::impact::unfrozen;
use smocka_shared::minigames::lighting::brighter;
use smocka_shared::minigames::smoothing::{
    PreviousTick, Smoothed, remember_previous_tick, smoothed,
};
use smocka_shared::minigames::tabletop::{
    Pinned, PlacePinned, WORLD_SCALE, facing, from_world, to_world,
};
use smocka_shared::players::player_color;

/// A little larger than what crashes, so its glow doesn't hide where it is.
const BALL_RADIUS: f32 = (HEAD_RADIUS + 0.7) * WORLD_SCALE;
/// How much brighter than its player's colour a head is.
const BALL_GLOW: f32 = 5.0;
/// How much of a head is left to see while it leaves no trail, and once it has crashed.
const FAINT: f32 = 0.6;
const CRASHED: f32 = 0.35;

/// How much a head lights up the floor, in lumens, and how far, in metres.
const LIGHT: f32 = 14_000.0;
const LIGHT_RANGE: f32 = 2.2;
const LIGHT_HEIGHT: f32 = 0.3;

/// The arrow's length and width, and how far ahead its middle is, in world units: large during the
/// countdown, so players see where they'll go, and small after.
const COUNTDOWN_ARROW: (Vec2, f32) = (Vec2::new(12.0, 10.0), HEAD_RADIUS + 8.5);
const PLAY_ARROW: (Vec2, f32) = (Vec2::new(6.0, 5.5), HEAD_RADIUS + 2.8);
/// How thick it is, in metres.
const ARROW_THICKNESS: f32 = 0.05;
const ARROW_GLOW: f32 = 3.0;

const RING_RADIUS: f32 = 0.22;
const RING_THICKNESS: f32 = 0.02;
const RING_GLOW: f32 = 3.0;
const GHOST_COLOR: Color = Color::srgb(0.55, 0.96, 1.0);
const WRAP_COLOR: Color = Color::srgb(0.35, 0.72, 1.0);
const SPEED_COLOR: Color = Color::srgb(1.0, 0.85, 0.25);
const SLOW_COLOR: Color = Color::srgb(0.42, 0.95, 0.55);
const DEBUFF_COLOR: Color = Color::srgb(1.0, 0.32, 0.48);

const NAME_FONT_SIZE: f32 = 18.0;
/// How far up from a head its name is, in world units: clear of the arrow, whichever way it points.
const NAME_OFFSET_Y: f32 = 23.0;
/// A name fades out between these distances from the start.
const NAME_FADE_START_DIST: f32 = 55.0;
const NAME_FADE_END_DIST: f32 = 115.0;

/// The arrow on a head.
#[derive(Component)]
struct Arrow;

/// The ring round a head, for the effects on it.
#[derive(Component)]
struct EffectRing;

/// The name over `head`.
#[derive(Component)]
struct HeadName {
    head: Entity,
}

/// Draws the heads.
pub(super) struct HeadsPlugin;

impl Plugin for HeadsPlugin {
    fn build(&self, app: &mut App) {
        app.add_observer(add_head_model);
        app.add_systems(
            FixedFirst,
            remember_previous_tick::<CurveState>.run_if(in_state(PHASE)),
        );
        app.add_systems(
            Update,
            (
                color_heads,
                point_arrows,
                show_effect_rings,
                sync_emote_anchors,
            )
                .run_if(in_state(PHASE))
                .run_if(unfrozen),
        );
        app.add_systems(
            PostUpdate,
            (sync_head_transform, place_names)
                .chain()
                .before(PlacePinned)
                .before(TransformSystems::Propagate)
                .run_if(in_state(PHASE))
                .run_if(unfrozen),
        );
    }
}

fn add_head_model(
    trigger: On<Add<CurveHead>>,
    heads: Query<(&CurveHead, &CurveState)>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut shared: ResMut<EffectMaterials>,
    mut commands: Commands,
) {
    let Ok((head, state)) = heads.get(trigger.entity) else {
        return;
    };
    let color = player_color(head.color);
    let glowing = shared.glowing(&mut materials, brighter(color, BALL_GLOW));
    let ring = Torus {
        major_radius: RING_RADIUS,
        minor_radius: RING_THICKNESS,
    };
    // Its tip along +x.
    let pointing = Quat::from_rotation_z(-FRAC_PI_2);
    commands.entity(trigger.entity).insert((
        Mesh3d(meshes.add(Sphere::new(BALL_RADIUS).mesh().uv(20, 14))),
        MeshMaterial3d(glowing.clone()),
        NotShadowCaster,
        head_place(state),
        EmoteAnchor::head_3d(head.owner, 0.9),
    ));
    // The curve is replicated: keep its parts on this peer.
    commands.entity(trigger.entity).with_children(|parent| {
        parent.spawn((
            Arrow,
            DisableReplicateHierarchy,
            Mesh3d(meshes.add(Cone::new(0.5, 1.0).mesh().resolution(24))),
            MeshMaterial3d(glowing.clone()),
            NotShadowCaster,
            Transform::from_rotation(pointing),
        ));
        parent.spawn((
            EffectRing,
            DisableReplicateHierarchy,
            Visibility::Hidden,
            Mesh3d(meshes.add(ring.mesh().minor_resolution(8).major_resolution(36))),
            MeshMaterial3d(glowing),
            NotShadowCaster,
            Transform::default(),
        ));
        parent.spawn((
            DisableReplicateHierarchy,
            PointLight {
                color,
                intensity: LIGHT,
                range: LIGHT_RANGE,
                shadow_maps_enabled: false,
                ..default()
            },
            Transform::from_xyz(0.0, LIGHT_HEIGHT, 0.0),
        ));
    });

    let over = to_world(state.position + Vec2::Y * NAME_OFFSET_Y, 0.0);
    let name = HeadName {
        head: trigger.entity,
    };
    spawn_caption(&mut commands, over, &head.name, NAME_FONT_SIZE, color, name);
}

fn head_place(state: &CurveState) -> Transform {
    Transform::from_translation(to_world(state.position, BALL_RADIUS))
        .with_rotation(facing(state.heading))
}

/// Draw each head between its last two ticks (see
/// [`smoothing`](smocka_shared::minigames::smoothing)).
pub(super) fn sync_head_transform(
    time: Res<Time<Fixed>>,
    mut curves: Query<Smoothed<CurveState>, With<CurveHead>>,
) {
    for (state, previous, mut transform) in &mut curves {
        let previous = previous.filter(|PreviousTick(previous)| {
            previous.position.distance(state.position) <= SNAP_DISTANCE
        });
        *transform = head_place(&smoothed(state, previous, time.overstep_fraction()));
    }
}

/// How much of a name shows after `distance` world units.
fn name_alpha(distance: f32) -> f32 {
    let faded = (distance - NAME_FADE_START_DIST) / (NAME_FADE_END_DIST - NAME_FADE_START_DIST);
    0.95 * (1.0 - faded.clamp(0.0, 1.0))
}

/// Keep names over their heads during the countdown and the launch, then fade them out so they
/// never hide trails.
fn place_names(
    heads: Query<(&Transform, &CurveState, &CurveAlive), With<CurveHead>>,
    mut names: Query<(Entity, &HeadName, &mut Pinned, &Children)>,
    mut texts: Query<CaptionText>,
    mut commands: Commands,
) {
    for (entity, name, mut pinned, children) in &mut names {
        let Ok((place, state, alive)) = heads.get(name.head) else {
            commands.entity(entity).despawn();
            continue;
        };
        let over = from_world(place.translation) + Vec2::Y * NAME_OFFSET_Y;
        pinned.at = to_world(over, 0.0);
        let alpha = if alive.0 {
            name_alpha(state.distance)
        } else {
            0.0
        };
        fade_caption(children, &mut texts, alpha);
    }
}

type HeadLook = (
    &'static CurveHead,
    &'static CurveState,
    &'static CurveAlive,
    &'static CurveEffects,
    &'static Children,
    &'static mut MeshMaterial3d<StandardMaterial>,
);

fn sync_emote_anchors(mut heads: Query<(&CurveAlive, &mut EmoteAnchor), With<CurveHead>>) {
    for (alive, mut anchor) in &mut heads {
        if anchor.active != alive.0 {
            anchor.active = alive.0;
        }
    }
}

/// Show at a glance who crashed, and who leaves no trail right now.
fn color_heads(
    timeline: Option<Res<LocalTimeline>>,
    mut heads: Query<HeadLook>,
    mut lights: Query<&mut PointLight>,
    mut shared: ResMut<EffectMaterials>,
    mut materials: ResMut<Assets<StandardMaterial>>,
) {
    let tick = timeline.map_or(Tick(0), |timeline| timeline.tick());
    for (head, state, alive, effects, children, mut material) in &mut heads {
        let color = player_color(head.color);
        let faint = effects.is_ghost(tick) || !state.is_drawing();
        let wanted = if !alive.0 {
            shared.fading(&mut materials, color, CRASHED)
        } else if faint {
            shared.fading(&mut materials, brighter(color, BALL_GLOW * 0.5), FAINT)
        } else {
            shared.glowing(&mut materials, brighter(color, BALL_GLOW))
        };
        material.set_if_neq(MeshMaterial3d(wanted));
        let light = if alive.0 { LIGHT } else { 0.0 };
        for child in children {
            if let Ok(mut shining) = lights.get_mut(*child)
                && (shining.intensity - light).abs() > 1.0
            {
                shining.intensity = light;
            }
        }
    }
}

type ArrowParts = (
    &'static ChildOf,
    &'static mut Transform,
    &'static mut Visibility,
    &'static mut MeshMaterial3d<StandardMaterial>,
);

/// Point out where everyone's going: large, white and pulsing until the round starts, then small
/// and in their own colour.
fn point_arrows(
    time: Res<Time>,
    timeline: Option<Res<LocalTimeline>>,
    start: Option<Single<&StartTick>>,
    heads: Query<(&CurveHead, &CurveAlive)>,
    mut arrows: Query<ArrowParts, With<Arrow>>,
    mut shared: ResMut<EffectMaterials>,
    mut materials: ResMut<Assets<StandardMaterial>>,
) {
    let tick = timeline.map_or(Tick(0), |timeline| timeline.tick());
    let started = start.is_some_and(|start| start.has_started(tick));
    let pulse = 1.0 + 0.14 * (time.elapsed_secs() * 6.0).sin();
    for (child_of, mut transform, mut visibility, mut material) in &mut arrows {
        let Ok((head, alive)) = heads.get(child_of.parent()) else {
            continue;
        };
        if !alive.0 {
            visibility.set_if_neq(Visibility::Hidden);
            continue;
        }
        visibility.set_if_neq(Visibility::Inherited);
        let ((size, ahead), color, pulse) = if started {
            (PLAY_ARROW, player_color(head.color), 1.0)
        } else {
            (COUNTDOWN_ARROW, Color::WHITE, pulse)
        };
        transform.translation.x = ahead * WORLD_SCALE;
        // Its own `y` is along it.
        let size = size * WORLD_SCALE * pulse;
        transform.scale = Vec3::new(ARROW_THICKNESS, size.x, size.y);
        let wanted = shared.glowing(&mut materials, brighter(color, ARROW_GLOW));
        material.set_if_neq(MeshMaterial3d(wanted));
    }
}

/// The colour of the ring for `effects` on `tick`, if any: the ones to watch out for first.
fn effect_color(effects: CurveEffects, tick: Tick) -> Option<Color> {
    if effects.is_inverted(tick) || effects.is_thick(tick) {
        Some(DEBUFF_COLOR)
    } else if effects.is_ghost(tick) {
        Some(GHOST_COLOR)
    } else if effects.can_wrap(tick) {
        Some(WRAP_COLOR)
    } else if effects.is_fast(tick) {
        Some(SPEED_COLOR)
    } else if effects.is_slow(tick) {
        Some(SLOW_COLOR)
    } else {
        None
    }
}

fn show_effect_rings(
    time: Res<Time>,
    timeline: Option<Res<LocalTimeline>>,
    heads: Query<(&CurveAlive, &CurveEffects)>,
    mut rings: Query<ArrowParts, With<EffectRing>>,
    mut shared: ResMut<EffectMaterials>,
    mut materials: ResMut<Assets<StandardMaterial>>,
) {
    let tick = timeline.map_or(Tick(0), |timeline| timeline.tick());
    let pulse = 1.0 + 0.12 * (time.elapsed_secs() * 8.0).sin();
    for (child_of, mut transform, mut visibility, mut material) in &mut rings {
        let color = heads
            .get(child_of.parent())
            .ok()
            .filter(|(alive, _)| alive.0)
            .and_then(|(_, effects)| effect_color(*effects, tick));
        let Some(color) = color else {
            visibility.set_if_neq(Visibility::Hidden);
            continue;
        };
        visibility.set_if_neq(Visibility::Inherited);
        transform.scale = Vec3::splat(pulse);
        let wanted = shared.glowing(&mut materials, brighter(color, RING_GLOW));
        material.set_if_neq(MeshMaterial3d(wanted));
    }
}

#[cfg(test)]
mod tests {
    use bevy::prelude::*;
    use lightyear::prelude::Tick;

    use super::{DEBUFF_COLOR, NAME_FADE_END_DIST, SPEED_COLOR, effect_color, name_alpha};
    use crate::curve::CurveEffects;

    #[test]
    fn names_fade_out_once_everyone_is_on_their_way() {
        assert!(name_alpha(0.0) > 0.9);
        assert!(name_alpha(80.0) < name_alpha(60.0));
        assert!(name_alpha(NAME_FADE_END_DIST) < 1e-6);
        assert!(name_alpha(1000.0) < 1e-6);
    }

    #[test]
    fn the_ring_warns_of_what_hurts_first() {
        let mut effects = CurveEffects::default();
        assert_eq!(effect_color(effects, Tick(5)), None);
        effects.grant_speed_up(Tick(5));
        assert_eq!(effect_color(effects, Tick(6)), Some(SPEED_COLOR));
        effects.grant_invert(Tick(5));
        assert_eq!(effect_color(effects, Tick(6)), Some(DEBUFF_COLOR));
        assert_eq!(effect_color(effects, Tick(5000)), None::<Color>);
    }
}
