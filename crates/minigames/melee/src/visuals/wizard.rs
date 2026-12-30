//! Local-only 3D visuals for Fallen Wizards and their world-shaking spells:
//! - Floating wizard avatars, targeting reticle, and slow auras (`avatar`).
//! - Interactive courtyard props blasted and swirled by spells (`props`).
//! - Terrain eruptions, sky meteors, vortices, frost spires, waves, and debris (`spells`).

mod avatar;
mod props;
mod spells;

use bevy::prelude::*;

use crate::PHASE;
use crate::config::VORTEX_RADIUS;
use crate::wizard::SpellKind;
use smocka_shared::minigames::impact::unfrozen;

const METEOR_COLOR: Color = Color::srgb(1.0, 0.42, 0.10);
const METEOR_CORE_COLOR: Color = Color::srgb(1.0, 0.86, 0.36);
const VORTEX_COLOR: Color = Color::srgb(0.66, 0.30, 1.0);
const VORTEX_ACCENT: Color = Color::srgb(0.32, 0.86, 1.0);
const FROST_COLOR: Color = Color::srgb(0.30, 0.88, 1.0);
const FROST_CORE_COLOR: Color = Color::srgb(0.82, 0.97, 1.0);

fn spell_color(kind: SpellKind) -> Color {
    match kind {
        SpellKind::Meteor => METEOR_COLOR,
        SpellKind::Vortex => VORTEX_COLOR,
        SpellKind::Frostquake => FROST_COLOR,
    }
}

/// Cached primitive meshes for wizard spells and auras so casts and meteor trails reuse handles
/// instead of allocating new GPU mesh assets every frame or cast.
#[derive(Resource)]
struct WizardVfxMeshes {
    meteor_outer: Handle<Mesh>,
    meteor_core: Handle<Mesh>,
    vortex_core: Handle<Mesh>,
    vortex_rings: [Handle<Mesh>; 5],
    slab: Handle<Mesh>,
    frost_spire: Handle<Mesh>,
    wave_ring: Handle<Mesh>,
    wave_dome: Handle<Mesh>,
    sky_beam: Handle<Mesh>,
    debris_cube: Handle<Mesh>,
    slow_aura: Handle<Mesh>,
}

fn init_wizard_vfx_meshes(mut meshes: ResMut<Assets<Mesh>>, mut commands: Commands) {
    let vortex_rings = std::array::from_fn(|i| {
        let frac = i as f32 / 4.0;
        let radius = 1.4 + frac * (VORTEX_RADIUS * 0.78);
        meshes.add(
            Torus::new(0.08 + frac * 0.04, radius)
                .mesh()
                .minor_resolution(8)
                .major_resolution(32),
        )
    });
    commands.insert_resource(WizardVfxMeshes {
        meteor_outer: meshes.add(Sphere::new(0.90).mesh().ico(1).expect("valid icosphere")),
        meteor_core: meshes.add(Sphere::new(0.55).mesh().ico(1).expect("valid icosphere")),
        vortex_core: meshes.add(Cylinder::new(0.65, 9.5).mesh().resolution(16)),
        vortex_rings,
        slab: meshes.add(Cuboid::new(1.55, 0.42, 1.55)),
        frost_spire: meshes.add(Cone::new(0.55, 2.8)),
        wave_ring: meshes.add(
            Torus::new(0.08, 1.0)
                .mesh()
                .minor_resolution(8)
                .major_resolution(32),
        ),
        wave_dome: meshes.add(Sphere::new(1.0).mesh().ico(2).expect("valid icosphere")),
        sky_beam: meshes.add(Cylinder::new(1.0, 28.0).mesh().resolution(12)),
        debris_cube: meshes.add(Cuboid::from_size(Vec3::ONE)),
        slow_aura: meshes.add(Torus::new(0.05, 0.72)),
    });
}

pub(super) struct WizardVisualsPlugin;

impl Plugin for WizardVisualsPlugin {
    fn build(&self, app: &mut App) {
        app.add_observer(spells::on_wizard_spell_vfx);
        app.add_systems(
            OnEnter(PHASE),
            (init_wizard_vfx_meshes, avatar::spawn_reticle),
        );
        app.add_systems(OnExit(PHASE), |mut commands: Commands| {
            commands.remove_resource::<WizardVfxMeshes>();
        });
        app.add_systems(
            Update,
            (
                props::spawn_arena_props,
                avatar::spawn_missing_wizard_avatars,
                avatar::sync_wizard_avatars,
                avatar::sync_reticle,
                avatar::sync_slow_auras,
                props::step_arena_props,
                spells::step_spell_debris,
                spells::step_heaving_slabs,
                spells::step_frost_spires,
                spells::step_falling_meteors,
                spells::step_expanding_waves,
                spells::step_sky_beams,
                spells::step_visual_vortices,
            )
                .run_if(unfrozen)
                .run_if(in_state(PHASE)),
        );
    }
}
