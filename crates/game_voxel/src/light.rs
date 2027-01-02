//! Light (ADR 0042): the light of a region of cells (`region.rs`), from what each block state
//! emits. It is derived from blocks, never stored on disk nor sent (only the open sky is, from
//! the server).

mod hood;
mod region;
mod sky;
mod why;
mod world;

pub use crate::emission::{Dampening, Emission, MAX_LIGHT_LEVEL};
pub use hood::LightHood;
pub use region::{
    Light, LightCell, LightRegion, MAX_REGION_CELLS, SKY, flood_light, reference_light,
};
pub use sky::{blocker_columns, is_sky_blocker};
pub use why::{Begins, Hidden, LightCheck, LightStep, LightWay, LitCells, SideLight, WrongLight};
pub use world::{
    CellSource, ChunkCells, ChunkLight, ChunkLightCells, ChunkSource, LightWorld, light_cell,
};
