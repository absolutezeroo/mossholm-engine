//! The far view's data (ADR 0046): **surface tiles**, 32 × 32 samples of a level L, a sample
//! every 2^L blocks, each the top height and top block of its block column and what is known
//! [`Under`] it; keyed by [`TileKey`], encoded by a bounded codec (heights, a palette of blocks,
//! two indices per sample, what lies between them) and compressed with zstd. Pure data: the server builds tiles (`game_worldgen`,
//! `game_server`), the client meshes them (`mesher::surface`).

use crate::chunk::compression::CompressError;
use crate::chunk::storage::BlockId;
use crate::registry::BlockRegistry;
use crate::spatial::coords::{WORLD_HALF_EXTENT, WORLD_MAX_Y, WORLD_MIN_Y};

/// Samples per side of a tile.
pub const TILE_SAMPLES: usize = 32;
/// Samples in a tile.
pub const TILE_SAMPLE_COUNT: usize = TILE_SAMPLES * TILE_SAMPLES;
/// The finest level: a sample every 2 blocks.
pub const MIN_TILE_LEVEL: u8 = 1;
/// The coarsest level: a sample every 16 blocks (a tile spans 512 blocks). Its height step,
/// a sixteenth of a sample, is still a whole block in the packed vertex.
pub const MAX_TILE_LEVEL: u8 = 4;
/// Version of the encoded tile, its first byte.
pub const TILE_FORMAT_VERSION: u8 = 2;
/// The most blocks a tile names: two a sample.
const MAX_PALETTE: usize = 2 * TILE_SAMPLE_COUNT;
/// The largest encoded tile: the version, the heights, the largest palette, two-byte indices, and
/// what lies between the two blocks of a sample.
pub const MAX_ENCODED_TILE_LEN: usize =
    1 + TILE_SAMPLE_COUNT * 2 + 2 + MAX_PALETTE * 2 + MAX_PALETTE * 2 + MAX_PALETTE;
/// The largest compressed tile zstd can produce from an encoded one (`ZSTD_COMPRESSBOUND`):
/// the bound a tile's bytes on the wire are held to.
pub const MAX_COMPRESSED_TILE_LEN: usize =
    crate::chunk::compression::zstd_compress_bound(MAX_ENCODED_TILE_LEN);
/// zstd level of a compressed tile: P0 measured level 3 under 3 % smaller than level 1.
pub const TILE_ZSTD_LEVEL: i32 = 1;

/// Whether `id` may be a column's top in the far view: a fluid, or what stops a body. What one
/// walks through (thin sheets, drawn near alone) would be a full cube of its colour there.
#[must_use]
pub fn is_seen_from_afar(registry: &BlockRegistry, id: BlockId) -> bool {
    registry.fluid(id).is_some() || !registry.collision(id).is_empty()
}

/// A tile: its level and its position in tiles of that level (tile `(x, z)` starts at block
/// column `(x, z) × 32 × 2^level`). Only tiles inside the world exist.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub struct TileKey {
    level: u8,
    x: i32,
    z: i32,
}

impl TileKey {
    /// The tile, when its level is a far view level and it lies inside the world.
    #[must_use]
    pub fn new(level: u8, x: i32, z: i32) -> Option<Self> {
        let key = Self { level, x, z };
        ((MIN_TILE_LEVEL..=MAX_TILE_LEVEL).contains(&level) && key.is_in_world()).then_some(key)
    }

    /// The tile of `level` holding block column `(x, z)`.
    #[must_use]
    pub fn containing(level: u8, x: i32, z: i32) -> Option<Self> {
        let span = Self::span_of(level)?;
        Self::new(level, x.div_euclid(span), z.div_euclid(span))
    }

    fn span_of(level: u8) -> Option<i32> {
        (MIN_TILE_LEVEL..=MAX_TILE_LEVEL)
            .contains(&level)
            .then(|| (TILE_SAMPLES as i32) << level)
    }

    fn is_in_world(self) -> bool {
        let span = (TILE_SAMPLES as i64) << self.level;
        let (x, z) = (i64::from(self.x) * span, i64::from(self.z) * span);
        let half = i64::from(WORLD_HALF_EXTENT);
        (-half..half).contains(&x) && (-half..half).contains(&z)
    }

    #[must_use]
    pub fn level(self) -> u8 {
        self.level
    }

    #[must_use]
    pub fn x(self) -> i32 {
        self.x
    }

    #[must_use]
    pub fn z(self) -> i32 {
        self.z
    }

    /// Blocks between two samples.
    #[must_use]
    pub fn cell(self) -> i32 {
        1 << self.level
    }

    /// Blocks along a side of the tile.
    #[must_use]
    pub fn span(self) -> i32 {
        (TILE_SAMPLES as i32) << self.level
    }

    /// The block column of sample `(0, 0)`.
    #[must_use]
    pub fn origin(self) -> (i32, i32) {
        (self.x * self.span(), self.z * self.span())
    }

    /// The block column sample `(sx, sz)` reads.
    #[must_use]
    pub fn sample_column(self, sx: usize, sz: usize) -> (i32, i32) {
        let (ox, oz) = self.origin();
        // Samples are below 32: the casts are exact.
        (ox + sx as i32 * self.cell(), oz + sz as i32 * self.cell())
    }
}

/// A sample: the height of its column's highest block and that block; [`BlockId::AIR`] for a
/// column with no block at all (nothing drawn).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Top {
    pub height: i16,
    pub block: BlockId,
}

impl Top {
    pub const EMPTY: Self = Self {
        height: WORLD_MIN_Y as i16,
        block: BlockId::AIR,
    };

    /// The higher of two tops (the later on a tie): a coarse sample raised by the edited tops
    /// inside its cell (ADR 0046), so builds stay visible at every level.
    #[must_use]
    pub fn highest(self, other: Self) -> Self {
        if other.block == BlockId::AIR || (self.block != BlockId::AIR && self.height > other.height)
        {
            self
        } else {
            other
        }
    }
}

/// What is known under a [`Top`]:
///
/// - nothing ([`Self::NOTHING`]): the top is drawn as a full column;
/// - the block seen through it, right under a fluid ([`Self::seen_through`]);
/// - the ground under what hangs over it ([`Self::hanging`]): the top's block is `thickness`
///   cells high, then come `gap` cells drawn as air, then `block`.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Under {
    block: BlockId,
    thickness: u8,
    gap: u8,
}

impl Under {
    pub const NOTHING: Self = Self {
        block: BlockId::AIR,
        thickness: 0,
        gap: 0,
    };

    /// `block` seen through the top.
    #[must_use]
    pub const fn seen_through(block: BlockId) -> Self {
        Self {
            block,
            thickness: 0,
            gap: 0,
        }
    }

    /// `block`, the ground `gap` cells under a top `thickness` cells high; [`Self::NOTHING`] when
    /// it is not one: without thickness or gap, past 255 cells, or of air.
    #[must_use]
    pub fn hanging(thickness: i32, gap: i32, block: BlockId) -> Self {
        match (u8::try_from(thickness), u8::try_from(gap)) {
            (Ok(thickness @ 1..), Ok(gap @ 1..)) if block != BlockId::AIR => Self {
                block,
                thickness,
                gap,
            },
            _ => Self::NOTHING,
        }
    }

    /// The block under the top; [`BlockId::AIR`] when nothing is known.
    #[must_use]
    pub fn block(self) -> BlockId {
        self.block
    }

    /// Of a hanging `top`: its lowest cell's height, and the ground under it.
    #[must_use]
    pub fn ground(self, top: Top) -> Option<(i32, Top)> {
        let lowest = i32::from(top.height) + 1 - i32::from(self.thickness);
        let height = i16::try_from(lowest - 1 - i32::from(self.gap)).ok()?;
        (self.gap > 0).then_some((
            lowest,
            Top {
                height,
                block: self.block,
            },
        ))
    }

    /// Whether it may lie under `top`: one of the three forms, its ground in the world, under a
    /// block.
    fn fits(self, top: Top) -> bool {
        if self.block == BlockId::AIR {
            return self == Self::NOTHING;
        }
        top.block != BlockId::AIR
            && (self.thickness == 0) == (self.gap == 0)
            && self
                .ground(top)
                .is_none_or(|(_, ground)| i32::from(ground.height) >= WORLD_MIN_Y)
    }
}

/// 32 × 32 tops and what is under each, sample `(sx, sz)` at index `sx + 32 sz`.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct SurfaceTile {
    tops: Box<[Top]>,
    under: Box<[Under]>,
}

/// Why bytes are not a tile.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum TileDecodeError {
    #[error("the tile ends early")]
    Truncated,
    #[error("unknown tile format version {0}")]
    Version(u8),
    #[error("a height outside the world")]
    Height,
    #[error("a palette of {0} blocks")]
    Palette(usize),
    #[error("a sample's index past its palette")]
    Index,
    #[error("a sample whose under cannot lie under its top")]
    Under,
    #[error("bytes after the tile")]
    Trailing,
    #[error("the compressed tile is invalid or too large")]
    Compression,
}

impl SurfaceTile {
    /// The tile whose sample `(sx, sz)` is `top(sx, sz)`, with nothing known under it.
    pub fn from_fn(mut top: impl FnMut(usize, usize) -> Top) -> Self {
        Self::from_samples(|sx, sz| (top(sx, sz), Under::NOTHING))
    }

    /// The tile whose sample `(sx, sz)` is `sample(sx, sz)`; a height outside the world is
    /// clamped into it, and what cannot lie under its top is not kept.
    pub fn from_samples(mut sample: impl FnMut(usize, usize) -> (Top, Under)) -> Self {
        let (tops, under): (Vec<Top>, Vec<Under>) = (0..TILE_SAMPLE_COUNT)
            .map(|i| {
                let (mut top, under) = sample(i % TILE_SAMPLES, i / TILE_SAMPLES);
                top.height = top
                    .height
                    .clamp(WORLD_MIN_Y as i16, (WORLD_MAX_Y - 1) as i16);
                let kept = if under.fits(top) {
                    under
                } else {
                    Under::NOTHING
                };
                (top, kept)
            })
            .unzip();
        Self {
            tops: tops.into_boxed_slice(),
            under: under.into_boxed_slice(),
        }
    }

    /// Sample `(sx, sz)`; [`Top::EMPTY`] outside the tile.
    #[must_use]
    pub fn get(&self, sx: usize, sz: usize) -> Top {
        if sx >= TILE_SAMPLES || sz >= TILE_SAMPLES {
            return Top::EMPTY;
        }
        self.tops
            .get(sx + TILE_SAMPLES * sz)
            .copied()
            .unwrap_or(Top::EMPTY)
    }

    /// What is known under sample `(sx, sz)`; [`Under::NOTHING`] outside the tile.
    #[must_use]
    pub fn under(&self, sx: usize, sz: usize) -> Under {
        if sx >= TILE_SAMPLES || sz >= TILE_SAMPLES {
            return Under::NOTHING;
        }
        self.under
            .get(sx + TILE_SAMPLES * sz)
            .copied()
            .unwrap_or(Under::NOTHING)
    }

    /// Every sample's top, `x` fastest.
    #[must_use]
    pub fn tops(&self) -> &[Top] {
        &self.tops
    }

    /// Every block the tile names, once a sample's top and once what is under it.
    pub fn blocks(&self) -> impl Iterator<Item = BlockId> {
        let under = self.under.iter().map(|under| under.block);
        self.tops.iter().map(|top| top.block).chain(under)
    }

    /// The version, every height (`i16`, little endian), the palette's length (`u16`) and
    /// ids (`u16` each, sorted), then each top's index into it, then each under's: one byte while
    /// the palette holds at most 256 blocks, else two. Last, every under's thickness, then every
    /// gap (a byte each).
    #[must_use]
    pub fn encode(&self) -> Vec<u8> {
        let mut palette: Vec<u16> = self.blocks().map(|block| block.0).collect();
        palette.sort_unstable();
        palette.dedup();
        let wide = palette.len() > 256;
        let mut bytes =
            Vec::with_capacity(1 + TILE_SAMPLE_COUNT * 2 + 2 + palette.len() * 2 + MAX_PALETTE * 3);
        bytes.push(TILE_FORMAT_VERSION);
        for top in self.tops.iter() {
            bytes.extend_from_slice(&top.height.to_le_bytes());
        }
        // At most 2,048 distinct blocks: the cast is exact.
        bytes.extend_from_slice(&(palette.len() as u16).to_le_bytes());
        for id in &palette {
            bytes.extend_from_slice(&id.to_le_bytes());
        }
        for block in self.blocks() {
            let index = palette.binary_search(&block.0).unwrap_or(0);
            if wide {
                bytes.extend_from_slice(&(index as u16).to_le_bytes());
            } else {
                bytes.push(index as u8);
            }
        }
        bytes.extend(self.under.iter().map(|under| under.thickness));
        bytes.extend(self.under.iter().map(|under| under.gap));
        bytes
    }

    /// The tile `bytes` encode, checked whole: no panic and no allocation past the format's
    /// size whatever the bytes (the network's, INV-19). Block ids are not checked against a
    /// registry: the caller does.
    pub fn decode(bytes: &[u8]) -> Result<Self, TileDecodeError> {
        let mut rest = bytes;
        let mut take = |n: usize| -> Result<&[u8], TileDecodeError> {
            let (head, tail) = rest.split_at_checked(n).ok_or(TileDecodeError::Truncated)?;
            rest = tail;
            Ok(head)
        };
        let version = take(1)?.first().copied().unwrap_or(0);
        if version != TILE_FORMAT_VERSION {
            return Err(TileDecodeError::Version(version));
        }
        let mut heights = Vec::with_capacity(TILE_SAMPLE_COUNT);
        for pair in take(TILE_SAMPLE_COUNT * 2)?.as_chunks::<2>().0 {
            let height = i16::from_le_bytes(*pair);
            if !(WORLD_MIN_Y..WORLD_MAX_Y).contains(&i32::from(height)) {
                return Err(TileDecodeError::Height);
            }
            heights.push(height);
        }
        let len = take(2)?;
        let len = usize::from(u16::from_le_bytes([len[0], len[1]]));
        if !(1..=MAX_PALETTE).contains(&len) {
            return Err(TileDecodeError::Palette(len));
        }
        let palette: Vec<BlockId> = take(len * 2)?
            .as_chunks::<2>()
            .0
            .iter()
            .map(|pair| BlockId(u16::from_le_bytes(*pair)))
            .collect();
        let wide = len > 256;
        let indices = take(MAX_PALETTE * if wide { 2 } else { 1 })?;
        let thicknesses = take(TILE_SAMPLE_COUNT)?;
        let gaps = take(TILE_SAMPLE_COUNT)?;
        if !rest.is_empty() {
            return Err(TileDecodeError::Trailing);
        }
        let block = |i: usize| -> Result<BlockId, TileDecodeError> {
            let index = if wide {
                usize::from(u16::from_le_bytes([indices[2 * i], indices[2 * i + 1]]))
            } else {
                usize::from(indices[i])
            };
            palette.get(index).copied().ok_or(TileDecodeError::Index)
        };
        let tops = heights
            .into_iter()
            .enumerate()
            .map(|(i, height)| block(i).map(|block| Top { height, block }))
            .collect::<Result<Box<[Top]>, _>>()?;
        let under = tops
            .iter()
            .zip(thicknesses.iter().zip(gaps))
            .enumerate()
            .map(|(i, (&top, (&thickness, &gap)))| {
                let under = Under {
                    block: block(TILE_SAMPLE_COUNT + i)?,
                    thickness,
                    gap,
                };
                under
                    .fits(top)
                    .then_some(under)
                    .ok_or(TileDecodeError::Under)
            })
            .collect::<Result<Box<[Under]>, _>>()?;
        Ok(Self { tops, under })
    }

    /// [`Self::encode`] compressed with zstd at [`TILE_ZSTD_LEVEL`].
    pub fn encode_compressed(&self) -> Result<Vec<u8>, CompressError> {
        crate::chunk::compression::compress(&self.encode(), TILE_ZSTD_LEVEL)
    }

    /// The tile `bytes` hold compressed, never decompressing past [`MAX_ENCODED_TILE_LEN`].
    pub fn decode_compressed(bytes: &[u8]) -> Result<Self, TileDecodeError> {
        let raw = zstd::bulk::decompress(bytes, MAX_ENCODED_TILE_LEN)
            .map_err(|_| TileDecodeError::Compression)?;
        Self::decode(&raw)
    }
}

#[cfg(test)]
mod tests;
