//! What minigames share, and the [`Minigame`]s themselves as the rest of the game knows them: what
//! each one is called, its settings and its controls.

pub mod asset_preload;
pub mod bursts;
mod catalog;
pub mod countdown;
pub mod effect_materials;
pub mod gltf_models;
pub mod impact;
pub mod kinematic_3d;
pub mod lag_compensation;
pub mod lighting;
pub mod mipmaps;
pub mod model;
pub mod outcome;
pub mod outline;
pub mod paddle_model;
pub mod paddle_skin;
pub mod pong_paddle;
pub mod runner_figure;
pub mod scroll_zoom;
pub mod settings;
pub mod shader_preload;
pub mod sky;
pub mod smoothing;
pub mod sounds;
pub mod spectate;
pub mod surface_grain;
pub mod surroundings;
pub mod tabletop;
pub mod teams;
pub mod tumble;
pub mod util;
pub mod water;
pub mod wind_sway;
pub mod world_bar;

pub use bursts::BurstEffect;
pub use catalog::{Minigame, MinigameInfo, mark_controlled};
pub use effect_materials::EffectMaterials;
