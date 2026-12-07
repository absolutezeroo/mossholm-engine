//! Networking glue shared by client and server: channels, messages, replicated components, inputs.
//!
//! The only crate that knows the networking library (ADR 0003); switching libraries must only
//! touch this crate and the client/server plugin wiring.

// Placeholders: remove once the crate actually uses these dependencies.
use game_protocol as _;
use game_sim as _;
