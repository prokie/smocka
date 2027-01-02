//! Everyone who's seen at the keep: a jointed model for every hero and every frostborn, moved by
//! what they're doing.

mod archer;
mod pose;

use std::f32::consts::PI;

use avian3d::physics_transform::PhysicsTransformSystems;
use avian3d::prelude::LinearVelocity;
use bevy::light::NotShadowCaster;
use bevy::prelude::*;
use bevy::world_serialization::{WorldAssetRoot, WorldInstanceReady};
use lightyear::prelude::input::native::InputMarker;
use lightyear::prelude::{LocalTimeline, PeerId, Tick};

use crate::PHASE;
use crate::body::{Deeds, Hero, HeroState, Vitals, body_center};
use crate::combat::help_at;
use crate::config::{CHAMPION_SIZE, CLIMB_SPEED, WALK_SPEED};
use crate::foes::{Act, Foe, FoeKind, FoeState};
use crate::fortress::{is_clear, ladder_in_reach};
use crate::happenings::{Happened, Happening};
use crate::heroes::HeroKind;
use crate::keep_input::{KeepInput, LookAngles};
use crate::round::Siege;
use crate::spectate::Watched;
use crate::visuals::shots::ShotModels;
use pose::{FoeMoves, HeroMoves, Pose, foe_pose, hero_pose};
use smocka_shared::camera::GameplayCamera;
use smocka_shared::minigames::gltf_models::{TeamColorTint, load_glb_scene};
use smocka_shared::minigames::impact::unfrozen;
use smocka_shared::minigames::lighting::brighter;
use smocka_shared::minigames::model::Model;
use smocka_shared::minigames::outline::OcclusionSilhouette;
use smocka_shared::players::player_color;

/// How long a frostborn takes to rise out of the snow, and to fall to pieces.
const RISE_SECS: f32 = 0.7;
const CRUMBLE_SECS: f32 = 0.38;
const COLOSSUS_CRUMBLE_SECS: f32 = 1.9;
/// Whoever came longer ago than this, in seconds, is already standing when it's first seen: this
/// player joined late.
const SEEN_COMING_SECS: f32 = 1.5;
/// How fast a Rumbler turns over as it rolls, in radians for every metre.
const ROLL_TURN: f32 = 1.0 / 0.75;
/// How fast a hero's stride goes on a ladder, where each step is π: two rungs at a time.
const CLIMB_STRIDE: f32 = 13.0;
/// How long after a shot the archer keeps their bow up, in seconds, and how fast it goes up and down.
const BOW_STAYS_UP_SECS: f32 = 1.3;
const BOW_UP_PACE: f32 = 42.0;
const BOW_DOWN_PACE: f32 = 6.0;

/// Local, on every peer: a hero is seen starting an attack.
#[derive(Event, Debug, Clone, Copy)]
pub struct AttackSeen {
    pub hero: PeerId,
    pub kind: HeroKind,
    pub at: Vec3,
    pub yaw: f32,
    /// Every other swing goes the other way.
    pub backhand: bool,
}

/// Local, on every peer: a frostborn is seen raising its claws.
#[derive(Event, Debug, Clone, Copy)]
pub struct StrikeSeen {
    pub kind: FoeKind,
    pub at: Vec3,
}

/// Local, on every peer: something heavy put its foot down.
#[derive(Event, Debug, Clone, Copy)]
pub struct Stomped {
    pub at: Vec3,
    pub heavy: bool,
}

/// The parts of a figure, and how each is placed at rest.
#[derive(Component, Default)]
struct Joints(Vec<(Part, Entity, Transform)>);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Part {
    Body,
    Head,
    ArmL,
    ArmR,
    LegL,
    LegR,
    // Only the archer has these.
    ForeL,
    ForeR,
    Bow,
    LimbT,
    LimbB,
    StringT,
    StringB,
    /// The arrow on the string, which isn't in the model.
    Arrow,
}

impl Part {
    fn named(name: &str) -> Option<Self> {
        Some(match name {
            "Body" => Self::Body,
            "Head" => Self::Head,
            "ArmL" => Self::ArmL,
            "ArmR" => Self::ArmR,
            "LegL" => Self::LegL,
            "LegR" => Self::LegR,
            "ForeL" => Self::ForeL,
            "ForeR" => Self::ForeR,
            "Bow" => Self::Bow,
            "LimbT" => Self::LimbT,
            "LimbB" => Self::LimbB,
            "StringT" => Self::StringT,
            "StringB" => Self::StringB,
            _ => return None,
        })
    }
}

/// Goes on the entity a figure's model is spawned on.
#[derive(Component)]
struct Jointed;

#[derive(Component)]
pub(super) struct HeroFigure {
    hero: Entity,
    owner: PeerId,
    pub(super) kind: HeroKind,
    /// Where the archer's bow is in the world.
    pub(super) bow: Vec3,
    /// How far they've raised it, from 0 to 1.
    raised: f32,
    stride: f32,
    pace: f32,
    seen_attack: Option<Tick>,
    seen_special: Option<Tick>,
    /// How long ago each was seen to start, in seconds.
    attack_age: f32,
    special_age: f32,
    backhand: bool,
    /// From 0 (standing) to 1 (flat on their back).
    fallen: f32,
    helping: f32,
    flinch: f32,
    /// How long they've been in the air, in seconds.
    airborne: f32,
    /// How far they've taken hold of a ladder, from 0 to 1.
    climb: f32,
}

#[derive(Component)]
pub(super) struct FoeFigure {
    foe: Entity,
    pub(super) kind: FoeKind,
    pub(super) champion: bool,
    pub(super) hurried: bool,
    place: Vec3,
    yaw: f32,
    pub(super) act: Act,
    stride: f32,
    pace: f32,
    seen_strikes: u8,
    strike_age: f32,
    flinch: f32,
    climb: f32,
    curl: f32,
    /// How long it has been there, and how long it's been gone.
    age: f32,
    gone: Option<f32>,
    shift: f32,
}

impl FoeFigure {
    /// How many times its usual size it's drawn.
    fn size(&self) -> f32 {
        if self.champion { CHAMPION_SIZE } else { 1.0 }
    }
}

/// What spins over a stunned frostborn's head.
#[derive(Component)]
struct Daze(Entity);

/// What a champion wears.
#[derive(Component)]
struct Crown(Entity);

pub(super) struct FiguresPlugin;

impl Plugin for FiguresPlugin {
    fn build(&self, app: &mut App) {
        app.add_observer(find_joints);
        app.add_observer(flinch);
        app.add_systems(
            Update,
            (spawn_heroes, spawn_foes, show_hidden_friends).run_if(in_state(PHASE)),
        );
        app.add_systems(
            PostUpdate,
            (move_heroes, move_foes, (spin_dazes, carry_crowns))
                .chain()
                .after(PhysicsTransformSystems::PositionToTransform)
                .before(TransformSystems::Propagate)
                .run_if(in_state(PHASE))
                .run_if(unfrozen),
        );
    }
}

/// The `.glb` of a hero, under `assets/`.
pub const fn hero_model(kind: HeroKind) -> &'static str {
    match kind {
        HeroKind::Kestrel => "minigames/icefall/kestrel.glb",
        HeroKind::Tempest => "minigames/icefall/tempest.glb",
        HeroKind::Warden => "minigames/icefall/warden.glb",
        HeroKind::Bellringer => "minigames/icefall/bellringer.glb",
    }
}

pub(super) const fn foe_model(kind: FoeKind) -> &'static str {
    match kind {
        FoeKind::Nibbler => "minigames/icefall/nibbler.glb",
        FoeKind::Spitter => "minigames/icefall/spitter.glb",
        FoeKind::Brute => "minigames/icefall/brute.glb",
        FoeKind::Colossus => "minigames/icefall/colossus.glb",
        FoeKind::Rimewing => "minigames/icefall/rimewing.glb",
        FoeKind::Chanter => "minigames/icefall/chanter.glb",
        FoeKind::Rumbler => "minigames/icefall/rumbler.glb",
    }
}

fn find_joints(
    trigger: On<WorldInstanceReady>,
    jointed: Query<Option<&HeroFigure>, With<Jointed>>,
    children: Query<&Children>,
    parts: Query<(&Name, &Transform)>,
    shots: Option<Res<ShotModels>>,
    mut commands: Commands,
) {
    let Ok(hero) = jointed.get(trigger.entity) else {
        return;
    };
    let mut joints = Joints::default();
    for entity in children.iter_descendants(trigger.entity) {
        let Ok((name, place)) = parts.get(entity) else {
            continue;
        };
        // What's drawn of a part hangs from it and can have its name too.
        if let Some(part) = Part::named(name.as_str())
            && !joints.0.iter().any(|(known, ..)| *known == part)
        {
            joints.0.push((part, entity, *place));
        }
    }
    if hero.is_some_and(|hero| hero.kind == HeroKind::Kestrel)
        && let Some(shots) = shots
    {
        let arrow = commands
            .spawn((shots.arrow(), ChildOf(trigger.entity)))
            .id();
        joints.0.push((Part::Arrow, arrow, Transform::IDENTITY));
    }
    commands.entity(trigger.entity).insert(joints);
}

fn spawn_heroes(
    assets: Res<AssetServer>,
    heroes: Query<(Entity, &Hero, &Deeds, &Vitals)>,
    figures: Query<&HeroFigure>,
    mut commands: Commands,
) {
    for (entity, hero, deeds, vitals) in &heroes {
        if figures.iter().any(|figure| figure.hero == entity) {
            continue;
        }
        let Some(scene) = load_glb_scene(&assets, hero_model(hero.kind)) else {
            continue;
        };
        let color = player_color(hero.color);
        commands.spawn((
            HeroFigure {
                hero: entity,
                owner: hero.owner,
                kind: hero.kind,
                bow: Vec3::ZERO,
                raised: 0.0,
                stride: 0.0,
                pace: 0.0,
                seen_attack: deeds.attack,
                seen_special: deeds.special,
                attack_age: f32::INFINITY,
                special_age: f32::INFINITY,
                backhand: false,
                fallen: if vitals.is_up() { 0.0 } else { 1.0 },
                helping: 0.0,
                flinch: 0.0,
                airborne: 0.0,
                climb: 0.0,
            },
            Jointed,
            WorldAssetRoot(scene),
            TeamColorTint::new(color),
            // Friends can be seen through the wall, to know where help is needed.
            OcclusionSilhouette::new(color.with_alpha(0.45)).with_enabled(false),
            Transform::default(),
            Visibility::Hidden,
            DespawnOnExit(PHASE),
        ));
    }
}

/// Friends behind the wall show through it, but only then: their own arms are in front of them too.
fn show_hidden_friends(
    siege: Option<Single<&Siege>>,
    watched: Res<Watched>,
    camera: Single<&Transform, (With<GameplayCamera>, Without<HeroFigure>)>,
    mut figures: Query<(&HeroFigure, &Transform, &mut OcclusionSilhouette)>,
) {
    let gate = siege.is_some_and(|siege| siege.gate_stands());
    for (figure, place, mut silhouette) in &mut figures {
        let hidden = [0.7, 0.0].into_iter().all(|up| {
            let at = place.translation + Vec3::Y * up;
            !is_clear(camera.translation, at, gate)
        });
        let shown = hidden && Some(figure.owner) != watched.0;
        if silhouette.enabled != shown {
            silhouette.enabled = shown;
        }
    }
}

/// Three little stars around the origin.
fn daze_mesh() -> Mesh {
    let mut model = Model::default();
    for i in 0..3 {
        let turn = Quat::from_rotation_y(i as f32 * PI * 2.0 / 3.0);
        for lean in [0.0, PI / 2.0] {
            model.add_flat(
                Cone::new(0.09, 0.16).mesh().resolution(4),
                Color::WHITE,
                Transform::from_translation(turn * Vec3::X * 0.5)
                    .with_rotation(turn * Quat::from_rotation_z(lean)),
            );
        }
    }
    model.build()
}

/// The crown of ice champions wear, around the origin: 1 m across, and standing on it.
fn crown_mesh() -> Mesh {
    let mut model = Model::default();
    let gold = Color::srgb(1.0, 0.80, 0.42);
    model.add(
        Torus::new(0.44, 0.52)
            .mesh()
            .major_resolution(16)
            .minor_resolution(6),
        gold,
        Transform::from_scale(Vec3::new(1.0, 1.6, 1.0)),
    );
    for i in 0..7 {
        let turn = Quat::from_rotation_y(i as f32 * PI * 2.0 / 7.0);
        let tall = if i % 2 == 0 { 0.52 } else { 0.34 };
        model.add_flat(
            Cone::new(0.105, tall).mesh().resolution(4),
            gold.mix(&Color::WHITE, 0.45),
            Transform::from_translation(turn * Vec3::new(0.0, tall * 0.5, 0.50))
                .with_rotation(turn * Quat::from_rotation_x(0.22)),
        );
    }
    model.build()
}

/// A mesh and what it's made of.
type Looks = (Handle<Mesh>, Handle<StandardMaterial>);

/// What goes over the heads of the stunned, and on those of champions.
#[derive(Default)]
struct Headwear {
    daze: Option<Looks>,
    crown: Option<Looks>,
}

#[allow(clippy::too_many_arguments)]
fn spawn_foes(
    assets: Res<AssetServer>,
    fixed: Res<Time<Fixed>>,
    timeline: Res<LocalTimeline>,
    foes: Query<(Entity, &Foe, &FoeState)>,
    figures: Query<&FoeFigure>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut headwear: Local<Headwear>,
    mut commands: Commands,
) {
    for (entity, foe, state) in &foes {
        if figures.iter().any(|figure| figure.foe == entity) {
            continue;
        }
        let Some(scene) = load_glb_scene(&assets, foe_model(foe.kind)) else {
            continue;
        };
        let since = (timeline.tick() - foe.born).max(0) as f32 * fixed.timestep().as_secs_f32();
        let rises = since < SEEN_COMING_SECS;
        let figure = commands
            .spawn((
                FoeFigure {
                    foe: entity,
                    kind: foe.kind,
                    champion: foe.champion,
                    hurried: state.hurried,
                    place: state.position,
                    yaw: state.yaw,
                    act: state.act,
                    stride: entity.index_u32() as f32 * 1.3,
                    pace: 0.0,
                    seen_strikes: state.strikes,
                    strike_age: f32::INFINITY,
                    flinch: 0.0,
                    climb: if state.act == Act::Climb { 1.0 } else { 0.0 },
                    curl: if state.act == Act::Roll { 1.0 } else { 0.0 },
                    age: if rises { 0.0 } else { RISE_SECS },
                    gone: None,
                    shift: entity.index_u32() as f32 * 0.77,
                },
                Jointed,
                WorldAssetRoot(scene),
                TeamColorTint::NONE,
                Transform::from_translation(state.position),
                Visibility::Hidden,
                DespawnOnExit(PHASE),
            ))
            .id();
        let (mesh, material) = headwear
            .daze
            .get_or_insert_with(|| {
                (
                    meshes.add(daze_mesh()),
                    materials.add(StandardMaterial {
                        base_color: brighter(Color::srgb(1.0, 0.86, 0.40), 2.4),
                        unlit: true,
                        ..default()
                    }),
                )
            })
            .clone();
        commands.spawn((
            Daze(figure),
            Mesh3d(mesh),
            MeshMaterial3d(material),
            Transform::default(),
            Visibility::Hidden,
            NotShadowCaster,
            DespawnOnExit(PHASE),
        ));
        if foe.champion {
            let (mesh, material) = headwear
                .crown
                .get_or_insert_with(|| {
                    (
                        meshes.add(crown_mesh()),
                        materials.add(StandardMaterial {
                            emissive: LinearRgba::rgb(1.6, 0.95, 0.30),
                            perceptual_roughness: 0.25,
                            metallic: 0.3,
                            ..default()
                        }),
                    )
                })
                .clone();
            let glow = PointLight {
                color: Color::srgb(1.0, 0.74, 0.36),
                intensity: 90_000.0,
                range: 8.0,
                shadow_maps_enabled: false,
                ..default()
            };
            commands
                .spawn((
                    Crown(figure),
                    Mesh3d(mesh),
                    MeshMaterial3d(material),
                    Transform::default(),
                    Visibility::Hidden,
                    DespawnOnExit(PHASE),
                ))
                .with_child((glow, Transform::from_xyz(0.0, 0.5, 0.0)));
        }
    }
}

/// Crowns float over their champions, and tumble off as those fall.
fn carry_crowns(
    time: Res<Time>,
    figures: Query<(&FoeFigure, &Transform)>,
    mut crowns: Query<(Entity, &Crown, &mut Transform, &mut Visibility), Without<FoeFigure>>,
    mut commands: Commands,
) {
    for (entity, Crown(figure), mut place, mut visibility) in &mut crowns {
        let Ok((figure, body)) = figures.get(*figure) else {
            commands.entity(entity).despawn();
            continue;
        };
        visibility.set_if_neq(Visibility::Inherited);
        let stats = figure.kind.stats();
        let hover = 0.05 * (time.elapsed_secs() * 2.2).sin();
        let up = stats.height + 0.16 + hover / figure.size();
        *place = Transform {
            translation: body.transform_point(Vec3::Y * up),
            rotation: body.rotation * Quat::from_rotation_y(time.elapsed_secs() * 0.7),
            scale: body.scale * (stats.radius * 0.95).max(0.55),
        };
    }
}

fn flinch(
    trigger: On<Happened>,
    mut heroes: Query<&mut HeroFigure>,
    mut foes: Query<&mut FoeFigure>,
) {
    match trigger.event().0 {
        Happening::HeroHurt { hero, .. } => {
            for mut figure in &mut heroes {
                if figure.owner == hero {
                    figure.flinch = 1.0;
                }
            }
        }
        Happening::FoeHurt { kind, at, .. } => {
            // The host doesn't say which one, but it's the one standing there.
            let nearest = foes
                .iter_mut()
                .filter(|figure| figure.kind == kind && figure.gone.is_none())
                .map(|figure| (figure.place.distance(at), figure))
                .min_by(|a, b| a.0.total_cmp(&b.0));
            if let Some((gap, mut figure)) = nearest
                && gap < 3.5
            {
                figure.flinch = 1.0;
            }
        }
        _ => {}
    }
}

/// Put every part where `pose` has it.
fn apply(pose: &Pose, joints: Option<&Joints>, parts: &mut Parts) {
    let Some(joints) = joints else {
        return;
    };
    for (part, entity, rest) in &joints.0 {
        let Ok(mut place) = parts.get_mut(*entity) else {
            continue;
        };
        let turned = |turn: Quat| Transform {
            rotation: turn * rest.rotation,
            ..*rest
        };
        *place = match part {
            Part::Body => pose.torso * *rest,
            Part::Head => {
                let mut head = turned(pose.head);
                head.scale *= pose.head_scale;
                pose.torso * head
            }
            Part::ArmL => pose.torso * turned(pose.arm_l),
            Part::ArmR => pose.torso * turned(pose.arm_r),
            Part::LegL => turned(pose.leg_l),
            Part::LegR => turned(pose.leg_r),
            _ => *rest,
        };
        let Some(archer) = &pose.archer else {
            continue;
        };
        *place = match part {
            Part::ArmL => archer.upper_arms[0],
            Part::ArmR => archer.upper_arms[1],
            Part::ForeL => archer.forearms[0],
            Part::ForeR => archer.forearms[1],
            Part::Bow => archer.bow,
            Part::LimbT => archer.limbs[0],
            Part::LimbB => archer.limbs[1],
            Part::StringT => archer.strings[0],
            Part::StringB => archer.strings[1],
            // Too small to see while there's none.
            Part::Arrow => archer
                .arrow
                .unwrap_or(Transform::from_scale(Vec3::splat(1e-4))),
            Part::Body | Part::Head | Part::LegL | Part::LegR => continue,
        };
    }
}

/// Moves `value` towards `wanted`, faster the higher `pace` is.
fn ease(value: &mut f32, wanted: f32, pace: f32, dt: f32) {
    *value += (wanted - *value) * (1.0 - (-pace * dt).exp());
}

type HeroRow<'w> = (
    &'w Hero,
    &'w HeroState,
    &'w Deeds,
    &'w Vitals,
    &'w Transform,
    Option<&'w LinearVelocity>,
    Has<InputMarker<KeepInput>>,
);
type FigureRow<'w, F> = (
    Entity,
    &'w mut F,
    &'w mut Transform,
    &'w mut Visibility,
    Option<&'w Joints>,
);
type Parts<'w, 's> =
    Query<'w, 's, &'static mut Transform, (Without<HeroFigure>, Without<FoeFigure>, Without<Hero>)>;

#[allow(clippy::too_many_arguments)]
fn move_heroes(
    time: Res<Time>,
    timeline: Res<LocalTimeline>,
    look: Res<LookAngles>,
    siege: Option<Single<&Siege>>,
    heroes: Query<HeroRow, Without<HeroFigure>>,
    mut figures: Query<FigureRow<HeroFigure>, Without<Hero>>,
    mut parts: Parts,
    mut commands: Commands,
) {
    let dt = time.delta_secs();
    let downed: Vec<(PeerId, Vec3)> = heroes
        .iter()
        .filter(|(_, _, _, vitals, ..)| !vitals.is_up())
        .map(|(hero, _, _, _, place, ..)| (hero.owner, place.translation))
        .collect();
    for (entity, mut figure, mut root, mut visibility, joints) in &mut figures {
        let Ok((hero, state, deeds, vitals, place, velocity, own)) = heroes.get(figure.hero) else {
            // They left.
            commands.entity(entity).despawn();
            continue;
        };
        visibility.set_if_neq(Visibility::Inherited);
        let (yaw, pitch) = if own && look.initialized {
            (look.yaw, look.pitch)
        } else {
            (state.yaw, state.pitch)
        };
        let turn = Quat::from_rotation_y(yaw);

        figure.attack_age += dt;
        figure.special_age += dt;
        // A rollback can take one back, but that's not another one.
        if deeds.attack != figure.seen_attack {
            if deeds.attack.is_some() && later(deeds.attack, figure.seen_attack) {
                figure.attack_age = 0.0;
                figure.backhand = !figure.backhand;
                commands.trigger(AttackSeen {
                    hero: hero.owner,
                    kind: hero.kind,
                    at: place.translation,
                    yaw,
                    backhand: figure.backhand,
                });
            }
            figure.seen_attack = deeds.attack;
        }
        if deeds.special != figure.seen_special {
            if deeds.special.is_some() && later(deeds.special, figure.seen_special) {
                figure.special_age = 0.0;
            }
            figure.seen_special = deeds.special;
        }

        let shooting = figure.attack_age.min(figure.special_age) < BOW_STAYS_UP_SECS;
        let (wanted, pace) = if shooting {
            (1.0, BOW_UP_PACE)
        } else {
            (0.0, BOW_DOWN_PACE)
        };
        ease(&mut figure.raised, wanted, pace, dt);

        let velocity = velocity.map_or(Vec3::ZERO, |velocity| velocity.0);
        let feet = place.translation - body_center(Vec3::ZERO);
        let climbs =
            !state.grounded && velocity.y > 0.5 * CLIMB_SPEED && ladder_in_reach(feet).is_some();
        ease(&mut figure.climb, if climbs { 1.0 } else { 0.0 }, 12.0, dt);
        let velocity = velocity.with_y(0.0);
        let ahead = turn.inverse() * velocity / WALK_SPEED;
        let speed = ahead.length().min(1.3);
        ease(&mut figure.pace, speed, 14.0, dt);
        figure.stride += dt
            * if climbs {
                CLIMB_STRIDE
            } else if speed > 0.05 {
                3.0 + 8.5 * figure.pace
            } else {
                0.0
            };
        figure.airborne = if state.grounded || climbs {
            0.0
        } else {
            figure.airborne + dt
        };
        figure.flinch = (figure.flinch - dt * 5.0).max(0.0);
        let down = if vitals.is_up() { 0.0 } else { 1.0 };
        ease(
            &mut figure.fallen,
            down,
            if down > 0.0 { 9.0 } else { 7.0 },
            dt,
        );
        let others = downed.iter().copied().filter(|(id, _)| *id != hero.owner);
        // Nobody is told who holds the button, but whoever stands still next to work is at it.
        let at_work = vitals.is_up()
            && speed < 0.2
            && figure.attack_age > 1.2
            && siege
                .as_ref()
                .is_some_and(|siege| help_at(place.translation, siege, others).is_some());
        ease(
            &mut figure.helping,
            if at_work { 1.0 } else { 0.0 },
            8.0,
            dt,
        );

        let pose = hero_pose(&HeroMoves {
            kind: figure.kind,
            now: time.elapsed_secs(),
            stride: figure.stride,
            ahead: -ahead.z,
            aside: ahead.x,
            pace: figure.pace,
            airborne: figure.airborne,
            climb: figure.climb,
            pitch,
            attack: figure.attack_age,
            special: figure.special_age,
            backhand: figure.backhand,
            raised: figure.raised,
            fallen: figure.fallen,
            revival: vitals.revival,
            helping: figure.helping,
            flinch: figure.flinch,
        });
        *root = Transform::from_translation(place.translation).with_rotation(turn) * pose.root;
        if let Some(archer) = &pose.archer {
            figure.bow = root.transform_point(archer.bow.translation);
        }
        // Whoever just came back shimmers for as long as nothing hurts them.
        if vitals.is_safe(timeline.tick()) {
            let blink = (time.elapsed_secs() * 22.0).sin() > -0.4;
            visibility.set_if_neq(if blink {
                Visibility::Inherited
            } else {
                Visibility::Hidden
            });
        }
        apply(&pose, joints, &mut parts);
    }
}

fn later(now: Option<Tick>, before: Option<Tick>) -> bool {
    match (now, before) {
        (Some(now), Some(before)) => now - before > 0,
        (now, _) => now.is_some(),
    }
}

fn move_foes(
    time: Res<Time>,
    foes: Query<&FoeState>,
    mut figures: Query<FigureRow<FoeFigure>, Without<Hero>>,
    mut parts: Parts,
    mut commands: Commands,
) {
    let dt = time.delta_secs();
    for (entity, mut figure, mut root, mut visibility, joints) in &mut figures {
        let kind = figure.kind;
        let stats = kind.stats();
        visibility.set_if_neq(Visibility::Inherited);
        figure.age += dt;
        figure.strike_age += dt;
        figure.flinch = (figure.flinch - dt * 6.0).max(0.0);
        if let Ok(state) = foes.get(figure.foe) {
            let moved = (state.position - figure.place).with_y(0.0).length();
            let speed = if dt > 0.0 {
                moved / dt / stats.speed
            } else {
                0.0
            };
            ease(&mut figure.pace, speed.min(1.4), 9.0, dt);
            if state.act == Act::Roll {
                figure.stride += moved * ROLL_TURN;
            }
            figure.place = state.position;
            figure.yaw = state.yaw;
            figure.act = state.act;
            figure.hurried = state.hurried;
            if state.strikes != figure.seen_strikes {
                figure.seen_strikes = state.strikes;
                figure.strike_age = 0.0;
                commands.trigger(StrikeSeen {
                    kind,
                    at: state.position,
                });
            }
        } else {
            let gone = figure.gone.unwrap_or(0.0) + dt;
            figure.gone = Some(gone);
            let lasts = if kind == FoeKind::Colossus {
                COLOSSUS_CRUMBLE_SECS
            } else {
                CRUMBLE_SECS
            };
            if gone > lasts {
                commands.entity(entity).despawn();
                continue;
            }
        }
        let climbs = figure.act == Act::Climb;
        ease(&mut figure.climb, if climbs { 1.0 } else { 0.0 }, 10.0, dt);
        let rolls = figure.act == Act::Roll;
        ease(&mut figure.curl, if rolls { 1.0 } else { 0.0 }, 9.0, dt);
        let steps = match kind {
            FoeKind::Nibbler => 26.0,
            FoeKind::Spitter => 9.0,
            FoeKind::Brute => 6.2,
            FoeKind::Colossus => 3.6,
            // It beats its wings wherever it goes.
            FoeKind::Rimewing => 11.0,
            FoeKind::Chanter => 5.0,
            FoeKind::Rumbler => 8.5,
        };
        let before = figure.stride;
        let going = match kind {
            _ if climbs => 1.0,
            // The distance it covers turns it instead.
            _ if rolls => 0.0,
            FoeKind::Rimewing => 0.75 + 0.35 * figure.pace,
            _ => figure.pace,
        };
        if figure.gone.is_none() {
            figure.stride += dt * steps * going;
        }
        let heavy = matches!(kind, FoeKind::Brute | FoeKind::Colossus);
        let rumbles = rolls && figure.gone.is_none();
        if rumbles && (before * 0.25).floor() < (figure.stride * 0.25).floor() {
            commands.trigger(Stomped {
                at: figure.place,
                heavy: false,
            });
        }
        // A foot comes down twice in every stride.
        if heavy
            && figure.pace > 0.3
            && (before / PI).floor() < (figure.stride / PI).floor()
            && figure.age > RISE_SECS
        {
            commands.trigger(Stomped {
                at: figure.place,
                heavy: kind == FoeKind::Colossus,
            });
        }
        let lasts = if kind == FoeKind::Colossus {
            COLOSSUS_CRUMBLE_SECS
        } else {
            CRUMBLE_SECS
        };
        let pose = foe_pose(&FoeMoves {
            kind,
            now: time.elapsed_secs() + figure.shift,
            stride: figure.stride,
            pace: figure.pace,
            strike: figure.strike_age,
            stunned: figure.act == Act::Stunned,
            climb: figure.climb,
            curl: figure.curl,
            flinch: figure.flinch,
            risen: (figure.age / RISE_SECS).min(1.0),
            crumbled: figure.gone.map_or(0.0, |gone| (gone / lasts).min(1.0)),
        });
        let base = Transform {
            translation: figure.place,
            rotation: Quat::from_rotation_y(figure.yaw),
            scale: Vec3::splat(figure.size()),
        };
        *root = base * pose.root;
        apply(&pose, joints, &mut parts);
    }
}

fn spin_dazes(
    time: Res<Time>,
    figures: Query<&FoeFigure>,
    mut dazes: Query<(Entity, &Daze, &mut Transform, &mut Visibility), Without<FoeFigure>>,
    mut commands: Commands,
) {
    for (entity, Daze(figure), mut place, mut visibility) in &mut dazes {
        let Ok(figure) = figures.get(*figure) else {
            commands.entity(entity).despawn();
            continue;
        };
        let shown = figure.act == Act::Stunned && figure.gone.is_none();
        visibility.set_if_neq(if shown {
            Visibility::Inherited
        } else {
            Visibility::Hidden
        });
        if shown {
            let stats = figure.kind.stats();
            let now = time.elapsed_secs();
            *place = Transform {
                translation: figure.place + Vec3::Y * (stats.height * figure.size() + 0.28),
                rotation: Quat::from_rotation_y(now * 5.0)
                    * Quat::from_rotation_x(0.16 * (now * 3.0).sin()),
                scale: Vec3::splat((stats.radius * figure.size() * 1.5).max(0.8)),
            };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::later;
    use lightyear::prelude::Tick;

    #[test]
    fn only_a_later_attack_is_a_new_one() {
        assert!(later(Some(Tick(5)), None));
        assert!(later(Some(Tick(9)), Some(Tick(5))));
        assert!(!later(Some(Tick(4)), Some(Tick(5))));
        assert!(!later(None, Some(Tick(5))));
    }
}
