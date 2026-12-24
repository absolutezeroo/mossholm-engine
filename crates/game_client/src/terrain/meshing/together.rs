//! [`Together`]: sets of chunks to be shown in one frame. A block at a chunk's border shows on
//! several chunks: shown one after the other, they leave a hole or a doubled face between them.

use std::collections::BTreeSet;

use game_voxel::ChunkPos;

/// Sets of chunks, each to be shown in one frame. Sets that share a chunk are joined into one,
/// up to a size: beyond it they stay apart (a hole may then show for a few frames), so that no
/// change of the server, however far it spreads, asks one frame for more.
#[derive(Default, Debug)]
pub struct Together(Vec<BTreeSet<ChunkPos>>);

impl Together {
    /// Adds the chunks one change shows on, joined with the sets they touch into sets of at
    /// most `most` chunks (or of this one change's).
    pub fn join(&mut self, chunks: impl IntoIterator<Item = ChunkPos>, most: usize) {
        let mut joined: BTreeSet<ChunkPos> = chunks.into_iter().collect();
        // The usual case: a message's cells are in one chunk, away from its borders.
        if self.0.last().is_some_and(|last| joined.is_subset(last)) {
            return;
        }
        self.0.retain_mut(|set| {
            let joins = !set.is_disjoint(&joined)
                && set.union(&joined).count() <= most.max(set.len()).max(joined.len());
            if joins {
                joined.append(set);
            }
            !joins
        });
        if !joined.is_empty() {
            self.0.push(joined);
        }
    }

    /// Forgets the sets whose chunks are all in `shown`: meshed in this frame anyway.
    pub fn forget_within(&mut self, shown: &BTreeSet<ChunkPos>) {
        self.0.retain(|set| !set.is_subset(shown));
    }

    pub fn into_sets(self) -> impl Iterator<Item = BTreeSet<ChunkPos>> {
        self.0.into_iter()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn set(xs: impl IntoIterator<Item = i32>) -> BTreeSet<ChunkPos> {
        xs.into_iter().map(|x| ChunkPos::new(x, 0, 0)).collect()
    }

    fn joined(changes: &[&[i32]], most: usize) -> BTreeSet<BTreeSet<ChunkPos>> {
        let mut together = Together::default();
        for change in changes {
            together.join(set(change.iter().copied()), most);
        }
        together.into_sets().collect()
    }

    #[test]
    fn changes_that_share_a_chunk_are_shown_together() {
        assert!(joined(&[], 32).is_empty());
        assert!(joined(&[&[]], 32).is_empty());
        assert_eq!(
            joined(&[&[1], &[1], &[5, 6], &[1, 2], &[6]], 32),
            [set([1, 2]), set([5, 6])].into()
        );
        // The last change touches two sets: all three are one.
        assert_eq!(
            joined(&[&[1, 2], &[4, 5], &[9], &[2, 3, 4]], 32),
            [set(1..=5), set([9])].into()
        );
    }

    #[test]
    fn a_set_shown_anyway_is_forgotten_and_one_shown_in_part_is_not() {
        let mut together = Together::default();
        for change in [set([1, 2]), set([5]), set([8, 9])] {
            together.join(change, 32);
        }
        together.forget_within(&set([1, 2, 5, 8]));
        assert_eq!(together.into_sets().collect::<Vec<_>>(), [set([8, 9])]);
    }

    /// A chain of changes across the world stays in sets a frame can show, and loses no chunk.
    #[test]
    fn sets_never_grow_past_what_a_frame_shows() {
        let chain: Vec<[i32; 2]> = (0..100).map(|x| [x, x + 1]).collect();
        let changes: Vec<&[i32]> = chain.iter().map(<[i32; 2]>::as_slice).collect();
        let sets = joined(&changes, 8);
        assert!(sets.iter().all(|set| set.len() <= 8), "{sets:?}");
        assert!(sets.len() <= 101_usize.div_ceil(7) + 1, "{}", sets.len());
        let all: BTreeSet<ChunkPos> = sets.into_iter().flatten().collect();
        assert_eq!(all, set(0..=100));
        // One change larger than that is still shown whole, once.
        assert_eq!(
            joined(&[&[1, 2, 3], &[2], &[1, 2, 3]], 2),
            [set([1, 2, 3])].into()
        );
    }
}
