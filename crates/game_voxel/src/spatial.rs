//! Where things are: block, chunk and local coordinates, the faces of a block, fixed-point
//! sub-block positions and boxes.

pub(crate) mod coords;
pub(crate) mod edge;
pub(crate) mod face;
pub(crate) mod fixed;

pub use fixed::SUB_BLOCK_SHIFT;
