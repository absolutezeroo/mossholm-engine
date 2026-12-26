//! The world on screen: chunk meshes, built as the server's chunks arrive, drawn with the
//! block texture array (ADR 0022).

pub mod animation;
pub mod chunks;
pub mod culling;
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
