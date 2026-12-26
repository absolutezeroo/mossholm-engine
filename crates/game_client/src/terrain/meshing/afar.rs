//! [`SeenAfar`]: which chunks are drawn as seen from afar (ADR 0022 amendment of 2026-12-26), the
//! holes of their blocks closed where the packs say so (`filled_afar`): a mass of such blocks far
//! away costs its outside alone, not every face seen through its holes. Or all of them, near ones too,
//! for a player who chose so (`MeshingSettings::open_holes`): then nothing changes with the distance.
//!
//! Only the chunks that hold such a block are followed: the mesh of any other is the same at every
//! distance.

use std::collections::HashMap;

use bevy::prelude::*;
use game_voxel::ChunkPos;

use super::MeshingSettings;
use super::pacing::distance_sq;

/// How the blocks `filled_afar` of a chunk are drawn.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Holes {
    #[default]
    Open,
    /// Closed, for the chunk is far away. Those of the chunks around may not be.
    Closed,
    /// Closed, as in every other chunk.
    ClosedEverywhere,
}

/// How the chunks holding a block `filled_afar` are drawn, and from where they are seen.
#[derive(Resource, Debug, Default)]
pub struct SeenAfar {
    /// The player's chunk.
    center: ChunkPos,
    /// `MeshingSettings::fill_holes_from`.
    from: u32,
    /// Not `MeshingSettings::open_holes`.
    everywhere: bool,
    /// How the mesh shown of each is drawn. Walked only when the player enters another chunk or a
    /// setting changes; its order decides nothing.
    shown: HashMap<ChunkPos, Holes>,
}

impl SeenAfar {
    /// How chunk `pos` is to be drawn. One shown with its holes keeps them for a chunk more: a
    /// player who walks to and fro over a border changes nothing.
    pub fn holes(&self, pos: ChunkPos) -> Holes {
        if self.everywhere {
            return Holes::ClosedEverywhere;
        }
        let with_holes = self.shown.get(&pos) == Some(&Holes::Open);
        let from = i64::from(self.from) + i64::from(with_holes);
        if self.from > 0 && distance_sq(pos, self.center) >= from * from {
            Holes::Closed
        } else {
            Holes::Open
        }
    }

    /// The player is in chunk `center`; `settings` say where holes are closed. The chunks to mesh
    /// again for it.
    pub fn look_from(&mut self, center: ChunkPos, settings: &MeshingSettings) -> Vec<ChunkPos> {
        let (from, everywhere) = (settings.fill_holes_from, !settings.open_holes);
        if (self.center, self.from, self.everywhere) == (center, from, everywhere) {
            return Vec::new();
        }
        (self.center, self.from, self.everywhere) = (center, from, everywhere);
        self.shown
            .iter()
            .filter(|&(&pos, &holes)| self.holes(pos) != holes)
            .map(|(&pos, _)| pos)
            .collect()
    }

    /// Chunk `pos` is drawn with `holes`; `None`: it is not drawn, or holds no block it matters
    /// for. Whether it is to be meshed again: the player moved meanwhile.
    pub fn show(&mut self, pos: ChunkPos, holes: Option<Holes>) -> bool {
        let Some(holes) = holes else {
            self.shown.remove(&pos);
            return false;
        };
        self.shown.insert(pos, holes);
        self.holes(pos) != holes
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HERE: ChunkPos = ChunkPos::new(0, 0, 0);

    const fn east(x: i32) -> ChunkPos {
        ChunkPos::new(x, 0, 0)
    }

    fn from(chunks: u32) -> MeshingSettings {
        MeshingSettings {
            fill_holes_from: chunks,
            ..MeshingSettings::default()
        }
    }

    fn is_closed(seen: &SeenAfar, pos: ChunkPos) -> bool {
        seen.holes(pos) == Holes::Closed
    }

    #[test]
    fn a_chunk_on_the_border_does_not_change_at_every_step() {
        let mut seen = SeenAfar::default();
        assert!(seen.look_from(HERE, &from(8)).is_empty());
        assert!(!is_closed(&seen, east(7)) && is_closed(&seen, east(8)));
        assert!(!seen.show(east(7), Some(Holes::Open)));
        // One step back: at 8 chunks it keeps its holes, at 9 it loses them.
        assert!(seen.look_from(east(-1), &from(8)).is_empty());
        assert!(!is_closed(&seen, east(7)));
        assert_eq!(seen.look_from(east(-2), &from(8)), [east(7)]);
        assert!(!seen.show(east(7), Some(Holes::Closed)));
        // Closed, it opens only under 8.
        assert!(seen.look_from(east(-1), &from(8)).is_empty());
        assert_eq!(seen.look_from(HERE, &from(8)), [east(7)]);
    }

    #[test]
    fn a_mesh_that_comes_too_late_is_made_again() {
        let mut seen = SeenAfar::default();
        seen.look_from(HERE, &from(8));
        assert!(is_closed(&seen, east(8)));
        // The player came near while it was meshed.
        seen.look_from(east(4), &from(8));
        assert!(seen.show(east(8), Some(Holes::Closed)));
        assert!(!seen.show(east(8), Some(Holes::Open)));
    }

    #[test]
    fn the_setting_off_opens_every_hole() {
        let mut seen = SeenAfar::default();
        seen.look_from(HERE, &from(8));
        seen.show(east(20), Some(Holes::Closed));
        assert_eq!(seen.look_from(HERE, &from(0)), [east(20)]);
        assert!(!is_closed(&seen, east(1_000)));
    }

    #[test]
    fn a_chunk_that_left_is_forgotten() {
        let mut seen = SeenAfar::default();
        seen.look_from(HERE, &from(8));
        seen.show(east(20), Some(Holes::Closed));
        assert!(!seen.show(east(20), None));
        assert!(seen.look_from(east(20), &from(8)).is_empty() && seen.shown.is_empty());
    }

    /// Closed for all, no chunk is meshed again as the player moves; open again, those near are,
    /// and those far away too: they are closed for themselves alone.
    #[test]
    fn closed_everywhere_no_distance_counts() {
        let closed = MeshingSettings {
            open_holes: false,
            ..from(8)
        };
        let mut seen = SeenAfar::default();
        seen.look_from(HERE, &from(8));
        seen.show(east(1), Some(Holes::Open));
        seen.show(east(20), Some(Holes::Closed));
        let mut again = seen.look_from(HERE, &closed);
        again.sort_unstable_by_key(|pos| pos.x);
        assert_eq!(again, [east(1), east(20)]);
        for pos in again {
            assert_eq!(seen.holes(pos), Holes::ClosedEverywhere);
            assert!(!seen.show(pos, Some(Holes::ClosedEverywhere)));
        }
        assert!(seen.look_from(east(20), &closed).is_empty());
        assert_eq!(seen.look_from(HERE, &from(8)).len(), 2);
        assert_eq!(seen.holes(east(1)), Holes::Open);
        assert_eq!(seen.holes(east(20)), Holes::Closed);
    }
}
