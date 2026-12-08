//! What each `BlockId` *looks like* to the mesher: one texture array layer and shading flags
//! per face (ADR 0022). Client-only data, resolved by `game_content` from the pack's
//! `assets/blocks/` files; this crate only knows plain layer numbers, never images.

use crate::chunk::storage::BlockId;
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
}

impl BlockAppearance {
    /// The missing-texture pattern on every face, untinted.
    pub const MISSING: Self = Self {
        faces: [FaceTexture {
            layer: MISSING_TEXTURE_LAYER,
            flags: FaceFlags(0),
        }; 6],
        tint: [255; 3],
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unknown_ids_get_the_missing_texture() {
        let stone = BlockAppearance {
            faces: [FaceTexture {
                layer: 3,
                flags: FaceFlags::TINTED,
            }; 6],
            tint: [1, 2, 3],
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
