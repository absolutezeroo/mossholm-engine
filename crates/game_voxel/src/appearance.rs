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
    /// The terrain fragment shader turns the texture by [`random_quarter_turns`] of the block
    /// the fragment belongs to (ADR 0022, amendment of 2026-12-09). The mesher sets it from
    /// [`BlockAppearance::random_rotation`] and leaves the UVs unrotated, so faces that only
    /// differ by their quarter turns carry identical vertex data (a greedy mesher can merge
    /// them).
    pub const RANDOM_ROTATION: Self = Self(1 << 1);
    /// The face's layer is an overlaid layer (ADR 0022 stage B, amendment of 2026-12-12): a
    /// base texture with an overlay drawn over it, the overlay's coverage kept in the alpha
    /// channel. The shader multiplies only the covered texels by the block's tint (the grass
    /// fringe of a grass side over its dirt) and draws the face opaque.
    pub const OVERLAY: Self = Self(1 << 2);
    /// Bits 3 and 4: fixed quarter turns of the face's texture (`0..4`, step B1-9, ADR 0033):
    /// an oriented block's faces turned to follow its orientation (a lying log's bark). The
    /// shader adds them to the random turns of a [`FaceFlags::RANDOM_ROTATION`] face.
    pub const QUARTER_TURNS_SHIFT: u8 = 3;
    /// The two bits of [`FaceFlags::QUARTER_TURNS_SHIFT`].
    pub const QUARTER_TURNS_MASK: u8 = 0b11 << Self::QUARTER_TURNS_SHIFT;

    /// These flags with `turns` (modulo 4) fixed quarter turns in place of any earlier.
    #[must_use]
    pub const fn with_quarter_turns(self, turns: u8) -> Self {
        Self((self.0 & !Self::QUARTER_TURNS_MASK) | ((turns & 0b11) << Self::QUARTER_TURNS_SHIFT))
    }

    /// The fixed quarter turns these flags hold (`0..4`).
    #[must_use]
    pub const fn quarter_turns(self) -> u8 {
        (self.0 & Self::QUARTER_TURNS_MASK) >> Self::QUARTER_TURNS_SHIFT
    }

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
    /// Indexed by `Face as usize`: faces whose texture turns by [`random_quarter_turns`] of
    /// the block's position, to break the grid look of a large flat surface. Only for textures
    /// with no up direction (no baked light from above). The mesher marks these faces
    /// [`FaceFlags::RANDOM_ROTATION`]; the shader does the turning.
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
/// The reference implementation: the terrain fragment shader (`game_client`'s
/// `terrain.wesl`, function of the same name) computes the same value bit for bit from the
/// fragment's block, and both are pinned by the same table of positions.
///
/// A fixed integer hash of the world position (Minecraft's random block rotation, ADR 0022
/// stage C): the same block always looks the same, whatever the chunk, session or platform,
/// and the mesher stays a pure function. No world seed: the look is purely visual, and
/// sending the seed to clients would let them predict ore positions.
/// Changing the constants reshuffles every rotated face of every world (pinned by a test).
#[must_use]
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
    fn quarter_turns_live_in_two_bits_beside_the_other_flags() {
        let flags = FaceFlags::TINTED.union(FaceFlags::OVERLAY);
        for turns in 0..8u8 {
            let turned = flags.with_quarter_turns(turns);
            assert_eq!(turned.quarter_turns(), turns % 4);
            assert!(turned.contains(flags));
            assert_eq!(turned.with_quarter_turns(0), flags);
        }
        assert_eq!(FaceFlags::QUARTER_TURNS_MASK, 0b1_1000);
    }

    /// `(x, y, z, quarter turns)`. Stable across runs and platforms: changing the hash
    /// changes how every world looks. `game_client`'s `terrain.wesl` lists the same table for
    /// its port of the hash (checked against this function by a `game_client` test).
    /// Negative coordinates and the `i32` extremes cover the shader's `bitcast<u32>`, which
    /// must keep the bits as `cast_unsigned` does.
    const PINNED_QUARTER_TURNS: [(i32, i32, i32, u8); 14] = [
        (0, 0, 0, 0),
        (1, 0, 0, 0),
        (0, 1, 0, 2),
        (0, 0, 1, 2),
        (-1, 64, -1, 2),
        (1_000_000, -64, -1_000_000, 1),
        (-1, -1, -1, 3),
        (-2, 5, 3, 2),
        (7, -3, -9, 2),
        (-32_768, -64, 32_767, 3),
        (32_767, 319, -32_768, 1),
        (-17, 70, -250, 0),
        (123, -45, 678, 0),
        (i32::MIN, 0, i32::MAX, 1),
    ];

    #[test]
    fn quarter_turns_are_pinned_per_position() {
        for (x, y, z, turns) in PINNED_QUARTER_TURNS {
            assert_eq!(
                random_quarter_turns(BlockPos::new(x, y, z)),
                turns,
                "({x}, {y}, {z})"
            );
        }
        // Every value occurs, so a port stuck on one value cannot match the table.
        for value in 0..4 {
            assert!(PINNED_QUARTER_TURNS.iter().any(|p| p.3 == value), "{value}");
        }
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
