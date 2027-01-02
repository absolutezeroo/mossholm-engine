//! What tells the realms' rows apart: the keys of their chunks, columns and containers, and the tables of
//! `20270102120000_realms`.

use game_voxel::{BlockPos, ChunkPos, LocalPos, WORLD_HALF_EXTENT, WORLD_MAX_Y, WORLD_MIN_Y};
use proptest::prelude::*;

use super::RealmId;
use crate::item::{cell_from_id, cell_id, owner_from_db};
use crate::test_support::Value::{Blob, Int, Text};
use crate::test_support::{
    TempDir, Value, block_on, commit, execute, ints, key, open, uniform_checkpoint,
};
use crate::{ChunkKey, ColumnKey, CreatureIndex, DbError, ItemOwner, Outcome, Request, TickBatch};

const H: i32 = WORLD_HALF_EXTENT / 32;
const Y_MIN: i32 = WORLD_MIN_Y / 32;
const Y_MAX: i32 = WORLD_MAX_Y / 32;

fn realm(number: u32) -> RealmId {
    RealmId::new(number).unwrap()
}

/// Any realm, the main one, the first and the last often.
fn realms() -> impl Strategy<Value = RealmId> {
    prop_oneof![Just(0), Just(1), Just(RealmId::MOST), 0..=RealmId::MOST].prop_map(realm)
}

/// Any chunk of the world, its edges often.
fn chunks() -> impl Strategy<Value = ChunkPos> {
    let side = || prop_oneof![Just(-H), Just(H - 1), -H..H];
    (side(), Y_MIN..Y_MAX, side()).prop_map(|(x, y, z)| ChunkPos::new(x, y, z))
}

fn cells() -> impl Strategy<Value = BlockPos> {
    (chunks(), 0..32_768_u16)
        .prop_map(|(chunk, local)| chunk.block(LocalPos::from_index(local).unwrap()))
}

proptest! {
    /// A key says its realm and its chunk, so no two of them share one; and a row of the main realm alone is
    /// read back.
    #[test]
    fn a_chunk_of_any_realm_has_a_key_that_round_trips(realm in realms(), pos in chunks()) {
        let key = ChunkKey::of(realm, pos).unwrap();
        prop_assert!(key.get() >= 0);
        prop_assert_eq!((key.realm(), key.pos()), (realm, pos));
        prop_assert_eq!(ChunkKey::from_raw(key.get()), Some(key));
        prop_assert_eq!(ChunkKey::from_db("chunk", key.get()).is_ok(), realm.is_main());
    }

    /// As [`a_chunk_of_any_realm_has_a_key_that_round_trips`]; and it is the key that its chunks give.
    #[test]
    fn a_column_of_any_realm_has_a_key_that_round_trips(realm in realms(), pos in chunks()) {
        let column = ColumnKey::of(realm, pos.x, pos.z).unwrap();
        prop_assert!(column.get() >= 0);
        prop_assert_eq!((column.realm(), column.x(), column.z()), (realm, pos.x, pos.z));
        prop_assert_eq!(ColumnKey::from_raw(column.get()), Some(column));
        prop_assert_eq!(ColumnKey::from_db("column_surface", column.get()).is_ok(), realm.is_main());
        prop_assert_eq!(ColumnKey::of_chunk(ChunkKey::of(realm, pos).unwrap()), column);
    }

    #[test]
    fn a_container_of_any_realm_has_an_id_that_round_trips(realm in realms(), cell in cells()) {
        let id = cell_id(realm, cell);
        prop_assert!(id >= 1, "the schema's least owner");
        prop_assert_eq!(cell_from_id(id), Some((realm, cell)));
    }

    /// No damaged value is taken for a key: most of `i64` is none, so values near those of each layout.
    #[test]
    fn a_raw_value_is_a_key_only_if_it_is_exactly_one(raw in any::<i64>(), kept in 1..64_u32) {
        for raw in [raw, raw >> kept, (raw >> kept) | 1 << 62] {
            if let Some(key) = ChunkKey::from_raw(raw) {
                prop_assert_eq!(key.get(), raw);
                prop_assert_eq!(ChunkKey::of(key.realm(), key.pos()), Some(key));
            }
            if let Some(key) = ColumnKey::from_raw(raw) {
                prop_assert_eq!(key.get(), raw);
                prop_assert_eq!(ColumnKey::of(key.realm(), key.x(), key.z()), Some(key));
            }
        }
    }
}

/// The values that the worlds made before realms hold: written down, never computed, since a change of them
/// would lose every chunk and every chest there is.
#[test]
fn the_main_realm_keeps_the_keys_it_had() {
    for (pos, chunk, column) in [
        (
            ChunkPos::new(1, 0, -1),
            4_611_692_615_496_105_984,
            2_199_026_401_279,
        ),
        (
            ChunkPos::new(0, 0, 0),
            4_611_688_217_451_692_032,
            2_199_024_304_128,
        ),
        (
            ChunkPos::new(-H, Y_MIN, -H),
            4_607_184_615_676_837_872,
            2_196_876_819_456,
        ),
        (
            ChunkPos::new(H - 1, Y_MAX - 1, H - 1),
            4_616_187_421_177_937_935,
            2_201_169_691_647,
        ),
    ] {
        assert_eq!(ChunkKey::main(pos).unwrap().get(), chunk, "{pos:?}");
        assert_eq!(
            ColumnKey::main(pos.x, pos.z).unwrap().get(),
            column,
            "{pos:?}"
        );
    }
    for (cell, id) in [
        (BlockPos::new(-32_768, -512, -32_768), 1),
        (BlockPos::new(0, 0, 0), 2_200_097_521_665),
        (BlockPos::new(32_767, 511, 32_767), 1 << 42),
    ] {
        assert_eq!(cell_id(RealmId::MAIN, cell), id, "{cell:?}");
    }
}

/// Of a realm that is not the main one, the chunks, the columns and the containers are one range each, that no
/// other realm's are in: what ends a realm deletes ranges.
#[test]
fn the_rows_of_a_realm_are_one_range() {
    let first = ChunkPos::new(-H, Y_MIN, -H);
    let last = ChunkPos::new(H - 1, Y_MAX - 1, H - 1);
    let chunk = |number, pos| ChunkKey::of(realm(number), pos).unwrap().get();
    let column = |number, pos: ChunkPos| ColumnKey::of(realm(number), pos.x, pos.z).unwrap().get();
    let cell = |number, pos: ChunkPos, local| {
        cell_id(
            realm(number),
            pos.block(LocalPos::from_index(local).unwrap()),
        )
    };
    for number in [1, 2, 77, RealmId::MOST - 1] {
        assert_eq!(chunk(number, last) + 1, chunk(number + 1, first));
        assert_eq!(chunk(number, last) - chunk(number, first), (1 << 27) - 1);
        assert_eq!(column(number, last) + 1, column(number + 1, first));
        assert_eq!(cell(number, last, 32_767) + 1, cell(number + 1, first, 0));
    }
    assert!(
        chunk(RealmId::MOST, last) < chunk(0, first),
        "under the main realm's"
    );
    assert!(column(1, first) > column(0, last), "over the main realm's");
    assert_eq!(cell(0, last, 32_767) + 1, cell(1, first, 0));
}

/// The rows of a column of chunks stay together, bottom first, and those of columns along `z`: what a sky's and
/// a surface's read rests on.
#[test]
fn the_keys_of_a_column_follow_one_another_in_every_realm() {
    for number in [0, 1, RealmId::MOST] {
        let chunk = |y| ChunkKey::of(realm(number), ChunkPos::new(-5, y, 7)).unwrap();
        assert_eq!(chunk(1).get(), chunk(0).get() + 1);
        assert_eq!(chunk(0).get(), chunk(-1).get() + 1);
        let column = |z| ColumnKey::of(realm(number), -5, z).unwrap().get();
        assert_eq!(column(0), column(-1) + 1);
        let (from, to) = crate::chunk::column_from(chunk(-3));
        assert_eq!((from, to), (chunk(-3).get(), chunk(Y_MAX - 1).get()));
    }
}

#[test]
fn a_realm_past_the_last_has_no_number_nor_a_key() {
    assert_eq!(RealmId::new(RealmId::MOST + 1), None);
    let first = ChunkPos::new(-H, Y_MIN, -H);
    let last = ChunkKey::of(realm(RealmId::MOST), first).unwrap().get();
    assert_eq!(ChunkKey::from_raw(last + (1 << 27)), None);
    assert_eq!(
        ChunkKey::from_raw(0),
        None,
        "the number 0 is the main realm's"
    );
    assert_eq!(cell_from_id(0), None);
    assert_eq!(cell_from_id(i64::MAX), None);
    assert_eq!(cell_from_id(i64::MIN), None);
}

/// The stacks at one place in two realms have two owners, each read back as itself.
#[test]
fn the_owner_of_a_stack_says_its_realm() {
    let (chunk, cell) = (ChunkPos::new(1, 0, -1), BlockPos::new(40, 5, -3));
    let numbers = [0, 1, RealmId::MOST].map(realm);
    let owners: Vec<ItemOwner> = (numbers.into_iter())
        .flat_map(|realm| {
            [
                ItemOwner::Block(realm, cell),
                ItemOwner::Lying(realm, chunk),
            ]
        })
        .collect();
    for (i, owner) in owners.iter().enumerate() {
        let (kind, id) = owner.columns();
        assert_eq!(owner_from_db(kind, id).unwrap(), *owner);
        assert!(
            owners[..i]
                .iter()
                .all(|other| other.columns() != (kind, id))
        );
    }
}

/// What is read when a world opens: a row whose damaged key names another realm is left out, or refused, as one
/// that is no key. Taken for the main realm's chunk at the same place, what blocks owe would be given again at
/// every start.
#[test]
fn no_row_of_another_realm_is_read_for_one_of_the_main() {
    let temp = TempDir::new("realm-rows");
    block_on(async {
        let db = open(&temp).await;
        let batch = TickBatch {
            checkpoints: vec![uniform_checkpoint(key(1), 1, 1)],
            ..TickBatch::default()
        };
        commit(&db, batch).await;
        let other = ChunkKey::of(realm(1), key(1).pos()).unwrap().get();
        for sql in [
            "INSERT INTO chunk (key, format, codec, dict_id, revision, data, parts_codec, parts) \
             SELECT ?1, format, codec, dict_id, revision, data, parts_codec, parts FROM chunk",
            "INSERT INTO owed (chunk, place, local, type_name, quantity, data) \
             VALUES (?1, 0, 2, 'ns:stone', 70, NULL)",
            "INSERT INTO item (item_id, type_name, quantity, owner_kind, owner_id, slot) \
             VALUES (3, 'ns:stone', 2, 3, ?1, 6)",
            "INSERT INTO creature (creature_id, chunk, kind, x, y, z, yaw, born, saved) \
             VALUES (7, ?1, 'ns:walker', 0, 0, 0, 0, 20, 40)",
        ] {
            execute(&db, sql, ints(&[other])).await.unwrap();
        }
        let page = db.chunk_keys(None, 10).await.unwrap();
        assert_eq!((page.keys, page.invalid), (vec![key(1)], vec![other]));
        let owed = db.handle(Request::Owed).await.unwrap();
        assert_eq!(owed, Outcome::Owed(Vec::new()));
        let lying = db.handle(Request::LyingChunks).await.unwrap();
        assert_eq!(lying, Outcome::LyingChunks(Vec::new()));
        let index = CreatureIndex {
            last: 7,
            ..CreatureIndex::default()
        };
        let creatures = db.handle(Request::Creatures).await.unwrap();
        assert_eq!(creatures, Outcome::Creatures(index));

        // The land is refused whole, as for any other key that is none.
        let column = ColumnKey::of(realm(1), 1, -1).unwrap().get();
        for (add, take) in [
            (
                "INSERT INTO creature_land (spawn, piece) VALUES ('ns:walkers', ?1)",
                "DELETE FROM creature_land",
            ),
            (
                "INSERT INTO creature_lack (spawn, region, lack, gone, since) \
                 VALUES ('ns:walkers', ?1, 2500, 4, 35)",
                "DELETE FROM creature_lack",
            ),
        ] {
            execute(&db, add, ints(&[column])).await.unwrap();
            let read = db.handle(Request::Creatures).await;
            assert!(matches!(read, Err(DbError::Corrupt { .. })), "{read:?}");
            execute(&db, take, Vec::new()).await.unwrap();
        }
        db.close().await.unwrap();
    });
}

const LAND: &str = "INSERT INTO realm_land (id, hash, format, data) VALUES (?1, ?2, ?3, ?4)";
/// One byte past what a realm's key may hold.
const LONG_KEY: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const REALM: &str = "INSERT INTO realm (name, key, seed, land, generator, state, made) \
     VALUES (?1, ?2, -5, ?3, 3, ?4, ?5)";
const STATE: &str = "INSERT INTO player_state \
     (player, session, x, y, z, yaw, flying, login_ms, saved_ms, realm) \
     VALUES (1, 1, 0, 0, 0, 0, 0, 0, 0, ?1)";
const WAY: &str = "INSERT INTO player_way (player, depth, realm, x, y, z, yaw) \
     VALUES (?1, ?2, ?3, 0, 0, 0, 0)";

#[test]
fn the_schema_refuses_realms_the_code_would_never_write() {
    let temp = TempDir::new("realm-schema");
    block_on(async {
        let db = open(&temp).await;
        let player = "INSERT INTO player (id, created_ms) VALUES (1, 0)";
        execute(&db, player, Vec::new()).await.unwrap();
        let land =
            |id, hash, format, bytes| vec![Int(id), Blob(hash), Int(format), Blob(vec![0; bytes])];
        let hash = |of| vec![of; 32];
        execute(&db, LAND, land(1, hash(1), 1, 1)).await.unwrap();
        // The same bytes mean something else in another format.
        execute(&db, LAND, land(2, hash(1), 2, 1)).await.unwrap();
        for (values, why) in [
            (land(3, hash(1), 1, 1), "the same land twice"),
            (land(3, vec![2; 31], 1, 1), "a short hash"),
            (land(3, vec![2; 33], 1, 1), "a long hash"),
            (land(3, hash(2), 1, 0), "a land of nothing"),
            (land(3, hash(2), 0, 1), "no format"),
        ] {
            assert!(execute(&db, LAND, values).await.is_err(), "land: {why}");
        }

        let made = |name, key, land, state, at| -> Vec<Value> {
            vec![Text(name), Text(key), Int(land), Int(state), Int(at)]
        };
        execute(&db, REALM, made("ns:deep", "player/1", 1, 0, 0))
            .await
            .unwrap();
        for (values, why) in [
            (
                made("ns:deep", "player/1", 1, 0, 0),
                "a living one of that key",
            ),
            (made("Deep", "", 1, 0, 0), "a name of no pack"),
            (made("ns:deep", "", 9, 0, 0), "a land that is not there"),
            (made("ns:deep", LONG_KEY, 1, 0, 0), "a key too long"),
            (made("ns:deep", "", 1, 2, 0), "an unknown state"),
            (made("ns:deep", "", 1, 0, -1), "a clock under 0"),
        ] {
            assert!(execute(&db, REALM, values).await.is_err(), "realm: {why}");
        }
        let past = "INSERT INTO realm (id, name, key, seed, land, generator, state, made) \
             VALUES (?1, 'ns:past', '', 0, 1, 0, 0, 0)";
        for id in [0, i64::from(RealmId::MOST) + 1] {
            assert!(execute(&db, past, ints(&[id])).await.is_err(), "realm {id}");
        }
        for id in [-1, i64::from(RealmId::MOST) + 1] {
            let put = execute(&db, STATE, ints(&[id])).await;
            assert!(put.is_err(), "a player in realm {id}");
        }
        execute(&db, STATE, ints(&[i64::from(RealmId::MOST)]))
            .await
            .unwrap();

        // One that is ending leaves its key to the next; a number is never given again.
        execute(&db, "UPDATE realm SET state = 1", Vec::new())
            .await
            .unwrap();
        execute(&db, REALM, made("ns:deep", "player/1", 1, 0, 0))
            .await
            .unwrap();
        execute(&db, "DELETE FROM realm", Vec::new()).await.unwrap();
        execute(&db, REALM, made("ns:deep", "player/1", 1, 0, 0))
            .await
            .unwrap();
        let ids: Vec<i64> = sqlx::query_scalar("SELECT id FROM realm")
            .fetch_all(db.writer())
            .await
            .unwrap();
        let [id] = ids[..] else { panic!("{ids:?}") };
        assert!(id > 2, "{id} was given before");

        execute(&db, WAY, vec![Int(1), Int(7), Int(0)])
            .await
            .unwrap();
        for (values, why) in [
            (vec![Int(1), Int(7), Int(0)], "two at one depth"),
            (vec![Int(1), Int(8), Int(0)], "one too deep"),
            (vec![Int(2), Int(0), Int(0)], "no such player"),
            (
                vec![Int(1), Int(0), Int(i64::from(RealmId::MOST) + 1)],
                "a realm past the last",
            ),
        ] {
            assert!(execute(&db, WAY, values).await.is_err(), "way: {why}");
        }
        db.close().await.unwrap();
    });
}

/// An older build would put who was in a realm at the same place of the main one, and take its chunks for
/// damaged ones: a world that made a realm does not go down, even once that realm is gone.
#[test]
fn the_realms_migration_never_goes_down_once_a_realm_was_made() {
    const BEFORE: i64 = 20_270_101_120_000;
    let temp = TempDir::new("realms-down");
    block_on(async {
        let db = open(&temp).await;
        let migrator = &crate::database::MIGRATOR;
        migrator.undo(db.writer(), BEFORE).await.unwrap();
        migrator.run(db.writer()).await.unwrap();

        // A player somewhere else is enough, whatever became of the realm's row.
        let player = "INSERT INTO player (id, created_ms) VALUES (1, 0)";
        execute(&db, player, Vec::new()).await.unwrap();
        execute(&db, STATE, ints(&[1])).await.unwrap();
        assert!(migrator.undo(db.writer(), BEFORE).await.is_err());
        execute(&db, "UPDATE player_state SET realm = 0", Vec::new())
            .await
            .unwrap();
        migrator.undo(db.writer(), BEFORE).await.unwrap();
        migrator.run(db.writer()).await.unwrap();

        let land = vec![Int(1), Blob(vec![1; 32]), Int(1), Blob(vec![0])];
        execute(&db, LAND, land).await.unwrap();
        let made = vec![Text("ns:deep"), Text(""), Int(1), Int(0), Int(0)];
        execute(&db, REALM, made).await.unwrap();
        assert!(migrator.undo(db.writer(), BEFORE).await.is_err());
        execute(&db, "DELETE FROM realm", Vec::new()).await.unwrap();
        assert!(migrator.undo(db.writer(), BEFORE).await.is_err());
        db.close().await.unwrap();
    });
}
