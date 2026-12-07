//! Player physics: the axis-by-axis AABB sweep, the integer trig table, the pure player
//! controller and its ECS wiring (ADR 0008).

pub(crate) mod collision;
pub(crate) mod movement;
pub(crate) mod player;
pub(crate) mod trig;
