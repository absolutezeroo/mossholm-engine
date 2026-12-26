//! The way of each mesh, from the moment a chunk needs one to the moment it is on screen or given
//! up ([`MESHES`], a [`Journey`] of `game_profiler`): how long it waited for its neighbours, for its
//! turn and for a thread, how long the work took, and which meshes were made for nothing.

use std::collections::HashMap;

use game_profiler::{Journey, MAX_STAGES, Trip, now};
use game_voxel::ChunkPos;

/// Every mesh wanted by the queue. The chunks known empty need none and are not in it.
pub static MESHES: Journey = Journey::new(
    "chunk mesh",
    &["neighbours", "turn", "thread", "mesh", "collect", "upload"],
    &[
        "arrival",
        "neighbour",
        "light",
        "server change",
        "moving part",
        "distance",
        "setting",
    ],
    &[
        "shown",
        "replaced",
        "unloaded",
        "edited",
        "neighbour left",
        "never started",
    ],
)
// The wait for the neighbours is the network's, and lasts seconds: only a figure on the item.
.drawn_from(READY);

const READY: usize = 1;
const STARTED: usize = 2;
const COLLECTED: usize = 5;

/// Why a chunk needs a mesh: a place in [`MESHES`]' reasons.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum Reason {
    /// It arrived.
    Arrival,
    /// A chunk around it arrived.
    Neighbour,
    /// The light it reads changed.
    Light,
    /// The server changed blocks that show on it.
    ServerChange,
    /// A moving part it draws got where it went.
    MovingPart,
    /// The player came near it, or went far from it.
    Distance,
    /// The player changed how chunks are drawn.
    Setting,
}

/// How a mesh ended: a place in [`MESHES`]' endings. All but the first and the last are work
/// thrown away.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum Ending {
    Shown,
    /// Another mesh of the chunk was started, or its blocks came again.
    Replaced,
    Unloaded,
    /// The player changed the chunk, which was meshed at once.
    Edited,
    /// A chunk around it left before it was shown.
    NeighbourLeft,
    /// Given up while it waited: no work was lost.
    NeverStarted,
}

/// Meshes made and not shown, since the start of the process.
pub fn thrown_away() -> u64 {
    [
        Ending::Replaced,
        Ending::Unloaded,
        Ending::Edited,
        Ending::NeighbourLeft,
    ]
    .into_iter()
    .map(|ending| MESHES.ended_as(ending as u8))
    .sum()
}

#[derive(Debug, Clone, Copy)]
struct Attempt {
    reason: Reason,
    moments: [u64; MAX_STAGES + 1],
}

/// The meshes on their way. A chunk has at most one waiting and one started: a change of the light
/// queues it again without giving up the mesh being made.
#[derive(Debug, Default)]
pub(super) struct Attempts {
    waiting: HashMap<ChunkPos, Attempt>,
    started: HashMap<ChunkPos, Attempt>,
}

impl Attempts {
    /// `pos` needs a mesh for `reason`; one that waits already keeps its place and its reason.
    pub(super) fn wanted(&mut self, pos: ChunkPos, reason: Reason) {
        self.waiting.entry(pos).or_insert_with(|| {
            let mut moments = [0; MAX_STAGES + 1];
            moments[0] = now();
            Attempt { reason, moments }
        });
    }

    /// `pos` has all it needs to be meshed.
    pub(super) fn ready(&mut self, pos: ChunkPos) {
        if let Some(attempt) = self.waiting.get_mut(&pos)
            && attempt.moments[READY] == 0
        {
            attempt.moments[READY] = now();
        }
    }

    /// `pos` waits for a neighbour, again if it was ready.
    pub(super) fn not_ready(&mut self, pos: ChunkPos) {
        if let Some(attempt) = self.waiting.get_mut(&pos) {
            attempt.moments[READY] = 0;
        }
    }

    /// `pos` was given to the mesh threads.
    pub(super) fn started(&mut self, pos: ChunkPos) {
        self.finish(pos, Ending::Replaced);
        // One the server changed may be started with others before it was queued itself.
        self.wanted(pos, Reason::ServerChange);
        self.ready(pos);
        if let Some(mut attempt) = self.waiting.remove(&pos) {
            attempt.moments[STARTED] = now();
            self.started.insert(pos, attempt);
        }
    }

    /// `pos` needs no mesh after all: it is known empty.
    pub(super) fn known_empty(&mut self, pos: ChunkPos) {
        self.finish(pos, Ending::Replaced);
        self.waiting.remove(&pos);
    }

    /// The mesh of `pos`, made from `built[0]` to `built[1]`, is back on the main thread.
    pub(super) fn collected(&mut self, pos: ChunkPos, built: [u64; 2]) {
        if let Some(attempt) = self.started.get_mut(&pos) {
            [attempt.moments[3], attempt.moments[4]] = built;
            attempt.moments[COLLECTED] = now();
        }
    }

    /// The mesh started for `pos`, if any, ended.
    pub(super) fn finish(&mut self, pos: ChunkPos, ending: Ending) {
        if let Some(attempt) = self.started.remove(&pos) {
            end(pos, attempt, ending);
        }
    }

    /// Nothing about `pos` is wanted any more.
    pub(super) fn give_up(&mut self, pos: ChunkPos, ending: Ending) {
        self.finish(pos, ending);
        if let Some(attempt) = self.waiting.remove(&pos) {
            end(pos, attempt, Ending::NeverStarted);
        }
    }
}

fn end(pos: ChunkPos, mut attempt: Attempt, ending: Ending) {
    attempt.moments[MAX_STAGES] = now();
    MESHES.ended(Trip {
        item: [pos.x, pos.y, pos.z],
        reason: attempt.reason as u8,
        ending: ending as u8,
        moments: attempt.moments,
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    const POS: ChunkPos = ChunkPos::new(1, 2, 3);

    fn ended(ending: Ending) -> u64 {
        MESHES.ended_as(ending as u8)
    }

    #[test]
    fn the_lists_of_the_journey_are_those_of_the_code() {
        assert_eq!(MESHES.stages().len(), COLLECTED + 1);
        assert_eq!(
            MESHES.snapshot().endings().last(),
            Some(&("never started", 0))
        );
        assert_eq!(Ending::NeverStarted as usize, 5);
        assert_eq!(MESHES.snapshot().reasons().last(), Some(&("setting", 0)));
        assert_eq!(Reason::Setting as usize, 6);
    }

    #[test]
    fn a_mesh_shown_went_through_every_stage() {
        game_profiler::set_on(true);
        let mut attempts = Attempts::default();
        attempts.wanted(POS, Reason::Arrival);
        // The light changed while it waited: the same mesh answers both.
        attempts.wanted(POS, Reason::Light);
        attempts.ready(POS);
        attempts.started(POS);
        attempts.collected(POS, [now(), now()]);
        attempts.finish(POS, Ending::Shown);
        let done = MESHES.snapshot();
        assert_eq!(done.count(), 1);
        assert_eq!(done.reasons()[0], ("arrival", 1));
        assert_eq!(done.whole.count(), 1);
        assert!(done.times.iter().all(|stage| stage.count() == 1));
    }

    #[test]
    fn work_thrown_away_is_told_from_a_wait_given_up() {
        let mut attempts = Attempts::default();
        attempts.wanted(POS, Reason::Arrival);
        attempts.started(POS);
        attempts.wanted(POS, Reason::Light);
        // The first is still being made: the second takes its place.
        attempts.started(POS);
        assert_eq!((ended(Ending::Replaced), thrown_away()), (1, 1));
        attempts.wanted(POS, Reason::Light);
        attempts.give_up(POS, Ending::Unloaded);
        assert_eq!((ended(Ending::Unloaded), thrown_away()), (1, 2));
        assert_eq!(ended(Ending::NeverStarted), 1);
        attempts.wanted(POS, Reason::Arrival);
        attempts.known_empty(POS);
        assert_eq!(MESHES.snapshot().count(), 3, "it needed no mesh");
        assert!(attempts.waiting.is_empty() && attempts.started.is_empty());
    }
}
