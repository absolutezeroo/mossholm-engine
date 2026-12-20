//! Modular voxel characters (step 1 of the pipeline in the "Optimized modular voxel
//! characters" report): the skeleton glb is spawned once per player through
//! `WorldAssetRoot`, the parts of its look become rigid children of the bones, and one shared
//! `AnimationGraph` drives every character from its simulated motion.
//!
//! - `assets`: loads the skeleton and part glbs (asset root = the content dir), then builds the
//!   shared graph and the part pieces once everything is loaded.
//! - `spawn`: gives each [`Character`] its model, attaches parts and hides covered regions.
//! - `animation`: picks the clip from `SimVel`/`MoveState`, faces the movement direction.
//! - `material`: the toon material shared per source material (never per player): every
//!   imported `StandardMaterial` becomes one cached `CharacterMaterial`.
//! - `light`: each character's meshes tagged with the terrain light at its eyes (ADR 0042).
//
// The glb textures are kept (their key colours are the default palette); palette tinting
// (MeshTag + palette texture, read by `character.wesl`) is the next step of the report.

mod animation;
mod assets;
pub mod light;
pub(crate) mod material;
mod spawn;

use bevy::prelude::*;
use game_content::CharacterDef;

use crate::content::PlayerCharacter;

pub(crate) use animation::AnimationSettings;
pub use spawn::Character;

/// Adds modular characters, built from this definition (the game pack's player character).
pub struct CharacterPlugin(pub PlayerCharacter);

/// The character definition every model is built from, and the pack its model paths are in.
#[derive(Resource)]
struct Humanoid {
    pack: String,
    def: CharacterDef,
}

impl Plugin for CharacterPlugin {
    fn build(&self, app: &mut App) {
        app.insert_resource(Humanoid {
            pack: self.0.pack.clone(),
            def: self.0.def.clone(),
        })
        .add_plugins((
            material::plugin,
            assets::plugin,
            spawn::plugin,
            animation::plugin,
            light::plugin,
        ));
    }
}
