//! What each `BlockId` *looks like* to the mesher: one texture array layer and shading flags
//! per face (ADR 0022). Client-only data, resolved by `game_content` from the pack's
//! `assets/blocks/` files; this crate only knows plain layer numbers, never images.

use crate::chunk::storage::BlockId;
use crate::spatial::coords::BlockPos;
use crate::spatial::raycast::Face;

/// Layer of the engine's "missing texture" pattern, drawn for any id without appearance
/// (removed pack, unknown id). Pack textures start at layer 1.
pub const MISSING_TEXTURE_LAYER: u16 = 0;

/// How the shader shades one face. A bit set: it travels to the GPU as a small integer.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Default)]
pub struct FaceFlags(pub u8);

impl FaceFlags {
    /// The texture is multiplied by the block's tint (`COLOR.rgb`, ADR 0019 amended by 0022).
    pub const TINTED: Self = Self(1 << 0);

    pub const fn contains(self, other: Self) -> bool {
        self.0 & other.0 == other.0
    }

    pub const fn union(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }
}

/// One face of a block: its texture array layer and its flags.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Default)]
pub struct FaceTexture {
    pub layer: u16,
    pub flags: FaceFlags,
}

/// How one block is drawn.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct BlockAppearance {
    /// Indexed by `Face as usize` (`NegX`, `PosX`, `NegY`, `PosY`, `NegZ`, `PosZ`).
    pub faces: [FaceTexture; 6],
    /// sRGB tint of the faces flagged [`FaceFlags::TINTED`]: the block's default tint until
    /// biome tint exists (ADR 0019), white when nothing is tinted.
    pub tint: [u8; 3],
    /// Indexed by `Face as usize`: faces whose texture the mesher turns by
    /// [`random_quarter_turns`] of the block's position, to break the grid look of a large
    /// flat surface. Only for textures with no up direction (no baked light from above).
    pub random_rotation: [bool; 6],
}

impl BlockAppearance {
    /// The missing-texture pattern on every face, untinted.
    pub const MISSING: Self = Self {
        faces: [FaceTexture {
            layer: MISSING_TEXTURE_LAYER,
            flags: FaceFlags(0),
        }; 6],
        tint: [255; 3],
        random_rotation: [false; 6],
    };

    pub fn face(&self, face: Face) -> FaceTexture {
        self.faces[face as usize]
    }
}

/// Appearances indexed by `BlockId`, built once at load like the `BlockRegistry`.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct BlockAppearances(Vec<BlockAppearance>);

impl BlockAppearances {
    /// `appearances[i]` is the look of `BlockId(i)`.
    pub fn new(appearances: Vec<BlockAppearance>) -> Self {
        Self(appearances)
    }

    /// Appearance of `id`; [`BlockAppearance::MISSING`] past the end, so an unknown id is
    /// visibly wrong instead of invisible.
    pub fn get(&self, id: BlockId) -> BlockAppearance {
        self.0
            .get(usize::from(id.0))
            .copied()
            .unwrap_or(BlockAppearance::MISSING)
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

/// Quarter turns (`0..4`) of the randomly rotated faces of the block at `pos`.
///
/// A fixed integer hash of the world position (Minecraft's random block rotation, ADR 0022
/// stage C): the same block always looks the same, whatever the chunk, session or platform,
/// and the mesher stays a pure function. No world seed: the look is purely visual, and
/// sending the seed to clients would let them predict ore positions.
/// Changing the constants reshuffles every rotated face of every world (pinned by a test).
pub fn random_quarter_turns(pos: BlockPos) -> u8 {
    // Each axis times an odd constant (distinct per axis, so mirrored positions differ), then
    // murmur3's 32-bit finalizer to spread the bits. `cast_unsigned` keeps the bits of
    // negative coordinates.
    let mut h = pos.x.cast_unsigned().wrapping_mul(0x9e37_79b1)
        ^ pos.y.cast_unsigned().wrapping_mul(0x85eb_ca77)
        ^ pos.z.cast_unsigned().wrapping_mul(0xc2b2_ae3d);
    h ^= h >> 16;
    h = h.wrapping_mul(0x85eb_ca6b);
    h ^= h >> 13;
    h = h.wrapping_mul(0xc2b2_ae35);
    h ^= h >> 16;
    // The top two bits: 0..=3, fits in u8.
    (h >> 30) as u8
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quarter_turns_are_pinned_per_position() {
        // Stable across runs and platforms: changing the hash changes how every world looks.
        let turns = [
            BlockPos::new(0, 0, 0),
            BlockPos::new(1, 0, 0),
            BlockPos::new(0, 1, 0),
            BlockPos::new(0, 0, 1),
            BlockPos::new(-1, 64, -1),
            BlockPos::new(1_000_000, -64, -1_000_000),
        ]
        .map(random_quarter_turns);
        assert_eq!(turns, [0, 0, 2, 2, 2, 1]);
    }

    #[test]
    fn quarter_turns_are_roughly_uniform_on_a_grid() {
        // Horizontal 64 x 64 planes at a few heights, across negative coordinates, plus a
        // vertical wall: each of the 4 values within 10 % of a quarter.
        let planes = [-64, -1, 0, 63].map(|y| {
            let mut counts = [0u32; 4];
            for x in -32..32 {
                for z in -32..32 {
                    counts[usize::from(random_quarter_turns(BlockPos::new(x, y, z)))] += 1;
                }
            }
            counts
        });
        let mut wall = [0u32; 4];
        for x in -32..32 {
            for y in -32..32 {
                wall[usize::from(random_quarter_turns(BlockPos::new(x, y, 7)))] += 1;
            }
        }
        for counts in planes.iter().chain([&wall]) {
            for &n in counts {
                assert!((922..=1126).contains(&n), "{counts:?}");
            }
        }
        // Neighbours along each axis differ often: no stripes.
        let changes = |step: [i32; 3]| {
            (0..1000)
                .filter(|&i| {
                    let a = BlockPos::new(i, 5, i * 3);
                    let b = BlockPos::new(a.x + step[0], a.y + step[1], a.z + step[2]);
                    random_quarter_turns(a) != random_quarter_turns(b)
                })
                .count()
        };
        for step in [[1, 0, 0], [0, 1, 0], [0, 0, 1]] {
            assert!(changes(step) > 650, "{step:?}: {}", changes(step));
        }
    }

    #[test]
    fn unknown_ids_get_the_missing_texture() {
        let stone = BlockAppearance {
            faces: [FaceTexture {
                layer: 3,
                flags: FaceFlags::TINTED,
            }; 6],
            tint: [1, 2, 3],
            random_rotation: [true; 6],
        };
        let table = BlockAppearances::new(vec![BlockAppearance::MISSING, stone]);
        assert_eq!(table.get(BlockId(1)), stone);
        assert_eq!(table.get(BlockId(1)).face(Face::PosY).layer, 3);
        assert_eq!(table.get(BlockId(9)), BlockAppearance::MISSING);
        assert_eq!(
            BlockAppearances::default().get(BlockId::AIR),
            BlockAppearance::MISSING
        );
    }
}
