//! Player characters (ADR 0043): the body shape's glb is spawned once per player through
//! `WorldAssetRoot`, its meshes drawn by the one skin material every player shares, and one
//! shared `AnimationGraph` drives every character from its simulated motion.
//!
//! - `assets`: loads the default body shape's glb (asset root = the content dir), then builds
//!   the shared graph and the skin material once it is loaded.
//! - `spawn`: gives each [`Character`] its model and switches its meshes to the skin material.
//! - `skin`: the data the shader reads (layer array, ramp table, look rows), proven equal to
//!   `game_content`'s reference compositing.
//! - `skin_material`: that material and `skin.wesl`.
//! - `animation`: picks the clip from `SimVel`/`MoveState`, faces the movement direction.
//! - `material`: the lit material of held items and equipment, shared per source material.
//! - `light`: each character's meshes tagged with the terrain light at its eyes (ADR 0042);
//!   the tag's high 16 bits name its look's row (`looks`).
//! - `looks`: the look this player declares (`client.ron`'s `appearance`) and the row of the
//!   looks buffer each player's replicated look is drawn with.

mod animation;
mod assets;
pub mod light;
pub(crate) mod looks;
pub(crate) mod material;
mod skin;
pub(crate) mod skin_material;
mod spawn;

use bevy::prelude::*;

use crate::content::PlayerCharacter;

pub(crate) use animation::{AnimationSettings, animate};
pub use spawn::Character;

/// Adds the player characters, built from this definition (the game pack's player character).
pub struct CharacterPlugin(pub PlayerCharacter);

/// The character every model is built from: its file, decoded layers, and the pack its
/// paths are in.
#[derive(Resource)]
struct PlayerSkins(PlayerCharacter);

impl Plugin for CharacterPlugin {
    fn build(&self, app: &mut App) {
        app.insert_resource(PlayerSkins(self.0.clone()))
            .add_plugins((
                material::plugin,
                skin_material::plugin,
                assets::plugin,
                spawn::plugin,
                animation::plugin,
                light::plugin,
                looks::plugin,
            ));
    }
}
