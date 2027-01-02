//! What a reopened world holds, read back and compared with the model.

use std::path::Path;
use std::time::{Duration, Instant};

use game_persistence::{
    ChunkBlob, ChunkLoads, CreatureIndex, CreatureKey, CreatureRecord, DbSettings, IdentityKey,
    IdentityProvider, MetaKey, ModEntry, PlayerLookup, RealmId, SkyRow, StoredPlayer, StoredTimed,
    SurfaceEntry, WorldDb,
};
use game_voxel::{BlockId, ChunkRevision, ChunkStorage};

use super::workload::{ModelChunk, ModelPlayer, key, local};
use super::{CHUNK_CELLS, CHUNKS, DEADLINE, Workload};

/// What a check reads of a killed child's database.
pub(super) struct Found {
    /// Each chunk: its blocks and revision (`None`: never saved).
    pub(super) chunks: Vec<Option<([ChunkStorage; 3], ChunkRevision)>>,
    /// Rows of the `chunk` table.
    pub(super) saved: i64,
    /// Each identity of `player_identity` and what a load of it answers, in player id order.
    pub(super) players: Vec<(IdentityKey, StoredPlayer)>,
    /// Rows of the `player` table.
    player_rows: i64,
    /// Every `player_role` row (player, role), in player order.
    pub(super) roles: Vec<(i64, String)>,
    /// Every `player_capability` row (player, capability, end), in key order.
    pub(super) grants: Vec<(i64, String, Option<i64>)>,
    /// Rows of `permission_audit`.
    pub(super) audit_rows: i64,
    /// Each chunk's stored sky row, as a sky load of its column answers it.
    pub(super) sky: Vec<Option<SkyRow>>,
    /// Each chunk column's stored surface, as a surface load answers it.
    pub(super) surface: Vec<Option<Vec<SurfaceEntry>>>,
    /// Rows of `column_surface`.
    pub(super) surface_rows: i64,
    /// What each chunk's cells keep, as its load answers it (`None`: never saved).
    pub(super) timed: Vec<Option<StoredTimed>>,
    /// The world's clock, as a restarted server reads it.
    pub(super) clock: u64,
    /// What mods keep, as a restarted server reads it.
    pub(super) mod_data: Vec<ModEntry>,
    /// Rows of `item`.
    pub(super) stacks: i64,
    /// The creatures of each chunk, as a load of it reads them.
    pub(super) creatures: Vec<Vec<(CreatureKey, CreatureRecord)>>,
    /// Where they are said to be, the highest number and the land, as a restarted server reads it.
    pub(super) creature_index: CreatureIndex,
    /// Rows of `creature`.
    pub(super) creature_rows: i64,
}

/// Whether the permission tables are the model's: roles, grants and as many
/// audit rows as changes.
pub(super) fn same_permissions(workload: &Workload, found: &Found) -> bool {
    let roles: Vec<(i64, String)> = workload
        .players
        .iter()
        .filter_map(|model| {
            let role = model.role.clone()?;
            Some((i64::from(model.stored.player.get()), role))
        })
        .collect();
    let grants: Vec<(i64, String, Option<i64>)> = workload
        .players
        .iter()
        .flat_map(|model| {
            model.grants.iter().map(|(capability, end)| {
                (
                    i64::from(model.stored.player.get()),
                    capability.clone(),
                    *end,
                )
            })
        })
        .collect();
    roles == found.roles && grants == found.grants && workload.audit_rows == found.audit_rows
}

/// Reopens the world as a restarted server does, then reads it: integrity, orphan rows, the
/// chunk and player counts and the identity rows on a connection of its own while the world is
/// open (so the writer connection did the WAL recovery and that connection is not the last to
/// close), then every chunk and every identity's player through the real loaders.
pub(super) fn read(seed: u64, path: &Path) -> Found {
    let WorldDb {
        mut client,
        loads,
        player_loads,
        writer,
        ..
    } = WorldDb::open(path, DbSettings::default())
        .unwrap_or_else(|e| panic!("seed {seed}: the world does not open: {e}"));
    let clock = client
        .world_clock_blocking()
        .unwrap_or_else(|e| panic!("seed {seed}: the clock does not load: {e}"));
    // Written in one transaction with the clock: never one without the other.
    let beside = client.meta_blocking(MetaKey::DayAnchor).unwrap();
    assert!(
        beside
            .as_ref()
            .is_none_or(|text| *text == clock.to_string())
            && (beside.is_some() || clock == 0),
        "seed {seed}: the clock at {clock} beside {beside:?}"
    );
    let mod_data = client
        .mod_data_blocking()
        .unwrap_or_else(|e| panic!("seed {seed}: what the mods keep does not load: {e}"));
    let creature_index = loads
        .load_realm_blocking(RealmId::MAIN)
        .unwrap_or_else(|e| panic!("seed {seed}: the creatures do not load: {e}"))
        .creatures;
    let runtime = tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap();
    let (integrity, orphans, saved, surface_rows, rows, stacks, creature_rows) =
        runtime.block_on(async {
            use sqlx::{ConnectOptions, Connection};
            let mut connection = sqlx::sqlite::SqliteConnectOptions::new()
                .filename(path)
                .connect()
                .await
                .unwrap();
            let integrity: String = sqlx::query_scalar("PRAGMA integrity_check")
                .fetch_one(&mut connection)
                .await
                .unwrap();
            let orphans: i64 = sqlx::query_scalar(
                "SELECT count(*) FROM chunk_edits WHERE chunk NOT IN (SELECT key FROM chunk)",
            )
            .fetch_one(&mut connection)
            .await
            .unwrap();
            let saved: i64 = sqlx::query_scalar("SELECT count(*) FROM chunk")
                .fetch_one(&mut connection)
                .await
                .unwrap();
            let surface_rows: i64 = sqlx::query_scalar("SELECT count(*) FROM column_surface")
                .fetch_one(&mut connection)
                .await
                .unwrap();
            let rows = read_player_rows(&mut connection).await;
            // Each stack's ledger adds up to what it holds, whenever the process died.
            let unbalanced: Vec<i64> = sqlx::query_scalar(
                "SELECT e.item_id FROM item_events e LEFT JOIN item i ON i.item_id = e.item_id \
             GROUP BY e.item_id HAVING sum(e.delta) <> coalesce(i.quantity, 0)",
            )
            .fetch_all(&mut connection)
            .await
            .unwrap();
            assert!(
                unbalanced.is_empty(),
                "seed {seed}: the ledger of items {unbalanced:?} does not add up"
            );
            let stacks: i64 = sqlx::query_scalar("SELECT count(*) FROM item")
                .fetch_one(&mut connection)
                .await
                .unwrap();
            let creatures: i64 = sqlx::query_scalar("SELECT count(*) FROM creature")
                .fetch_one(&mut connection)
                .await
                .unwrap();
            connection.close().await.unwrap();
            (
                integrity,
                orphans,
                saved,
                surface_rows,
                rows,
                stacks,
                creatures,
            )
        });
    assert_eq!(integrity, "ok", "seed {seed}");
    assert_eq!(orphans, 0, "seed {seed}: journal rows without a checkpoint");
    assert_eq!(rows.foreign_keys, 0, "seed {seed}: foreign key violations");
    assert_eq!(
        rows.orphans,
        (0, 0, 0),
        "seed {seed}: states without their player, players without their state, identities \
         without their state"
    );
    let mut chunks = Vec::new();
    let mut timed = Vec::new();
    for x in 0..CHUNKS {
        let chunk = loads
            .load_blocking(key(x))
            .unwrap_or_else(|e| panic!("seed {seed}: chunk {x} does not load: {e}"));
        timed.push(chunk.as_ref().map(|chunk| chunk.timed.clone()));
        chunks.push(chunk.map(|chunk| {
            let mut storage = chunk.blob.decode().unwrap();
            let layer = |blob: &Option<ChunkBlob>| {
                blob.as_ref()
                    .map_or(ChunkStorage::Uniform(BlockId::AIR), |blob| {
                        blob.decode().unwrap()
                    })
            };
            let (mut parts, mut fluids) = (layer(&chunk.parts), layer(&chunk.fluids));
            let mut revision = chunk.revision;
            for edit in &chunk.edits {
                storage.set(edit.local, edit.block);
                parts.set(edit.local, edit.second);
                fluids.set(edit.local, edit.fluid);
                revision = edit.revision;
            }
            ([storage, parts, fluids], revision)
        }));
    }
    // Each chunk's column through the real sky load: its own row only (one chunk a column).
    let mut sky = Vec::new();
    for x in 0..CHUNKS {
        let rows = loads
            .load_sky_blocking(key(x))
            .unwrap_or_else(|e| panic!("seed {seed}: the sky of chunk {x} does not load: {e}"));
        assert!(rows.len() <= 1, "seed {seed}: sky rows of another chunk");
        sky.push(rows.first().map(|&(chunk, row)| {
            assert_eq!(chunk, key(x), "seed {seed}");
            row
        }));
    }
    // The columns' rows through the real surface load: the workload's chunks are columns
    // (x, 0), x in 0..CHUNKS, one rectangle.
    let mut surface = vec![None; CHUNKS as usize];
    let stored = loads
        .load_surface_blocking(RealmId::MAIN, (0, 0), (CHUNKS - 1, 0))
        .unwrap_or_else(|e| panic!("seed {seed}: the surface rows do not load: {e}"));
    for (column, entries) in stored {
        assert_eq!(column.z(), 0, "seed {seed}");
        surface[column.x() as usize] = Some(entries);
    }
    let mut players = Vec::new();
    for (provider, subject, player) in rows.identities {
        assert_eq!(
            provider,
            IdentityProvider::DevClient.as_db(),
            "seed {seed}: the identity of player {player}"
        );
        let subject: [u8; 8] = subject.try_into().unwrap_or_else(|subject: Vec<u8>| {
            panic!(
                "seed {seed}: a dev_client subject of {} bytes",
                subject.len()
            )
        });
        let identity = IdentityKey::dev_client(u64::from_be_bytes(subject));
        let stored = match player_loads.load_blocking(identity.clone()) {
            Ok(PlayerLookup::Found(stored)) => stored,
            other => panic!("seed {seed}: the identity of player {player} loads {other:?}"),
        };
        assert_eq!(
            i64::from(stored.player.get()),
            player,
            "seed {seed}: an identity loads another player than its row names"
        );
        players.push((identity, stored));
    }
    let creatures = (0..CHUNKS).map(|x| creatures_of(&loads, seed, x)).collect();
    drop(loads);
    drop(player_loads);
    writer.shutdown().unwrap();
    Found {
        chunks,
        saved,
        players,
        player_rows: rows.players,
        roles: rows.roles,
        grants: rows.grants,
        audit_rows: rows.audit_rows,
        sky,
        surface,
        surface_rows,
        timed,
        clock,
        mod_data,
        stacks,
        creatures,
        creature_index,
        creature_rows,
    }
}

fn creatures_of(loads: &ChunkLoads, seed: u64, x: i32) -> Vec<(CreatureKey, CreatureRecord)> {
    let mut pending = loads.try_load_creatures(key(x)).unwrap();
    let deadline = Instant::now() + DEADLINE;
    loop {
        match pending.try_answer() {
            Ok(answer) => {
                let stored = answer
                    .unwrap_or_else(|e| panic!("seed {seed}: the creatures of chunk {x}: {e}"));
                assert_eq!(stored.left, 0, "seed {seed}: creatures that cannot be read");
                return stored.creatures;
            }
            Err(still) => pending = still,
        }
        assert!(
            Instant::now() < deadline,
            "seed {seed}: no creatures of chunk {x}"
        );
        std::thread::sleep(Duration::from_millis(1));
    }
}

/// What a check reads of the player tables in SQL.
struct PlayerRows {
    /// Rows of `PRAGMA foreign_key_check`.
    foreign_keys: usize,
    /// States without their `player`, `player` rows without their state, identities without
    /// their state.
    orphans: (i64, i64, i64),
    /// Rows of the `player` table.
    players: i64,
    /// Every `player_identity` row (provider, subject, player), in player id order.
    identities: Vec<(String, Vec<u8>, i64)>,
    /// The permission tables, in key order, and the audit rows.
    roles: Vec<(i64, String)>,
    grants: Vec<(i64, String, Option<i64>)>,
    audit_rows: i64,
}

/// The player tables' rows a check counts or compares, read in SQL on `connection`.
async fn read_player_rows(connection: &mut sqlx::sqlite::SqliteConnection) -> PlayerRows {
    let foreign_keys = sqlx::query("PRAGMA foreign_key_check")
        .fetch_all(&mut *connection)
        .await
        .unwrap()
        .len();
    let orphans = sqlx::query_as(
        "SELECT \
         (SELECT count(*) FROM player_state WHERE player NOT IN (SELECT id FROM player)), \
         (SELECT count(*) FROM player WHERE id NOT IN (SELECT player FROM player_state)), \
         (SELECT count(*) FROM player_identity \
          WHERE player NOT IN (SELECT player FROM player_state))",
    )
    .fetch_one(&mut *connection)
    .await
    .unwrap();
    let players = sqlx::query_scalar("SELECT count(*) FROM player")
        .fetch_one(&mut *connection)
        .await
        .unwrap();
    let identities = sqlx::query_as(
        "SELECT provider, subject, player FROM player_identity \
         ORDER BY player, provider, subject",
    )
    .fetch_all(&mut *connection)
    .await
    .unwrap();
    let roles = sqlx::query_as("SELECT player, role FROM player_role ORDER BY player")
        .fetch_all(&mut *connection)
        .await
        .unwrap();
    let grants = sqlx::query_as(
        "SELECT player, capability, expires_ms FROM player_capability \
         ORDER BY player, capability",
    )
    .fetch_all(&mut *connection)
    .await
    .unwrap();
    let audit_rows = sqlx::query_scalar("SELECT count(*) FROM permission_audit")
        .fetch_one(&mut *connection)
        .await
        .unwrap();
    PlayerRows {
        foreign_keys,
        orphans,
        players,
        identities,
        roles,
        grants,
        audit_rows,
    }
}

/// Whether every chunk is saved as in the model and at its revision.
pub(super) fn same_revisions(
    model: &[ModelChunk],
    found: &[Option<([ChunkStorage; 3], ChunkRevision)>],
) -> bool {
    model.iter().zip(found).all(|(chunk, found)| match found {
        None => !chunk.saved,
        Some((_, revision)) => chunk.saved && *revision == chunk.revision,
    })
}

/// Whether the database holds exactly the model's players: the same ids, identities, sessions
/// and snapshots, and no other `player` row or identity.
pub(super) fn same_players(model: &[ModelPlayer], found: &Found) -> bool {
    found.player_rows == model.len() as i64
        && found.players.len() == model.len()
        && model
            .iter()
            .zip(&found.players)
            .all(|(model, (identity, stored))| {
                model.identity == *identity && model.stored == *stored
            })
}

/// Whether every block, second part and fluid of every saved chunk is the model's.
pub(super) fn same_blocks(
    model: &[ModelChunk],
    found: &[Option<([ChunkStorage; 3], ChunkRevision)>],
) -> bool {
    model.iter().zip(found).all(|(chunk, found)| match found {
        None => true,
        Some((layers, _)) => (0..CHUNK_CELLS).map(local).all(|cell| {
            let model = [&chunk.storage, &chunk.parts, &chunk.fluids];
            layers.each_ref().map(|layer| layer.get(cell)) == model.map(|layer| layer.get(cell))
        }),
    })
}
