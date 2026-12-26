//! Where something changed that a block's tests may read, by cubes of 4 cells a side: coarse, so that
//! a change costs little whatever stands around it, and the blocks in a marked cube are those judged
//! again: the speeds of `timed` (ADR 0053), and the cells a `spreads` may take (ADR 0060). One too many
//! costs a look; none is left out.

use std::collections::BTreeMap;
use std::ops::RangeInclusive;

use game_voxel::{BlockPos, CHUNK_SIZE, ChunkPos, LocalPos, chunk::ColumnMask};

/// A cube's side, in cells, and how many a chunk has along an axis.
const SIDE: u16 = 4;
const COUNT: u16 = CHUNK_SIZE as u16 / SIDE;
const _: () = assert!(COUNT == 8, "a layer of cubes is a word");

/// Some of a chunk's cubes: a word for each layer of them, bottom first, bit `x + 8 z`.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
struct Cubes([u64; COUNT as usize]);

impl Cubes {
    /// Those that hold a cell of this box, in the chunk's own coordinates.
    fn insert(&mut self, [x, y, z]: [RangeInclusive<u16>; 3]) {
        let cubes = |axis: RangeInclusive<u16>| axis.start() / SIDE..=axis.end() / SIDE;
        let (x, y, z) = (cubes(x), cubes(y), cubes(z));
        let layer = z.fold(0_u64, |layer, z| {
            x.clone()
                .fold(layer, |layer, x| layer | 1 << (x + COUNT * z))
        });
        self.stack(layer, y);
    }

    /// The cubes `layer` of each of these layers.
    fn stack(&mut self, layer: u64, layers: RangeInclusive<u16>) {
        for y in layers {
            if let Some(word) = self.0.get_mut(usize::from(y)) {
                *word |= layer;
            }
        }
    }

    fn contains(self, at: LocalPos) -> bool {
        let bit = at.x() / SIDE + COUNT * (at.z() / SIDE);
        let layer = self.0.get(usize::from(at.y() / SIDE));
        layer.is_some_and(|layer| layer & (1 << bit) != 0)
    }
}

/// The columns of cubes, a bit each as in a layer of [`Cubes`], that hold one of `columns`.
fn columns_of_cubes(columns: ColumnMask) -> u64 {
    (0_u16..).zip(columns.rows()).fold(0, |layer, (z, row)| {
        (0..COUNT)
            .filter(|x| row >> (x * SIDE) & 0b1111 != 0)
            .fold(layer, |layer, x| layer | 1 << (x + COUNT * (z / SIDE)))
    })
}

/// What changed in a chunk, for the blocks that read the cells around them and for those that look at
/// the sky.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub(crate) struct Changed {
    around: Cubes,
    sky: Cubes,
}

impl Changed {
    /// What `more` marks is marked too.
    pub(crate) fn join(&mut self, more: Self) {
        let cubes = |mine: &mut Cubes, more: Cubes| {
            for (mine, more) in mine.0.iter_mut().zip(more.0) {
                *mine |= more;
            }
        };
        cubes(&mut self.around, more.around);
        cubes(&mut self.sky, more.sky);
    }

    /// The cell `at` changed: marks what is no farther than `reach` from it in its chunk.
    pub(crate) fn around(&mut self, at: LocalPos, reach: u8) {
        let reach = u16::from(reach);
        let axis = |at: u16| at.saturating_sub(reach)..=(at + reach).min(CHUNK_SIZE as u16 - 1);
        self.around
            .insert([axis(at.x()), axis(at.y()), axis(at.z())]);
    }

    /// The cells of the marked cubes, whatever marked them.
    pub(crate) fn cells(self) -> impl Iterator<Item = LocalPos> {
        let layers = (0_u16..).zip(self.around.0.into_iter().zip(self.sky.0));
        let cubes = layers.flat_map(|(y, (around, sky))| {
            let layer = around | sky;
            (0..COUNT * COUNT)
                .filter(move |bit| layer & (1_u64 << bit) != 0)
                .map(move |bit| [bit % COUNT, y, bit / COUNT])
        });
        cubes.flat_map(|cube| {
            let [x, y, z] = cube.map(|axis| axis * SIDE);
            (0..SIDE * SIDE * SIDE).filter_map(move |cell| {
                let (up, along) = (cell / (SIDE * SIDE), cell / SIDE % SIDE);
                LocalPos::new(x + cell % SIDE, y + up, z + along)
            })
        })
    }

    /// Whether the cell `at` is marked, for a block that reads the cells around it (the first) and
    /// for one that looks at the sky (the second).
    pub(crate) fn marks(self, at: LocalPos) -> [bool; 2] {
        [self.around.contains(at), self.sky.contains(at)]
    }
}

/// What changed in the frame, by chunk.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub(crate) struct Marks(BTreeMap<ChunkPos, Changed>);

/// What of the chunk `chunk` is in the box from `low` to `high` and no more than `more` cells out of it,
/// in the chunk's own coordinates.
fn within(
    chunk: ChunkPos,
    [low, high]: [BlockPos; 2],
    more: u8,
) -> Option<[RangeInclusive<u16>; 3]> {
    let corner = chunk.block(LocalPos::default());
    let more = i32::from(more);
    let axis = |low: i32, high: i32, corner: i32| {
        let low = low.saturating_sub(corner).saturating_sub(more).max(0);
        let high = high.saturating_sub(corner).saturating_add(more);
        let high = high.min(CHUNK_SIZE - 1);
        (low <= high)
            .then(|| Some(u16::try_from(low).ok()?..=u16::try_from(high).ok()?))
            .flatten()
    };
    Some([
        axis(low.x, high.x, corner.x)?,
        axis(low.y, high.y, corner.y)?,
        axis(low.z, high.z, corner.z)?,
    ])
}

impl Marks {
    /// The cell `pos` changed: marks what is no farther than `reach` cells from it (less than a
    /// chunk) in the chunks `has` accepts.
    pub(crate) fn around(&mut self, pos: BlockPos, reach: u8, has: impl Fn(ChunkPos) -> bool) {
        for chunk in pos.chunk().neighbourhood() {
            if let Some(cells) = within(chunk, [pos; 2], reach)
                && has(chunk)
            {
                self.0.entry(chunk).or_default().around.insert(cells);
            }
        }
    }

    /// The cell `pos` changed: marks the blocks under it, in its chunk, that look at the sky; `spread`
    /// is how far across the cells of one are from its first. What is in the chunks below hears of it
    /// from the sky ([`Self::sky`]).
    pub(crate) fn under(&mut self, pos: BlockPos, spread: u8, has: impl Fn(ChunkPos) -> bool) {
        let bottom = pos.chunk().block(LocalPos::default()).y;
        let column = [BlockPos::new(pos.x, bottom, pos.z), pos];
        for chunk in pos.chunk().neighbourhood() {
            if let Some(cells) = within(chunk, column, spread)
                && has(chunk)
            {
                self.0.entry(chunk).or_default().sky.insert(cells);
            }
        }
    }

    /// The columns `columns` of `chunk` see the sky no more from above it, or see it again: marks its
    /// blocks there, and with cells `spread` away from their first, those around the box that holds them.
    pub(crate) fn sky(
        &mut self,
        chunk: ChunkPos,
        columns: ColumnMask,
        spread: u8,
        has: impl Fn(ChunkPos) -> bool,
    ) {
        let layers = 0..=COUNT - 1;
        if spread == 0 {
            if has(chunk) {
                let marks = &mut self.0.entry(chunk).or_default().sky;
                marks.stack(columns_of_cubes(columns), layers);
            }
            return;
        }
        let rows = columns.rows();
        let across = rows.iter().fold(0_u32, |all, row| all | row);
        let filled = |row: &u32| *row != 0;
        let (Some(first), Some(last)) =
            (rows.iter().position(filled), rows.iter().rposition(filled))
        else {
            return;
        };
        let corner = |x: u32, y: i32, z: usize| {
            let from = chunk.block(LocalPos::default());
            BlockPos::new(from.x + x as i32, from.y + y, from.z + z as i32)
        };
        let columns = [
            corner(across.trailing_zeros(), 0, first),
            corner(31 - across.leading_zeros(), CHUNK_SIZE - 1, last),
        ];
        for near in chunk.neighbourhood() {
            if let Some(cells) = within(near, columns, spread)
                && has(near)
            {
                self.0.entry(near).or_default().sky.insert(cells);
            }
        }
    }

    /// The chunks with something marked, each with what is.
    pub(crate) fn chunks(&self) -> impl Iterator<Item = (ChunkPos, Changed)> {
        self.0.iter().map(|(&chunk, &changed)| (chunk, changed))
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::*;

    fn at(x: u16, y: u16, z: u16) -> LocalPos {
        LocalPos::new(x, y, z).unwrap()
    }

    /// The chunks with something marked for blocks that read around them (0) or look at the sky (1),
    /// each with how many of its cells.
    fn marked(marks: &Marks, which: usize) -> Vec<(ChunkPos, usize)> {
        marks
            .chunks()
            .map(|(chunk, marked)| {
                (
                    chunk,
                    LocalPos::all()
                        .filter(|&at| marked.marks(at)[which])
                        .count(),
                )
            })
            .filter(|&(_, cells)| cells > 0)
            .collect()
    }

    /// Every cell in reach is marked, in whatever chunk it is, and none two cubes away.
    #[test]
    fn a_change_marks_what_is_in_reach() {
        for (pos, reach) in [
            (BlockPos::new(0, 0, 0), 1),
            (BlockPos::new(-1, 31, 32), 4),
            (BlockPos::new(17, 40, -30), 9),
            (BlockPos::new(5, 5, 5), 0),
        ] {
            let mut marks = Marks::default();
            marks.around(pos, reach, |_| true);
            let known: BTreeMap<_, _> = marks.chunks().collect();
            let far = i32::from(reach) + 5;
            for (y, z, x) in (-far..=far)
                .flat_map(|y| (-far..=far).flat_map(move |z| (-far..=far).map(move |x| (y, z, x))))
            {
                let near = BlockPos::new(pos.x + x, pos.y + y, pos.z + z);
                let (chunk, local) = near.split();
                let is_marked = known
                    .get(&chunk)
                    .is_some_and(|marked| marked.marks(local)[0]);
                let distance = x.abs().max(y.abs()).max(z.abs());
                if distance <= i32::from(reach) {
                    assert!(is_marked, "{near:?} from {pos:?}");
                } else if distance > i32::from(reach) + 3 {
                    assert!(!is_marked, "{near:?} from {pos:?}");
                }
            }
        }
        // Nor in a chunk without a block that has a test.
        let mut marks = Marks::default();
        marks.around(BlockPos::new(0, 0, 0), 4, |chunk| chunk.x == 0);
        assert!(marks.chunks().all(|(chunk, _)| chunk.x == 0));
        assert_eq!(marks.chunks().count(), 4);
    }

    /// A cell that changed stops the sky for what is under it in its chunk; a chunk above that changed,
    /// for whole columns.
    #[test]
    fn a_change_marks_what_is_under_it() {
        let mut marks = Marks::default();
        marks.under(BlockPos::new(9, 17, 9), 0, |_| true);
        let here = ChunkPos::new(0, 0, 0);
        assert_eq!(marked(&marks, 1), [(here, 4 * 4 * 20)]);
        assert!(marked(&marks, 0).is_empty());

        let mut columns = ColumnMask::EMPTY;
        columns.insert(3, 0);
        columns.insert(4, 31);
        let mut marks = Marks::default();
        marks.sky(here, columns, 0, |_| true);
        assert_eq!(marked(&marks, 1), [(here, 2 * 4 * 4 * 32)]);
        let (_, marked_there) = marks.chunks().next().unwrap();
        let is_marked = |at| marked_there.marks(at)[1];
        assert!(is_marked(at(0, 0, 3)) && is_marked(at(7, 31, 28)));
        assert!(!is_marked(at(4, 0, 0)));

        // What a tick leaves for the next is not lost to what that one marks.
        let mut both = Changed::default();
        both.join(marked_there);
        both.join(Changed::default());
        assert_eq!(both, marked_there);

        // A block of several cells may stand in a column and its first cell in another.
        let mut marks = Marks::default();
        marks.under(BlockPos::new(31, 0, 5), 2, |_| true);
        let chunks: Vec<ChunkPos> = marked(&marks, 1).iter().map(|&(chunk, _)| chunk).collect();
        for x in [0, 1] {
            assert!(chunks.contains(&ChunkPos::new(x, 0, 0)));
            assert!(chunks.contains(&ChunkPos::new(x, -1, 0)));
        }
        let mut marks = Marks::default();
        marks.sky(here, columns, 1, |_| true);
        // The chunks above and below, and those on both sides the box touches.
        assert_eq!(marked(&marks, 1).len(), 9);
        let known: BTreeMap<_, _> = marks.chunks().collect();
        let is_marked = |z, at| known[&ChunkPos::new(0, 0, z)].marks(at)[1];
        assert!(is_marked(0, at(2, 9, 0)) && is_marked(1, at(5, 9, 0)));
        assert!(!is_marked(0, at(8, 9, 9)));
        let mut marks = Marks::default();
        marks.sky(here, ColumnMask::EMPTY, 1, |_| true);
        assert_eq!(marks, Marks::default());
    }

    /// The cells of the marked cubes are those that say they are.
    #[test]
    fn the_marked_cells_are_named_once_each() {
        let mut some = Changed::default();
        some.around(at(31, 0, 5), 2);
        some.sky.insert([4..=4, 17..=20, 30..=31]);
        let mut cells: Vec<LocalPos> = some.cells().collect();
        let count = cells.len();
        cells.sort_unstable();
        cells.dedup();
        assert_eq!(cells.len(), count, "each once");
        // Around: x 29..=31, y 0..=2, z 3..=7. Sky: two layers of cubes.
        assert_eq!(count, 64 * (2 + 2));
        let marked: BTreeSet<LocalPos> = LocalPos::all()
            .filter(|&at| some.marks(at) != [false; 2])
            .collect();
        assert!(cells.iter().copied().eq(marked));
        assert_eq!(Changed::default().cells().count(), 0);
    }
}
