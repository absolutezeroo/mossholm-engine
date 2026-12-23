//! Compressed chunk bytes (ADR 0005, note of 2026-12-10): zstd over [`ChunkStorage::encode`].
//! The wire's `ChunkPayload::Encoded` carries them, and the world database stores the same
//! bytes (ADR 0006).
//!
//! The codec was chosen by `cargo bench -p game_worldgen --bench chunk_codec` on 403 generated
//! surface chunks (2026-12-10): 8,344 encoded bytes per chunk; lz4 861 (ratio 9.7, 4.7 µs to
//! compress, 3.1 µs to decompress); zstd level 1 430 (ratio 19.4, 13 µs, 6.4 µs); zstd level
//! 3 428 (21 µs). The server compresses once per chunk revision and the bytes on the wire are
//! what its flow control counts, so the ratio wins.
//!
//! Decompression is always bounded: at most [`MAX_ENCODED_CHUNK_LEN`] bytes come out (zstd
//! checks the size a frame declares before allocating, and stops at the capacity otherwise),
//! then [`ChunkStorage::decode`] validates them as for uncompressed bytes.
//!
//! Each frame ends with zstd's own checksum of its content (4 bytes, audit A53): a damaged bit of
//! a stored chunk usually decompresses to a valid chunk of other blocks. Decompression checks it
//! by itself, and still reads the frames without one written before.

use super::codec::{DecodeError, MAX_ENCODED_CHUNK_LEN};
use super::storage::ChunkStorage;

/// zstd level of chunk compression. Not a tunable: it is part of the format decision above
/// (levels 1 and 3 give the same ratio on chunks; 1 is the faster), and any level decodes.
pub const CHUNK_ZSTD_LEVEL: i32 = 1;

/// Most bytes [`ChunkStorage::encode_compressed`] can produce: zstd's worst case
/// (`ZSTD_COMPRESSBOUND`) for [`MAX_ENCODED_CHUNK_LEN`] input bytes, 65,825. Receivers reject
/// a longer payload before decompressing.
pub const MAX_COMPRESSED_CHUNK_LEN: usize = zstd_compress_bound(MAX_ENCODED_CHUNK_LEN);

/// `ZSTD_COMPRESSBOUND` from `zstd.h` (single-pass, inputs under 128 KiB get a small margin).
/// A `const fn` copy so the bound is a constant; a test compares it with libzstd's own.
pub(crate) const fn zstd_compress_bound(len: usize) -> usize {
    const SMALL: usize = 128 << 10;
    let margin = if len < SMALL { (SMALL - len) >> 11 } else { 0 };
    len + (len >> 8) + margin
}

/// zstd failed to compress a chunk or a far view tile: only on allocation failure inside libzstd.
#[derive(Debug, thiserror::Error)]
#[error("zstd could not compress: {0}")]
pub struct CompressError(#[source] std::io::Error);

/// `bytes` compressed with zstd at `level`, without a checksum: for what is sent and never kept.
pub(crate) fn compress(bytes: &[u8], level: i32) -> Result<Vec<u8>, CompressError> {
    zstd::bulk::compress(bytes, level).map_err(CompressError)
}

impl ChunkStorage {
    /// [`ChunkStorage::encode`], compressed with zstd at [`CHUNK_ZSTD_LEVEL`], with a checksum
    /// of its content. At most [`MAX_COMPRESSED_CHUNK_LEN`] bytes. Compact first for canonical
    /// bytes, as for `encode`.
    pub fn encode_compressed(&self) -> Result<Vec<u8>, CompressError> {
        let mut compressor =
            zstd::bulk::Compressor::new(CHUNK_ZSTD_LEVEL).map_err(CompressError)?;
        compressor.include_checksum(true).map_err(CompressError)?;
        compressor.compress(&self.encode()).map_err(CompressError)
    }

    /// Decompresses and decodes bytes produced by [`ChunkStorage::encode_compressed`]. At most
    /// [`MAX_ENCODED_CHUNK_LEN`] bytes are ever allocated for the decompressed data, however
    /// large a size the input declares. Block ids are not checked against the registry.
    pub fn decode_compressed(bytes: &[u8]) -> Result<Self, DecodeError> {
        let encoded = zstd::bulk::decompress(bytes, MAX_ENCODED_CHUNK_LEN)
            .map_err(|error| DecodeError::Decompress(error.to_string()))?;
        Self::decode(&encoded)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chunk::storage::BlockId;
    use crate::spatial::coords::LocalPos;

    fn mixed() -> ChunkStorage {
        let mut chunk = ChunkStorage::default();
        for (i, local) in LocalPos::all().enumerate() {
            if i % 7 == 0 || i < 4 * 32 * 32 {
                chunk.set(local, BlockId((i % 5) as u16 + 1));
            }
        }
        chunk.compact();
        chunk
    }

    #[test]
    fn round_trips_and_compresses() {
        let chunk = mixed();
        let bytes = chunk.encode_compressed().unwrap();
        assert!(bytes.len() < chunk.encode().len());
        assert_eq!(ChunkStorage::decode_compressed(&bytes).unwrap(), chunk);
    }

    /// Failed before (audit A53): the frames held no checksum, and about a fifth of their bits
    /// could change and still give a valid chunk, of other blocks. A frame written then is still
    /// read.
    #[test]
    fn a_damaged_bit_never_gives_other_blocks() {
        let chunk = mixed();
        let misread = |frame: &[u8]| {
            (0..frame.len() * 8)
                .filter(|bit| {
                    let mut damaged = frame.to_vec();
                    damaged[bit / 8] ^= 1 << (bit % 8);
                    ChunkStorage::decode_compressed(&damaged).is_ok_and(|read| read != chunk)
                })
                .count()
        };
        let without_checksum = zstd::bulk::compress(&chunk.encode(), CHUNK_ZSTD_LEVEL).unwrap();
        assert_eq!(
            ChunkStorage::decode_compressed(&without_checksum).unwrap(),
            chunk
        );
        assert!(misread(&without_checksum) > 0, "the test can see damage");

        let frame = chunk.encode_compressed().unwrap();
        assert_eq!(frame.len(), without_checksum.len() + 4);
        assert_eq!(misread(&frame), 0);
    }

    #[test]
    fn the_bound_matches_libzstd() {
        assert_eq!(
            MAX_COMPRESSED_CHUNK_LEN,
            zstd::zstd_safe::compress_bound(MAX_ENCODED_CHUNK_LEN)
        );
        assert_eq!(MAX_COMPRESSED_CHUNK_LEN, 65_825);
    }

    #[test]
    fn the_worst_chunk_fits_the_bound() {
        // Over 256 distinct blocks: a direct chunk, the longest encoding.
        let mut direct = ChunkStorage::default();
        for (i, local) in LocalPos::all().enumerate() {
            direct.set(local, BlockId((i.wrapping_mul(2_654_435_761) >> 7) as u16));
        }
        let bytes = direct.encode_compressed().unwrap();
        assert!(bytes.len() <= MAX_COMPRESSED_CHUNK_LEN);
        assert_eq!(ChunkStorage::decode_compressed(&bytes).unwrap(), direct);
    }

    #[test]
    fn rejects_garbage() {
        assert!(matches!(
            ChunkStorage::decode_compressed(&[0xFF; 64]),
            Err(DecodeError::Decompress(_))
        ));
        // Empty input is an empty zstd stream: it fails at the chunk codec instead.
        assert_eq!(
            ChunkStorage::decode_compressed(&[]),
            Err(DecodeError::UnexpectedEnd)
        );
    }

    /// A frame that inflates past the largest encoded chunk is refused, never allocated.
    #[test]
    fn rejects_output_over_the_encoded_bound() {
        let bomb = zstd::bulk::compress(&vec![0u8; MAX_ENCODED_CHUNK_LEN + 1], 1).unwrap();
        assert!(bomb.len() < 100, "zeros compress to a tiny frame");
        assert!(matches!(
            ChunkStorage::decode_compressed(&bomb),
            Err(DecodeError::Decompress(_))
        ));
    }

    /// Valid zstd around bytes that are not a chunk: the codec's own validation still runs.
    #[test]
    fn decoded_bytes_are_still_validated() {
        let not_a_chunk = zstd::bulk::compress(&[CHUNK_FORMAT_PROBE, 9, 9, 9], 1).unwrap();
        assert!(matches!(
            ChunkStorage::decode_compressed(&not_a_chunk),
            Err(DecodeError::UnsupportedVersion(_) | DecodeError::UnknownLayout(_))
        ));
    }

    /// A version byte no build uses.
    const CHUNK_FORMAT_PROBE: u8 = 0xEE;
}
