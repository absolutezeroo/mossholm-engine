//! What the block mechanisms do in a frame of edits, a file each: the state of `crate::mechanisms` says
//! what is due, and here it is changed in the world, journaled and told like an edit. Their order is
//! `edit::systems::settle_edits`'s.

mod creatures;
mod falls;
mod flow;
mod matches;
mod movers;
mod noted;
mod pushes;
mod reservoirs;
mod responses;
mod scheduled;
mod scripted;
mod senses;
mod signals;
mod spreads;
mod timed;

pub(crate) use creatures::{CreatureWorks, Work, WorksOn};
pub(super) use falls::{Bodies, Fallen, Settling};
pub(crate) use flow::FlowContext;
pub(crate) use reservoirs::Held;
pub(super) use responses::Answered;
pub(crate) use scripted::NotSet;
pub(crate) use senses::Counts;
pub(super) use signals::Signalled;
pub(super) use timed::Aged;
