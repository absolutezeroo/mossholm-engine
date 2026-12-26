//! Where things are: block, chunk and local coordinates, fixed-point sub-block positions and
//! boxes, and the block raycast.

pub(crate) mod coords;
pub(crate) mod fixed;
pub(crate) mod raycast;

pub use fixed::SUB_BLOCK_SHIFT;
pub use raycast::{RayCell, RayHit, raycast, raycast_cells};
