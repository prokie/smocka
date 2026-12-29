//! Those who are out, at a mortar on the wall around the arena, and the paint bombs they fire: each
//! marks where it's about to land with a circle that fills up as it flies. The mark a player aims
//! with is only on their own screen, and its disc grows until their mortar is loaded.

use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use bevy::sprite::Anchor;
use bevy::sprite_render::AlphaMode2d;
use lightyear::prelude::input::native::InputMarker;
use lightyear::prelude::{
    DisableReplicateHierarchy, Interpolated, InterpolationTimeline, LocalTimeline, NetworkTimeline,
    Tick,
};

use super::health_bars::{gunner_name, label_side};
use super::{GUNNER_IMAGE, GUNNER_IMAGE_SIZE, PAINT_BALL_IMAGE};
use crate::config::{ARENA_HALF_WIDTH, BOMB_FLIGHT, BOMB_REACH, GUNNER_RADIUS, MORTAR_RELOAD};
use crate::gunner::Gunner;
use crate::mortar::{Mortar, MortarAim, PaintBomb, post_position};
use crate::{PHASE, ShootoutInput};
use smocka_shared::minigames::countdown::countdown_ticks;
use smocka_shared::minigames::impact::unfrozen;
use smocka_shared::minigames::smoothing::{Smoothed, remember_previous_tick, smoothed};
use smocka_shared::players::player_color;

/// Draw order: marks lie on the floor under the gunners, and bombs fly over everything.
const LANDING_Z: f32 = 0.7;
const OWN_MARK_Z: f32 = 0.75;
const MORTAR_Z: f32 = 0.95;
const SHADOW_Z: f32 = 1.9;
const BOMB_Z: f32 = 2.7;

/// From the middle of a mortar to its player's name.
const NAME_OFFSET_Y: f32 = GUNNER_RADIUS + 6.0;
/// How strong a mortar and its player's name are, so they don't look like someone to shoot at.
const MORTAR_ALPHA: f32 = 0.75;
/// How long firing makes a mortar bulge, in seconds, and how much.
const KICK_SECONDS: f32 = 0.22;
const KICK: f32 = 0.35;

/// How wide a bomb is as it's fired and lands, and how much wider at the top of its way, where it's
/// nearest to the camera.
const BOMB_SIZE: f32 = 11.0;
const BOMB_GROWS: f32 = 13.0;
/// How far from it its shadow falls there.
const SHADOW_FALLS: Vec2 = Vec2::new(14.0, -22.0);
const SHADOW_COLOR: Color = Color::srgba(0.0, 0.0, 0.0, 0.4);

const RING_WIDTH: f32 = 1.6;
/// How strong the ring and the disc of a landing bomb are.
const LANDING_STRENGTH: (f32, f32) = (0.95, 0.30);
/// How strong a player's own ring is while their mortar is loading, and once it's loaded.
const AIM_STRENGTH: (f32, f32) = (0.40, 0.95);
/// How big the disc in it is then, next to the ring.
const AIM_DISC: f32 = 0.35;
/// How long what marks where a bomb landed takes to fade, in seconds.
const MARK_FADES_IN: f32 = 0.25;

/// Local only: a paint bomb has just been fired.
#[derive(Event, Debug, Clone, Copy)]
pub(crate) struct PaintBombFired;

/// Local only: a paint bomb has just landed.
#[derive(Event, Debug, Clone, Copy)]
pub(crate) struct PaintBombLanded {
    pub(crate) position: Vec2,
    pub(crate) color: u8,
}

/// Draws the mortars, their bombs, and this player's own mark.
pub(super) struct MortarVisualsPlugin;

impl Plugin for MortarVisualsPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(OnEnter(PHASE), load_mark_meshes);
        app.add_systems(OnExit(PHASE), |mut commands: Commands| {
            commands.remove_resource::<MarkMeshes>();
        });
        app.add_observer(add_mortar_figure);
        app.add_systems(
            FixedFirst,
            remember_previous_tick::<MortarAim>.run_if(in_state(PHASE)),
        );
        app.add_systems(
            Update,
            (
                attach_own_mark,
                attach_bombs,
                (turn_mortars, draw_own_mark, draw_bombs).run_if(unfrozen),
            )
                .chain()
                .run_if(in_state(PHASE))
                .run_if(resource_exists::<MarkMeshes>),
        );
    }
}

/// The ring and the disc that all marks are made of.
#[derive(Resource)]
struct MarkMeshes {
    ring: Handle<Mesh>,
    disc: Handle<Mesh>,
}

fn load_mark_meshes(mut meshes: ResMut<Assets<Mesh>>, mut commands: Commands) {
    commands.insert_resource(MarkMeshes {
        ring: meshes.add(
            Annulus::new(BOMB_REACH - RING_WIDTH, BOMB_REACH)
                .mesh()
                .resolution(64),
        ),
        disc: meshes.add(Circle::new(BOMB_REACH).mesh().resolution(64)),
    });
}

fn mark_material(color: Color, alpha: f32) -> ColorMaterial {
    ColorMaterial {
        color: color.with_alpha(alpha),
        alpha_mode: AlphaMode2d::Blend,
        ..default()
    }
}

fn fade(materials: &mut Assets<ColorMaterial>, material: &Handle<ColorMaterial>, alpha: f32) {
    if let Some(mut material) = materials.get_mut(material) {
        material.color.set_alpha(alpha);
    }
}

/// The moment the bombs are drawn at.
///
/// A player's own gunner is drawn between its last two ticks (see
/// [`smoothing`](smocka_shared::minigames::smoothing)), as is everyone on the host. A joiner who
/// only watches, or fires a mortar, sees every gunner a little in the past, so sees the bombs then
/// too: otherwise they'd land before those they hit got there.
#[derive(SystemParam)]
struct ViewClock<'w, 's> {
    timeline: Res<'w, LocalTimeline>,
    fixed: Res<'w, Time<Fixed>>,
    interpolation: Option<Res<'w, InterpolationTimeline>>,
    own: Query<'w, 's, (), (With<Gunner>, With<InputMarker<ShootoutInput>>)>,
    interpolated: Query<'w, 's, (), (With<Gunner>, With<Interpolated>)>,
}

impl ViewClock<'_, '_> {
    /// How many seconds after tick `tick` the moment is. Negative before it.
    fn since(&self, tick: Tick) -> f32 {
        let watching = self.own.is_empty() && !self.interpolated.is_empty();
        let past = self
            .interpolation
            .as_deref()
            .filter(|interpolation| watching && interpolation.is_synced())
            .map(|interpolation| interpolation.now());
        let (now, overstep) = match past {
            Some(past) => (past.tick(), past.overstep().to_f32()),
            None => (self.timeline.tick() - 1, self.fixed.overstep_fraction()),
        };
        ((now - tick) as f32 + overstep) * self.fixed.timestep().as_secs_f32()
    }
}

/// On a [`Mortar`] that has its figure.
#[derive(Component)]
struct MortarFigure {
    /// The part that turns.
    body: Entity,
    /// Seconds since it last fired.
    fired: f32,
}

/// Put every new mortar's player on the wall, facing the arena, with their name.
fn add_mortar_figure(
    trigger: On<Add<Mortar>>,
    mortars: Query<&Mortar>,
    assets: Res<AssetServer>,
    mut commands: Commands,
) {
    let Ok(mortar) = mortars.get(trigger.entity) else {
        return;
    };
    let at = post_position(mortar.post);
    let body = commands
        .spawn((
            Sprite {
                color: player_color(mortar.color).with_alpha(MORTAR_ALPHA),
                custom_size: Some(Vec2::splat(GUNNER_IMAGE_SIZE)),
                ..Sprite::from_image(assets.load(GUNNER_IMAGE))
            },
            Transform::from_rotation(Quat::from_rotation_z((-at).to_angle())),
            DisableReplicateHierarchy,
        ))
        .id();
    let (anchor, x) = name_anchor(at);
    let name_at = Vec2::new(x, label_side(at.y) * NAME_OFFSET_Y);
    let name = commands
        .spawn((
            gunner_name(&mortar.name, MORTAR_ALPHA, name_at),
            anchor,
            DisableReplicateHierarchy,
        ))
        .id();
    commands
        .entity(trigger.entity)
        .insert((
            MortarFigure {
                body,
                fired: KICK_SECONDS,
            },
            Transform::from_translation(at.extend(MORTAR_Z)),
            Visibility::default(),
        ))
        .add_children(&[body, name]);
}

/// What part of its player's name goes how far to the right of a mortar at `position`, for the name
/// to stay inside the arena: on the walls to the left and right it only reaches inwards.
fn name_anchor(position: Vec2) -> (Anchor, f32) {
    if position.x.abs() < ARENA_HALF_WIDTH - GUNNER_RADIUS {
        (Anchor::CENTER, 0.0)
    } else if position.x > 0.0 {
        (Anchor::CENTER_RIGHT, GUNNER_RADIUS)
    } else {
        (Anchor::CENTER_LEFT, -GUNNER_RADIUS)
    }
}

/// Turn each mortar to where it aims, and have it bulge as it fires.
fn turn_mortars(
    time: Res<Time>,
    mut mortars: Query<(&Mortar, &mut MortarFigure, Option<&MortarAim>)>,
    mut bodies: Query<&mut Transform, Without<Mortar>>,
) {
    for (mortar, mut figure, aim) in &mut mortars {
        figure.fired = (figure.fired + time.delta_secs()).min(KICK_SECONDS);
        let Ok(mut body) = bodies.get_mut(figure.body) else {
            continue;
        };
        body.scale = Vec3::splat(1.0 + KICK * (1.0 - figure.fired / KICK_SECONDS));
        // Other players' aim arrives a moment after their mortar.
        if let Some(aim) = aim {
            let towards = aim.mark - post_position(mortar.post);
            body.rotation = Quat::from_rotation_z(towards.to_angle());
        }
    }
}

/// Where this player aims. Only on their own screen.
#[derive(Component)]
struct OwnMark {
    mortar: Entity,
    disc: Entity,
    material: Handle<ColorMaterial>,
}

/// On this player's own [`Mortar`] once it has its [`OwnMark`].
#[derive(Component)]
struct Marked;

type OwnUnmarked = (With<InputMarker<ShootoutInput>>, Without<Marked>);

fn attach_own_mark(
    own: Query<(Entity, &Mortar, &MortarAim), OwnUnmarked>,
    meshes: Res<MarkMeshes>,
    mut materials: ResMut<Assets<ColorMaterial>>,
    mut commands: Commands,
) {
    for (entity, mortar, aim) in &own {
        let material = materials.add(mark_material(player_color(mortar.color), AIM_STRENGTH.0));
        let disc = commands
            .spawn((
                Mesh2d(meshes.disc.clone()),
                MeshMaterial2d(material.clone()),
                Transform::from_scale(Vec3::ZERO),
            ))
            .id();
        commands
            .spawn((
                OwnMark {
                    mortar: entity,
                    disc,
                    material: material.clone(),
                },
                Mesh2d(meshes.ring.clone()),
                MeshMaterial2d(material),
                Transform::from_translation(aim.mark.extend(OWN_MARK_Z)),
                DespawnOnExit(PHASE),
            ))
            .add_child(disc);
        commands.entity(entity).insert(Marked);
    }
}

/// How close a mortar is to being loaded on `tick`, from 0 to 1, if that takes `reload` ticks.
fn loaded_share(aim: MortarAim, tick: Tick, reload: u32) -> f32 {
    let left = (aim.loaded_at - tick) as f32 / reload.max(1) as f32;
    (1.0 - left).clamp(0.0, 1.0)
}

/// Keep this player's mark where they aim, and take it away with their mortar.
fn draw_own_mark(
    timeline: Res<LocalTimeline>,
    fixed: Res<Time<Fixed>>,
    mut materials: ResMut<Assets<ColorMaterial>>,
    mut mortars: Query<Smoothed<MortarAim>, With<Mortar>>,
    marks: Query<(Entity, &OwnMark)>,
    mut parts: Query<&mut Transform, Without<Mortar>>,
    mut commands: Commands,
) {
    let tick = timeline.tick();
    let reload = countdown_ticks(MORTAR_RELOAD, fixed.timestep());
    for (entity, mark) in &marks {
        let Ok((current, previous, _)) = mortars.get_mut(mark.mortar) else {
            commands.entity(entity).despawn();
            continue;
        };
        let aim = smoothed(current, previous, fixed.overstep_fraction());
        if let Ok(mut ring) = parts.get_mut(entity) {
            ring.translation = aim.mark.extend(OWN_MARK_Z);
        }
        if let Ok(mut disc) = parts.get_mut(mark.disc) {
            disc.scale = Vec3::splat(loaded_share(aim, tick, reload) * AIM_DISC);
        }
        let (loading, loaded) = AIM_STRENGTH;
        let strength = if aim.is_loaded(tick) { loaded } else { loading };
        fade(&mut materials, &mark.material, strength);
    }
}

/// The parts of a [`PaintBomb`] on screen, and what has been shown of it.
#[derive(Component)]
struct BombVisual {
    ball: Entity,
    shadow: Entity,
    ring: Entity,
    disc: Entity,
    ring_material: Handle<ColorMaterial>,
    disc_material: Handle<ColorMaterial>,
    landed: bool,
}

/// Give each new bomb its ball and shadow, and the circle where it's about to land.
fn attach_bombs(
    clock: ViewClock,
    bombs: Query<(Entity, &PaintBomb), Without<BombVisual>>,
    meshes: Res<MarkMeshes>,
    assets: Res<AssetServer>,
    mut mortars: Query<(&Mortar, &mut MortarFigure)>,
    mut materials: ResMut<Assets<ColorMaterial>>,
    mut commands: Commands,
) {
    for (entity, bomb) in &bombs {
        let color = player_color(bomb.color);
        let image: Handle<Image> = assets.load(PAINT_BALL_IMAGE);
        let mut round = |color: Color| {
            commands
                .spawn((
                    Sprite {
                        color,
                        custom_size: Some(Vec2::splat(BOMB_SIZE)),
                        ..Sprite::from_image(image.clone())
                    },
                    Visibility::Hidden,
                    DisableReplicateHierarchy,
                ))
                .id()
        };
        let ball = round(color);
        let shadow = round(SHADOW_COLOR);
        let ring_material = materials.add(mark_material(color, LANDING_STRENGTH.0));
        let disc_material = materials.add(mark_material(color, LANDING_STRENGTH.1));
        let mut mark = |mesh: &Handle<Mesh>, material: &Handle<ColorMaterial>, scale: f32| {
            commands
                .spawn((
                    Mesh2d(mesh.clone()),
                    MeshMaterial2d(material.clone()),
                    Transform::from_scale(Vec3::splat(scale)),
                    DisableReplicateHierarchy,
                ))
                .id()
        };
        let ring = mark(&meshes.ring, &ring_material, 1.0);
        let disc = mark(&meshes.disc, &disc_material, 0.0);
        // One that landed before this player got here has nothing left to show.
        let landed = clock.since(bomb.lands_at) >= 0.0;
        commands
            .entity(entity)
            .insert((
                BombVisual {
                    ball,
                    shadow,
                    ring,
                    disc,
                    ring_material,
                    disc_material,
                    landed,
                },
                Transform::from_translation(bomb.target.extend(LANDING_Z)),
                Visibility::default(),
            ))
            .add_children(&[ball, shadow, ring, disc]);
        if landed {
            continue;
        }
        commands.trigger(PaintBombFired);
        let mortar = mortars
            .iter_mut()
            .find(|(mortar, _)| mortar.owner == bomb.fired_by);
        if let Some((_, mut figure)) = mortar {
            figure.fired = 0.0;
        }
    }
}

/// Where `bomb` is `progress` of the way from its mortar (0) to where it lands (1), where its
/// shadow is, and how wide it looks from above.
fn flying(bomb: &PaintBomb, progress: f32) -> (Vec2, Vec2, f32) {
    let up = 4.0 * progress * (1.0 - progress);
    let at = post_position(bomb.post).lerp(bomb.target, progress);
    (at, at + SHADOW_FALLS * up, BOMB_SIZE + up * BOMB_GROWS)
}

/// Fly the bombs, and fill up the circles where they land.
fn draw_bombs(
    clock: ViewClock,
    mut materials: ResMut<Assets<ColorMaterial>>,
    mut bombs: Query<(&PaintBomb, &mut BombVisual)>,
    mut parts: Query<(&mut Transform, &mut Visibility), Without<BombVisual>>,
    mut commands: Commands,
) {
    for (bomb, mut visual) in &mut bombs {
        let since = clock.since(bomb.lands_at);
        let progress = (1.0 + since / BOMB_FLIGHT.as_secs_f32()).clamp(0.0, 1.0);
        let (ball, shadow, size) = flying(bomb, progress);
        let shown = if since < 0.0 {
            Visibility::Inherited
        } else {
            Visibility::Hidden
        };
        // They're children of something on its target.
        for (part, at, z) in [
            (visual.ball, ball, BOMB_Z),
            (visual.shadow, shadow, SHADOW_Z),
        ] {
            if let Ok((mut transform, mut visibility)) = parts.get_mut(part) {
                transform.translation = (at - bomb.target).extend(z - LANDING_Z);
                transform.scale = Vec3::splat(size / BOMB_SIZE);
                visibility.set_if_neq(shown);
            }
        }
        // What marks where it landed fades fast.
        let fading = 1.0 - (since / MARK_FADES_IN).clamp(0.0, 1.0);
        if let Ok((mut disc, _)) = parts.get_mut(visual.disc) {
            disc.scale = Vec3::splat(progress);
        }
        if let Ok((mut ring, _)) = parts.get_mut(visual.ring) {
            ring.scale = Vec3::splat(1.0 + 0.25 * (1.0 - fading));
        }
        let (ring, disc) = LANDING_STRENGTH;
        fade(&mut materials, &visual.ring_material, ring * fading);
        fade(&mut materials, &visual.disc_material, disc * fading);
        if since >= 0.0 && !visual.landed {
            visual.landed = true;
            commands.trigger(PaintBombLanded {
                position: bomb.target,
                color: bomb.color,
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use bevy::prelude::*;
    use lightyear::prelude::{PeerId, Tick};

    use super::{BOMB_SIZE, flying, loaded_share, name_anchor};
    use crate::config::MORTAR_POSTS;
    use crate::mortar::{MortarAim, PaintBomb, post_position};

    #[test]
    fn a_bomb_flies_from_its_mortar_over_the_arena_to_its_mark() {
        let bomb = PaintBomb {
            fired_by: PeerId::Netcode(1),
            color: 0,
            team: None,
            post: 2,
            target: Vec2::new(40.0, -25.0),
            lands_at: Tick(0),
        };
        let post = post_position(2);
        assert_eq!(flying(&bomb, 0.0), (post, post, BOMB_SIZE));
        assert_eq!(flying(&bomb, 1.0), (bomb.target, bomb.target, BOMB_SIZE));
        let (ball, shadow, size) = flying(&bomb, 0.5);
        assert!(ball.distance(shadow) > BOMB_SIZE && size > 2.0 * BOMB_SIZE);
    }

    #[test]
    fn names_on_the_side_walls_reach_inwards() {
        for post in MORTAR_POSTS {
            let (anchor, x) = name_anchor(post);
            // The anchor is on the side of the wall, and the name on the other side of it.
            let side = if post.x.abs() > 400.0 {
                post.x.signum()
            } else {
                0.0
            };
            assert_eq!(anchor.as_vec().x * 2.0, side, "{post}");
            assert_eq!(x.signum() * side.abs(), side, "{post}");
        }
    }

    #[test]
    fn the_disc_grows_until_the_mortar_is_loaded() {
        let aim = MortarAim {
            mark: Vec2::ZERO,
            loaded_at: Tick(400),
        };
        let share = |tick: u32| loaded_share(aim, Tick(tick), 400);
        assert!(share(0) <= 0.0);
        assert!((share(200) - 0.5).abs() < 1e-5);
        assert!(share(400) >= 1.0 && share(900) >= 1.0);
    }
}
