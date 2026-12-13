//! Player interest management (ADR 0032): which players each client receives.
//!
//! The server indexes players by interest cell (a chunk column) and decides, on cell
//! crossings only, which pairs of players see each other: visible within `R` cells, hidden
//! past `R + h`, unchanged in between. `grid` is the pure index (no Bevy); the replication
//! side sets lightyear's visibility from the changes it returns.

pub mod grid;
