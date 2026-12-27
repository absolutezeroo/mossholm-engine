//! The world on screen: chunk meshes, built as the server's chunks arrive, drawn with the
//! block texture array (ADR 0022).

use bevy::prelude::*;

/// Gives the app these block textures: the looks, the files they come from and their pixels
/// apart, moved out and not cloned. [`textures::BlockTextures`] itself stays until the
/// materials upload it (`material`).
pub(crate) fn replace_textures(world: &mut World, mut textures: textures::BlockTextures) {
    let looks = chunks::PackLooks(std::mem::take(&mut textures.pack));
    world.insert_resource(looks);
    world.insert_resource(std::mem::take(&mut textures.files));
    world.insert_resource(textures.pixels());
    world.insert_resource(textures);
}

pub mod animation;
pub mod blended_jobs;
pub mod chunks;
pub mod covered;
pub mod culling;
pub mod facing;
pub mod fall;
pub mod far;
#[cfg(test)]
mod fluid_gpu_tests;
pub mod light;
pub mod look_files;
pub mod material;
pub mod meshing;
pub mod models;
pub mod moving;
pub mod places;
mod ready;
mod respecialize;
pub mod sight;
pub mod slabs;
pub mod textures;
pub mod vertex;

#[cfg(test)]
mod gpu_tests;
#[cfg(test)]
mod joined_gpu_tests;
#[cfg(test)]
mod parts_gpu_tests;
#[cfg(test)]
mod sky_gpu_tests;
