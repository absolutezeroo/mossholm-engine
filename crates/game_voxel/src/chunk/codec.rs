//! Byte encoding of [`ChunkStorage`], shared by the network and the disk (ADR 0005).
//!
//! Layout, all integers little-endian:
//!
//! ```text
//! u8   CHUNK_FORMAT_VERSION
//! u8   layout tag: 0 = Uniform, 1 = Paletted, 2 = Direct
//! Uniform:  u16 block
//! Paletted: u16 palette length n (2..=256), n × u16 blocks,
//!           CHUNK_VOLUME × bits / 64 × u64 packed indices (bits derived from n)
//! Direct:   CHUNK_VOLUME × u16 blocks
//! ```
//!
//! Voxels are in storage index order `x + z*32 + y*1024`. In Paletted, voxel `i`'s index
//! starts at bit `(i * bits) % 64` of word `(i * bits) / 64`, least significant bit first.
//!
//! [`ChunkStorage::decode`] validates everything and never panics: the bytes may come
//! from a client or a corrupted file.

use crate::BlockId;
use crate::chunk::storage::{ChunkStorage, MAX_PALETTE, Paletted, bits_for};
use crate::spatial::coords::CHUNK_VOLUME;

/// Version of the chunk byte format, independent of `PROTOCOL_VERSION`.
/// Bump it on any layout change, and keep decoding the old versions stored on disk.
pub const CHUNK_FORMAT_VERSION: u8 = 1;

/// Largest output of [`ChunkStorage::encode`]: a `Direct` chunk (version, tag, one `u16` per
/// voxel), 65 538 bytes. `Paletted` is at most 33 284 bytes (256 entries, 8 bits per voxel).
/// Receivers reject a longer payload before allocating.
pub const MAX_ENCODED_CHUNK_LEN: usize = 2 + CHUNK_VOLUME * 2;

const TAG_UNIFORM: u8 = 0;
const TAG_PALETTED: u8 = 1;
const TAG_DIRECT: u8 = 2;

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum DecodeError {
    #[error("unsupported chunk format version {0}")]
    UnsupportedVersion(u8),
    #[error("unknown chunk layout tag {0}")]
    UnknownLayout(u8),
    #[error("chunk data ends early")]
    UnexpectedEnd,
    #[error("{0} trailing bytes after the chunk data")]
    TrailingBytes(usize),
    #[error("palette length {0} is outside 2..=256")]
    InvalidPaletteLength(usize),
    #[error("block {0:?} appears twice in the palette")]
    DuplicatePaletteEntry(BlockId),
    #[error("voxel {voxel} points past the end of the palette")]
    IndexOutOfPalette { voxel: usize },
    /// The zstd layer of [`ChunkStorage::decode_compressed`] refused the bytes: not zstd, or
    /// more than `MAX_ENCODED_CHUNK_LEN` bytes once decompressed. libzstd's message.
    #[error("compressed chunk refused: {0}")]
    Decompress(String),
}

impl ChunkStorage {
    /// Encodes the storage as is. Run [`ChunkStorage::compact`] first to get the canonical
    /// bytes (equal chunks give equal bytes), e.g. before caching or saving them.
    #[must_use]
    pub fn encode(&self) -> Vec<u8> {
        let mut out = vec![CHUNK_FORMAT_VERSION];
        match self {
            Self::Uniform(block) => {
                out.push(TAG_UNIFORM);
                out.extend(block.0.to_le_bytes());
            }
            Self::Paletted(p) => {
                out.push(TAG_PALETTED);
                // At most MAX_PALETTE (256) entries, so the length fits in u16.
                out.extend((p.palette.len() as u16).to_le_bytes());
                out.extend(p.palette.iter().flat_map(|b| b.0.to_le_bytes()));
                out.extend(p.data.iter().flat_map(|w| w.to_le_bytes()));
            }
            Self::Direct(blocks) => {
                out.push(TAG_DIRECT);
                out.extend(blocks.iter().flat_map(|b| b.0.to_le_bytes()));
            }
        }
        out
    }

    /// Decodes and validates bytes produced by [`ChunkStorage::encode`].
    ///
    /// Accepts non-compacted forms too (unsorted palette, unused entries, Direct with few
    /// blocks): call [`ChunkStorage::compact`] if you need the canonical form.
    /// Block ids are not checked against the block registry: that is the caller's job.
    pub fn decode(bytes: &[u8]) -> Result<Self, DecodeError> {
        let mut r = Reader(bytes);
        let version = r.u8()?;
        if version != CHUNK_FORMAT_VERSION {
            return Err(DecodeError::UnsupportedVersion(version));
        }
        let storage = match r.u8()? {
            TAG_UNIFORM => Self::Uniform(r.block()?),
            TAG_PALETTED => Self::Paletted(decode_paletted(&mut r)?),
            TAG_DIRECT => {
                let blocks = (0..CHUNK_VOLUME)
                    .map(|_| r.block())
                    .collect::<Result<Vec<_>, _>>()?;
                // collect succeeded, so there are exactly CHUNK_VOLUME blocks.
                let blocks = blocks
                    .into_boxed_slice()
                    .try_into()
                    .map_err(|_| DecodeError::UnexpectedEnd)?;
                Self::Direct(blocks)
            }
            tag => return Err(DecodeError::UnknownLayout(tag)),
        };
        match r.0.len() {
            0 => Ok(storage),
            extra => Err(DecodeError::TrailingBytes(extra)),
        }
    }
}

fn decode_paletted(r: &mut Reader<'_>) -> Result<Paletted, DecodeError> {
    let len = usize::from(r.u16()?);
    if !(2..=MAX_PALETTE).contains(&len) {
        return Err(DecodeError::InvalidPaletteLength(len));
    }
    let palette = (0..len).map(|_| r.block()).collect::<Result<Vec<_>, _>>()?;
    let mut sorted = palette.clone();
    sorted.sort_unstable();
    if let Some(dup) = sorted.windows(2).find_map(|w| match w {
        [a, b] if a == b => Some(*a),
        _ => None,
    }) {
        return Err(DecodeError::DuplicatePaletteEntry(dup));
    }

    let bits = bits_for(len);
    let words = CHUNK_VOLUME * usize::from(bits) / 64;
    let data = (0..words).map(|_| r.u64()).collect::<Result<Vec<_>, _>>()?;
    // `data` has exactly the length `read` expects, so indexing inside it cannot go out of bounds.
    let p = Paletted {
        palette,
        bits,
        data,
    };
    match index_past_palette(&p.data, bits, len) {
        Some(voxel) => Err(DecodeError::IndexOutOfPalette { voxel }),
        None => Ok(p),
    }
}

/// The first voxel whose `bits`-wide index is `len` or more, if any. A palette of exactly
/// `2^bits` entries cannot be pointed past, so nothing is read then (a 2-, 4-, 16- or
/// 256-entry palette); otherwise each word is read once and its indices shifted out in turn,
/// without the per-voxel division of `Paletted::read` (a hot path: the client checks every
/// paletted chunk it receives on the main thread). Same answer as testing `read(i)` for every
/// voxel in order (`bits` divides 64, so index `i` is word `i / per_word`, slot
/// `i % per_word`).
fn index_past_palette(data: &[u64], bits: u8, len: usize) -> Option<usize> {
    if len >= 1 << bits {
        return None;
    }
    let per_word = 64 / usize::from(bits);
    let mask = (1u64 << bits) - 1;
    data.iter().enumerate().find_map(|(w, &word)| {
        (0..per_word).find_map(|slot| {
            // The mask keeps at most 8 bits: the cast is lossless.
            let index = ((word >> (slot * usize::from(bits))) & mask) as usize;
            (index >= len).then_some(w * per_word + slot)
        })
    })
}

/// Cursor over untrusted bytes: every read is bounds-checked, nothing indexes.
struct Reader<'a>(&'a [u8]);

impl Reader<'_> {
    fn array<const N: usize>(&mut self) -> Result<[u8; N], DecodeError> {
        let (head, rest) = self
            .0
            .split_first_chunk::<N>()
            .ok_or(DecodeError::UnexpectedEnd)?;
        self.0 = rest;
        Ok(*head)
    }

    fn u8(&mut self) -> Result<u8, DecodeError> {
        Ok(u8::from_le_bytes(self.array()?))
    }

    fn u16(&mut self) -> Result<u16, DecodeError> {
        Ok(u16::from_le_bytes(self.array()?))
    }

    fn u64(&mut self) -> Result<u64, DecodeError> {
        Ok(u64::from_le_bytes(self.array()?))
    }

    fn block(&mut self) -> Result<BlockId, DecodeError> {
        self.u16().map(BlockId)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chunk::storage::direct_from;
    use crate::chunk::storage::tests::{apply, edits};
    use crate::spatial::coords::LocalPos;
    use core::fmt::Write as _;
    use proptest::prelude::*;

    fn at(x: u16, y: u16, z: u16) -> LocalPos {
        LocalPos::new(x, y, z).unwrap()
    }

    /// `xxd -a`-style dump: 32 bytes per line, runs of identical lines collapsed to `*`.
    fn hexdump(bytes: &[u8]) -> String {
        let mut out = String::new();
        let mut prev: Option<&[u8]> = None;
        let mut collapsed = false;
        for (n, line) in bytes.chunks(32).enumerate() {
            if prev == Some(line) {
                if !collapsed {
                    out.push_str("*\n");
                    collapsed = true;
                }
                continue;
            }
            collapsed = false;
            prev = Some(line);
            let hex: Vec<String> = line.iter().map(|b| format!("{b:02x}")).collect();
            writeln!(out, "{:06x}: {}", n * 32, hex.join(" ")).unwrap();
        }
        writeln!(out, "{} bytes", bytes.len()).unwrap();
        out
    }

    /// Golden bytes: a change here is a disk and wire format change. Bump
    /// CHUNK_FORMAT_VERSION, then review the snapshot with `cargo insta review`.
    #[test]
    fn golden_uniform() {
        insta::assert_snapshot!(hexdump(&ChunkStorage::Uniform(BlockId(5)).encode()));
    }

    #[test]
    fn golden_paletted() {
        let mut s = ChunkStorage::default();
        s.set(at(0, 0, 0), BlockId(7));
        s.set(at(31, 31, 31), BlockId(0x0102));
        s.compact();
        insta::assert_snapshot!(hexdump(&s.encode()));
    }

    #[test]
    fn golden_direct() {
        let s = ChunkStorage::Direct(direct_from(|i| {
            BlockId(if i < 3 { 0x0a00 + i as u16 } else { 0 })
        }));
        insta::assert_snapshot!(hexdump(&s.encode()));
    }

    #[test]
    fn max_encoded_len_is_a_direct_chunk() {
        assert_eq!(MAX_ENCODED_CHUNK_LEN, 65_538);
        let direct = ChunkStorage::Direct(direct_from(|i| BlockId(i as u16)));
        assert_eq!(direct.encode().len(), MAX_ENCODED_CHUNK_LEN);
        // Largest paletted form: 256 distinct blocks, 8 bits per voxel.
        let mut paletted = ChunkStorage::Direct(direct_from(|i| BlockId((i % 256) as u16)));
        paletted.compact();
        assert!(matches!(paletted, ChunkStorage::Paletted(_)));
        assert_eq!(paletted.encode().len(), 33_284);
    }

    fn header(tag: u8) -> Vec<u8> {
        vec![CHUNK_FORMAT_VERSION, tag]
    }

    #[test]
    fn rejects_bad_header_and_lengths() {
        let decode = ChunkStorage::decode;
        assert_eq!(decode(&[]), Err(DecodeError::UnexpectedEnd));
        assert_eq!(
            decode(&[99, 0, 0, 0]),
            Err(DecodeError::UnsupportedVersion(99))
        );
        assert_eq!(decode(&header(7)), Err(DecodeError::UnknownLayout(7)));
        assert_eq!(
            decode(&header(TAG_UNIFORM)),
            Err(DecodeError::UnexpectedEnd)
        );

        let mut extra = ChunkStorage::Uniform(BlockId(1)).encode();
        extra.push(0);
        assert_eq!(decode(&extra), Err(DecodeError::TrailingBytes(1)));

        let mut s = ChunkStorage::default();
        s.set(LocalPos::new(1, 2, 3).unwrap(), BlockId(9));
        for storage in [s, ChunkStorage::Direct(direct_from(|_| BlockId(1)))] {
            let mut extra = storage.encode();
            extra.push(0);
            assert_eq!(decode(&extra), Err(DecodeError::TrailingBytes(1)));
        }

        let mut truncated = ChunkStorage::Direct(direct_from(|_| BlockId(1))).encode();
        truncated.pop();
        assert_eq!(decode(&truncated), Err(DecodeError::UnexpectedEnd));
    }

    #[test]
    fn rejects_bad_palettes() {
        let paletted = |palette: &[u16], data: &[u64]| {
            let mut bytes = header(TAG_PALETTED);
            bytes.extend((palette.len() as u16).to_le_bytes());
            bytes.extend(palette.iter().flat_map(|b| b.to_le_bytes()));
            bytes.extend(data.iter().flat_map(|w| w.to_le_bytes()));
            ChunkStorage::decode(&bytes)
        };
        let two_bits = |first_word: u64| {
            let mut data = vec![0u64; CHUNK_VOLUME * 2 / 64];
            data[0] = first_word;
            data
        };

        assert_eq!(
            paletted(&[], &[]),
            Err(DecodeError::InvalidPaletteLength(0))
        );
        let full: Vec<u16> = (0..256).collect();
        assert!(paletted(&full, &vec![0; CHUNK_VOLUME * 8 / 64]).is_ok());
        assert_eq!(
            paletted(&[1], &[]),
            Err(DecodeError::InvalidPaletteLength(1))
        );
        let big: Vec<u16> = (0..257).collect();
        assert_eq!(
            paletted(&big, &[]),
            Err(DecodeError::InvalidPaletteLength(257))
        );
        assert_eq!(
            paletted(&[4, 9, 4], &two_bits(0)),
            Err(DecodeError::DuplicatePaletteEntry(BlockId(4)))
        );
        // Voxel 1 holds index 3 (bits 2..4) but the palette has 3 entries.
        assert_eq!(
            paletted(&[4, 9, 6], &two_bits(0b11_00)),
            Err(DecodeError::IndexOutOfPalette { voxel: 1 })
        );
        assert!(paletted(&[4, 9, 6], &two_bits(0b10_00)).is_ok());
    }

    proptest! {
        #[test]
        fn round_trips(edits in edits(), compact in any::<bool>()) {
            let (mut storage, _) = apply(&edits);
            if compact {
                storage.compact();
            }
            prop_assert_eq!(ChunkStorage::decode(&storage.encode()), Ok(storage));
        }

        /// Corrupted input never panics, and anything accepted re-encodes to the same bytes
        /// (one byte string per `ChunkStorage` value; equal *contents* only share bytes
        /// after `compact`).
        #[test]
        fn corrupted_input_is_rejected_or_exact(
            edits in edits(),
            flips in prop::collection::vec((any::<prop::sample::Index>(), any::<u8>()), 1..4),
            cut in any::<prop::sample::Index>(),
            truncate in any::<bool>(),
        ) {
            let (storage, _) = apply(&edits);
            let mut bytes = storage.encode();
            for (pos, value) in flips {
                let i = pos.index(bytes.len());
                bytes[i] = value;
            }
            if truncate {
                bytes.truncate(cut.index(bytes.len()));
            }
            if let Ok(decoded) = ChunkStorage::decode(&bytes) {
                prop_assert_eq!(decoded.encode(), bytes);
            }
        }

        #[test]
        fn random_bytes_never_panic(bytes in prop::collection::vec(any::<u8>(), 0..64)) {
            let _ = ChunkStorage::decode(&bytes);
        }

        /// The word-wise scan finds the same first voxel as reading every index in order,
        /// for every width and palette length, a few indices past the palette or none.
        #[test]
        fn the_word_scan_is_the_voxel_scan(
            len in 2_usize..=256,
            seed in any::<u64>(),
            bad in prop::collection::vec(0_usize..CHUNK_VOLUME, 0..3),
        ) {
            let bits = bits_for(len);
            let words = CHUNK_VOLUME * usize::from(bits) / 64;
            // Valid indices everywhere, then a few voxels pointing at the last slot.
            let mut p = Paletted {
                palette: (0..len).map(|i| BlockId(u16::try_from(i).unwrap())).collect(),
                bits,
                data: vec![0; words],
            };
            let top = (1_usize << bits) - 1;
            let mut state = seed;
            for i in 0..CHUNK_VOLUME {
                state = state.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
                p.write(i, usize::try_from(state >> 40).unwrap() % len);
            }
            for &voxel in &bad {
                p.write(voxel, top);
            }
            let naive = (0..CHUNK_VOLUME).find(|&i| p.read(i) >= len);
            prop_assert_eq!(index_past_palette(&p.data, bits, len), naive);
        }
    }

    #[test]
    fn palette_lists_the_possible_blocks() {
        assert_eq!(
            ChunkStorage::Uniform(BlockId(7)).palette(),
            Some(&[BlockId(7)][..])
        );
        let mut chunk = ChunkStorage::default();
        chunk.set(LocalPos::new(1, 2, 3).unwrap(), BlockId(9));
        assert_eq!(chunk.palette(), Some(&[BlockId::AIR, BlockId(9)][..]));
        let direct = ChunkStorage::Direct(direct_from(|i| BlockId((i % 300) as u16)));
        assert_eq!(direct.palette(), None);
    }
}
