//! Worlds of every older schema: each opens with all it held, whole and killed at each
//! commit of its opening; the committed migrations never change.
//!
//! No world made by an old build is kept: [`old_world`] applies the committed migrations up to a
//! version and writes the rows the program of that time wrote (a chunk's frame without a checksum,
//! journal rows numbered over the whole world). What proves it is the old schema is
//! [`MIGRATIONS`]: the checksum of each migration, frozen here.

use std::num::{NonZeroU8, NonZeroU16, NonZeroU32};
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

use game_voxel::{ChunkRevision, LocalPos, SubBlockPos, Top, chunk::ColumnMask};
use sqlx::Connection as _;
use sqlx::sqlite::SqliteConnection;

use super::*;
use crate::kill_harness::{ChildEnd, child_parameters, park, run_and_kill};
use crate::test_support::{TempDir, block_on, edit, key, row, uniform_checkpoint};
use game_protocol::{ItemId, PlayerId};

use crate::{
    ColumnKey, CreatureIndex, CreatureKey, CreatureRecord, FluidRecord, IdentityKey, LandGiven,
    LandLack, LyingPlace, OwedChunk, OwedGive, OwedWhat, PlayerLookup, PlayerSession,
    PlayerSnapshot, RealmId, SkyRow, StoredAside, StoredCapability, StoredCellData, StoredCooldown,
    StoredCreatures, StoredFluids, StoredGauge, StoredGrants, StoredLying, StoredMode,
    StoredPlayer, StoredStack, StoredStatus, StoredTimed, StoredTrait, StoredTrust, StoredWork,
    SurfaceEntry, TickBatch, TimedRecord, WayPlace, WorkRecord, WorldDb, WorldProbe,
    latest_schema_version,
};

const WORLD: i64 = 20_261_210_120_000;
const CHUNKS: i64 = 20_261_210_180_000;
const PLAYERS: i64 = 20_261_211_120_000;
const PERMISSIONS: i64 = 20_261_213_120_000;
const CHUNK_SKY: i64 = 20_261_220_120_000;
const COLUMN_SURFACE: i64 = 20_261_221_120_000;
const TIMED_CELLS: i64 = 20_261_223_120_000;
const ITEMS: i64 = 20_261_225_120_000;
const ITEM_WEAR: i64 = 20_261_225_180_000;
const MOD_DATA: i64 = 20_261_226_120_000;
const PLAYER_GAUGES: i64 = 20_261_226_180_000;
const PLAYER_STATUSES: i64 = 20_261_226_200_000;
const CONTAINER_ITEMS: i64 = 20_261_226_210_000;
const ITEM_DATA: i64 = 20_261_227_120_000;
const LYING_STACKS: i64 = 20_261_227_180_000;
const CELL_DATA: i64 = 20_261_227_210_000;
const BLOCK_WORK: i64 = 20_261_227_230_000;
const OWED: i64 = 20_261_227_233_000;
const PLAYER_COOLDOWNS: i64 = 20_261_227_234_000;
const BLOCK_FLUID: i64 = 20_261_228_120_000;
const CREATURES: i64 = 20_261_228_150_000;
const PLAYER_MODES: i64 = 20_261_228_170_000;
const CREATURE_TRUST: i64 = 20_261_228_190_000;
const CREATURE_AGES: i64 = 20_261_228_210_000;
const CREATURE_HOME: i64 = 20_261_229_120_000;
const CREATURE_DATA: i64 = 20_261_230_120_000;
const CREATURE_STATUSES: i64 = 20_261_231_120_000;
const CREATURE_TRAITS: i64 = 20_261_231_180_000;
const CREATURE_LACK: i64 = 20_261_231_210_000;
const LYING_GATHERED: i64 = 20_270_101_120_000;
const REALMS: i64 = 20_270_102_120_000;
const REALM_META: i64 = 20_270_102_190_000;
const REALM_ENDS: i64 = 20_270_103_120_000;

/// Each committed migration and the SHA-384 of its text, which every world it was applied to
/// stores: a single changed byte, and none of them opens again. A new migration adds its line; a
/// line here never changes.
const MIGRATIONS: [(i64, &str); 37] = [
    (
        WORLD,
        "23f3dd868abb19409869a2f5e1096522074e901841971745c0de1bf22a90d308aa29adec39e594817618a89364578b61",
    ),
    (
        CHUNKS,
        "b1f03d1826052e717a601e7f09f9fd9c3972356ce84513ecbb537157b6ff1b28fae91b87ce1029af4d5506b80fd4e8bc",
    ),
    (
        PLAYERS,
        "16d4065db415c0197495a12e4242547fa10762510ead72d29de9d63e07f9e70c656c37be12b868dfa777ca2c5403fc8a",
    ),
    (
        PERMISSIONS,
        "08b20462148000d21175019bcaf45ead7b166267469a1fd405c4cc1711e7d8551edfdcc6327302149649811a76a63857",
    ),
    (
        20_261_213_180_000,
        "bc7d57058939b59a56979c8f8c6fc997bc244803dc1ab0560b31338e0c914456eb5a222f3da878306c0440cdd5ae8b7d",
    ),
    (
        20_261_213_200_000,
        "3f400aec3e953fa987653dd5276ca43b9b8571b079ed6e1488f9e3baf3b9e84532b87c555f8bb9f842e8f867fb7151eb",
    ),
    (
        20_261_218_120_000,
        "37aafbcbbed6c92273eca68351a6c93a8ed1fbb39cea76bf5b57af2d1e862b5b6b096af3f51631f514e12a6a27180de6",
    ),
    (
        CHUNK_SKY,
        "493820a0039374e07fa038b1f66ea6fa2d6b76862ebc3874467b7d6424c500172b55d060add2d0d112c05c9ab8e824b7",
    ),
    (
        COLUMN_SURFACE,
        "cab33f7b1f2c6fe176f34caac455fa52d843e149e66b190659bae80d5371d60e699632479e74abe12363741aac4a9b11",
    ),
    (
        20_261_222_120_000,
        "1868e710c5d5d6f5ec22ce04d65cd65263c9465d63e81d9311643d7ae74e1f99cc3ac52e266101d6036ea0a8fcf2fd16",
    ),
    (
        TIMED_CELLS,
        "58c5272771a528f95af251e2a24be20e0b011669bb446ddecc90453949d04620009c9bbeabe769dc2f53276e6f5d0d14",
    ),
    (
        ITEMS,
        "0fa06bfd83ba306469e0e46b09d3502f3d33a818a3dd3dbe09b010b432eb0db4d60261bbc44e62d210499bd4542c3503",
    ),
    (
        ITEM_WEAR,
        "471bbce83a310a8cd02abdd34c7794d09ae0398b5a47a954450e9ba9233ddb2fbb1a1165afe8972dc702bc88307a7f79",
    ),
    (
        MOD_DATA,
        "978b3ad5e9f70701474e2b5b3394b713ffe4a3d85f70598f38e7f68fbfa4acb0e8650a64c355094c28bba45ba8b97a83",
    ),
    (
        PLAYER_GAUGES,
        "e78ff80b022678679f007e35dceddd6f3fbaf5ddb1686eefc6b0b026ff0b956fc58ab2971651f5029265c7c8df7b610b",
    ),
    (
        PLAYER_STATUSES,
        "efb914000ad529c2148f565dd5e04be7f14c01b42ed4c26ae4c0862ae40fc99c2fb6385a2eb3506a675b80366ecace5f",
    ),
    (
        CONTAINER_ITEMS,
        "c319906d7ba4c114c7a505768c97079253b8b51b715034e9e6d1c5f5735313428d6d3597956a8ae5777c688eb2668931",
    ),
    (
        ITEM_DATA,
        "f76d6ba2fa39ca899869e8d14bf19af79dccc145dfbf959c3b9b03008f2c8dede5803bc9da51de97b5793ab5561656de",
    ),
    (
        LYING_STACKS,
        "cdec73c53080b6dc4e9480c63f14454b8e5513fcfa57a9d277d8199820021a58ede94755d68be534c6cfaf4c19b96db7",
    ),
    (
        CELL_DATA,
        "ccfc2564df7404f4384a0dc436078c564cfaceb64de0efec4d59f9f9501b8adfd978d7204cbe65eb928c625e14257caf",
    ),
    (
        BLOCK_WORK,
        "cc9530e507bbfc2e9fd2db48bf9dc02627d3ab2093f792fe893d481ec79fa359f28e08066854015c984d309729a74c3f",
    ),
    (
        OWED,
        "b553a361122cc0d8c6b4b7ee103d760816e8b5fbe9117936df80528e9e9da739f099632287560a2e6a842de02e580a42",
    ),
    (
        PLAYER_COOLDOWNS,
        "5f4bcbb887184e0295b22ca270032f707c31168ab8f1c45c79d25a1e61154f234275e1d844e7f3b04884c8636bea7927",
    ),
    (
        BLOCK_FLUID,
        "682c4095194825e40f6d9412524ec6bf5f876afd5121efc0cdf9ad1cd0c6d809ca5573b0ad1330e9e70547256d5fda78",
    ),
    (
        CREATURES,
        "dd31657cf22be7ffe07d5b657e5d6a3d8196f3802440f618a0957a17a40137e2fae07f03cddc04cb754e9f572c3f1394",
    ),
    (
        PLAYER_MODES,
        "475e7f4ea41906aecfd5e484fce03061ce74fa2f4de360b8d02d7a077d8dfb159f2a3060e8922b6d3b72df8046fcda34",
    ),
    (
        CREATURE_TRUST,
        "0d186c159d519c101bbdac3b2827ae008211e25ceb4928d13ef68125a3ac3f075248ef86505d7c47ae010e4b4ec53e99",
    ),
    (
        CREATURE_AGES,
        "4a54b1f44ef25afc080e12e1d38c2629de68607519cc007b7e17ca51e752f6570de7799da13321bc44ce7fb51000bd29",
    ),
    (
        CREATURE_HOME,
        "88883d7c140e07ad8396318dc31f725b45c97dab07766e54c0f9789a4d7f202b19954f4db3af486d1edcb209921e240b",
    ),
    (
        CREATURE_DATA,
        "7b88e5d76e0e31011af1d2217de8087c2ae34c7cc91733eb4ca3346651fae10a05a20d6e9a52c7093f819232faf52097",
    ),
    (
        CREATURE_STATUSES,
        "77013d873036b2c892e9ceab6576eb51bfe7248498452f99146932883372e209c62b36919c677a5f82d4c7490de209ce",
    ),
    (
        CREATURE_TRAITS,
        "24a528efe37cd184f7a26cc2783eb21f340b6ddbce89b014a14e4695b97f7be337ff5b03b2e76f792891d5b7e8bad1ba",
    ),
    (
        CREATURE_LACK,
        "caeb7ee1611731658a1437636f6b4f3940ba56e4819480ce61c00ed5a6eb8420e7444d6717f7d4622f282efbceb73276",
    ),
    (
        LYING_GATHERED,
        "3aa4d882c99b64070589c7e6d98c55e7903142d1c86c17c4defcea432dcb0c917536c7244e55cd492d2acd0927085dc8",
    ),
    (
        REALMS,
        "27ff381fec162178fe732cb498a809b5605b46407487434d6b89a8dbf7799bd0500eb3bda010e0b5fb9e2ae8d52de031",
    ),
    (
        REALM_META,
        "c28bde57dd14d0662c9c4220450b027ebac313b54faa1cf29a58c7b138f6478ef533327fce4eeeef1806ee03d750b658",
    ),
    (
        REALM_ENDS,
        "8d0d81bd64a1fccc0923d96461b7900fc2405a01c8202fd0668a64b3fe26d30bf3b4da86d87af31a7d5cd8737d6509d2",
    ),
];

/// What each migration's tables were first given, by the columns they had then: chunk `key(1)`
/// (blocks 1 below y 16, air above; two edits), one player with a role and a grant.
const ROWS: [(i64, &[&str]); 30] = [
    (
        WORLD,
        &[
            "INSERT INTO block_names (id, name) VALUES (0, 'core:air'), (1, 'mossholm_survival:stone')",
            "INSERT INTO world_meta (key, value) VALUES ('content_hash', 'h1')",
        ],
    ),
    (
        CHUNKS,
        &[
            "INSERT INTO chunk (key, format, codec, dict_id, revision, data) \
             VALUES (4611692615496105984, 1, 1, NULL, 3, \
             X'28B52FFD60080FA50000500101020000000100FF000200FC835FF0FF8323')",
            "INSERT INTO chunk_edits (chunk, seq, revision, local, block) \
             VALUES (4611692615496105984, 5, 4, 0, 0), (4611692615496105984, 9, 5, 1, 0)",
        ],
    ),
    (
        PLAYERS,
        &[
            "INSERT INTO player (id, created_ms) VALUES (1, 1000)",
            "INSERT INTO player_identity (provider, subject, player, created_ms) \
             VALUES ('dev_client', X'0000000000000007', 1, 1000)",
            "INSERT INTO player_state (player, session, x, y, z, yaw, flying, login_ms, saved_ms) \
             VALUES (1, 2, -4096, 8192, 12288, 300, 1, 1000, 2000)",
        ],
    ),
    (
        PERMISSIONS,
        &[
            "INSERT INTO player_role (player, role, granted_ms) VALUES (1, 'admin', 1000)",
            "INSERT INTO player_capability (player, capability, granted_ms, expires_ms) \
             VALUES (1, 'mossholm.fly', 1000, NULL)",
            "INSERT INTO permission_audit (at_ms, actor_kind, actor, target, action, subject) \
             VALUES (1000, 'console', NULL, 1, 'role_set', 'admin')",
        ],
    ),
    (
        CHUNK_SKY,
        &["INSERT INTO chunk_sky (key, columns, generated) VALUES \
           (4611692615496105984, CAST(X'01' || zeroblob(127) AS BLOB), zeroblob(128))"],
    ),
    (
        COLUMN_SURFACE,
        &["INSERT INTO column_surface (key, surface) VALUES (2199026401279, X'050028000100')"],
    ),
    (
        TIMED_CELLS,
        &[
            "INSERT INTO timed_cell (chunk, local, anchor, progress, speed, seed) \
             VALUES (4611692615496105984, 2, 10, 2048, 1024, -1)",
            "INSERT INTO timed_chunk (chunk, released) VALUES (4611692615496105984, 20)",
        ],
    ),
    (
        ITEMS,
        &[
            "UPDATE id_blocks SET next = 5 WHERE name = 'item'",
            "INSERT INTO item (item_id, type_name, quantity, owner_kind, owner_id, slot) \
             VALUES (4, 'mossholm_survival:stone', 7, 0, 1, 3)",
            "INSERT INTO item_events (at_ms, op, item_id, delta, quantity, owner_kind, \
             owner_id, slot, type_name) \
             VALUES (1000, 0, 4, 7, 7, 0, 1, 3, 'mossholm_survival:stone')",
        ],
    ),
    (
        MOD_DATA,
        &["INSERT INTO mod_data (pack, space, key, value) VALUES ('ns', 0, 'count', X'010101')"],
    ),
    (
        PLAYER_GAUGES,
        &["INSERT INTO player_gauge (player, gauge, value) VALUES (1, 'ns:life', 7500)"],
    ),
    (
        PLAYER_STATUSES,
        &[
            "INSERT INTO player_status (player, status, times, left_ticks) \
           VALUES (1, 'ns:slow', 2, 90), (1, 'ns:wet', 1, NULL)",
        ],
    ),
    (
        LYING_STACKS,
        &[
            "INSERT INTO item (item_id, type_name, quantity, owner_kind, owner_id, slot) \
             VALUES (3, 'mossholm_survival:stone', 2, 3, 4611692615496105984, 6)",
            "INSERT INTO lying (item_id, x, y, z, ticks_left) VALUES (3, 4096, 8192, 12288, 900)",
        ],
    ),
    (
        CELL_DATA,
        &["INSERT INTO cell_data (chunk, local, data) VALUES (4611692615496105984, 2, X'0A0B')"],
    ),
    (
        BLOCK_WORK,
        &[
            "INSERT INTO block_work (chunk, local, recipe, done, burning, burns, at) \
             VALUES (4611692615496105984, 2, 'ns:made', 1500, 30, 80, 40)",
        ],
    ),
    (
        OWED,
        &[
            "INSERT INTO owed (chunk, place, local, type_name, quantity, data) \
             VALUES (4611692615496105984, 0, 2, 'mossholm_survival:stone', 70, X'0A0B')",
        ],
    ),
    (
        PLAYER_COOLDOWNS,
        &[
            "INSERT INTO player_cooldown (player, name, left_ticks, lasts_ticks) \
             VALUES (1, 'ns:horn', 90, 600)",
        ],
    ),
    (
        BLOCK_FLUID,
        &["INSERT INTO block_fluid (chunk, local, fluid, amount) \
             VALUES (4611692615496105984, 2, 'ns:flows', 2500)"],
    ),
    (
        CREATURES,
        &[
            "INSERT INTO creature (creature_id, chunk, kind, x, y, z, yaw, born, saved) \
             VALUES (7, 4611692615496105984, 'ns:walker', 4096, -8192, 12288, 300, 20, 40)",
            "INSERT INTO creature_gauge (creature, gauge, value) VALUES (7, 'ns:hunger', 7500)",
            "INSERT INTO creature_land (spawn, piece) VALUES ('ns:walkers', 2199026401279)",
        ],
    ),
    (
        PLAYER_MODES,
        &[
            "INSERT INTO player_mode (player, mode, holds) VALUES (1, 'ns:builder', 'ns:free')",
            "INSERT INTO player_inventory (player, number, name) VALUES (1, 1, '')",
            "INSERT INTO item (item_id, type_name, quantity, owner_kind, owner_id, slot) \
             VALUES (2, 'mossholm_survival:stone', 9, 4, 257, 5)",
        ],
    ),
    (
        CREATURE_TRUST,
        &["INSERT INTO creature_trust (creature, player, value, seen) VALUES (7, 1, 30500, 35)"],
    ),
    (
        CREATURE_AGES,
        &["UPDATE creature SET mother = 3, became = 30 WHERE creature_id = 7"],
    ),
    (
        CREATURE_HOME,
        &["UPDATE creature SET home_x = -5, home_y = 6, home_z = 7 WHERE creature_id = 7"],
    ),
    (
        CREATURE_DATA,
        &["UPDATE creature SET data = X'0102' WHERE creature_id = 7"],
    ),
    (
        CREATURE_STATUSES,
        &[
            "INSERT INTO creature_status (creature, status, times, left_ticks) \
           VALUES (7, 'ns:slow', 2, 90), (7, 'ns:wet', 1, NULL)",
        ],
    ),
    (
        CREATURE_TRAITS,
        &[
            "UPDATE creature SET sooner = 12, coat = 200 WHERE creature_id = 7",
            "INSERT INTO creature_trait (creature, trait, value) VALUES (7, 'calm', 850)",
        ],
    ),
    (
        CREATURE_LACK,
        &[
            "INSERT INTO creature_lack (spawn, region, lack, gone, since) \
           VALUES ('ns:walkers', 2199026401279, 2500, 4, 35)",
        ],
    ),
    (
        LYING_GATHERED,
        &["UPDATE lying SET gathered = 0 WHERE item_id = 3"],
    ),
    (
        REALMS,
        &[
            "INSERT INTO realm_land (id, hash, format, data) VALUES (1, zeroblob(32), 1, X'0A')",
            "INSERT INTO realm (name, key, seed, land, generator, state, made) \
             VALUES ('ns:deep', 'player/1', -5, 1, 3, 0, 40)",
            "INSERT INTO player_way (player, depth, realm, x, y, z, yaw) \
             VALUES (1, 0, 0, -4096, 8192, 12288, 300)",
        ],
    ),
    (
        REALM_META,
        &["INSERT INTO realm_meta (realm, key, value) VALUES (1, 'danger', 'ns:grim')"],
    ),
    (
        REALM_ENDS,
        &[
            "UPDATE realm SET lasts = 6000, brought = 1, held_for = 9000, ends_at = 700 WHERE id = 1",
            "INSERT INTO realm_member (realm, player) VALUES (1, 1)",
            "INSERT INTO realm_share (realm, type_name, player, brought) VALUES (1, 'ns:stone', 1, 12)",
        ],
    ),
];

/// A closed world at `path` as a build whose last migration was `version` left it.
fn old_world(path: &Path, version: i64) {
    block_on(async {
        let options = writer_options(path, &DbSettings::default());
        let mut connection = SqliteConnection::connect_with(&options).await.unwrap();
        MIGRATOR.run_to(version, &mut connection).await.unwrap();
        for (since, statements) in ROWS {
            if since > version {
                continue;
            }
            for &statement in statements {
                sqlx::query(statement)
                    .execute(&mut connection)
                    .await
                    .unwrap();
            }
        }
        connection.close().await.unwrap();
    });
}

/// Opens the world at `path` as a server does, checks it holds all [`old_world`] gave a world of
/// schema `made` (`None`: a new world, nothing), and that it still saves.
fn check(path: &Path, made: Option<i64>, what: &str) {
    let has = |since: i64| made.is_some_and(|made| made >= since);
    let WorldDb {
        mut client,
        loads,
        player_loads,
        writer,
        ..
    } = WorldDb::open(path, DbSettings::default()).unwrap_or_else(|e| panic!("{what}: {e}"));

    let mut names = Vec::new();
    if has(WORLD) {
        names = vec![row(0, "core:air"), row(1, "mossholm_survival:stone")];
    }
    assert_eq!(client.block_names_blocking().unwrap(), names, "{what}");
    assert_eq!(
        client.meta_blocking(MetaKey::ContentHash).unwrap(),
        has(WORLD).then(|| "h1".to_owned()),
        "{what}"
    );

    let chunk = loads.load_blocking(key(1)).unwrap();
    assert_eq!(chunk.is_some(), has(CHUNKS), "{what}");
    if let Some(chunk) = &chunk {
        assert_eq!(chunk.revision, ChunkRevision(3), "{what}");
        let blocks = chunk.blob.decode().unwrap();
        for at in LocalPos::all() {
            let expected = BlockId(u16::from(at.y() < 16));
            assert_eq!(blocks.get(at), expected, "{what}: {at:?}");
        }
        assert!(chunk.parts.is_none() && chunk.fluids.is_none(), "{what}");
        assert_eq!(
            chunk.edits,
            [edit(key(1), 4, 0, 0), edit(key(1), 5, 1, 0)],
            "{what}"
        );
        let mut timed = StoredTimed::default();
        if has(TIMED_CELLS) {
            let record = TimedRecord {
                anchor: 10,
                progress: 2048,
                speed: 1024,
                seed: u64::MAX,
            };
            timed.cells = vec![(LocalPos::from_index(2).unwrap(), record)];
            timed.released = Some(20);
        }
        assert_eq!(chunk.timed, timed, "{what}");
        let mut data = StoredCellData::default();
        if has(CELL_DATA) {
            data.cells = vec![(LocalPos::from_index(2).unwrap(), vec![10, 11])];
        }
        assert_eq!(chunk.data, data, "{what}");
        let mut work = StoredWork::default();
        if has(BLOCK_WORK) {
            let record = WorkRecord {
                recipe: "ns:made".to_owned(),
                done: 1500,
                burning: 30,
                burns: 80,
                at: 40,
            };
            work.cells = vec![(LocalPos::from_index(2).unwrap(), record)];
        }
        assert_eq!(chunk.work, work, "{what}");
        let mut held = StoredFluids::default();
        if has(BLOCK_FLUID) {
            let record = FluidRecord {
                fluid: "ns:flows".to_owned(),
                amount: 2500.try_into().unwrap(),
            };
            held.cells = vec![(LocalPos::from_index(2).unwrap(), record)];
        }
        assert_eq!(chunk.held, held, "{what}");
    }

    let player = if has(PLAYERS) {
        let mut grants = StoredGrants::default();
        if has(PERMISSIONS) {
            grants = StoredGrants {
                role: Some("admin".to_owned()),
                capabilities: vec![StoredCapability {
                    name: "mossholm.fly".to_owned(),
                    expires_ms: None,
                }],
            };
        }
        PlayerLookup::Found(StoredPlayer {
            player: PlayerId::new(1).unwrap(),
            session: PlayerSession::new(2).unwrap(),
            snapshot: PlayerSnapshot {
                realm: RealmId::MAIN,
                pos: SubBlockPos::new(-4096, 8192, 12288),
                yaw: 300,
                flying: true,
                noclip: false,
            },
            grants,
            items: if has(ITEMS) {
                vec![StoredStack {
                    item: ItemId::new(4).unwrap(),
                    name: "mossholm_survival:stone".to_owned(),
                    quantity: NonZeroU16::new(7).unwrap(),
                    slot: 3,
                    wear: 0,
                    data: None,
                    inside: Vec::new(),
                }]
            } else {
                Vec::new()
            },
            gauges: if has(PLAYER_GAUGES) {
                vec![StoredGauge {
                    gauge: "ns:life".to_owned(),
                    value: 7500,
                }]
            } else {
                Vec::new()
            },
            statuses: if has(PLAYER_STATUSES) {
                let status = |name: &str, times, left| StoredStatus {
                    status: name.to_owned(),
                    times,
                    left,
                };
                vec![status("ns:slow", 2, Some(90)), status("ns:wet", 1, None)]
            } else {
                Vec::new()
            },
            cooldowns: if has(PLAYER_COOLDOWNS) {
                vec![StoredCooldown {
                    name: "ns:horn".to_owned(),
                    left: 90,
                    lasts: 600,
                }]
            } else {
                Vec::new()
            },
            mode: has(PLAYER_MODES).then(|| StoredMode {
                mode: Some("ns:builder".to_owned()),
                holds: "ns:free".to_owned(),
                aside: vec![StoredAside {
                    number: NonZeroU8::MIN,
                    name: String::new(),
                    items: vec![StoredStack {
                        item: ItemId::new(2).unwrap(),
                        name: "mossholm_survival:stone".to_owned(),
                        quantity: NonZeroU16::new(9).unwrap(),
                        slot: 5,
                        wear: 0,
                        data: None,
                        inside: Vec::new(),
                    }],
                }],
            }),
            way: has(REALMS)
                .then(|| WayPlace {
                    realm: RealmId::MAIN,
                    pos: SubBlockPos::new(-4096, 8192, 12288),
                    yaw: 300,
                })
                .into_iter()
                .collect(),
            // It is in none beside the main one, nor was.
            realms: Vec::new(),
        })
    } else {
        PlayerLookup::Absent
    };
    let identity = IdentityKey::dev_client(7);
    assert_eq!(
        player_loads.load_blocking(identity).unwrap(),
        player,
        "{what}"
    );

    let mut sky = Vec::new();
    if has(CHUNK_SKY) {
        let mut columns = ColumnMask::EMPTY;
        columns.insert(0, 0);
        let generated = ColumnMask::EMPTY;
        sky.push((key(1), SkyRow { columns, generated }));
    }
    assert_eq!(loads.load_sky_blocking(key(1)).unwrap(), sky, "{what}");
    let mut surface = Vec::new();
    if has(COLUMN_SURFACE) {
        let top = Top {
            height: 40,
            block: BlockId(1),
        };
        let column = ColumnKey::main(1, -1).unwrap();
        surface.push((column, vec![SurfaceEntry { index: 5, top }]));
    }
    assert_eq!(
        loads
            .load_surface_blocking(RealmId::MAIN, (1, -1), (1, -1))
            .unwrap(),
        surface,
        "{what}"
    );

    let mut mods = Vec::new();
    if has(MOD_DATA) {
        mods.push(crate::ModEntry {
            pack: "ns".to_owned(),
            space: crate::ModSpace::Storage,
            key: "count".to_owned(),
            value: vec![1, 1, 1],
        });
    }
    assert_eq!(client.mod_data_blocking().unwrap(), mods, "{what}");

    let mut lying = Vec::new();
    if has(LYING_STACKS) {
        lying.push(StoredLying {
            stack: StoredStack {
                item: ItemId::new(3).unwrap(),
                name: "mossholm_survival:stone".to_owned(),
                quantity: NonZeroU16::new(2).unwrap(),
                slot: 6,
                wear: 0,
                data: None,
                inside: Vec::new(),
            },
            place: Some(LyingPlace {
                at: SubBlockPos::new(4096, 8192, 12288),
                left: Some(900),
                gathered: has(LYING_GATHERED).then_some(false),
            }),
        });
    }
    let chunks: Vec<_> = lying.iter().map(|_| key(1)).collect();
    let rows = loads.load_realm_blocking(RealmId::MAIN).unwrap();
    assert_eq!(rows.lying, chunks, "{what}");
    let mut pending = loads.try_load_lying(key(1)).unwrap();
    let stored = loop {
        match pending.try_answer() {
            Ok(answer) => break answer.unwrap(),
            Err(waits) => pending = waits,
        }
        std::thread::yield_now();
    };
    assert_eq!(stored, lying, "{what}");

    let mut owed = Vec::new();
    if has(OWED) {
        owed.push(OwedChunk {
            chunk: key(1),
            list: vec![OwedGive {
                local: LocalPos::from_index(2).unwrap(),
                what: OwedWhat::Items {
                    name: "mossholm_survival:stone".to_owned(),
                    count: NonZeroU32::new(70).unwrap(),
                    data: Some(vec![10, 11]),
                },
            }],
        });
    }
    assert_eq!(rows.owed, owed, "{what}");
    let mut index = CreatureIndex::default();
    let mut creatures = StoredCreatures::default();
    if has(CREATURES) {
        index = CreatureIndex {
            chunks: vec![key(1)],
            last: 7,
            given: vec![LandGiven {
                spawn: "ns:walkers".to_owned(),
                piece: ColumnKey::main(1, -1).unwrap(),
            }],
            lacks: (has(CREATURE_LACK).then(|| LandLack {
                spawn: "ns:walkers".to_owned(),
                region: ColumnKey::main(1, -1).unwrap(),
                lack: 2500,
                gone: 4,
                since: 35,
            }))
            .into_iter()
            .collect(),
        };
        let record = CreatureRecord {
            kind: "ns:walker".to_owned(),
            at: SubBlockPos::new(4096, -8192, 12288),
            yaw: 300,
            born: 20,
            saved: 40,
            mother: (has(CREATURE_AGES).then(|| CreatureKey::new(3))).flatten(),
            // One of a world that knew of no age became what it is as it came.
            became: if has(CREATURE_AGES) { 30 } else { 20 },
            home: has(CREATURE_HOME).then(|| SubBlockPos::new(-5, 6, 7)),
            gauges: vec![StoredGauge {
                gauge: "ns:hunger".to_owned(),
                value: 7500,
            }],
            trusts: (has(CREATURE_TRUST).then(|| StoredTrust {
                player: PlayerId::new(1).unwrap(),
                value: 30_500,
                seen: 35,
            }))
            .into_iter()
            .collect(),
            statuses: if has(CREATURE_STATUSES) {
                [("ns:slow", 2, Some(90)), ("ns:wet", 1, None)]
                    .map(|(status, times, left)| StoredStatus {
                        status: status.to_owned(),
                        times,
                        left,
                    })
                    .into()
            } else {
                Vec::new()
            },
            sooner: if has(CREATURE_TRAITS) { 12 } else { 0 },
            coat: has(CREATURE_TRAITS).then_some(200),
            traits: (has(CREATURE_TRAITS).then(|| StoredTrait {
                name: "calm".to_owned(),
                value: 850,
            }))
            .into_iter()
            .collect(),
            data: has(CREATURE_DATA).then(|| vec![1, 2]),
        };
        creatures.creatures = vec![(CreatureKey::new(7).unwrap(), record)];
    }
    assert_eq!(rows.creatures, index, "{what}");
    let mut pending = loads.try_load_creatures(key(1)).unwrap();
    let stored = loop {
        match pending.try_answer() {
            Ok(answer) => break answer.unwrap(),
            Err(waits) => pending = waits,
        }
        std::thread::yield_now();
    };
    assert_eq!(stored, creatures, "{what}");

    // No id already given is reserved again.
    let next = client.reserve_item_ids_blocking(NonZeroU32::MIN).unwrap();
    assert_eq!(next.get(), if has(ITEMS) { 5 } else { 1 }, "{what}");

    // It goes on: the next edit of the old chunk, or a first chunk.
    let mut batch = TickBatch::default();
    if chunk.is_some() {
        batch.edits.push(edit(key(1), 6, 2, 0));
    } else {
        batch.checkpoints.push(uniform_checkpoint(key(1), 1, 1));
    }
    let saved = client.call_blocking(Request::CommitTick(batch));
    assert!(
        matches!(saved, Ok(Outcome::TickCommitted(_))),
        "{what}: {saved:?}"
    );
    let chunk = loads.load_blocking(key(1)).unwrap().unwrap();
    assert_eq!(chunk.edits.len(), if has(CHUNKS) { 3 } else { 0 }, "{what}");
    drop((client, loads, player_loads));
    writer.shutdown().unwrap();

    let mut probe = WorldProbe::open(path).unwrap().unwrap();
    assert_eq!(
        probe.schema_version().unwrap(),
        latest_schema_version(),
        "{what}"
    );
    probe.close().unwrap();
    check_realms(path, (has(REALMS), has(REALM_META)), what);
    check_ends(path, (has(REALMS), has(REALM_ENDS)), what);
}

/// The realms of the closed world at `path`: those that [`old_world`] made if it knew of them, and nobody in any.
fn check_realms(path: &Path, (made, changed): (bool, bool), what: &str) {
    type Land = (i64, Vec<u8>, i64, Vec<u8>);
    type Realm = (i64, String, String, i64, i64, i64, i64, i64);
    type Way = (i64, i64, i64, i64, i64, i64, i64);
    block_on(async {
        let options = writer_options(path, &DbSettings::default());
        let mut connection = SqliteConnection::connect_with(&options).await.unwrap();
        let lands: Vec<Land> = sqlx::query_as("SELECT id, hash, format, data FROM realm_land")
            .fetch_all(&mut connection)
            .await
            .unwrap();
        let realms: Vec<Realm> =
            sqlx::query_as("SELECT id, name, key, seed, land, generator, state, made FROM realm")
                .fetch_all(&mut connection)
                .await
                .unwrap();
        let ways: Vec<Way> =
            sqlx::query_as("SELECT player, depth, realm, x, y, z, yaw FROM player_way")
                .fetch_all(&mut connection)
                .await
                .unwrap();
        let away: i64 = sqlx::query_scalar("SELECT count(*) FROM player_state WHERE realm <> 0")
            .fetch_one(&mut connection)
            .await
            .unwrap();
        let own: Vec<(i64, String, String)> =
            sqlx::query_as("SELECT realm, key, value FROM realm_meta")
                .fetch_all(&mut connection)
                .await
                .unwrap();
        connection.close().await.unwrap();
        let danger = (1, "danger".to_owned(), "ns:grim".to_owned());
        assert_eq!(own, Vec::from_iter(changed.then_some(danger)), "{what}");
        if made {
            let realm = ("ns:deep".to_owned(), "player/1".to_owned());
            assert_eq!(lands, [(1, vec![0; 32], 1, vec![10])], "{what}");
            assert_eq!(realms, [(1, realm.0, realm.1, -5, 1, 3, 0, 40)], "{what}");
            assert_eq!(ways, [(1, 0, 0, -4096, 8192, 12288, 300)], "{what}");
        } else {
            assert!(
                lands.is_empty() && realms.is_empty() && ways.is_empty(),
                "{what}"
            );
        }
        assert_eq!(away, 0, "{what}");
    });
}

/// How the realms of the closed world at `path` end: none that was made before they could does.
fn check_ends(path: &Path, (made, ends): (bool, bool), what: &str) {
    type Ends = (Option<i64>, i64, i64, Option<i64>);
    block_on(async {
        let options = writer_options(path, &DbSettings::default());
        let mut connection = SqliteConnection::connect_with(&options).await.unwrap();
        let realms: Vec<Ends> =
            sqlx::query_as("SELECT lasts, brought, held_for, ends_at FROM realm")
                .fetch_all(&mut connection)
                .await
                .unwrap();
        let shares: Vec<(i64, String, i64, i64, Option<i64>)> =
            sqlx::query_as("SELECT realm, type_name, player, brought, due FROM realm_share")
                .fetch_all(&mut connection)
                .await
                .unwrap();
        connection.close().await.unwrap();
        let row = if ends {
            (Some(6000), 1, 9000, Some(700))
        } else {
            (None, 0, 0, None)
        };
        assert_eq!(realms, Vec::from_iter(made.then_some(row)), "{what}");
        let share = (1, "ns:stone".to_owned(), 1, 12, None);
        assert_eq!(shares, Vec::from_iter(ends.then_some(share)), "{what}");
    });
}

/// The versions of the migrations, oldest first.
fn versions() -> impl Iterator<Item = i64> {
    MIGRATOR
        .iter()
        .filter(|migration| !migration.migration_type.is_down_migration())
        .map(|migration| migration.version)
}

#[test]
fn a_committed_migration_never_changes() {
    let embedded: Vec<(i64, String)> = MIGRATOR
        .iter()
        .filter(|migration| !migration.migration_type.is_down_migration())
        .map(|migration| {
            let checksum = migration.checksum.iter().map(|byte| format!("{byte:02x}"));
            (migration.version, checksum.collect())
        })
        .collect();
    let committed = MIGRATIONS.map(|(version, checksum)| (version, checksum.to_owned()));
    assert_eq!(
        embedded, committed,
        "worlds store these checksums: add a migration, never edit one"
    );
}

#[test]
fn a_world_of_every_schema_opens_with_all_it_held() {
    for version in versions() {
        let temp = TempDir::new(&format!("schema-{version}"));
        old_world(&temp.db(), version);
        check(&temp.db(), Some(version), &format!("schema {version}"));
    }
}

/// The child: opens the world database as [`Database::open`] does, parked inside the asked commit
/// of its connection, before anything of it is written.
#[test]
#[ignore = "the child process of the opening's kill tests, started by them"]
fn opening_child() {
    let Some(parameters) = child_parameters() else {
        return;
    };
    let (pass, path) = parameters.split_once(' ').unwrap();
    let pass: u32 = pass.parse().unwrap();
    let path = Path::new(path);
    let commits = Arc::new(AtomicU32::new(0));
    let settings = DbSettings::default();
    block_on(async {
        let writer = SqlitePoolOptions::new()
            .max_connections(1)
            .after_connect(move |connection, _| {
                let commits = Arc::clone(&commits);
                Box::pin(async move {
                    connection.lock_handle().await?.set_commit_hook(move || {
                        if commits.fetch_add(1, Ordering::SeqCst) + 1 == pass {
                            park();
                        }
                        true
                    });
                    Ok(())
                })
            })
            .connect_with(writer_options(path, &settings))
            .await
            .unwrap();
        init(&writer, path, &settings).await.unwrap();
        writer.close().await;
    });
}

/// Kills the opening of a world of schema `made` (`None`: a new one) at each of its commits in
/// turn, and checks what each left.
fn kill_at_each_commit(made: Option<i64>) {
    let migrations = versions()
        .filter(|&version| made.is_none_or(|made| version > made))
        .count();
    let mut kills = 0;
    loop {
        let temp = TempDir::new(&format!("open-kill-{}-{kills}", made.unwrap_or(0)));
        if let Some(version) = made {
            old_world(&temp.db(), version);
        }
        let end = run_and_kill(
            "database::upgrade_tests::opening_child",
            &format!("{} {}", kills + 1, temp.db().display()),
        )
        .unwrap();
        // The world list looks at it before anyone opens it: never an error.
        if let Some(probe) = WorldProbe::open(&temp.db()).unwrap() {
            probe.close().unwrap();
        }
        check(
            &temp.db(),
            made,
            &format!("killed at commit {} of its opening", kills + 1),
        );
        if end == ChildEnd::Finished {
            break;
        }
        kills += 1;
    }
    assert!(
        kills >= migrations,
        "{kills} kills for {migrations} migrations"
    );
}

#[test]
fn kills_at_each_commit_of_a_creation_leave_a_world_that_opens() {
    kill_at_each_commit(None);
}

#[test]
fn kills_at_each_commit_of_an_upgrade_lose_nothing() {
    kill_at_each_commit(Some(PERMISSIONS));
}
