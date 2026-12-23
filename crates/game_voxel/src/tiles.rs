//! Connected textures (ADR 0022 stage C): which tile of its texture a face shows, from which of
//! the eight cells around it, in its plane, join it. Pure: the mesher says who joins
//! ([`JoinedSides`]), [`TileMethod::tile`] numbers the tile, which the mesher adds to the
//! face's layer.
//!
//! The tiles are numbered as resource packs of common voxel games order them, so an existing
//! set of images is used as it is.

use crate::chunk::storage::BlockId;

/// The cells around a face that join it, in its image's axes, a bit each.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Default)]
pub struct JoinedSides(pub u8);

impl JoinedSides {
    pub const UP: u8 = 1;
    pub const RIGHT: u8 = 1 << 1;
    pub const DOWN: u8 = 1 << 2;
    pub const LEFT: u8 = 1 << 3;
    pub const UP_RIGHT: u8 = 1 << 4;
    pub const DOWN_RIGHT: u8 = 1 << 5;
    pub const DOWN_LEFT: u8 = 1 << 6;
    pub const UP_LEFT: u8 = 1 << 7;

    /// Each corner with the two sides it touches.
    const CORNERS: [(u8, u8); 4] = [
        (Self::UP_RIGHT, Self::UP | Self::RIGHT),
        (Self::DOWN_RIGHT, Self::DOWN | Self::RIGHT),
        (Self::DOWN_LEFT, Self::DOWN | Self::LEFT),
        (Self::UP_LEFT, Self::UP | Self::LEFT),
    ];

    /// These without the corners that change nothing: one whose two sides are not both joined
    /// lies past an edge the face draws anyway. 47 values are left.
    #[must_use]
    pub const fn meaningful(self) -> Self {
        let mut bits = self.0;
        let mut i = 0;
        while i < Self::CORNERS.len() {
            let (corner, sides) = Self::CORNERS[i];
            if bits & sides != sides {
                bits &= !corner;
            }
            i += 1;
        }
        Self(bits)
    }

    const fn has(self, bits: u8) -> bool {
        self.0 & bits == bits
    }
}

/// Where the cell behind bit `i` of a [`JoinedSides`] is, in steps right and down in the
/// image: the sides clockwise from the top, then the corners clockwise from the top right, so
/// a quarter turn of the image moves each bit one place within its four.
pub const SIDE_STEPS: [(i32, i32); 8] = [
    (0, -1),
    (1, 0),
    (0, 1),
    (-1, 0),
    (1, -1),
    (1, 1),
    (-1, 1),
    (-1, -1),
];

/// A texture drawn as tiles: its layer number is the lone tile's look, and the mesher draws
/// layer `first` plus the tile.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Tiled {
    pub first: u16,
    pub method: TileMethod,
}

/// Who a block joins, and what a join does.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Joins {
    /// A bit per block id.
    with: Vec<u64>,
    /// Faces between two joined blocks are drawn (seen through a cutout or from inside).
    pub inner_faces: bool,
    /// A neighbour whose own face is covered by the cell in front of it still joins.
    pub under_covers: bool,
}

impl Joins {
    #[must_use]
    pub fn new(
        with: impl IntoIterator<Item = BlockId>,
        inner_faces: bool,
        under_covers: bool,
    ) -> Self {
        let mut bits = Vec::new();
        for BlockId(id) in with {
            let word = usize::from(id / 64);
            if bits.len() <= word {
                bits.resize(word + 1, 0_u64);
            }
            if let Some(word) = bits.get_mut(word) {
                *word |= 1 << (id % 64);
            }
        }
        Self {
            with: bits,
            inner_faces,
            under_covers,
        }
    }

    /// Whether a cell of `block` joins.
    #[must_use]
    pub fn joins(&self, block: BlockId) -> bool {
        self.with
            .get(usize::from(block.0 / 64))
            .is_some_and(|word| word >> (block.0 % 64) & 1 != 0)
    }
}

/// How a texture's tiles follow the cells around a face.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum TileMethod {
    /// 47 tiles: every way the four sides and the corners between them join
    /// ([`FULL_TILES`]).
    Full,
    /// 4 tiles: the left end, the middle, the right end, alone.
    Horizontal,
    /// 4 tiles: the bottom end, the middle, the top end, alone.
    Vertical,
    /// 2 tiles: alone, joined above.
    Top,
}

const NONE: u8 = 0;
const U: u8 = JoinedSides::UP;
const R: u8 = JoinedSides::RIGHT;
const D: u8 = JoinedSides::DOWN;
const L: u8 = JoinedSides::LEFT;
const UR: u8 = JoinedSides::UP_RIGHT;
const DR: u8 = JoinedSides::DOWN_RIGHT;
const DL: u8 = JoinedSides::DOWN_LEFT;
const UL: u8 = JoinedSides::UP_LEFT;
const ALL: u8 = U | R | D | L;

/// What each tile of [`TileMethod::Full`] joins, by number: twelve to a row in the usual
/// template.
#[rustfmt::skip]
pub const FULL_TILES: [JoinedSides; 47] = {
    let bits = [
        // 0 to 11
        NONE, R, L | R, L,
        D | R, D | L, U | D | R, D | L | R,
        ALL | UR, ALL | DR, ALL | UL | DL, ALL | UL | UR,
        // 12 to 23
        D, D | R | DR, D | L | R | DL | DR, D | L | DL,
        U | R, U | L, U | L | R, U | D | L,
        ALL | UL, ALL | DL, ALL | DL | DR, ALL | UR | DR,
        // 24 to 35
        U | D, U | D | R | UR | DR, ALL | UL | UR | DL | DR, U | D | L | UL | DL,
        U | D | R | DR, D | L | R | DL, U | D | R | UR, D | L | R | DR,
        ALL | UL | UR | DL, ALL | UL | UR | DR, ALL | UR | DL, ALL | UL | DR,
        // 36 to 46
        U, U | R | UR, U | L | R | UL | UR, U | L | UL,
        U | L | R | UR, U | D | L | UL, U | L | R | UL, U | D | L | DL,
        ALL | UL | DL | DR, ALL | UR | DL | DR, ALL,
    ];
    let mut tiles = [JoinedSides(0); 47];
    let mut i = 0;
    while i < bits.len() {
        tiles[i] = JoinedSides(bits[i]);
        i += 1;
    }
    tiles
};

/// The full tile of every meaningful set of sides (0 elsewhere).
const FULL_TILE_OF: [u8; 256] = {
    let mut of = [0; 256];
    let mut i = 0;
    while i < FULL_TILES.len() {
        of[FULL_TILES[i].0 as usize] = i as u8;
        i += 1;
    }
    of
};

impl TileMethod {
    /// How many tiles a texture of this method has.
    #[must_use]
    pub const fn tiles(self) -> u16 {
        match self {
            Self::Full => FULL_TILES.len() as u16,
            Self::Horizontal | Self::Vertical => 4,
            Self::Top => 2,
        }
    }

    /// The sides this method looks at: the others need not be read.
    #[must_use]
    pub const fn looks_at(self) -> u8 {
        match self {
            Self::Full => u8::MAX,
            Self::Horizontal => L | R,
            Self::Vertical => U | D,
            Self::Top => U,
        }
    }

    /// The tile of a face joined on `sides`, less than [`Self::tiles`].
    #[must_use]
    pub fn tile(self, sides: JoinedSides) -> u16 {
        // The end that joins only the first side, the middle, the other end, alone.
        let line = |after: u8, before: u8| match (sides.has(after), sides.has(before)) {
            (true, false) => 0,
            (true, true) => 1,
            (false, true) => 2,
            (false, false) => 3,
        };
        match self {
            Self::Full => u16::from(FULL_TILE_OF[usize::from(sides.meaningful().0)]),
            Self::Horizontal => line(R, L),
            Self::Vertical => line(U, D),
            Self::Top => u16::from(sides.has(U)),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::*;

    #[test]
    fn a_join_holds_the_blocks_it_was_given_and_no_other() {
        let joins = Joins::new([3, 64, 200].map(BlockId), true, true);
        for id in 0..=300 {
            assert_eq!(joins.joins(BlockId(id)), [3, 64, 200].contains(&id), "{id}");
        }
        assert!(!joins.joins(BlockId(u16::MAX)));
        assert!(!Joins::new([], true, true).joins(BlockId::AIR));
    }

    /// Each bit's step is the sum of the steps of the sides it touches.
    #[test]
    fn corners_lie_past_their_two_sides() {
        for (corner, sides) in JoinedSides::CORNERS {
            let step = (0..4)
                .filter(|i| sides >> i & 1 != 0)
                .map(|i| SIDE_STEPS[i])
                .fold((0, 0), |a, b| (a.0 + b.0, a.1 + b.1));
            assert_eq!(SIDE_STEPS[corner.trailing_zeros() as usize], step);
        }
    }

    /// The 256 sets of joined cells come down to 47, each with its own tile.
    #[test]
    fn every_set_of_sides_has_its_own_full_tile() {
        let meaningful: BTreeSet<u8> = (0..=u8::MAX)
            .map(|bits| JoinedSides(bits).meaningful().0)
            .collect();
        let listed: BTreeSet<u8> = FULL_TILES.iter().map(|sides| sides.0).collect();
        assert_eq!(meaningful, listed);
        assert_eq!(listed.len(), FULL_TILES.len(), "no tile twice");
        for (tile, &sides) in FULL_TILES.iter().enumerate() {
            assert_eq!(usize::from(TileMethod::Full.tile(sides)), tile);
        }
        // A corner without its two sides is not drawn: alone.
        assert_eq!(TileMethod::Full.tile(JoinedSides(UL | DR)), 0);
        assert_eq!(TileMethod::Full.tile(JoinedSides(u8::MAX)), 26);
    }

    #[test]
    fn a_line_has_two_ends_a_middle_and_a_lone_tile() {
        let across = |bits| TileMethod::Horizontal.tile(JoinedSides(bits));
        assert_eq!(
            [across(R), across(L | R), across(L), across(0)],
            [0, 1, 2, 3]
        );
        assert_eq!(across(U | D), 3, "only its own sides");
        let up = |bits| TileMethod::Vertical.tile(JoinedSides(bits));
        assert_eq!([up(U), up(U | D), up(D), up(0)], [0, 1, 2, 3]);
        assert_eq!(TileMethod::Top.tile(JoinedSides(U | L)), 1);
        assert_eq!(TileMethod::Top.tile(JoinedSides(D)), 0);
    }

    /// Whatever joins, the tile exists, and only the sides a method looks at matter.
    #[test]
    fn a_tile_is_always_in_its_texture() {
        use TileMethod::{Full, Horizontal, Top, Vertical};
        for method in [Full, Horizontal, Vertical, Top] {
            for bits in 0..=u8::MAX {
                let tile = method.tile(JoinedSides(bits));
                assert!(tile < method.tiles(), "{method:?} {bits:08b}");
                assert_eq!(tile, method.tile(JoinedSides(bits & method.looks_at())));
            }
        }
    }
}
