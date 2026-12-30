//! Player physics: the axis-by-axis AABB sweep, the integer trig table, the body it moves
//! and how it comes from what a pack says of it (ADR 0055), the pure player controller and its ECS wiring (ADR 0008), the surfaces it walks on
//! and the blocks that move it (ADR 0051), the fluids it swims in (ADR 0047), the solid blocks it holds on to (ADR 0097), the fields that draw it (ADR 0093), and the stacks of items that lie
//! in the world (ADR 0091). [`told`] is the state of a body that is no player, as clients are told it (ADR 0096).

pub(crate) mod body;
pub(crate) mod cling;
pub(crate) mod collision;
pub(crate) mod derive;
mod edge;
mod feels;
mod fields;
pub(crate) mod lying;
pub(crate) mod motion;
pub(crate) mod movement;
pub(crate) mod player;
pub(crate) mod statuses;
pub(crate) mod surface;
pub(crate) mod swim;
mod told;
pub(crate) mod touch;
pub(crate) mod trig;
