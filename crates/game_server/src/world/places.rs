//! The places the server's work behind the tick shares with the client of the same process (ADR
//! 0089): chunks and far tiles are made only while they have one.

use std::sync::Arc;

use bevy::prelude::Resource;
use game_work::Places;

/// The places of the process: the client's in single player. By default there is no limit, as on a
/// dedicated server: no frame shares its machine, and its pools are sized for it alone.
#[derive(Resource, Clone, Debug)]
pub struct WorkPlaces(pub Arc<Places>);

impl Default for WorkPlaces {
    fn default() -> Self {
        Self(Arc::new(Places::new(usize::MAX)))
    }
}
