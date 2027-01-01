//! What the server says of the world, applied: chunks, their unloads, fluids and cell changes,
//! the view distance granted, and what a correct server never sends.

use bevy::prelude::*;
use game_protocol::{ChunkPayload, EncodedChunk, WorldToClient};
use game_voxel::{BlockId, BlockPos, ChunkPos, ChunkRevision};

use super::{CENTER, Net, app_state, one_block_world, uniform};
use crate::AppState;
use crate::net::view_distance::GrantedViewDistance;
use crate::skies::biomes::BiomeMaps;
use crate::terrain::chunks::ChunkEntities;
use crate::terrain::light::TerrainLight;
use crate::terrain::meshing::{MeshQueue, MeshingSettings};
use crate::terrain::sight::ChunkSight;

#[test]
fn received_chunks_are_stored_meshed_and_unloaded() {
    let mut net = Net::new();
    let stone = net.block("mossholm_survival:stone");
    net.send(one_block_world(stone));
    net.step_until(|net| {
        net.client
            .world()
            .resource::<ChunkEntities>()
            .positions()
            .any(|pos| pos == CENTER)
    });
    assert_eq!(net.client_world().chunk_positions().count(), 27);
    assert_eq!(
        net.client_world().block(BlockPos::new(5, 5, 5)),
        Some(stone)
    );
    // The air chunks around it have no faces, hence no mesh; nothing is left to do.
    assert_eq!(net.client.world().resource::<ChunkEntities>().len(), 1);
    assert_eq!(
        net.client.world().resource::<MeshQueue>().counts(),
        (0, 0, 0)
    );

    net.send([WorldToClient::ChunkUnload { pos: CENTER }]);
    net.step_until(|net| net.client_world().chunk_positions().count() == 26);
    assert_eq!(net.client_world().block(BlockPos::new(5, 5, 5)), None);
    assert_eq!(net.client.world().resource::<ChunkEntities>().len(), 0);
    let meshes = net
        .client
        .world_mut()
        .query::<&Mesh3d>()
        .iter(net.client.world())
        .count();
    assert_eq!(meshes, 0, "the mesh entity is despawned");
}

/// What the loading screen waits for comes true with chunks that get no mesh,
/// all air or buried, as with the one that has faces.
#[test]
fn chunks_with_nothing_to_draw_count_as_drawn() {
    let mut net = Net::new();
    let stone = net.block("mossholm_survival:stone");
    let drawn = |net: &Net, pos| {
        let sight = net.client.world().resource::<ChunkSight>();
        sight.is_drawn_around(pos, 8)
    };
    assert!(!drawn(&net, CENTER));
    net.send(one_block_world(stone));
    net.step_until(|net| drawn(net, CENTER));
    assert_eq!(net.client.world().resource::<ChunkEntities>().len(), 1);

    // Far from it, a cube of 5 chunks of one opaque block: the 27 inside are buried.
    let buried = ChunkPos::new(20, 0, 0);
    let cube = (0..125).map(|i| buried.offset(i % 5 - 2, i / 25 - 2, i / 5 % 5 - 2));
    net.send(cube.map(|pos| uniform(pos, stone)));
    net.step_until(|net| drawn(net, buried));
    assert_eq!(net.client.world().resource::<ChunkEntities>().len(), 1);
}

/// Unloads are done a few per frame (never a crossing's hundreds at once), and a chunk sent
/// again after its unload (newer: same ordered channel) cancels the pending unload.
#[test]
fn unloads_are_paced_and_a_newer_chunk_cancels_its_unload() {
    let mut net = Net::new();
    net.client.insert_resource(MeshingSettings {
        min_arrivals_per_frame: 10,
        max_unloads_per_frame: 10,
        ..MeshingSettings::default()
    });
    let row: Vec<ChunkPos> = (0..100).map(|x| ChunkPos::new(x, 0, 0)).collect();
    net.send(row.iter().map(|&pos| uniform(pos, BlockId::AIR)));
    net.step_until(|net| net.client_world().chunk_positions().count() == row.len());
    let kept = row[50];
    net.send(row.iter().map(|&pos| WorldToClient::ChunkUnload { pos }));
    net.send([uniform(kept, BlockId::AIR)]);
    let mut counts = Vec::new();
    net.step_until(|net| {
        let count = net.client_world().chunk_positions().count();
        counts.push(count);
        count == 1
    });
    for pair in counts.windows(2) {
        assert!(pair[0].saturating_sub(pair[1]) <= 10, "{counts:?}");
    }
    let left: Vec<_> = net.client_world().chunk_positions().collect();
    assert_eq!(left, [kept]);
    assert_eq!(
        net.client
            .world()
            .resource::<crate::net::world_sync::WorldInbox>()
            .pending_unloads(),
        0
    );
}

#[test]
fn invalid_chunks_are_dropped_and_the_stream_goes_on() {
    let mut net = Net::new();
    let marker = ChunkPos::new(3, 0, 0);
    net.send([
        uniform(ChunkPos::new(0, -10_000, 0), BlockId::AIR),
        WorldToClient::ChunkData {
            pos: ChunkPos::new(2, 0, 0),
            revision: ChunkRevision(0),
            payload: ChunkPayload::Encoded(EncodedChunk::try_from(vec![0xFF; 100]).unwrap()),
            parts: None,
            sky: game_protocol::SkyMask::Open,
            fluids: None,
            biomes: game_protocol::ChunkBiomes::default(),
        },
        // Unloading an unknown chunk is not an error (ADR 0014).
        WorldToClient::ChunkUnload {
            pos: ChunkPos::new(4, 0, 0),
        },
        // Same ordered channel: once it is stored, the ones before it were handled.
        uniform(marker, BlockId::AIR),
    ]);
    net.step_until(|net| net.client_world().chunk_positions().count() > 0);
    let stored: Vec<_> = net.client_world().chunk_positions().collect();
    assert_eq!(stored, [marker]);
}

/// The biomes of a column of chunks come with its chunks and go with the last of them, and with
/// the world.
#[test]
fn the_biomes_follow_the_chunks_held() {
    let mut net = Net::new();
    let (low, high) = (ChunkPos::new(0, 0, 0), ChunkPos::new(0, 1, 0));
    let of = |pos, biome| {
        let mut message = uniform(pos, BlockId::AIR);
        if let WorldToClient::ChunkData { biomes, .. } = &mut message {
            *biomes = game_protocol::ChunkBiomes::Uniform(biome);
        }
        message
    };
    let here = |net: &Net| {
        let maps = net.client.world().resource::<BiomeMaps>();
        maps.at(5, 5)
    };
    // A biome past the sky's list is one it does not name: nothing to refuse.
    net.send([of(low, 3), of(high, 250)]);
    net.step_until(|net| here(net) == Some(250));
    net.send([WorldToClient::ChunkUnload { pos: low }]);
    for _ in 0..20 {
        net.step();
    }
    assert_eq!(here(&net), Some(250));
    net.send([WorldToClient::ChunkUnload { pos: high }]);
    net.step_until(|net| here(net).is_none());
}

/// The server's view distance answer becomes the granted view distance (the fog's), the
/// latest answer winning.
#[test]
fn the_view_distance_answer_is_recorded() {
    let mut net = Net::new();
    let granted = |net: &Net| net.client.world().resource::<GrantedViewDistance>().0;
    assert_eq!(granted(&net), None, "no answer from this test server yet");
    net.send([
        WorldToClient::ViewDistance { chunks: 5 },
        WorldToClient::ViewDistance { chunks: 12 },
    ]);
    net.step_until(|net| granted(net) == Some(12));
    net.step();
    assert_eq!(granted(&net), Some(12), "the latest answer stays");
}

/// ADR 0012, decision D11: the registry is the server's, so a block id outside
/// it, in a chunk, a block change or an edit refusal, is invalid server data: nothing of it is written, nothing
/// after it is applied, and the client disconnects itself.
#[test]
fn a_block_id_outside_the_registry_disconnects_the_client() {
    use lightyear::prelude::client::Disconnected;

    for case in [
        "chunk",
        "block change",
        "edit refusal",
        "cell change",
        "fluid change",
        "refusal's fluid",
        "refusal's second part",
    ] {
        let mut net = Net::new();
        let stone = net.block("mossholm_survival:stone");
        net.send(one_block_world(stone));
        net.step_until(|net| net.client_world().block(BlockPos::new(5, 5, 5)) == Some(stone));
        let unknown = BlockId(u16::try_from(net.registry.len()).unwrap());
        let after = ChunkPos::new(10, 0, 0);
        let invalid = match case {
            "chunk" => uniform(ChunkPos::new(9, 0, 0), unknown),
            "block change" => WorldToClient::BlockChanged {
                pos: BlockPos::new(5, 5, 5),
                block: unknown,
                revision: ChunkRevision(1),
            },
            "edit refusal" => WorldToClient::EditAck {
                seq: 0,
                result: game_protocol::EditResult::Rejected {
                    pos: BlockPos::new(5, 5, 5),
                    actual: unknown,
                    actual_second: BlockId::AIR,
                    actual_fluid: BlockId::AIR,
                },
            },
            // A second part is checked like a block.
            "cell change" => WorldToClient::CellChanged {
                pos: BlockPos::new(5, 5, 5),
                first: stone,
                second: unknown,
                revision: ChunkRevision(1),
            },
            // And a fluid.
            "fluid change" => WorldToClient::FluidsChanged {
                chunk: CENTER,
                revision: ChunkRevision(1),
                cells: fluid_cells(&[(BlockPos::new(1, 1, 1), unknown)]),
            },
            "refusal's fluid" => WorldToClient::EditAck {
                seq: 0,
                result: game_protocol::EditResult::Rejected {
                    pos: BlockPos::new(5, 5, 5),
                    actual: BlockId::AIR,
                    actual_second: BlockId::AIR,
                    actual_fluid: unknown,
                },
            },
            _ => WorldToClient::EditAck {
                seq: 0,
                result: game_protocol::EditResult::Rejected {
                    pos: BlockPos::new(5, 5, 5),
                    actual: stone,
                    actual_second: unknown,
                    actual_fluid: BlockId::AIR,
                },
            },
        };
        net.send([invalid, uniform(after, BlockId::AIR)]);
        net.step_until(|net| {
            net.client
                .world()
                .get::<Disconnected>(net.client_entity)
                .is_some()
        });
        // Checked in the frame of the disconnection, before the session's reset.
        let world = net.client_world();
        assert!(world.chunk(ChunkPos::new(9, 0, 0)).is_none());
        assert!(world.chunk(after).is_none(), "nothing after it is applied");
        assert_eq!(world.block(BlockPos::new(5, 5, 5)), Some(stone));
        // A lost connection ends the session (ADR 0028): back to the title, world reset.
        net.step_until(|net| app_state(&net.client) == AppState::Title);
        assert_eq!(net.client_world().len(), 0);
        // The cause the client found, not the disconnection it led to (the first wins).
        let notice = net.client.world().resource::<crate::MenuNotice>();
        assert!(
            notice.0.contains("invalid world data"),
            "{case}: {notice:?}"
        );
    }
}

/// A host that ignores the window is left, the player told why, before it takes all the memory.
/// Failed before: the queue had no bound.
#[test]
fn a_server_that_floods_the_inbox_is_left() {
    let mut net = Net::new();
    net.client.insert_resource(MeshingSettings {
        max_inbox_mib: 1,
        arrival_budget_ms: 0.0,
        min_arrivals_per_frame: 1,
        ..MeshingSettings::default()
    });
    // Small on the wire; in memory each takes the room of the largest message, over 128 bytes.
    net.send((0..10_000).map(|x| WorldToClient::ChunkUnload {
        pos: ChunkPos::new(x, 0, 0),
    }));
    net.step_until(|net| app_state(&net.client) == AppState::Title);
    let notice = net.client.world().resource::<crate::MenuNotice>();
    assert!(notice.0.contains("more world data"), "{notice:?}");
}

/// Steps until the client has left the server for sending too much, and returns the most chunks
/// it held on the way.
fn most_held_until_left(net: &mut Net) -> usize {
    let mut most = 0;
    net.step_until(|net| {
        most = most.max(net.client_world().len());
        app_state(&net.client) == AppState::Title
    });
    let notice = net.client.world().resource::<crate::MenuNotice>();
    assert!(notice.0.contains("more world data"), "{notice:?}");
    most
}

/// A host that never unloads what it sends is left at the first chunk past
/// what the view distance it granted can hold; up to there it is an honest one. Failed before:
/// the client kept every chunk it was sent.
#[test]
fn a_server_that_leaves_more_chunks_than_its_view_distance_holds_is_left() {
    let mut net = Net::new();
    // The columns within 2 + 2 chunks of the player's, 32 layers high.
    let most = 49 * 32;
    net.send([WorldToClient::ViewDistance { chunks: 2 }]);
    // Ever farther from the player, in one layer.
    let far = |i: usize| ChunkPos::new((i % 1_000) as i32, 0, (i / 1_000) as i32);
    net.send((0..most).map(|i| uniform(far(i), BlockId::AIR)));
    net.step_until(|net| net.client_world().len() == most);
    for _ in 0..10 {
        net.step();
    }
    assert_eq!(
        app_state(&net.client),
        AppState::Session,
        "still an honest server"
    );
    // A chunk held already is one more message, not one more chunk; one unloaded makes room.
    net.send([
        uniform(far(0), BlockId::AIR),
        WorldToClient::ChunkUnload { pos: far(1) },
        uniform(far(most), BlockId::AIR),
    ]);
    net.step_until(|net| net.client_world().chunk(far(most)).is_some());
    for _ in 0..10 {
        net.step();
    }
    assert_eq!(app_state(&net.client), AppState::Session);
    net.send([uniform(far(most + 1), BlockId::AIR)]);
    assert!(most_held_until_left(&mut net) <= most);
}

/// `count` chunks of one block each, too far from each other to touch, from column `first` on.
fn one_block_chunks(stone: BlockId, first: i32, count: i32) -> Vec<WorldToClient> {
    let mut chunk = game_voxel::ChunkStorage::default();
    chunk.set(BlockPos::new(5, 5, 5).split().1, stone);
    let bytes = EncodedChunk::try_from(chunk.encode_compressed().unwrap()).unwrap();
    (first..first + count)
        .map(|i| WorldToClient::ChunkData {
            pos: ChunkPos::new(i * 2, 0, 0),
            revision: ChunkRevision(0),
            payload: ChunkPayload::Encoded(bytes.clone()),
            parts: None,
            sky: game_protocol::SkyMask::Open,
            fluids: None,
            biomes: game_protocol::ChunkBiomes::default(),
        })
        .collect()
}

/// The light of `chunks` chunks lit cell by cell in one channel: the sky, under their block.
fn sky_bytes(chunks: usize) -> usize {
    chunks * 16 * 1024
}

fn light_bytes(net: &Net) -> usize {
    let light = net.client.world().resource::<TerrainLight>();
    light.heap_bytes()
}

/// Few enough chunks, but heavy ones: their blocks and their light count, and
/// the host is left once they take more than the client gives a world.
#[test]
fn a_server_whose_chunks_take_too_much_memory_is_left() {
    let mut net = Net::new();
    let stone = net.block("mossholm_survival:stone");
    net.client.insert_resource(MeshingSettings {
        max_world_mib: 1,
        arrival_budget_ms: 0.0,
        min_arrivals_per_frame: 8,
        ..MeshingSettings::default()
    });
    net.send(one_block_chunks(stone, 0, 400));
    let most = most_held_until_left(&mut net);
    // About 21 KiB each, the light counted from the frame after: 49 of them, and a frame's.
    assert!((40..=64).contains(&most), "{most} chunks held");
}

/// The memory of chunks the server has unloaded is given back a few chunks a frame: meanwhile
/// the messages wait, and an honest server is not left for what it took back.
#[test]
fn chunks_being_unloaded_make_the_next_ones_wait() {
    let mut net = Net::new();
    let stone = net.block("mossholm_survival:stone");
    net.client.insert_resource(MeshingSettings {
        max_world_mib: 1,
        arrival_budget_ms: 100.0,
        min_arrivals_per_frame: 1,
        max_unloads_per_frame: 1,
        ..MeshingSettings::default()
    });
    let count = 48;
    net.send(one_block_chunks(stone, 0, count));
    net.step_until(|net| light_bytes(net) >= sky_bytes(48));
    assert_eq!(net.client_world().len(), 48);
    // The player is sent far away: everything goes, and as much comes.
    net.send((0..count).map(|i| WorldToClient::ChunkUnload {
        pos: ChunkPos::new(i * 2, 0, 0),
    }));
    net.send(one_block_chunks(stone, 100, count));
    let mut most = 0;
    net.step_until(|net| {
        most = most.max(net.client_world().len());
        assert_eq!(app_state(&net.client), AppState::Session);
        let first_left = net.client_world().chunk(ChunkPos::new(0, 0, 0)).is_none();
        first_left && net.client_world().len() == 48 && light_bytes(net) <= sky_bytes(48)
    });
    assert!(
        most < 96,
        "the new chunks waited for the old ones to go: {most}"
    );
}

/// The unloads wait for their turn, a few per frame: those of chunks never sent would pile up
/// without end.
#[test]
fn an_unload_of_a_chunk_not_held_is_not_kept() {
    let mut net = Net::new();
    net.client.insert_resource(MeshingSettings {
        arrival_budget_ms: 100.0,
        min_arrivals_per_frame: 1,
        max_unloads_per_frame: 1,
        ..MeshingSettings::default()
    });
    net.send((0..100).map(|x| WorldToClient::ChunkUnload {
        pos: ChunkPos::new(x, 0, 0),
    }));
    net.send([uniform(CENTER, BlockId::AIR)]);
    net.step_until(|net| net.client_world().chunk_positions().count() == 1);
    let inbox = net
        .client
        .world()
        .resource::<crate::net::world_sync::WorldInbox>();
    assert_eq!(inbox.pending_unloads(), 0);
}

/// A `FluidsChanged`'s cells.
fn fluid_cells(
    cells: &[(BlockPos, BlockId)],
) -> game_protocol::BoundedList<game_protocol::ChangedCell, { game_protocol::MAX_CHANGED_CELLS }> {
    let cells = cells
        .iter()
        .map(|&(pos, block)| game_protocol::ChangedCell {
            index: u16::try_from(pos.split().1.index()).unwrap(),
            block,
        });
    game_protocol::BoundedList::new(cells.collect()).unwrap()
}

/// ADR 0047: a chunk arrives with its fluids; a block change displaces the fluid of
/// its cell without a message for it, and a break leaves it; `FluidsChanged` writes the layer,
/// its cells each one revision; a fluid the cell cannot hold is dropped and the chunk stale.
#[test]
fn the_servers_fluids_are_applied() {
    let mut net = Net::new();
    let stone = net.block("mossholm_survival:stone");
    let source = net
        .registry
        .resolve_name("mossholm_survival:water")
        .and_then(|full| net.registry.id_of(&full))
        .unwrap();
    let mut messages = one_block_world(stone);
    let mut sea = uniform(CENTER, BlockId::AIR);
    if let WorldToClient::ChunkData { fluids, .. } = &mut sea {
        *fluids = Some(ChunkPayload::Uniform(source));
    }
    messages.push(sea);
    let (a, b, c) = (
        BlockPos::new(1, 1, 1),
        BlockPos::new(2, 1, 1),
        BlockPos::new(3, 1, 1),
    );
    let block = |pos, block, revision| WorldToClient::BlockChanged {
        pos,
        block,
        revision: ChunkRevision(revision),
    };
    messages.extend([
        block(a, stone, 1),
        block(b, stone, 2),
        block(b, BlockId::AIR, 3),
        WorldToClient::FluidsChanged {
            chunk: CENTER,
            revision: ChunkRevision(5),
            cells: fluid_cells(&[(b, source), (c, BlockId::AIR)]),
        },
    ]);
    net.send(messages);
    let revision = |net: &Net| {
        let revisions = net
            .client
            .world()
            .resource::<crate::net::world_sync::ChunkRevisions>();
        revisions.get(CENTER)
    };
    net.step_until(|net| revision(net) == Some(ChunkRevision(5)));
    let world = net.client_world();
    assert_eq!(
        [a, b, c].map(|pos| world.fluid(pos)),
        [Some(BlockId::AIR), Some(source), Some(BlockId::AIR)]
    );
    assert_eq!(world.fluid(BlockPos::new(9, 9, 9)), Some(source));
    let stale = |net: &Net| {
        let revisions = net
            .client
            .world()
            .resource::<crate::net::world_sync::ChunkRevisions>();
        revisions.stale().contains(&CENTER)
    };
    assert!(!stale(&net));

    // Into the stone at `a`, and a block that is no fluid at `c`: neither is written.
    for (pos, fluid) in [(a, source), (c, stone)] {
        net.send([WorldToClient::FluidsChanged {
            chunk: CENTER,
            revision: ChunkRevision(6),
            cells: fluid_cells(&[(pos, fluid)]),
        }]);
    }
    net.step_until(|net| stale(net));
    for _ in 0..5 {
        net.step();
    }
    let world = net.client_world();
    assert_eq!(
        [a, c].map(|pos| world.fluid(pos)),
        [Some(BlockId::AIR); 2],
        "nothing the cells cannot hold is written"
    );
}

/// A `CellChanged` whose two known parts make no cell (two stone blocks) is
/// dropped: the cell keeps its block, the connection lives, and later messages apply.
#[test]
fn a_cell_change_with_parts_that_make_no_cell_is_dropped() {
    let mut net = Net::new();
    let stone = net.block("mossholm_survival:stone");
    net.send(one_block_world(stone));
    net.step_until(|net| net.client_world().block(BlockPos::new(5, 5, 5)) == Some(stone));
    let after = ChunkPos::new(10, 0, 0);
    net.send([
        WorldToClient::CellChanged {
            pos: BlockPos::new(5, 5, 5),
            first: stone,
            second: stone,
            revision: ChunkRevision(1),
        },
        uniform(after, BlockId::AIR),
    ]);
    net.step_until(|net| net.client_world().chunk(after).is_some());
    let world = net.client_world();
    assert_eq!(
        world.cell(BlockPos::new(5, 5, 5)),
        Some(game_voxel::Cell::single(stone))
    );
}

/// The server said that the world no longer saves: the client knows it for the rest of the session
/// (`menu::notices` shows it) and plays on; the next session starts without it.
#[test]
fn a_world_that_no_longer_saves_is_known_until_the_session_ends() {
    use crate::session::SavesStopped;

    let mut net = Net::new();
    let stone = net.block("mossholm_survival:stone");
    let told = |net: &Net| net.client.world().contains_resource::<SavesStopped>();
    assert!(!told(&net));
    let mut messages = vec![WorldToClient::SavesStopped];
    messages.extend(one_block_world(stone));
    net.send(messages);
    // What follows it is applied: the player can go on looking around.
    net.step_until(|net| net.client_world().block(BlockPos::new(5, 5, 5)) == Some(stone));
    assert!(told(&net));
    assert_eq!(app_state(&net.client), AppState::Session);
    net.client.world_mut().trigger(crate::LeaveSession);
    net.step_until(|net| app_state(&net.client) == AppState::Title);
    assert!(!told(&net));
}

/// What the server says beside the blocks reaches the resource of whoever shows it, in the order said; what this
/// client has nobody to show is passed over, and the blocks that follow are applied.
#[test]
fn what_is_said_beside_the_blocks_reaches_who_shows_it() {
    use crate::net::emotes::OfferedEmotes;
    use crate::net::players::PlayersHarmPlayers;
    use crate::net::{BreaksTold, LyingTold, ParticlesTold, SoundsTold};
    use crate::session::{Died, ModNotices, ToldGauges};
    use game_protocol::{
        BoundedList, BoundedText, ContentName, DeathLine, DeathPart, EffectName, EmoteName,
        GaugeNow, GaugesNow, ItemBroke, ParticlesStarted, SoundName, SoundStarted, StartsAt,
    };

    let mut net = Net::new();
    let at = StartsAt::Block(BlockPos::new(1, 2, 3));
    let particles = |name: &str| ParticlesStarted {
        effect: EffectName::new(name).unwrap(),
        at,
    };
    let sound = SoundStarted {
        sound: SoundName::new("ns:sound").unwrap(),
        at,
    };
    let broke = ItemBroke {
        item: game_voxel::ItemTypeId(3),
        at: game_voxel::SubBlockPos::new(4, 5, 6),
    };
    let gauges = |value| GaugesNow {
        tick: 7,
        gauges: BoundedList::new(vec![GaugeNow {
            gauge: 0,
            value,
            rate: 0,
            max: 9_000,
        }])
        .unwrap(),
    };
    let emote = EmoteName::new("ns:emote").unwrap();
    let line = DeathLine {
        what: DeathPart::Ended {
            status: ContentName::new("ns:status").unwrap(),
        },
        ago_s: 3,
    };
    let said = || {
        vec![
            WorldToClient::Particles(particles("ns:one")),
            WorldToClient::Particles(particles("ns:two")),
            WorldToClient::Sound(sound.clone()),
            WorldToClient::ItemBroke(broke),
            WorldToClient::PlayersHarmPlayers(true),
            WorldToClient::Notice {
                text: BoundedText::new("a line").unwrap(),
                seconds: 60,
            },
            WorldToClient::EmotesOffered {
                emotes: BoundedList::new(vec![emote.clone()]).unwrap(),
            },
            WorldToClient::Gauges(gauges(1_000)),
            WorldToClient::Gauges(gauges(2_000)),
            WorldToClient::Died {
                words: BoundedText::new("ns.death"),
                lines: BoundedList::new(vec![line.clone()]).unwrap(),
            },
        ]
    };
    // Nobody to show any of it yet.
    net.client.world_mut().remove_resource::<ParticlesTold>();
    let first = ChunkPos::new(10, 0, 0);
    let mut messages = said();
    messages.push(uniform(first, BlockId::AIR));
    net.send(messages);
    net.step_until(|net| net.client_world().chunk(first).is_some());
    assert!(!net.client.world().contains_resource::<ParticlesTold>());

    net.client
        .insert_resource(ParticlesTold::default())
        .insert_resource(SoundsTold::default())
        .insert_resource(BreaksTold::default())
        .insert_resource(LyingTold::default())
        .insert_resource(PlayersHarmPlayers::default())
        .insert_resource(ModNotices::default())
        .insert_resource(OfferedEmotes::default())
        .insert_resource(ToldGauges::default())
        .insert_resource(Died::default());
    let second = ChunkPos::new(11, 0, 0);
    let mut messages = said();
    messages.push(uniform(second, BlockId::AIR));
    net.send(messages);
    net.step_until(|net| net.client_world().chunk(second).is_some());
    let now = net.client.world().resource::<Time>().elapsed();
    let world = net.client.world_mut();
    assert_eq!(
        world.resource_mut::<ParticlesTold>().take(),
        [particles("ns:one"), particles("ns:two")]
    );
    assert_eq!(world.resource_mut::<SoundsTold>().take(), [sound]);
    assert_eq!(world.resource_mut::<BreaksTold>().take(), [broke]);
    assert!(world.resource::<PlayersHarmPlayers>().0);
    let notices = world.resource::<ModNotices>();
    assert_eq!(notices.shown(now).collect::<Vec<_>>(), ["a line"]);
    assert_eq!(world.resource::<OfferedEmotes>().0, Some(vec![emote]));
    assert_eq!(world.resource::<ToldGauges>().0, Some(gauges(2_000)));
    let died = world.resource::<Died>();
    assert_eq!(died.words.as_deref(), Some("ns.death"));
    assert_eq!(died.lines, [line]);
}
