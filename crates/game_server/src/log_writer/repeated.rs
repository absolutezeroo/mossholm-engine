//! How often one place of the code may write a line that a peer can cause at will: the network
//! library logs each packet it cannot read, so a connected client could fill the disk, and the
//! queue in which every other line waits.

use std::collections::HashMap;
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use bevy::log::tracing::Metadata;
use bevy::log::tracing::callsite::Identifier;

/// The targets (and what is under them) whose lines a peer can cause at will.
const CAUSED_BY_PEERS: [&str; 2] = ["lightyear", "game_server::lan"];

/// Lines each place of these targets may write per [`PERIOD`]: enough to see what goes on.
pub(super) const LINES: u32 = 10;
pub(super) const PERIOD: Duration = Duration::from_secs(60);

/// The places that wrote, one entry each: as many as the code has, at most.
#[derive(Default, Debug)]
pub(super) struct Repeated(Mutex<HashMap<Identifier, Place>>);

#[derive(Debug)]
struct Place {
    since: Instant,
    lines: u32,
    left_out: u64,
}

impl Repeated {
    /// Whether the line of `place` may be written `now`; `Some` with how many of its lines were
    /// left out since the last one written.
    pub(super) fn admit(&self, place: &Metadata<'_>, now: Instant) -> Option<u64> {
        if !CAUSED_BY_PEERS
            .iter()
            .any(|target| place.target().starts_with(target))
        {
            return Some(0);
        }
        // Held for a few instructions, by whoever logs one of these lines. A panic in here cannot
        // leave the counts wrong enough to matter.
        let mut places = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let place = places.entry(place.callsite()).or_insert(Place {
            since: now,
            lines: 0,
            left_out: 0,
        });
        if now.saturating_duration_since(place.since) >= PERIOD {
            place.since = now;
            place.lines = 0;
        }
        if place.lines >= LINES {
            place.left_out = place.left_out.saturating_add(1);
            return None;
        }
        place.lines += 1;
        Some(std::mem::take(&mut place.left_out))
    }
}
