//! [`SeenAfar`]: which chunks are drawn as seen from afar (ADR 0022 amendment of 2026-12-26), the
//! holes of their blocks closed where the packs say so (`filled_afar`): a mass of such blocks far
//! away costs its outside alone, not every face seen through its holes.
//!
//! Only the chunks that hold such a block are followed: the mesh of any other is the same at every
//! distance.

use std::collections::HashMap;

use bevy::prelude::*;
use game_voxel::ChunkPos;

use super::pacing::distance_sq;

/// How the chunks holding a block `filled_afar` are drawn, and from where they are seen.
#[derive(Resource, Debug, Default)]
pub struct SeenAfar {
    /// The player's chunk.
    center: ChunkPos,
    /// `MeshingSettings::fill_holes_from`.
    from: u32,
    /// Whether the mesh shown of each has its holes closed. Walked only when the player enters
    /// another chunk or the setting changes; its order decides nothing.
    shown: HashMap<ChunkPos, bool>,
}

impl SeenAfar {
    /// Whether the holes of chunk `pos` are to be closed. One shown with its holes keeps them for
    /// a chunk more: a player who walks to and fro over a border changes nothing.
    pub fn is_afar(&self, pos: ChunkPos) -> bool {
        let with_holes = self.shown.get(&pos) == Some(&false);
        let from = i64::from(self.from) + i64::from(with_holes);
        self.from > 0 && distance_sq(pos, self.center) >= from * from
    }

    /// The player is in chunk `center`, and holes are closed `from` chunks away (0: nowhere). The
    /// chunks to mesh again for it.
    pub fn look_from(&mut self, center: ChunkPos, from: u32) -> Vec<ChunkPos> {
        if (self.center, self.from) == (center, from) {
            return Vec::new();
        }
        (self.center, self.from) = (center, from);
        self.shown
            .iter()
            .filter(|&(&pos, &closed)| self.is_afar(pos) != closed)
            .map(|(&pos, _)| pos)
            .collect()
    }

    /// Chunk `pos` is drawn with its holes closed or not; `None`: it is not drawn, or holds no
    /// block it matters for. Whether it is to be meshed again: the player moved meanwhile.
    pub fn show(&mut self, pos: ChunkPos, closed: Option<bool>) -> bool {
        let Some(closed) = closed else {
            self.shown.remove(&pos);
            return false;
        };
        self.shown.insert(pos, closed);
        self.is_afar(pos) != closed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HERE: ChunkPos = ChunkPos::new(0, 0, 0);

    const fn east(x: i32) -> ChunkPos {
        ChunkPos::new(x, 0, 0)
    }

    #[test]
    fn a_chunk_on_the_border_does_not_change_at_every_step() {
        let mut seen = SeenAfar::default();
        assert!(seen.look_from(HERE, 8).is_empty());
        assert!(!seen.is_afar(east(7)) && seen.is_afar(east(8)));
        assert!(!seen.show(east(7), Some(false)));
        // One step back: at 8 chunks it keeps its holes, at 9 it loses them.
        assert!(seen.look_from(east(-1), 8).is_empty());
        assert!(!seen.is_afar(east(7)));
        assert_eq!(seen.look_from(east(-2), 8), [east(7)]);
        assert!(!seen.show(east(7), Some(true)));
        // Closed, it opens only under 8.
        assert!(seen.look_from(east(-1), 8).is_empty());
        assert_eq!(seen.look_from(HERE, 8), [east(7)]);
    }

    #[test]
    fn a_mesh_that_comes_too_late_is_made_again() {
        let mut seen = SeenAfar::default();
        seen.look_from(HERE, 8);
        assert!(seen.is_afar(east(8)));
        // The player came near while it was meshed.
        seen.look_from(east(4), 8);
        assert!(seen.show(east(8), Some(true)));
        assert!(!seen.show(east(8), Some(false)));
    }

    #[test]
    fn the_setting_off_opens_every_hole() {
        let mut seen = SeenAfar::default();
        seen.look_from(HERE, 8);
        seen.show(east(20), Some(true));
        assert_eq!(seen.look_from(HERE, 0), [east(20)]);
        assert!(!seen.is_afar(east(1_000)));
    }

    #[test]
    fn a_chunk_that_left_is_forgotten() {
        let mut seen = SeenAfar::default();
        seen.look_from(HERE, 8);
        seen.show(east(20), Some(true));
        assert!(!seen.show(east(20), None));
        assert!(seen.look_from(east(20), 8).is_empty() && seen.shown.is_empty());
    }
}
