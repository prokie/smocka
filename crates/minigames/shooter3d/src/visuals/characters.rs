//! Opponents: each player's avatar, built in 3D out of rounded shapes, holding a paint gun. They
//! walk, jump and aim the way their player does.
//!
//! All of a character's body and feet stays within reach of a paint ball aimed at it (see the
//! tests), so whatever can be seen can be hit. Only the gun and the hands on it stick out.

use std::f32::consts::{FRAC_PI_2, PI, TAU};

use avian3d::prelude::{LinearVelocity, Position, Rotation};
use bevy::light::NotShadowCaster;
use bevy::prelude::*;
use bevy::render::render_resource::Face;
use bevy::world_serialization::WorldAssetRoot;
use lightyear::prelude::{Client, Connected, DisableReplicateHierarchy, LocalId, LocalTimeline};

use super::gun::{
    Muzzle, PAINT_GUN_GLB_PATH, WeaponParts, gun_model, held_gun_model, muzzle, view_gun_material,
    weapon_parts_model,
};
use super::paint::{flash_size, glowing_paint};
use super::weapons::glowing_weapon;
use crate::PHASE;
use crate::body::{Health, Shooter, ShooterState, SpawnShield};
use crate::config::{PLAYER_HEIGHT, WALK_SPEED};
use crate::pickups::HeldWeapon;
use crate::shots::PaintBall;
use crate::spectate::Watched;
use smocka_shared::avatars::AVATARS;
use smocka_shared::minigames::effect_materials::EffectMaterials;
use smocka_shared::minigames::gltf_models::{TeamColorTint, load_glb_scene};
use smocka_shared::minigames::impact::unfrozen;
use smocka_shared::minigames::model::{Model, Rounded, surface};
use smocka_shared::minigames::outline::OcclusionSilhouette;
use smocka_shared::minigames::teams::Team;
use smocka_shared::minigames::world_bar::{
    WorldBar, WorldBarMaterial, WorldBarMesh, health_bar_color, spawn_world_bar,
};
use smocka_shared::players::{PLAYER_COLORS, local_peer_id};
use smocka_shared::ui::waypoints::{OffscreenWaypoint, ProjectWaypoints, spawn_waypoint};
use smocka_shootout::pickups::BuffKind;

/// The dark line around characters, like the one around the avatars, and how wide it is (metres).
const OUTLINE: Color = Color::srgb(0.11, 0.12, 0.16);
const OUTLINE_WIDTH: f32 = 0.014;
/// The line around spawn-shielded characters instead. Bright enough to glow.
const SHIELD: LinearRgba = LinearRgba::rgb(0.6, 3.4, 4.6);

/// The stripes and paint of guns on weapon pads.
const PAD_GUN: Color = Color::srgb(0.93, 0.94, 0.96);

/// A little brighter than white, to stay white in the shade.
const EYE_WHITE: LinearRgba = LinearRgba::rgb(1.35, 1.35, 1.38);
const PUPIL: Color = Color::srgb(0.06, 0.06, 0.09);
const CHEEK: Color = Color::srgb(1.0, 0.59, 0.67);
const BEAK: Color = Color::srgb(1.0, 0.62, 0.15);
const MOUTH: Color = Color::srgb(0.27, 0.09, 0.13);
const TONGUE: Color = Color::srgb(0.90, 0.38, 0.43);
/// The light on the robot's antenna.
const ROBOT_LIGHT: LinearRgba = LinearRgba::rgb(3.0, 0.25, 0.25);

/// The middle of a foot when standing, from the feet of the player (metres).
const FOOT: Vec3 = Vec3::new(0.17, 0.09, -0.03);
/// Where a character's arms turn up and down, and where the gun is from there (metres).
const SHOULDERS: Vec3 = Vec3::new(0.0, 1.05, 0.0);
const HELD: Vec3 = Vec3::new(0.25, -0.07, -0.50);
/// How much bigger than the one in front of the camera guns in others' hands are, to be seen from
/// across the arena.
const HELD_SCALE: f32 = 1.25;
/// How far back a shot kicks the gun (metres), and how long it takes to settle (seconds).
const RECOIL: f32 = 0.10;
const RECOIL_TIME: f32 = 0.16;

/// How far feet swing and lift (metres), and how much of a full turn of the legs goes into each
/// metre walked (radians).
const STRIDE: f32 = 0.17;
const FOOT_LIFT: f32 = 0.11;
const STRIDE_RATE: f32 = 2.1;
/// How far characters lean into a run (radians), and how much they bounce (metres).
const LEAN: f32 = 0.08;
const BOUNCE: f32 = 0.045;
/// How quickly they start and stop running, and leave and meet the ground (per second).
const EASE: f32 = 14.0;

/// How far ghosts float up and down (metres), and how fast (radians per second).
const FLOAT: f32 = 0.03;
const FLOAT_SPEED: f32 = 2.6;

/// A player's colour, and the ones that go with it.
#[derive(Clone, Copy)]
struct Tones {
    main: LinearRgba,
    light: LinearRgba,
    dark: LinearRgba,
}

impl Tones {
    fn new(color: Color) -> Self {
        let main = color.to_linear();
        Self {
            main,
            light: main.mix(&LinearRgba::WHITE, 0.20) * 1.45,
            dark: (main * 0.55).with_alpha(1.0),
        }
    }
}

/// An avatar's body: everything but its feet, standing at the origin and looking towards `-Z`.
struct Figure {
    model: Model,
    tones: Tones,
    /// What the face goes on, and how high its middle is.
    shape: Rounded,
    middle: f32,
    /// Whether it floats, rather than having feet.
    floats: bool,
}

/// Builds one avatar's body.
type BuildFigure = fn(Tones) -> Figure;

/// Every avatar's body, in the order of [`AVATARS`].
const FIGURES: [BuildFigure; 8] = [blob, bear, bunny, robot, cat, ghost, alien, bird];

const _: () = assert!(FIGURES.len() == AVATARS.len());

impl Figure {
    /// A body of `shape`, with its middle `middle` above the ground.
    fn new(tones: Tones, shape: Rounded, middle: f32) -> Self {
        let mut model = Model::default();
        model.add(shape, tones.main, Transform::from_xyz(0.0, middle, 0.0));
        Self {
            model,
            tones,
            shape,
            middle,
            floats: false,
        }
    }

    /// Something lying flat on the front, `x` to the side and `y` up, with `-Z` pointing out.
    fn on_front(&self, x: f32, y: f32) -> Transform {
        let (point, normal) = self.shape.front(x, y - self.middle);
        Transform::from_translation(point + Vec3::Y * self.middle)
            .with_rotation(Quat::from_rotation_arc(Vec3::NEG_Z, normal))
    }

    /// Paint an ellipse `size` in each direction from its middle on the front, standing out by
    /// `lift`.
    fn paint(&mut self, x: f32, y: f32, size: Vec2, lift: f32, color: impl Into<LinearRgba>) {
        let patch = self.shape.patch(x, y - self.middle, size, lift);
        let at = Transform::from_xyz(0.0, self.middle, 0.0);
        self.model.add(patch, color, at);
    }

    /// Two eyes with their middle at height `y`, square or round.
    fn eyes(mut self, y: f32, square: bool) -> Self {
        for side in [-1.0, 1.0] {
            let eye = self.on_front(side * 0.135, y);
            let white = Vec3::new(0.095, 0.115, 0.045);
            let white = if square {
                Rounded::new(white, 0.35, 0.35)
            } else {
                Rounded::ball(white)
            };
            self.model.add(white, EYE_WHITE, eye);
            let pupil = eye * Transform::from_xyz(-side * 0.012, 0.012, -0.026);
            let round = |x, y, z| Rounded::ball(Vec3::new(x, y, z));
            self.model.add(round(0.055, 0.068, 0.026), PUPIL, pupil);
            let shine = eye * Transform::from_xyz(0.012, 0.040, -0.046);
            self.model.add(round(0.018, 0.022, 0.012), EYE_WHITE, shine);
        }
        self
    }

    /// Pink cheeks, under eyes at height `eyes`.
    fn cheeks(mut self, eyes: f32) -> Self {
        for side in [-1.0, 1.0] {
            let size = Vec2::new(0.046, 0.032);
            self.paint(side * 0.245, eyes - 0.145, size, 0.005, CHEEK);
        }
        self
    }

    /// An open mouth, under eyes at height `eyes`.
    fn mouth(mut self, eyes: f32) -> Self {
        let below = eyes - 0.175;
        self.paint(0.0, below, Vec2::new(0.062, 0.042), 0.005, MOUTH);
        self.paint(0.0, below - 0.017, Vec2::new(0.036, 0.019), 0.008, TONGUE);
        self
    }

    /// A lighter belly.
    fn belly(mut self) -> Self {
        let (width, height) = (self.shape.half.x * 0.58, self.shape.half.y * 0.38);
        let middle = self.middle - self.shape.half.y * 0.40;
        let color = self.tones.light;
        self.paint(0.0, middle, Vec2::new(width, height), 0.005, color);
        self
    }

    fn shaded(mut self) -> Self {
        self.model.shade(0.0, 1.0);
        self
    }
}

fn blob(tones: Tones) -> Figure {
    let shape = Rounded::new(Vec3::new(0.40, 0.80, 0.38), 0.62, 0.92);
    Figure::new(tones, shape, 0.92)
        .belly()
        .eyes(1.34, false)
        .cheeks(1.34)
        .mouth(1.34)
        .shaded()
}

fn bear(tones: Tones) -> Figure {
    let shape = Rounded::new(Vec3::new(0.40, 0.75, 0.38), 0.72, 1.0);
    let mut bear = Figure::new(tones, shape, 0.85);
    for side in [-1.0, 1.0] {
        let ear = Transform::from_xyz(side * 0.255, 1.565, 0.02);
        let round = |radius, depth| Rounded::ball(Vec3::new(radius, radius, depth));
        bear.model.add(round(0.125, 0.07), tones.main, ear);
        let inner = ear * Transform::from_xyz(0.0, 0.0, -0.045);
        bear.model.add(round(0.075, 0.045), tones.light, inner);
    }
    bear.belly()
        .eyes(1.26, false)
        .cheeks(1.26)
        .mouth(1.26)
        .shaded()
}

fn bunny(tones: Tones) -> Figure {
    let shape = Rounded::new(Vec3::new(0.39, 0.69, 0.37), 0.68, 0.95);
    let mut bunny = Figure::new(tones, shape, 0.80);
    for side in [-1.0, 1.0] {
        let ear = Transform::from_xyz(side * 0.145, 1.59, 0.03)
            .with_rotation(Quat::from_rotation_z(-side * 0.12));
        let long = |x, y, z| Rounded::ball(Vec3::new(x, y, z));
        bunny.model.add(long(0.080, 0.27, 0.055), tones.main, ear);
        let inner = ear * Transform::from_xyz(0.0, 0.01, -0.035);
        bunny
            .model
            .add(long(0.042, 0.19, 0.035), tones.light, inner);
    }
    bunny
        .belly()
        .eyes(1.17, false)
        .cheeks(1.17)
        .mouth(1.17)
        .shaded()
}

fn robot(tones: Tones) -> Figure {
    let shape = Rounded::new(Vec3::new(0.38, 0.70, 0.31), 0.24, 0.26);
    let mut robot = Figure::new(tones, shape, 0.86);
    let boxy = |x, y, z| Rounded::new(Vec3::new(x, y, z), 0.3, 0.3);
    // A panel on the front with buttons, and a bolt on each side of the head.
    let front = -shape.half.z;
    let at = |x, y, z| Transform::from_xyz(x, y, z);
    robot
        .model
        .add(boxy(0.21, 0.15, 0.02), tones.light, at(0.0, 0.62, front));
    for (x, color) in [(-0.11, CHEEK.into()), (0.0, BEAK.into()), (0.11, EYE_WHITE)] {
        let button = Rounded::ball(Vec3::new(0.032, 0.032, 0.02));
        robot.model.add(button, color, at(x, 0.62, front - 0.016));
    }
    for side in [-1.0, 1.0] {
        let bolt = Rounded::new(Vec3::new(0.05, 0.075, 0.075), 0.9, 0.5);
        robot
            .model
            .add(bolt, tones.dark, at(side * 0.385, 1.26, 0.0));
    }
    let (top, tip) = (Vec3::new(0.0, 1.5, 0.0), Vec3::new(0.0, 1.78, 0.0));
    robot.model.add_stick(top, tip, 0.016, PUPIL);
    robot = robot.eyes(1.26, true).mouth(1.24).shaded();
    // Its light isn't shaded: it shines.
    let light = Rounded::ball(Vec3::splat(0.055));
    robot
        .model
        .add(light, ROBOT_LIGHT, Transform::from_translation(tip));
    robot
}

fn cat(tones: Tones) -> Figure {
    let shape = Rounded::new(Vec3::new(0.40, 0.745, 0.37), 0.62, 0.9);
    let mut cat = Figure::new(tones, shape, 0.845);
    for side in [-1.0, 1.0] {
        let ear = Transform::from_xyz(side * 0.225, 1.62, 0.0)
            .with_rotation(Quat::from_rotation_z(-side * 0.22))
            .with_scale(Vec3::new(1.0, 1.0, 0.55));
        let cone = |radius, height| Cone::new(radius, height).mesh().resolution(20);
        cat.model.add(cone(0.135, 0.30), tones.main, ear);
        let inner = ear * Transform::from_xyz(0.0, -0.025, -0.055);
        cat.model.add(cone(0.085, 0.20), tones.light, inner);
        for (from, to) in [(1.13, 1.15), (1.08, 1.06)] {
            let root = cat.on_front(side * 0.20, from).translation;
            let tip = Vec3::new(side * 0.41, to, root.z + 0.13);
            cat.model.add_stick(root, tip, 0.006, PUPIL);
        }
    }
    cat.belly().eyes(1.27, false).mouth(1.27).shaded()
}

/// A sheet over something dark, with a wavy hem.
fn ghost(tones: Tones) -> Figure {
    const SECTORS: usize = 48;
    const STACKS: usize = 24;
    let shape = Rounded::new(Vec3::new(0.40, 0.78, 0.38), 0.75, 1.0);
    let middle = 0.98;
    let rings: Vec<Vec<Vec3>> = (0..=STACKS)
        .map(|stack| {
            let up = stack as f32 / STACKS as f32;
            (0..SECTORS)
                .map(|sector| {
                    let turn = TAU * sector as f32 / SECTORS as f32;
                    let (sin, cos) = turn.sin_cos();
                    // Straight down below the middle, and pleated more towards the hem.
                    let hem = 0.17 + 0.065 * (turn * 7.0).cos();
                    let pleat = 1.0 + 0.045 * (turn * 7.0).cos() * (1.0 - up * 2.0).max(0.0);
                    let (level, y) = if up < 0.5 {
                        (pleat, hem.lerp(middle, up * 2.0))
                    } else {
                        let (sin, cos) = ((up - 0.5) * PI).sin_cos();
                        let bend = |wave: f32| wave.max(0.0).powf(shape.upright);
                        (bend(cos), middle + shape.half.y * bend(sin))
                    };
                    Vec3::new(cos * level * shape.half.x, y, sin * level * shape.half.z)
                })
                .collect()
        })
        .collect();
    let mut model = Model::default();
    let sheet = surface(&rings).with_computed_smooth_normals();
    model.add(sheet, tones.main, Transform::IDENTITY);
    let inside = Rounded::new(Vec3::new(0.35, 0.40, 0.33), 0.5, 1.0);
    model.add(inside, tones.dark, Transform::from_xyz(0.0, 0.58, 0.0));
    Figure {
        model,
        tones,
        shape,
        middle,
        floats: true,
    }
    .eyes(1.34, false)
    .cheeks(1.34)
    .mouth(1.34)
    .shaded()
}

fn alien(tones: Tones) -> Figure {
    let shape = Rounded::new(Vec3::new(0.40, 0.76, 0.38), 0.86, 1.0);
    let mut alien = Figure::new(tones, shape, 0.86);
    for side in [-1.0, 1.0] {
        let (from, to) = (
            Vec3::new(side * 0.11, 1.53, 0.0),
            Vec3::new(side * 0.21, 1.76, -0.02),
        );
        alien.model.add_stick(from, to, 0.017, tones.dark);
        let ball = Rounded::ball(Vec3::splat(0.062));
        alien
            .model
            .add(ball, tones.light, Transform::from_translation(to));
    }
    alien
        .belly()
        .eyes(1.27, false)
        .cheeks(1.27)
        .mouth(1.27)
        .shaded()
}

fn bird(tones: Tones) -> Figure {
    let shape = Rounded::new(Vec3::new(0.39, 0.75, 0.38), 0.75, 1.0);
    let mut bird = Figure::new(tones, shape, 0.85);
    for (x, height, tilt) in [(-0.085, 0.24, 0.35), (0.0, 0.32, 0.0), (0.085, 0.22, -0.35)] {
        let feather = Transform::from_xyz(x, 1.54 + height / 2.0, 0.02)
            .with_rotation(Quat::from_rotation_z(tilt));
        let cone = Cone::new(0.055, height).mesh().resolution(12);
        bird.model.add(cone, tones.light, feather);
    }
    for side in [-1.0, 1.0] {
        let wing = Transform::from_xyz(side * 0.40, 0.84, 0.03).with_rotation(Quat::from_euler(
            EulerRot::XYZ,
            0.25,
            0.0,
            side * 0.10,
        ));
        let shape = Rounded::ball(Vec3::new(0.055, 0.27, 0.17));
        bird.model.add(shape, tones.light, wing);
    }
    let eyes = 1.25;
    let beak = bird.on_front(0.0, eyes - 0.10)
        * Transform::from_xyz(0.0, 0.0, -0.045)
            .with_rotation(Quat::from_rotation_x(-FRAC_PI_2))
            .with_scale(Vec3::new(1.0, 1.0, 0.7));
    let cone = Cone::new(0.075, 0.13).mesh().resolution(16);
    bird.model.add(cone, BEAK, beak);
    bird.belly().eyes(eyes, false).shaded()
}

/// One foot, its middle at the origin.
fn foot_model(color: Color) -> Model {
    let mut foot = Model::default();
    let shape = Rounded::new(Vec3::new(0.125, 0.085, 0.175), 0.8, 0.9);
    foot.add(shape, Tones::new(color).dark, Transform::IDENTITY);
    foot
}

/// A mesh, and the outline around it.
pub(super) struct Outlined {
    pub(super) mesh: Handle<Mesh>,
    pub(super) outline: Handle<Mesh>,
}

impl Outlined {
    fn new(model: Model, meshes: &mut Assets<Mesh>) -> Self {
        Self {
            outline: meshes.add(model.thickened(OUTLINE_WIDTH).build()),
            mesh: meshes.add(model.build()),
        }
    }
}

/// What players and their guns are made of. Everything there's one of per colour is in the order of
/// [`PLAYER_COLORS`].
#[derive(Resource)]
pub(super) struct CharacterLook {
    bodies: Vec<Outlined>,
    /// `None` for those that float.
    feet: Vec<Option<Outlined>>,
    held_guns: Vec<Outlined>,
    /// The guns in front of the camera, and what they're drawn with.
    pub(super) guns: Vec<Handle<Mesh>>,
    pub(super) view_gun: Handle<StandardMaterial>,
    pub(super) flash: Handle<Mesh>,
    pub(super) flash_materials: Vec<Handle<StandardMaterial>>,
    /// The gun on a weapon pad, which is nobody's yet.
    pub(super) pad_gun: Outlined,
    /// What each weapon adds to a gun, in the order of [`BuffKind::ALL`].
    weapon_parts: [Outlined; BuffKind::ALL.len()],
    /// White, for the models to colour.
    pub(super) skin: Handle<StandardMaterial>,
    outline: Handle<StandardMaterial>,
    shield: Handle<StandardMaterial>,
    /// The line around whoever has each weapon, in the order of [`BuffKind::ALL`].
    weapon_lines: [Handle<StandardMaterial>; BuffKind::ALL.len()],
}

impl CharacterLook {
    pub(super) fn weapon_parts(&self, weapon: BuffKind) -> &Outlined {
        &self.weapon_parts[weapon as usize]
    }

    /// Draws the outline of something as bright as `weapon`.
    pub(super) fn weapon_line(&self, weapon: BuffKind) -> &Handle<StandardMaterial> {
        &self.weapon_lines[weapon as usize]
    }
}

/// Build every player's body and gun.
pub(super) fn prepare_characters(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut effects: ResMut<EffectMaterials>,
) {
    let mut bodies = Vec::new();
    let mut feet = Vec::new();
    let mut held_guns = Vec::new();
    for (color, build) in PLAYER_COLORS.into_iter().zip(FIGURES) {
        let figure = build(Tones::new(color));
        feet.push((!figure.floats).then(|| Outlined::new(foot_model(color), &mut meshes)));
        bodies.push(Outlined::new(figure.model, &mut meshes));
        held_guns.push(Outlined::new(held_gun_model(color), &mut meshes));
    }
    let weapon_parts =
        BuffKind::ALL.map(|weapon| Outlined::new(weapon_parts_model(weapon), &mut meshes));
    // Only the back of an outline is drawn, so it shows around what's inside it.
    let mut line = |color: LinearRgba| {
        materials.add(StandardMaterial {
            base_color: color.into(),
            unlit: true,
            cull_mode: Some(Face::Front),
            ..default()
        })
    };
    let (outline, shield) = (line(OUTLINE.into()), line(SHIELD));
    let weapon_lines = BuffKind::ALL.map(|weapon| line(glowing_weapon(weapon).into()));
    commands.insert_resource(CharacterLook {
        bodies,
        feet,
        guns: held_guns.iter().map(|gun| gun.mesh.clone()).collect(),
        held_guns,
        view_gun: materials.add(view_gun_material()),
        flash: meshes.add(Sphere::new(0.075)),
        flash_materials: PLAYER_COLORS
            .map(|color| effects.glowing(&mut materials, glowing_paint(color)))
            .into(),
        pad_gun: Outlined::new(gun_model(PAD_GUN), &mut meshes),
        weapon_parts,
        skin: materials.add(StandardMaterial {
            perceptual_roughness: 0.45,
            ..default()
        }),
        outline,
        shield,
        weapon_lines,
    });
}

/// An opponent that has been given a body: its moving parts, and how it's moving.
#[derive(Component)]
pub(super) struct Character {
    /// Everything there is of it, standing at its feet.
    figure: Entity,
    /// Left and right. `None` if it floats.
    feet: Option<[Entity; 2]>,
    arms: Entity,
    motion: Motion,
}

/// The outline around a part of a [`Character`], and whose it is.
#[derive(Component)]
struct Outline {
    character: Entity,
}

/// Draws opponents.
pub(super) struct CharactersPlugin;

impl Plugin for CharactersPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(OnEnter(PHASE), prepare_characters);
        app.add_systems(OnExit(PHASE), |mut commands: Commands| {
            commands.remove_resource::<CharacterLook>();
        });
        app.add_systems(
            Update,
            (
                attach_characters,
                hide_characters,
                light_outlines,
                sync_team_silhouettes,
                sync_shooter_bars,
                (move_characters, flash_held_guns).chain().run_if(unfrozen),
            )
                .chain()
                .run_if(in_state(PHASE)),
        );
        app.add_systems(
            PostUpdate,
            sync_rival_waypoints
                .after(TransformSystems::Propagate)
                .before(ProjectWaypoints)
                .run_if(in_state(PHASE)),
        );
        app.add_observer(recoil_when_firing);
    }
}

type ReadyOpponents<'w, 's> =
    Query<'w, 's, (Entity, &'static Shooter), (With<Position>, With<Rotation>, Without<Character>)>;

/// World-space enemy HP bar tracking a remote [`Shooter`].
#[derive(Component)]
struct ShooterHpBar(Entity);

/// Off-screen directional waypoint tracking a remote rival [`Shooter`].
#[derive(Component)]
struct ShooterRivalWaypoint(Entity);

/// Give every remote [`Shooter`] a body once both `Position` and `Rotation` have arrived (avoiding a
/// 1-frame flash at the origin on interpolated peers). The local player's own body is not drawn.
#[allow(clippy::too_many_arguments)]
fn attach_characters(
    mut commands: Commands,
    asset_server: Option<Res<AssetServer>>,
    look: Res<CharacterLook>,
    local_client: Query<&LocalId, (With<Client>, With<Connected>)>,
    shooters: ReadyOpponents,
    bar_mesh: Option<Res<WorldBarMesh>>,
    mut bar_materials: Option<ResMut<Assets<WorldBarMaterial>>>,
) {
    let gun_glb = asset_server
        .as_deref()
        .and_then(|server| load_glb_scene(server, PAINT_GUN_GLB_PATH));
    let local_owner = local_peer_id(&local_client);
    for (entity, shooter) in &shooters {
        if Some(shooter.owner) == local_owner {
            continue;
        }
        let color = usize::from(shooter.color) % PLAYER_COLORS.len();
        let mut part = |looks: &Outlined, at: Vec3, parent: Entity| {
            spawn_part(&mut commands, &look, looks, entity, at, parent)
        };
        let ground = Vec3::NEG_Y * (PLAYER_HEIGHT / 2.0);
        let figure = part(&look.bodies[color], ground, entity);
        let sil_color = shooter
            .team
            .map_or(PLAYER_COLORS[color], Team::color)
            .with_alpha(0.62);
        let feet = look.feet[color]
            .as_ref()
            .map(|foot| [-1.0, 1.0].map(|side| part(foot, foot_at(side), figure)));
        // Every peer builds its own: the host sends none of it.
        commands.entity(figure).insert((
            DisableReplicateHierarchy,
            OcclusionSilhouette::new(sil_color)
                .shallow()
                .with_enabled(false),
        ));
        let arms = commands
            .spawn((
                Transform::from_translation(SHOULDERS),
                Visibility::default(),
                ChildOf(figure),
            ))
            .id();
        let held = Transform::from_translation(HELD).with_scale(Vec3::splat(HELD_SCALE));
        let gun = if let Some(scene) = &gun_glb {
            commands
                .spawn((
                    WorldAssetRoot(scene.clone()),
                    TeamColorTint::new(PLAYER_COLORS[color]),
                    Visibility::default(),
                    held,
                    ChildOf(arms),
                ))
                .id()
        } else {
            let gun = &look.held_guns[color];
            let gun = spawn_part(&mut commands, &look, gun, entity, HELD, arms);
            commands.entity(gun).insert(held);
            gun
        };
        for weapon in BuffKind::ALL {
            let parts = look.weapon_parts(weapon);
            let parts = spawn_part(&mut commands, &look, parts, entity, Vec3::ZERO, gun);
            commands.entity(parts).insert((
                WeaponParts {
                    owner: Some(shooter.owner),
                    weapon,
                },
                Visibility::Hidden,
            ));
        }
        commands
            .entity(gun)
            .with_child(muzzle(Some(shooter.owner), &look, shooter.color));
        commands.entity(entity).insert((
            Character {
                figure,
                feet,
                arms,
                motion: Motion::default(),
            },
            Visibility::default(),
        ));
        if let (Some(bar_mesh), Some(bar_materials)) =
            (bar_mesh.as_deref(), bar_materials.as_deref_mut())
        {
            let hp_bar = spawn_world_bar(
                &mut commands,
                bar_mesh,
                bar_materials,
                WorldBar::new(Vec2::new(0.76, 0.10), health_bar_color(1.0)),
                Vec3::ZERO,
                PHASE,
            );
            commands.entity(hp_bar).insert(ShooterHpBar(entity));
        }
        let wp_color = shooter.team.map_or(PLAYER_COLORS[color], Team::color);
        let wp = spawn_waypoint(
            &mut commands,
            PHASE,
            OffscreenWaypoint::new(shooter.name.clone(), wp_color).with_distance(),
        );
        commands.entity(wp).insert(ShooterRivalWaypoint(entity));
    }
}

/// Show a through-wall team-coloured silhouette on alive teammates in team matches.
fn sync_team_silhouettes(
    watched: Res<Watched>,
    local_client: Query<&LocalId, (With<Client>, With<Connected>)>,
    all_shooters: Query<&Shooter>,
    characters: Query<(&Shooter, &Health, &Character)>,
    mut silhouettes: Query<&mut OcclusionSilhouette>,
) {
    let my_team = local_peer_id(&local_client)
        .and_then(|me| all_shooters.iter().find(|s| s.owner == me))
        .and_then(|s| s.team);
    for (shooter, health, character) in &characters {
        let Ok(mut sil) = silhouettes.get_mut(character.figure) else {
            continue;
        };
        let show = my_team.is_some()
            && shooter.team == my_team
            && health.is_alive()
            && !watched.sees_through(shooter, false);
        if sil.enabled != show {
            sil.enabled = show;
        }
    }
}

/// Keep off-screen rival waypoints anchored to living opponents (hiding teammates in Teams mode).
fn sync_rival_waypoints(
    watched: Res<Watched>,
    local_client: Query<&LocalId, (With<Client>, With<Connected>)>,
    all_shooters: Query<&Shooter>,
    shooters: Query<(&Shooter, &Health, &GlobalTransform), With<Character>>,
    mut waypoints: Query<(Entity, &ShooterRivalWaypoint, &mut OffscreenWaypoint)>,
    mut commands: Commands,
) {
    let my_team = local_peer_id(&local_client)
        .and_then(|me| all_shooters.iter().find(|s| s.owner == me))
        .and_then(|s| s.team);

    for (entity, ShooterRivalWaypoint(target), mut wp) in &mut waypoints {
        let Ok((shooter, health, s_tf)) = shooters.get(*target) else {
            commands.entity(entity).despawn();
            continue;
        };
        let is_teammate = my_team.is_some() && shooter.team == my_team;
        let show = health.is_alive() && !watched.sees_through(shooter, false) && !is_teammate;
        wp.enabled = show;
        if show {
            wp.world_pos = s_tf.translation() + Vec3::Y * (PLAYER_HEIGHT * 0.55);
            if wp.label != shooter.name {
                wp.label.clone_from(&shooter.name);
            }
            let color_idx = usize::from(shooter.color) % PLAYER_COLORS.len();
            wp.color = shooter.team.map_or(PLAYER_COLORS[color_idx], Team::color);
        }
    }
}

fn sync_shooter_bars(
    watched: Res<Watched>,
    shooters: Query<(&Shooter, &Health, &Transform), With<Character>>,
    mut bars: Query<
        (
            &ShooterHpBar,
            &mut WorldBar,
            &mut Transform,
            &mut Visibility,
        ),
        Without<Character>,
    >,
) {
    for (ShooterHpBar(target), mut bar, mut tf, mut vis) in &mut bars {
        let Ok((shooter, health, s_tf)) = shooters.get(*target) else {
            vis.set_if_neq(Visibility::Hidden);
            continue;
        };
        let seen = health.is_alive()
            && !watched.sees_through(shooter, false)
            && health.remaining < health.max;
        if !seen {
            if health.remaining >= health.max {
                bar.reset_fill(1.0);
            }
            vis.set_if_neq(Visibility::Hidden);
            continue;
        }
        let frac = health.remaining as f32 / health.max.max(1) as f32;
        bar.set_fill(frac);
        bar.fill_color = health_bar_color(frac);
        tf.translation = s_tf.translation + Vec3::Y * (PLAYER_HEIGHT * 0.5 + 0.22);
        vis.set_if_neq(Visibility::Inherited);
    }
}

/// Spawn one part of `character` inside `parent`, with its outline.
fn spawn_part(
    commands: &mut Commands,
    look: &CharacterLook,
    looks: &Outlined,
    character: Entity,
    at: Vec3,
    parent: Entity,
) -> Entity {
    commands
        .spawn((
            Mesh3d(looks.mesh.clone()),
            MeshMaterial3d(look.skin.clone()),
            Transform::from_translation(at),
            ChildOf(parent),
        ))
        .with_child((
            Outline { character },
            Mesh3d(looks.outline.clone()),
            MeshMaterial3d(look.outline.clone()),
            NotShadowCaster,
        ))
        .id()
}

/// Hide knocked-out opponents until they respawn. The player a spectator watches is hidden too: the
/// camera is inside them.
fn hide_characters(
    watched: Res<Watched>,
    mut characters: Query<(&Shooter, &Health, &mut Visibility), With<Character>>,
) {
    for (shooter, health, mut visibility) in &mut characters {
        let seen = health.is_alive() && !watched.sees_through(shooter, false);
        visibility.set_if_neq(if seen {
            Visibility::Inherited
        } else {
            Visibility::Hidden
        });
    }
}

/// Light up the outline of opponents to look out for: those with a weapon from a pad in its colour,
/// and spawn-shielded ones, who can't be hurt yet.
fn light_outlines(
    timeline: Res<LocalTimeline>,
    look: Res<CharacterLook>,
    characters: Query<(&SpawnShield, &HeldWeapon)>,
    mut outlines: Query<(&Outline, &mut MeshMaterial3d<StandardMaterial>)>,
) {
    let tick = timeline.tick();
    for (outline, mut material) in &mut outlines {
        let line = match characters.get(outline.character) {
            Ok((shield, _)) if shield.active(tick) => &look.shield,
            Ok((_, held)) => held
                .on(tick)
                .map_or(&look.outline, |weapon| look.weapon_line(weapon)),
            Err(_) => &look.outline,
        };
        if material.0 != *line {
            material.0 = line.clone();
        }
    }
}

/// How a [`Character`] is moving.
#[derive(Debug, Default, Clone, Copy)]
struct Motion {
    /// Its running speed as a share of the fastest, eased. Points where it runs, as seen by itself:
    /// `x` to its right and `y` backwards.
    run: Vec2,
    /// How far through a full turn of the legs it is (radians).
    stride: f32,
    /// How much it's in the air, eased: 0 to 1.
    air: f32,
    /// How much of the last shot's recoil is left, from 1 to 0.
    recoil: f32,
}

impl Motion {
    /// Let `dt` seconds pass, moving at `velocity` as seen by itself.
    fn step(&mut self, velocity: Vec3, grounded: bool, dt: f32) {
        let speed = velocity.xz();
        let run = if grounded {
            speed / WALK_SPEED
        } else {
            Vec2::ZERO
        };
        self.run.smooth_nudge(&run.clamp_length_max(1.0), EASE, dt);
        self.air
            .smooth_nudge(&if grounded { 0.0 } else { 1.0 }, EASE, dt);
        self.stride = (self.stride + speed.length() * STRIDE_RATE * dt) % TAU;
        self.recoil = (self.recoil - dt / RECOIL_TIME).max(0.0);
    }

    /// Where its body is, from standing still at its feet.
    fn body(&self) -> Transform {
        // Up on each step, so twice per turn of the legs.
        let bounce = self.run.length() * BOUNCE * self.stride.sin().abs();
        // Leaning forwards tips the top towards -Z, which is a negative turn around X.
        let lean = self.run * LEAN;
        let turned = Quat::from_euler(EulerRot::XZY, lean.y, -lean.x, 0.0);
        // Around its middle, so its head stays near the middle of what shots hit.
        let middle = Vec3::Y * (PLAYER_HEIGHT / 2.0);
        Transform::from_translation(middle - turned * middle + Vec3::Y * bounce)
            .with_rotation(turned)
    }

    /// Where the foot on `side` (-1 for left, 1 for right) is.
    fn foot(&self, side: f32) -> Transform {
        let (swing, lift) = (self.stride + if side > 0.0 { PI } else { 0.0 }).sin_cos();
        let forward = self.run * STRIDE * swing;
        // Off the ground on the way forward only.
        let step = self.run.length() * FOOT_LIFT * lift.max(0.0);
        // In the air, legs dangle apart with their toes down.
        let dangle = Vec3::new(side * 0.03, -0.03, side * 0.07) * self.air;
        // The heel comes up behind, high enough to keep the toes out of the floor.
        let toes = self.run.length() * 0.5 * swing.min(0.0) - self.air * 0.45;
        let up = step - toes * 0.07;
        Transform::from_translation(foot_at(side) + Vec3::new(forward.x, up, forward.y) + dangle)
            .with_rotation(Quat::from_rotation_x(toes))
    }

    /// Where the gun turns around, for a player looking up by `pitch` (radians).
    fn arms(&self, pitch: f32) -> Transform {
        let turned = Quat::from_rotation_x(pitch);
        let back = turned * Vec3::Z * (self.recoil * self.recoil * RECOIL);
        Transform::from_translation(SHOULDERS + back).with_rotation(turned)
    }
}

/// The middle of the foot on `side` (-1 for left, 1 for right) when standing.
fn foot_at(side: f32) -> Vec3 {
    FOOT * Vec3::new(side, 1.0, 1.0)
}

type MovingCharacter = (
    &'static Shooter,
    &'static ShooterState,
    &'static LinearVelocity,
    &'static Transform,
    &'static mut Character,
);

/// Make characters walk, jump and aim like their players.
fn move_characters(
    time: Res<Time>,
    mut characters: Query<MovingCharacter>,
    mut parts: Query<&mut Transform, Without<Character>>,
) {
    let dt = time.delta_secs();
    for (shooter, state, velocity, transform, mut character) in &mut characters {
        let velocity = transform.rotation.inverse() * velocity.0;
        character.motion.step(velocity, state.grounded, dt);
        let motion = character.motion;

        let mut place = |part: Entity, at: Transform| {
            if let Ok(mut transform) = parts.get_mut(part) {
                *transform = at;
            }
        };
        let mut body = motion.body();
        body.translation.y -= PLAYER_HEIGHT / 2.0;
        if character.feet.is_none() {
            // Each on its own beat.
            let beat = time.elapsed_secs_wrapped() * FLOAT_SPEED + f32::from(shooter.color);
            body.translation.y += FLOAT * beat.sin();
        }
        place(character.figure, body);
        for (foot, side) in character.feet.into_iter().flatten().zip([-1.0, 1.0]) {
            place(foot, motion.foot(side));
        }
        place(character.arms, motion.arms(state.pitch));
    }
}

fn recoil_when_firing(
    fired: On<Add<PaintBall>>,
    balls: Query<&PaintBall>,
    mut characters: Query<(&Shooter, &mut Character)>,
) {
    let Ok(ball) = balls.get(fired.entity) else {
        return;
    };
    for (shooter, mut character) in &mut characters {
        if shooter.owner == ball.shooter {
            character.motion.recoil = 1.0;
        }
    }
}

fn flash_held_guns(
    characters: Query<(&Shooter, &Character)>,
    mut muzzles: Query<(&Muzzle, &mut Transform, &mut Visibility)>,
) {
    for (muzzle, mut transform, mut visibility) in &mut muzzles {
        let holder = characters
            .iter()
            .find(|(shooter, _)| muzzle.0 == Some(shooter.owner));
        if let Some((_, character)) = holder {
            flash_size(character.motion.recoil, &mut transform, &mut visibility);
        }
    }
}

#[cfg(test)]
mod tests {
    use avian3d::prelude::{Position, Rotation};
    use bevy::prelude::*;
    use lightyear::prelude::{LocalTimeline, PeerId, Tick};

    use super::{
        Character, CharacterLook, FIGURES, Figure, Motion, Outline, Tones, attach_characters,
        foot_at, foot_model, hide_characters, light_outlines, prepare_characters,
    };
    use crate::body::{Health, Shooter, SpawnShield};
    use crate::config::{
        PAINT_BALL_RADIUS, PLAYER_CAPSULE_LENGTH, PLAYER_HEIGHT, PLAYER_RADIUS, WALK_SPEED,
    };
    use crate::pickups::HeldWeapon;
    use crate::spectate::Watched;
    use smocka_shared::avatars::AVATARS;
    use smocka_shared::minigames::effect_materials::EffectMaterials;
    use smocka_shared::players::PLAYER_COLORS;
    use smocka_shootout::pickups::{ActiveBuff, BuffKind};

    /// How far `point`, measured from a player's feet, is outside the capsule that shots hit.
    fn outside(point: Vec3) -> f32 {
        let bottom = PLAYER_RADIUS;
        let spine = Vec3::Y * point.y.clamp(bottom, bottom + PLAYER_CAPSULE_LENGTH);
        point.distance(spine) - PLAYER_RADIUS
    }

    fn figure(color: usize) -> Figure {
        FIGURES[color](Tones::new(PLAYER_COLORS[color]))
    }

    /// Every corner of the character in `color` while moving like `motion`, from the feet of the
    /// player: its body and its feet.
    fn corners(color: usize, motion: &Motion) -> Vec<Vec3> {
        let figure = figure(color);
        let mut corners = figure.model.positions;
        if !figure.floats {
            for side in [-1.0, 1.0] {
                let foot = foot_model(PLAYER_COLORS[color]).positions;
                corners.extend(foot.into_iter().map(|corner| motion.foot(side) * corner));
            }
        }
        let body = motion.body();
        corners.iter().map(|&corner| body * corner).collect()
    }

    /// The most any corner of the character in `color` sticks out of what shots hit.
    fn sticks_out(color: usize, motion: &Motion) -> f32 {
        corners(color, motion)
            .into_iter()
            .map(outside)
            .fold(f32::MIN, f32::max)
    }

    fn after_running(velocity: Vec3, grounded: bool, seconds: f32) -> Motion {
        let mut motion = Motion::default();
        for _ in 0..(seconds * 60.0) as u32 {
            motion.step(velocity, grounded, 1.0 / 60.0);
        }
        motion
    }

    #[test]
    fn whatever_you_see_of_a_player_you_can_hit() {
        for (color, avatar) in AVATARS.iter().enumerate() {
            let standing = sticks_out(color, &Motion::default());
            assert!(
                standing < PAINT_BALL_RADIUS,
                "the {} sticks out by {standing}",
                avatar.name
            );
            // Or as good as, while running.
            for frames in 0..12 {
                let time = 1.0 + frames as f32 / 60.0;
                let motion = after_running(Vec3::NEG_Z * WALK_SPEED, true, time);
                let running = sticks_out(color, &motion);
                assert!(
                    running < PAINT_BALL_RADIUS + 0.08,
                    "the {} sticks out by {running} running",
                    avatar.name
                );
            }
        }
    }

    #[test]
    fn characters_fill_most_of_what_can_be_hit() {
        for (color, avatar) in AVATARS.iter().enumerate() {
            let corners = corners(color, &Motion::default());
            let low = corners.iter().copied().reduce(Vec3::min).unwrap();
            let high = corners.iter().copied().reduce(Vec3::max).unwrap();
            assert!(low.y.abs() < 0.12, "the {} floats", avatar.name);
            assert!(
                high.y > PLAYER_HEIGHT * 0.93,
                "the {} is short",
                avatar.name
            );
            let width = (high.x - low.x) / 2.0;
            assert!(width > PLAYER_RADIUS * 0.94, "the {} is thin", avatar.name);
        }
    }

    #[test]
    fn standing_still_is_standing_still() {
        let motion = after_running(Vec3::ZERO, true, 1.0);
        assert_eq!(motion.body().translation, Vec3::ZERO);
        for side in [-1.0, 1.0] {
            assert!(motion.foot(side).translation.distance(foot_at(side)) < 1e-5);
        }
    }

    #[test]
    fn characters_lean_into_a_run() {
        for velocity in [Vec3::NEG_Z, Vec3::Z, Vec3::X, Vec3::NEG_X] {
            let body = after_running(velocity * WALK_SPEED, true, 1.0).body();
            let up = body * (Vec3::Y * PLAYER_HEIGHT) - body * Vec3::ZERO;
            assert!(up.dot(velocity) > 0.05, "leans to {up}, not {velocity}");
        }
    }

    #[test]
    fn feet_never_step_through_the_floor() {
        let foot = foot_model(PLAYER_COLORS[0]).positions;
        for frame in 0..60 {
            let time = frame as f32 / 60.0;
            let motion = after_running(Vec3::NEG_Z * WALK_SPEED, true, time);
            for side in [-1.0, 1.0] {
                let at = motion.foot(side);
                let lowest = foot.iter().map(|&corner| (at * corner).y);
                let lowest = lowest.fold(f32::MAX, f32::min);
                assert!(lowest > -0.01, "{lowest} at {time}");
            }
        }
    }

    #[test]
    fn every_opponent_gets_a_body_and_only_those_up_are_seen() {
        let mut world = World::new();
        world.init_resource::<Assets<Mesh>>();
        world.init_resource::<Assets<StandardMaterial>>();
        world.init_resource::<EffectMaterials>();
        world.insert_resource(Watched(Some(PeerId::Netcode(2))));
        world.run_system_cached(prepare_characters).unwrap();
        let players: Vec<Entity> = (0..PLAYER_COLORS.len() as u8)
            .map(|color| {
                let shooter = Shooter {
                    owner: PeerId::Netcode(u64::from(color)),
                    name: String::new(),
                    color,
                    team: None,
                };
                let health = Health {
                    remaining: if color == 3 { 0 } else { 4 },
                    max: 4,
                };
                world
                    .spawn((shooter, health, Position::default(), Rotation::default()))
                    .id()
            })
            .collect();
        world.run_system_cached(attach_characters).unwrap();
        world.run_system_cached(hide_characters).unwrap();
        for (color, player) in players.into_iter().enumerate() {
            let character = world.get::<Character>(player).unwrap();
            assert_eq!(character.feet.is_none(), figure(color).floats);
            // Not the one this peer sees through, nor the one who's knocked out.
            let hidden = *world.get::<Visibility>(player).unwrap() == Visibility::Hidden;
            assert_eq!(hidden, color == 2 || color == 3);
        }
    }

    #[test]
    fn armed_and_shielded_opponents_light_up() {
        let mut world = World::new();
        world.init_resource::<Assets<Mesh>>();
        world.init_resource::<Assets<StandardMaterial>>();
        world.init_resource::<EffectMaterials>();
        world.init_resource::<LocalTimeline>();
        world.run_system_cached(prepare_characters).unwrap();
        let until = Tick(0) + 10;
        let kind = BuffKind::RapidFire;
        let held = HeldWeapon(Some(ActiveBuff { kind, until }));
        let armed = world.spawn((SpawnShield::default(), held)).id();
        let shielded = world.spawn((SpawnShield(Some(until)), held)).id();
        let neither = world
            .spawn((SpawnShield::default(), HeldWeapon::default()))
            .id();
        let mut outline = |character| {
            let line = MeshMaterial3d::<StandardMaterial>::default();
            world.spawn((Outline { character }, line)).id()
        };
        let [armed, shielded, neither] = [armed, shielded, neither].map(&mut outline);
        world.run_system_cached(light_outlines).unwrap();

        let look = world.resource::<CharacterLook>();
        let line = |outline: Entity| {
            let material = world.get::<MeshMaterial3d<StandardMaterial>>(outline);
            &material.unwrap().0
        };
        assert_eq!(line(armed), look.weapon_line(kind));
        assert_eq!(line(shielded), &look.shield);
        assert_eq!(line(neither), &look.outline);
    }

    #[test]
    fn guns_point_where_players_look() {
        let motion = Motion {
            recoil: 1.0,
            ..default()
        };
        for pitch in [-1.2_f32, 0.0, 0.7] {
            let aim = motion.arms(pitch).rotation * Vec3::NEG_Z;
            assert!((aim.y - pitch.sin()).abs() < 1e-5);
        }
    }
}
