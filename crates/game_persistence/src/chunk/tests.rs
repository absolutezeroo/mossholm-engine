//! Chunk keys, blobs and the `chunk` / `chunk_edits` schema on a real file.

use game_protocol::{ChunkPayload, EncodedChunk};
use game_voxel::{
    BlockId, ChunkPos, ChunkStorage, LocalPos, WORLD_HALF_EXTENT, WORLD_MAX_Y, WORLD_MIN_Y,
    chunk::{CHUNK_FORMAT_VERSION, MAX_COMPRESSED_CHUNK_LEN, MAX_ENCODED_CHUNK_LEN},
};
use proptest::prelude::*;

use super::{ChunkBlob, ChunkCodec, ChunkKey, ColumnKey};
use crate::DbError;
use crate::test_support::{TempDir, block_on, execute, ints, open};

const H: i32 = WORLD_HALF_EXTENT / 32;
const Y_MIN: i32 = WORLD_MIN_Y / 32;
const Y_MAX: i32 = WORLD_MAX_Y / 32;

fn in_world() -> impl Strategy<Value = ChunkPos> {
    (-H..H, Y_MIN..Y_MAX, -H..H).prop_map(|(x, y, z)| ChunkPos::new(x, y, z))
}

proptest! {
    #[test]
    fn every_chunk_of_the_world_has_a_non_negative_key_that_round_trips(pos in in_world()) {
        let key = ChunkKey::main(pos).unwrap();
        prop_assert!(key.get() >= 0);
        prop_assert_eq!(key.pos(), pos);
        prop_assert_eq!(ChunkKey::from_db("chunk", key.get()).unwrap(), key);
    }

    #[test]
    fn a_raw_value_is_accepted_only_as_the_key_of_a_chunk_of_the_world(raw in any::<i64>()) {
        match ChunkKey::from_db("chunk", raw) {
            Ok(key) => {
                prop_assert_eq!(key.get(), raw);
                prop_assert!(key.pos().is_in_world());
            }
            Err(error) => {
                let corrupt = matches!(error, DbError::Corrupt { table: "chunk", .. });
                prop_assert!(corrupt);
            }
        }
    }
}

proptest! {
    /// A chunk column's key round trips, and is its chunks' keys without their `y` field.
    #[test]
    fn every_chunk_column_of_the_world_has_a_key_that_round_trips(pos in in_world()) {
        let column = ColumnKey::main(pos.x, pos.z).unwrap();
        prop_assert!(column.get() >= 0);
        prop_assert_eq!((column.x(), column.z()), (pos.x, pos.z));
        prop_assert_eq!(ColumnKey::from_db("column_surface", column.get()).unwrap(), column);
        prop_assert_eq!(ColumnKey::of_chunk(ChunkKey::main(pos).unwrap()), column);
    }

    #[test]
    fn a_raw_value_is_accepted_only_as_the_key_of_a_chunk_column_of_the_world(raw in any::<i64>()) {
        match ColumnKey::from_db("column_surface", raw) {
            Ok(column) => {
                prop_assert_eq!(column.get(), raw);
                prop_assert_eq!(ColumnKey::of(column.realm(), column.x(), column.z()), Some(column));
            }
            Err(error) => {
                let corrupt = matches!(error, DbError::Corrupt { table: "column_surface", .. });
                prop_assert!(corrupt);
            }
        }
    }
}

/// Columns outside the world have no key; along `z` (the lowest field) keys are consecutive,
/// so a rectangle is one key range per `x`.
#[test]
fn a_row_of_chunk_columns_along_z_has_consecutive_keys() {
    for (x, z) in [
        (H, 0),
        (-H - 1, 0),
        (0, H),
        (0, -H - 1),
        (i32::MIN, i32::MAX),
    ] {
        assert_eq!(ColumnKey::main(x, z), None, "({x}, {z})");
    }
    let key = |z| ColumnKey::main(-5, z).unwrap().get();
    assert_eq!(key(1), key(0) + 1);
    assert_eq!(key(0), key(-1) + 1);
    assert!(ColumnKey::main(-4, -H).unwrap().get() > key(H - 1));
    assert!(ColumnKey::from_db("column_surface", -1).is_err());
}

#[test]
fn chunks_outside_the_world_have_no_key() {
    for pos in [
        ChunkPos::new(H, 0, 0),
        ChunkPos::new(0, 0, -H - 1),
        ChunkPos::new(0, Y_MAX, 0),
        ChunkPos::new(0, Y_MIN - 1, 0),
        ChunkPos::new(i32::MIN, i32::MAX, 0),
    ] {
        assert_eq!(ChunkKey::main(pos), None, "{pos:?}");
    }
}

#[test]
fn a_column_of_chunks_has_consecutive_keys() {
    let key = |y| ChunkKey::main(ChunkPos::new(-5, y, 7)).unwrap().get();
    assert_eq!(key(1), key(0) + 1);
    assert_eq!(key(0), key(-1) + 1);
    assert!(ChunkKey::from_db("chunk", -1).is_err());
}

fn paletted() -> ChunkStorage {
    let mut chunk = ChunkStorage::Uniform(BlockId(1));
    for (i, local) in LocalPos::all().enumerate().filter(|(i, _)| i % 7 == 0) {
        chunk.set(local, BlockId(2 + (i % 5) as u16));
    }
    chunk.compact();
    chunk
}

#[test]
fn a_blob_keeps_the_wire_bytes_and_decodes_to_the_chunk() {
    let uniform = ChunkBlob::from_payload(&ChunkPayload::Uniform(BlockId(3))).unwrap();
    assert_eq!(uniform.codec(), ChunkCodec::Raw);
    assert_eq!(uniform.decode().unwrap(), ChunkStorage::Uniform(BlockId(3)));

    let chunk = paletted();
    let wire = chunk.encode_compressed().unwrap();
    let payload = ChunkPayload::Encoded(EncodedChunk::try_from(wire.clone()).unwrap());
    let blob = ChunkBlob::from_payload(&payload).unwrap();
    assert_eq!(blob.codec(), ChunkCodec::Zstd);
    assert_eq!(blob.bytes(), wire.as_slice());
    assert_eq!(blob.format(), CHUNK_FORMAT_VERSION);
    assert_eq!(blob.decode().unwrap(), chunk);

    // Read back from a row.
    let read = ChunkBlob::from_db(
        CHUNK_FORMAT_VERSION.into(),
        ChunkCodec::Zstd.to_db(),
        None,
        wire,
    )
    .unwrap();
    assert_eq!(read, blob);
}

#[test]
fn a_payload_the_chunk_table_would_refuse_is_no_blob() {
    // The wire accepts an empty `EncodedChunk`; the `chunk` table does not.
    let empty = ChunkPayload::Encoded(EncodedChunk::try_from(Vec::new()).unwrap());
    assert_eq!(ChunkBlob::from_payload(&empty), None);
}

#[test]
fn a_row_this_build_cannot_read_is_corrupt() {
    let format = i64::from(CHUNK_FORMAT_VERSION);
    let raw = ChunkCodec::Raw.to_db();
    let bytes = || ChunkStorage::Uniform(BlockId(1)).encode();
    let refused = [
        ChunkBlob::from_db(format + 1, raw, None, bytes()),
        ChunkBlob::from_db(format, 2, Some(1), bytes()),
        ChunkBlob::from_db(format, 7, None, bytes()),
        ChunkBlob::from_db(format, raw, Some(1), bytes()),
        ChunkBlob::from_db(format, raw, None, Vec::new()),
        ChunkBlob::from_db(format, raw, None, vec![1; MAX_ENCODED_CHUNK_LEN + 1]),
        ChunkBlob::from_db(
            format,
            ChunkCodec::Zstd.to_db(),
            None,
            vec![1; MAX_COMPRESSED_CHUNK_LEN + 1],
        ),
    ];
    for result in refused {
        assert!(
            matches!(result, Err(DbError::Corrupt { table: "chunk", .. })),
            "{result:?}"
        );
    }
    // Readable row, undecodable bytes: refused when decoded.
    for codec in [ChunkCodec::Raw, ChunkCodec::Zstd] {
        let blob = ChunkBlob::from_db(format, codec.to_db(), None, vec![0xFF; 64]).unwrap();
        assert!(matches!(blob.decode(), Err(DbError::Corrupt { .. })));
    }
}

#[test]
fn the_schema_refuses_rows_the_code_would_never_write() {
    let temp = TempDir::new("chunk-schema");
    block_on(async {
        let db = open(&temp).await;
        let chunk = "INSERT INTO chunk (key, format, codec, dict_id, revision, data) \
                     VALUES (?1, ?2, ?3, ?4, ?5, zeroblob(?6))";
        let key = ChunkKey::main(ChunkPos::new(-3, 1, 4)).unwrap().get();
        let oversized = i64::try_from(MAX_COMPRESSED_CHUNK_LEN + 1).unwrap();
        // A dictionary id is set exactly for the dictionary codec.
        assert!(
            execute(&db, chunk, ints(&[key, 1, 1, 0, 9, 430]))
                .await
                .is_err(),
            "dictionary id without the dictionary codec"
        );
        assert_eq!(
            execute(&db, chunk, ints(&[key + 2, 1, 2, 1, 9, 430]))
                .await
                .unwrap(),
            1,
            "the dictionary codec with its dictionary id"
        );
        for (values, why) in [
            // Otherwise valid rows (codec 2 with its dictionary id): only the format is wrong.
            (&[key + 3, 256, 2, 1, 9, 430][..], "format past u8"),
            (&[key + 3, -1, 2, 1, 9, 430], "negative format"),
        ] {
            assert!(execute(&db, chunk, ints(values)).await.is_err(), "{why}");
        }
        // Reading `dict_id` as NULL needs a NULL bind: the valid row goes through its own SQL.
        let valid = "INSERT INTO chunk (key, format, codec, revision, data) \
                     VALUES (?1, 1, ?2, ?3, zeroblob(?4))";
        assert_eq!(
            execute(&db, valid, ints(&[key, 1, 9, 430])).await.unwrap(),
            1
        );
        for (values, why) in [
            (&[-1, 1, 9, 430][..], "negative key"),
            (&[key + 1, 3, 9, 430], "unknown codec"),
            (
                &[key + 1, 2, 9, 430],
                "dictionary codec without a dictionary",
            ),
            (&[key + 1, 1, 1 << 32, 430], "revision past u32"),
            (&[key + 1, 1, 9, 0], "empty data"),
            (
                &[key + 1, 1, 9, oversized],
                "data past MAX_COMPRESSED_CHUNK_LEN",
            ),
            (&[key, 1, 9, 430], "duplicate key"),
        ] {
            assert!(execute(&db, valid, ints(values)).await.is_err(), "{why}");
        }

        let edit = "INSERT INTO chunk_edits (chunk, seq, revision, local, block) \
                    VALUES (?1, ?2, ?3, ?4, ?5)";
        assert_eq!(
            execute(&db, edit, ints(&[key, 1, 10, 32_767, 0]))
                .await
                .unwrap(),
            1
        );
        for (values, why) in [
            (&[key, 1, 11, 0, 1][..], "duplicate (chunk, seq)"),
            (&[key, 0, 11, 0, 1], "seq 0"),
            (&[key, 2, 11, 32_768, 1], "local past the chunk"),
            (&[key, 2, 11, -1, 1], "negative local"),
            (&[key, 2, 11, 0, 65_536], "block past u16"),
            (&[key, 2, 11, 0, -1], "negative block"),
            (&[key, 2, 1 << 32, 0, 1], "revision past u32"),
            (&[key, 2, -1, 0, 1], "negative revision"),
            (&[-1, 2, 11, 0, 1], "negative chunk key"),
        ] {
            assert!(execute(&db, edit, ints(values)).await.is_err(), "{why}");
        }

        // A second layer has its codec and bytes together, bounded like the data;
        // a journal row's second part is a block id.
        let layer = "UPDATE chunk SET parts_codec = ?2, parts = zeroblob(?3) WHERE key = ?1";
        assert_eq!(execute(&db, layer, ints(&[key, 1, 40])).await.unwrap(), 1);
        for (values, why) in [
            (&[key, 2, 40][..], "dictionary codec for a layer"),
            (&[key, 1, 0], "empty layer"),
            (&[key, 1, oversized], "layer past MAX_COMPRESSED_CHUNK_LEN"),
        ] {
            assert!(execute(&db, layer, ints(values)).await.is_err(), "{why}");
        }
        let codec_alone = "UPDATE chunk SET parts_codec = ?2, parts = NULL WHERE key = ?1";
        assert!(
            execute(&db, codec_alone, ints(&[key, 1])).await.is_err(),
            "a layer's codec without its bytes"
        );
        let second = "UPDATE chunk_edits SET second = ?2 WHERE chunk = ?1";
        assert_eq!(execute(&db, second, ints(&[key, 65_535])).await.unwrap(), 1);
        for (values, why) in [
            (&[key, 65_536][..], "second part past u16"),
            (&[key, -1], "negative second part"),
        ] {
            assert!(execute(&db, second, ints(values)).await.is_err(), "{why}");
        }

        // ADR 0047: a fluid layer and a journal row's fluid, bounded the same.
        let layer = "UPDATE chunk SET fluids_codec = ?2, fluids = zeroblob(?3) WHERE key = ?1";
        assert_eq!(execute(&db, layer, ints(&[key, 0, 3])).await.unwrap(), 1);
        for (values, why) in [
            (&[key, 2, 40][..], "dictionary codec for a layer"),
            (&[key, 1, 0], "empty layer"),
            (&[key, 1, oversized], "layer past MAX_COMPRESSED_CHUNK_LEN"),
        ] {
            assert!(execute(&db, layer, ints(values)).await.is_err(), "{why}");
        }
        let codec_alone = "UPDATE chunk SET fluids_codec = ?2, fluids = NULL WHERE key = ?1";
        assert!(
            execute(&db, codec_alone, ints(&[key, 1])).await.is_err(),
            "a layer's codec without its bytes"
        );
        let fluid = "UPDATE chunk_edits SET fluid = ?2 WHERE chunk = ?1";
        assert_eq!(execute(&db, fluid, ints(&[key, 65_535])).await.unwrap(), 1);
        for (values, why) in [
            (&[key, 65_536][..], "fluid past u16"),
            (&[key, -1], "negative fluid"),
        ] {
            assert!(execute(&db, fluid, ints(values)).await.is_err(), "{why}");
        }
        db.close().await.unwrap();
    });
}
