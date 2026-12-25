//! Edits: saved in the world database, across restarts and unloads, capped per frame.

use game_protocol::WorldToClient;
use game_server::streaming::{Interest, StreamingLimits};
use game_server::{ChunkMessages, WorldLimits};
use game_sim::{Blocks, VoxelWorld};
use game_voxel::{ChunkPos, LocalPos, SubBlockPos};

use crate::support::{
    Net, NetOptions, Received, TempDir, break_and_save, send_break, server_block, session_player,
};

/// Step S4b-4, end to end: a client breaks a block, and the server journals it in its world
/// database (with the chunk's first checkpoint in one transaction, unless the checkpoint
/// scheduler saved the explored chunk before); read back, the chunk has the block broken at
/// the revision the client was told.
#[test]
fn a_client_edit_is_saved_in_the_world_database() {
    use game_persistence::{ChunkKey, DbSettings, WorldDb};
    use game_server::world::ChunkSaves;
    use game_voxel::{BlockId, BlockPos};

    let dir = TempDir::new("save");
    let path = dir.path().join("world.sqlite");
    // The server as the binaries wire it: the world database with its loads (a database
    // without loads acquires nothing).
    let db = WorldDb::open(&path, DbSettings::default()).unwrap();
    // A handle on the loads, to read back what the server saved.
    let loads = db.loads.clone();
    let (mut net, writer) = Net::with_database(db, NetOptions::default());
    net.own_player();
    let (_, feet) = net.server_players()[0];
    let below = feet.0.block();
    let cell = BlockPos::new(below.x, below.y - 1, below.z);
    send_break(&mut net, 0, cell);
    let chunk = cell.chunk();
    net.step_until(|net| server_block(net, cell) == Some(BlockId::AIR));
    net.step_until(|net| {
        !net.server
            .world()
            .resource::<ChunkSaves>()
            .is_unconfirmed(chunk)
    });
    assert!(net.server.world().resource::<ChunkSaves>().accepts_edits());

    let stored = loads
        .load_blocking(ChunkKey::of(chunk).unwrap())
        .unwrap()
        .unwrap();
    let storage = stored.blob.decode().unwrap();
    // Since step S4b-6a the spawn chunks are explored: the checkpoint scheduler may have
    // given this one its first save before the edit, which is then a journal row; otherwise
    // the edit's tick carried the chunk's first checkpoint, with the edit in it.
    let (block, revision) = match stored.edits.as_slice() {
        [] => (storage.get(cell.split().1), stored.revision),
        [row] => {
            assert_eq!(row.local, cell.split().1);
            (row.block, row.revision)
        }
        rows => panic!("one edit, {} journal rows", rows.len()),
    };
    assert_eq!(block, BlockId::AIR, "the edit is saved");
    assert_eq!(
        Some(revision),
        net.server
            .world()
            .resource::<ChunkMessages>()
            .revision(chunk)
    );
    drop(net);
    writer.shutdown().unwrap();
}

/// A change everybody who holds the chunk is told of block by block needs no new bytes: the
/// chunk is encoded again when a client that does not hold it comes, and that one gets it as it
/// is now. Failed before: every tick that changed a chunk compressed it whole, read or not.
#[test]
fn a_changed_chunk_is_encoded_when_a_client_needs_it() {
    use game_protocol::ChunkPayload;
    use game_voxel::{BlockId, ChunkRevision, ChunkStorage};

    let mut net = Net::with(NetOptions {
        limits: StreamingLimits {
            interest: Interest::new(2, 1).unwrap(),
            ..StreamingLimits::default()
        },
        ..NetOptions::default()
    });
    net.own_player();
    let chunk = net.spawn_chunk().offset(4, -1, 0);
    let cell = chunk.block(LocalPos::new(16, 14, 16).unwrap());
    net.hold_in(chunk);
    net.step_until(|net| net.received().0.contains(&chunk));
    let cached = |net: &Net| match net.server.world().resource::<ChunkMessages>().0.get(&chunk) {
        Some(WorldToClient::ChunkData {
            revision, payload, ..
        }) => (*revision, payload.clone()),
        other => panic!("no chunk data: {other:?}"),
    };
    let (ChunkRevision(revision), before) = cached(&net);
    let changed = ChunkRevision(revision + 1);
    send_break(&mut net, 0, cell);
    net.step_until(|net| server_block(net, cell) == Some(BlockId::AIR));
    net.steps(5);
    assert_eq!(
        cached(&net),
        (changed, before),
        "its only client was told of the change: nobody needs the bytes"
    );

    // The client goes away, forgets the chunk, and comes back.
    net.hold_in(ChunkPos::new(chunk.x - 12, chunk.y, chunk.z));
    net.step_until(|net| !net.received().0.contains(&chunk));
    let mark = net.client.world().resource::<Received>().messages.len();
    net.hold_in(chunk);
    net.step_until(|net| net.received().0.contains(&chunk));
    let sent = received_since(&net, mark)
        .into_iter()
        .find_map(|message| match message {
            WorldToClient::ChunkData {
                pos,
                revision,
                payload,
                ..
            } if pos == chunk => Some((revision, payload)),
            _ => None,
        });
    let Some((revision, ChunkPayload::Encoded(bytes))) = &sent else {
        panic!("not the changed chunk: {sent:?}");
    };
    assert_eq!(*revision, changed);
    let storage = ChunkStorage::decode_compressed(bytes.as_bytes()).unwrap();
    assert_eq!(storage.get(cell.split().1), BlockId::AIR);
}

/// Step S4b-5c, failed before (the server regenerated every chunk at each start, so an edit
/// was lost at the restart): edits in the spawn area and in a chunk acquired on demand survive
/// a restart, read back from the world database (never generated over), and a reloaded chunk
/// edited again survives the next restart (its revision was restored, so its journal replays).
#[test]
fn edits_survive_restarts_in_the_spawn_area_and_beyond() {
    use game_persistence::{DbSettings, WorldDb};
    use game_server::world::ChunkGeneration;
    use game_voxel::{BlockId, BlockPos};

    let clock = |net: &Net| *net.server.world().resource::<game_server::WorldClock>();
    let dir = TempDir::new("restart");
    let path = dir.path().join("world.sqlite");
    let open = || {
        Net::with_database(
            WorldDb::open(&path, DbSettings::default()).unwrap(),
            NetOptions::default(),
        )
    };

    // Session 1: one edit in the spawn area, one in a chunk out of it (acquired on demand).
    let (mut net, writer) = open();
    net.own_player();
    let (_, feet) = net.server_players()[0];
    let below = feet.0.block();
    let near = BlockPos::new(below.x, below.y - 1, below.z);
    break_and_save(&mut net, 0, near);
    let far_chunk = {
        let spawn = net.spawn_chunk();
        spawn.offset(4, -1, 0)
    };
    let far = far_chunk.block(LocalPos::new(16, 14, 16).unwrap());
    net.hold_in(far_chunk);
    net.step_until(|net| server_block(net, far).is_some());
    let before_the_edit = clock(&net);
    break_and_save(&mut net, 1, far);
    let left = clock(&net);
    drop(net);
    writer.shutdown().unwrap();

    // Session 2: both read back, not generated; then the far chunk is edited again.
    let mut db = WorldDb::open(&path, DbSettings::default()).unwrap();
    let stored = db.client.world_clock_blocking().unwrap();
    assert!(
        before_the_edit.ticks() < stored && stored <= left.ticks(),
        "the world's clock was left at {stored}, not between {before_the_edit:?} and {left:?}"
    );
    let (mut net, writer) = Net::with_database(db, NetOptions::default());
    assert!(clock(&net).ticks() >= stored, "it goes on from there");
    assert_eq!(
        server_block(&net, near),
        Some(BlockId::AIR),
        "spawn area edit lost"
    );
    net.own_player();
    net.hold_in(far_chunk);
    net.step_until(|net| server_block(net, far).is_some());
    assert_eq!(
        server_block(&net, far),
        Some(BlockId::AIR),
        "on-demand chunk edit lost"
    );
    assert!(net.server.world().resource::<ChunkGeneration>().loaded > 0);
    let again = far_chunk.block(LocalPos::new(16, 13, 16).unwrap());
    send_break(&mut net, 0, again);
    net.step_until(|net| server_block(net, again) == Some(BlockId::AIR));
    // A checkpoint would have reset its journal to 0 rows.
    assert!(
        net.server
            .world()
            .resource::<game_server::world::ChunkSaves>()
            .journal_rows(far_chunk)
            > 0,
        "a chunk read back from disk needs no new checkpoint for its next edit"
    );
    drop(net);
    writer.shutdown().unwrap();

    // Session 3: the second edit of the reloaded chunk replays on its restored revision.
    let (mut net, writer) = open();
    net.own_player();
    net.hold_in(far_chunk);
    net.step_until(|net| server_block(net, again).is_some());
    assert_eq!(server_block(&net, far), Some(BlockId::AIR));
    assert_eq!(server_block(&net, again), Some(BlockId::AIR));
    assert_eq!(
        net.server.world().resource::<ChunkGeneration>().quarantined,
        0,
        "the journal replays on the restored revision"
    );
    drop(net);
    writer.shutdown().unwrap();
}

/// ADR 0042 step L5, end to end on a real file: a player's edit that takes the only blocker
/// out of a chunk's column writes that chunk's stored sky row in the tick's batch (its
/// columns now and as generated), read back by the column's sky load (review of L5c: no test
/// covered the server's rows).
#[test]
fn an_edit_opening_a_column_stores_its_chunks_sky_row() {
    use game_persistence::{ChunkKey, DbSettings, WorldDb};
    use game_voxel::{BlockId, BlockPos, is_sky_blocker};

    let dir = TempDir::new("sky_row");
    let path = dir.path().join("world.sqlite");
    let (mut net, writer) = Net::with_database(
        WorldDb::open(&path, DbSettings::default()).unwrap(),
        NetOptions::default(),
    );
    net.own_player();
    // The column of the spawn's surroundings with the fewest blocks in its chunk, all at its
    // bottom under open air: any land has one, and few digs open it.
    let spawn = net.spawn_chunk();
    let (chunk, x, z, filled) = {
        let world = net.server.world();
        let voxels = world.resource::<VoxelWorld>();
        let registry = &world.resource::<Blocks>().0;
        let filled = |chunk: ChunkPos, x: u16, z: u16| -> Option<u16> {
            let at = |y: u16| chunk.block(LocalPos::new(x, y, z).unwrap());
            let blocks: Vec<bool> = (0..32_u16)
                .map(|y| {
                    let id = voxels.block(at(y)).unwrap_or(BlockId::AIR);
                    is_sky_blocker(registry, id)
                })
                .collect();
            let filled = blocks.iter().take_while(|&&blocker| blocker).count() as u16;
            let open = (filled..32).all(|y| {
                voxels.block(at(y)) == Some(BlockId::AIR)
                    && voxels.fluid(at(y)) == Some(BlockId::AIR)
            });
            (filled > 0 && filled < 32 && open).then_some(filled)
        };
        (-2..=1)
            .flat_map(|dy| (-1..=1).flat_map(move |dx| (-1..=1).map(move |dz| (dx, dy, dz))))
            .map(|(dx, dy, dz)| spawn.offset(dx, dy, dz))
            .filter(|&chunk| voxels.chunk(chunk).is_some())
            .flat_map(|chunk| {
                (2..30_u16).flat_map(move |x| (2..30_u16).map(move |z| (chunk, x, z)))
            })
            .filter_map(|(chunk, x, z)| Some((chunk, x, z, filled(chunk, x, z)?)))
            .min_by_key(|&(.., filled)| filled)
            .expect("the surface near the spawn")
    };
    let u = game_voxel::SUB_BLOCK_UNITS;
    let block = chunk.block(LocalPos::new(x, 0, z).unwrap());
    for (seq, y) in (0..i32::from(filled)).rev().enumerate() {
        // Standing on it, the eyes well within reach.
        let dug = BlockPos::new(block.x, block.y + y, block.z);
        net.teleport(SubBlockPos::new(
            dug.x * u + u / 2,
            (dug.y + 1) * u,
            dug.z * u + u / 2,
        ));
        net.step();
        break_and_save(&mut net, seq as u32, dug);
    }
    let loads = net
        .server
        .world()
        .resource::<game_server::world::WorldLoads>()
        .0
        .clone();
    let rows = loads
        .load_sky_blocking(ChunkKey::of(chunk).unwrap())
        .unwrap();
    let (key, row) = rows.first().copied().expect("the chunk's sky row");
    assert_eq!(key, ChunkKey::of(chunk).unwrap());
    let (_, local) = block.split();
    assert!(!row.columns.contains(local.x(), local.z()), "opened now");
    assert!(
        row.generated.contains(local.x(), local.z()),
        "blocked as generated"
    );
    drop(net);
    writer.shutdown().unwrap();
}

/// The world messages the client received from index `from` on.
fn received_since(net: &Net, from: usize) -> Vec<WorldToClient> {
    net.client.world().resource::<Received>().messages[from..].to_vec()
}

/// Steps S4b-6b and S4b-6c, end to end: a client edits a chunk out of the spawn area, walks
/// away past its retained cylinder, the server unloads the chunk (its edit saved and
/// confirmed), the client comes back and receives it again from the world database, with
/// the edit and at the same revision; a later edit there goes
/// out as a `BlockChanged` at the next revision.
#[test]
fn an_edited_chunk_left_behind_unloads_and_comes_back_edited() {
    use game_persistence::{DbSettings, WorldDb};
    use game_server::world::ChunkMessages;
    use game_voxel::{BlockId, ChunkRevision};

    let dir = TempDir::new("unload");
    let interest = Interest::new(2, 1).unwrap();
    let (mut net, writer) = Net::with_database(
        WorldDb::open(&dir.path().join("world.sqlite"), DbSettings::default()).unwrap(),
        NetOptions {
            limits: StreamingLimits {
                interest,
                ..StreamingLimits::default()
            },
            world: WorldLimits {
                unload_delay_ticks: 15,
                ..WorldLimits::default()
            },
            ..NetOptions::default()
        },
    );
    net.own_player();
    let spawn = net.spawn_chunk();
    let far_chunk = spawn.offset(4, -1, 0);
    let far = far_chunk.block(LocalPos::new(16, 14, 16).unwrap());
    net.hold_in(far_chunk);
    net.step_until(|net| server_block(net, far).is_some());
    break_and_save(&mut net, 0, far);
    let revision = net
        .server
        .world()
        .resource::<ChunkMessages>()
        .revision(far_chunk)
        .unwrap();

    // Away, past the retained cylinder: the client is told to unload it, the server drops it.
    let away = ChunkPos::new(far_chunk.x - 12, spawn.y, spawn.z);
    net.hold_in(away);
    net.step_until(|net| !net.server_has(far_chunk) && !net.received().0.contains(&far_chunk));

    // Back: read from the database, the edit included, at the same revision.
    let mark = net.client.world().resource::<Received>().messages.len();
    net.hold_in(far_chunk);
    net.step_until(|net| net.received().0.contains(&far_chunk));
    // Generated again, it would be solid at revision 0: read back from the world database.
    assert_eq!(
        server_block(&net, far),
        Some(BlockId::AIR),
        "the edit is back"
    );
    let sent = received_since(&net, mark)
        .into_iter()
        .find_map(|message| match message {
            WorldToClient::ChunkData { pos, revision, .. } if pos == far_chunk => Some(revision),
            _ => None,
        });
    assert_eq!(
        sent,
        Some(revision),
        "sent again at the revision it was unloaded at"
    );

    // A later edit there: the next revision.
    let mark = net.client.world().resource::<Received>().messages.len();
    let again = far_chunk.block(LocalPos::new(16, 13, 16).unwrap());
    send_break(&mut net, 1, again);
    let next = ChunkRevision(revision.0.wrapping_add(1));
    net.step_until(|net| {
        received_since(net, mark).iter().any(|message| {
            matches!(
                message,
                WorldToClient::BlockChanged { pos, revision, .. } if *pos == again && *revision == next
            )
        })
    });
    drop(net);
    writer.shutdown().unwrap();
}

/// The intent reader queues at most the per-frame cap of a link's edit requests
/// (`MAX_EDIT_REQUESTS_PER_FRAME`); the rest is dropped unanswered and counted on the link's
/// limiter, and every queued request is answered by the edit systems.
#[test]
fn edit_requests_past_the_frame_cap_are_dropped_and_the_others_answered() {
    use game_server::edit::{EditLimiter, MAX_EDIT_REQUESTS_PER_FRAME};

    let mut net = Net::new();
    net.step_until(|net| session_player(net).is_some());
    let cap = u32::try_from(MAX_EDIT_REQUESTS_PER_FRAME).unwrap();
    let sent = cap + 4;
    // In one frame (one packet, delivered whole by the in-memory link), far out of reach:
    // each read one is refused, and answered.
    for seq in 0..sent {
        send_break(&mut net, seq, game_voxel::BlockPos::new(1_000, 40, 1_000));
    }
    let answered = |net: &Net| -> Vec<u32> {
        let mut seqs: Vec<u32> = net
            .client
            .world()
            .resource::<Received>()
            .messages
            .iter()
            .filter_map(|m| match m {
                WorldToClient::EditAck { seq, .. } => Some(*seq),
                _ => None,
            })
            .collect();
        seqs.sort_unstable();
        seqs
    };
    net.step_until(|net| answered(net).len() >= MAX_EDIT_REQUESTS_PER_FRAME);
    net.steps(5);
    assert_eq!(
        answered(&net),
        (0..cap).collect::<Vec<_>>(),
        "the first ones answered, the rest never"
    );
    let limiter = net.server.world().get::<EditLimiter>(net.link).unwrap();
    assert_eq!((limiter.rejected, limiter.dropped), (cap, sent - cap));
}

/// ADR 0041: a request sent again, or an older one, is read as none: dropped, counted, never
/// answered twice; the next one is.
#[test]
fn an_edit_request_sent_again_is_dropped() {
    use game_server::edit::EditLimiter;

    let mut net = Net::new();
    net.step_until(|net| session_player(net).is_some());
    let far = game_voxel::BlockPos::new(1_000, 40, 1_000);
    let answered = |net: &Net| -> Vec<u32> {
        let received = net.client.world().resource::<Received>();
        received
            .messages
            .iter()
            .filter_map(|message| match message {
                WorldToClient::EditAck { seq, .. } => Some(*seq),
                _ => None,
            })
            .collect()
    };
    for seq in [4, 4, 3, 5] {
        send_break(&mut net, seq, far);
        net.steps(5);
    }
    net.step_until(|net| answered(net).contains(&5));
    assert_eq!(answered(&net), [4, 5]);
    let world = net.server.world_mut();
    let dropped: Vec<u32> = world
        .query::<&EditLimiter>()
        .iter(world)
        .map(|limiter| limiter.dropped)
        .collect();
    assert_eq!(dropped, [2]);
}

/// A link cut off for confirming nothing: its edit requests are read and dropped, the world is
/// not changed and nothing is answered. Failed before: the block was broken and an `EditAck`
/// went to the client, one more message for lightyear to hold, for each request.
#[test]
fn an_edit_of_a_link_cut_off_changes_nothing_and_is_not_answered() {
    use game_server::edit::EditLimiter;
    use game_voxel::{BlockId, BlockPos};

    let mut net = Net::with(NetOptions::near());
    net.own_player();
    let (_, feet) = net.server_players()[0];
    let feet = feet.0.block();
    let below = BlockPos::new(feet.x, feet.y - 1, feet.z);
    let answers = |net: &Net| {
        let received = net.client.world().resource::<Received>();
        let ack = |m: &&WorldToClient| matches!(m, WorldToClient::EditAck { .. });
        received.messages.iter().filter(ack).count()
    };
    let counted = |net: &Net| {
        let limiter = net.server.world().get::<EditLimiter>(net.link).unwrap();
        (limiter.accepted, limiter.rejected, limiter.dropped)
    };
    net.cut_off();
    let before = server_block(&net, below);
    assert!(before.is_some_and(|block| block != BlockId::AIR));
    send_break(&mut net, 0, below);
    net.step_until(|net| counted(net) != (0, 0, 0));
    net.steps(5);
    assert_eq!(counted(&net), (0, 0, 1), "read, dropped and counted");
    assert_eq!(server_block(&net, below), before);
    assert_eq!(answers(&net), 0);
}

/// The world stops saving during the run: the players in game are told, once (until now the edits
/// were refused without a word, and the player went on for nothing).
#[test]
fn the_players_are_told_once_when_the_world_stops_saving() {
    use game_persistence::{
        Checkpoint, ChunkBlob, ChunkKey, DbSettings, Request, TickBatch, WorldDb,
    };
    use game_protocol::{ChunkPayload, EditResult};
    use game_server::world::{ChunkSaves, WorldDatabase};
    use game_voxel::{BlockId, BlockPos, ChunkRevision};

    fn told(net: &Net) -> usize {
        let received = net.client.world().resource::<Received>();
        let is_told = |message: &&WorldToClient| matches!(message, WorldToClient::SavesStopped);
        received.messages.iter().filter(is_told).count()
    }
    fn refused(net: &Net, number: u32) -> bool {
        let received = net.client.world().resource::<Received>();
        received.messages.iter().any(|message| {
            matches!(
                message,
                WorldToClient::EditAck { seq, result: EditResult::Rejected { .. } }
                    if *seq == number
            )
        })
    }

    let dir = TempDir::new("told-unsaved");
    let db = WorldDb::open(&dir.path().join("world.sqlite"), DbSettings::default()).unwrap();
    let (mut net, writer) = Net::with_database(db, NetOptions::default());
    net.own_player();
    let (_, feet) = net.server_players()[0];
    let below = feet.0.block();
    let floor = BlockPos::new(below.x, below.y - 1, below.z);
    assert_eq!(told(&net), 0, "the world saves");

    // A tick the database refuses halts its journal: the next real one halts the saves.
    let twice = Checkpoint {
        chunk: ChunkKey::of(ChunkPos::new(0, 0, 0)).unwrap(),
        revision: ChunkRevision(1),
        blob: ChunkBlob::from_payload(&ChunkPayload::Uniform(BlockId(1))).unwrap(),
        parts: None,
        fluids: None,
    };
    let refused_tick = TickBatch {
        checkpoints: vec![twice.clone(), twice],
        ..TickBatch::default()
    };
    net.server
        .world_mut()
        .resource_mut::<WorldDatabase>()
        .0
        .try_send(Request::CommitTick(refused_tick))
        .unwrap();
    send_break(&mut net, 0, floor);
    net.step_until(|net| told(net) > 0);
    assert!(net.server.world().resource::<ChunkSaves>().halted());

    net.steps(game_sim::EDIT_COOLDOWN_TICKS as usize);
    let deeper = BlockPos::new(floor.x, floor.y - 1, floor.z);
    send_break(&mut net, 1, deeper);
    net.step_until(|net| refused(net, 1));
    net.steps(20);
    assert_eq!(told(&net), 1, "once");
    drop(net);
    // What failed is in the log: only the thread's end matters here.
    let _ = writer.shutdown();
}

/// ADR 0041, end to end: the server refuses what a link's rights do not allow, whatever the
/// client asks. A visitor breaks nothing, nor does who may only interact; the same request is
/// accepted once the link may build (so it was the rights, and not another rule, and building is
/// not taken for interacting).
#[test]
fn a_visitor_breaks_nothing() {
    use game_persistence::{IdentityProvider, StoredCapability, StoredGrants};
    use game_protocol::EditResult;
    use game_server::commands::ServerRights;
    use game_voxel::{BlockId, BlockPos};

    let mut net = Net::new();
    net.own_player();
    let (_, feet) = net.server_players()[0];
    let below = feet.0.block();
    let floor = BlockPos::new(below.x, below.y - 1, below.z);
    let before = server_block(&net, floor);
    assert!(before.is_some_and(|block| block != BlockId::AIR));
    let answer = |net: &Net, number: u32| {
        let received = net.client.world().resource::<Received>();
        received.messages.iter().find_map(|message| match message {
            WorldToClient::EditAck { seq, result } if *seq == number => Some(*result),
            _ => None,
        })
    };
    let cases: [(&[&str], bool); 3] = [
        (&[], false),
        (&["mossholm.interact"], false),
        (&["mossholm.build"], true),
    ];
    for (seq, (granted, accepted)) in (0_u32..).zip(cases) {
        let grants = StoredGrants {
            role: Some("visitor".to_owned()),
            capabilities: granted
                .iter()
                .map(|name| StoredCapability {
                    name: (*name).to_owned(),
                    expires_ms: None,
                })
                .collect(),
        };
        let rights = net.server.world().resource::<ServerRights>().rights_with(
            IdentityProvider::DevClient,
            &grants,
            0,
        );
        net.server.world_mut().entity_mut(net.link).insert(rights);
        // Past the cooldown of the edit before.
        net.steps(game_sim::EDIT_COOLDOWN_TICKS as usize);
        send_break(&mut net, seq, floor);
        net.step_until(|net| answer(net, seq).is_some());
        let result = answer(&net, seq);
        if accepted {
            assert_eq!(result, Some(EditResult::Accepted), "{granted:?}");
            assert_eq!(server_block(&net, floor), Some(BlockId::AIR));
        } else {
            assert!(
                matches!(result, Some(EditResult::Rejected { .. })),
                "{granted:?}: {result:?}"
            );
            assert_eq!(server_block(&net, floor), before, "{granted:?}");
        }
    }
}

/// The step that settles a tick's edits fails (here it lacks what it reads; a panic, which Bevy
/// catches, ends the same way): the edit applied just before is in no journal. It is not sent, the
/// world stops being saved, and the player is told. Failed before: the change was sent as if it were
/// saved, and the next one of the chunk was journaled after a hole, so the chunk was refused when
/// the world opened again.
#[test]
fn an_edit_whose_tick_failed_is_not_sent_and_stops_the_saves() {
    use game_server::WorldClock;
    use game_server::world::ChunkSaves;
    use game_voxel::{BlockId, BlockPos};

    let mut net = Net::new();
    // As `add_server_plugins` does: a system that fails is logged, never a panic of the server.
    net.server.set_error_handler(bevy::ecs::error::warn);
    net.own_player();
    let (_, feet) = net.server_players()[0];
    let below = feet.0.block();
    let cell = BlockPos::new(below.x, below.y - 1, below.z);
    assert!(net.server.world().resource::<ChunkSaves>().accepts_edits());
    send_break(&mut net, 0, cell);
    net.server.world_mut().remove_resource::<WorldClock>();
    net.step_until(|net| server_block(net, cell) == Some(BlockId::AIR));
    assert!(net.server.world().resource::<ChunkSaves>().halted());

    let received = |net: &Net, wanted: fn(&WorldToClient) -> bool| {
        let received = net.client.world().resource::<Received>();
        received.messages.iter().any(wanted)
    };
    net.step_until(|net| received(net, |m| matches!(m, WorldToClient::SavesStopped)));
    assert!(
        !received(&net, |m| matches!(
            m,
            WorldToClient::BlockChanged { .. } | WorldToClient::EditAck { .. }
        )),
        "a change in no journal is not told"
    );
}
