//! The far view: tiles streamed nearest first, bounds, edits reaching every level.

use game_net::IntentChannel;
use game_protocol::{ClientIntent, FarToClient};
use game_server::MainState as _;
use game_server::{
    FarLimits, FarWorks, Interest, ServerSurface, SpawnPoint, StreamingLimits, TileGenerator,
    TileStream,
};
use game_voxel::{SubBlockPos, SurfaceTile, far::TileKey};
use game_worldgen::WorldGenerator;
use lightyear::prelude::MessageSender;

use crate::support::{
    FarReceived, Net, NetOptions, break_and_save, registry, server_block, worldgen,
};

impl Net {
    /// Client: sends `SetFarView { chunks }`.
    fn far_view(&mut self, chunks: u8) {
        self.client
            .world_mut()
            .get_mut::<MessageSender<ClientIntent>>(self.client_entity)
            .unwrap()
            .send::<IntentChannel>(ClientIntent::SetFarView { chunks });
    }

    /// Client: the far view's messages and tiles.
    fn far(&self) -> &FarReceived {
        self.client.world().resource::<FarReceived>()
    }

    /// Client: the `FarView` answers received so far, in order.
    fn far_answers(&self) -> Vec<u8> {
        self.far()
            .messages
            .iter()
            .filter_map(|message| match message {
                FarToClient::FarView { chunks } => Some(*chunks),
                _ => None,
            })
            .collect()
    }

    /// Server: the client's far view.
    fn tiles(&self) -> TileStream {
        self.server
            .world()
            .get::<TileStream>(self.link)
            .unwrap()
            .clone()
    }

    /// Server: its far view's surface.
    fn surface(&self) -> &ServerSurface {
        self.server.world().main_state::<ServerSurface>().unwrap()
    }

    /// Whether the client holds every tile the server wants it to have, each at the server's
    /// revision.
    fn holds_far_view(&self) -> bool {
        let tiles = self.tiles();
        let (far, surface) = (self.far(), self.surface());
        !tiles.desired().is_empty()
            && tiles.desired().iter().all(|&key| {
                far.held.get(&key).map(|(revision, _)| *revision) == Some(surface.revision(key))
            })
    }

    /// How far the client's far view is, for a wait's failure.
    fn describe_far(&self) -> String {
        let tiles = self.tiles();
        format!(
            "client holds {} tiles of {} desired; {} sent, {} in flight, {} built, {} building",
            self.far().held.len(),
            tiles.desired().len(),
            tiles.sent,
            tiles.in_flight(),
            self.surface().built,
            self.surface().builds_len()
        )
    }
}

/// A stand-in for the generator's tiles: flat land everywhere (cheap to build).
const FLAT: game_voxel::Top = game_voxel::Top {
    height: 10,
    block: game_voxel::BlockId(1),
};

fn flat_tiles() -> TileGenerator {
    TileGenerator::from_fn(|_| SurfaceTile::from_fn(|_, _| FLAT))
}

/// A client asking for a far view gets the answer, then every tile of it nearest first, each
/// the generator's tile for land nobody edited (level 1: the exact path), and acknowledges
/// them all.
#[test]
fn a_far_view_streams_the_generators_tiles_nearest_first() {
    use game_server::desired_tiles;

    let mut net = Net::new();
    net.own_player();
    let home = net.spawn_chunk();
    net.hold_in(home);
    net.far_view(10);
    net.step_until(|net| !net.far_answers().is_empty());
    assert_eq!(net.far_answers(), [10]);
    net.step_until_or(|net| net.holds_far_view(), Net::describe_far);
    let desired = desired_tiles((home.x, home.z), 10, net.stream().drawn_radius());
    assert_eq!(net.tiles().desired(), desired.as_slice());
    let sent: Vec<TileKey> = net
        .far()
        .messages
        .iter()
        .filter_map(|message| match message {
            FarToClient::Tile { key, .. } => Some(key.key()),
            _ => None,
        })
        .collect();
    assert_eq!(sent, desired, "each tile once, nearest first");
    let registry = registry();
    let generator = WorldGenerator::with_fluids(
        7,
        &worldgen(&registry),
        &registry,
        &game_content::test_support::shipped_fluids(),
    )
    .unwrap();
    for (&key, (revision, tile)) in &net.far().held {
        assert_eq!((key.level(), *revision), (1, 0));
        assert_eq!(
            *tile,
            generator.surface_tile(key, game_worldgen::TilePath::Exact),
            "{key:?}"
        );
    }
    net.steps(5);
    let tiles = net.tiles();
    assert_eq!((tiles.in_flight(), tiles.excess_acks), (0, 0));
    assert_eq!(tiles.acked, tiles.sent);
}

/// INV-30: a world where nobody asks for a far view builds no tile, even when edited.
#[test]
fn an_idle_world_without_far_views_builds_nothing() {
    let mut net = Net::new();
    net.own_player();
    let (_, feet) = net.server_players()[0];
    let below = feet.0.block();
    break_and_save(
        &mut net,
        0,
        game_voxel::BlockPos::new(below.x, below.y - 1, below.z),
    );
    net.steps(90);
    let surface = net.surface();
    let works = net.server.world().resource::<FarWorks>();
    assert_eq!(
        (surface.built, surface.builds_len(), works.cached_len()),
        (0, 0, 0)
    );
    assert!(net.far().messages.is_empty());
    assert_eq!(net.tiles().radius(), 0);
}

/// A modified client: its far view request past the protocol's range is clamped and capped,
/// a flood of tile acks is counted and throttles the link's one byte budget, the window
/// holds, and every tile it gets is one the server chose around its player (it can name
/// none).
#[test]
fn a_hostile_far_view_client_is_clamped_counted_and_throttled() {
    use game_server::desired_tiles;

    let window = 8;
    let mut net = Net::with(NetOptions {
        limits: StreamingLimits {
            ack_abuse_threshold: 40,
            ..StreamingLimits::default()
        },
        far: FarLimits {
            max_radius: 16,
            window,
            ..FarLimits::default()
        },
        tiles: Some(flat_tiles()),
        ..NetOptions::default()
    });
    net.own_player();
    let home = net.spawn_chunk();
    net.hold_in(home);
    net.far_view(255);
    net.step_until(|net| !net.far_answers().is_empty());
    assert_eq!(
        net.far_answers(),
        [16],
        "clamped to 128, capped at the server's"
    );
    assert_eq!(net.tiles().clamped_requests, 1);
    {
        let mut far = net.client.world_mut().resource_mut::<FarReceived>();
        far.auto_ack = false;
        far.flood_ack = Some(u16::try_from(window).unwrap());
    }
    assert!(!net.stream().throttled());
    net.step_until_or(
        |net| {
            let tiles = net.tiles();
            assert!(tiles.in_flight() <= window, "the window holds");
            tiles.abusive()
        },
        Net::describe_far,
    );
    let tiles = net.tiles();
    assert!(tiles.excess_acks + tiles.dropped_acks >= 40);
    assert!(net.stream().throttled(), "the link's budget is throttled");
    let chosen = desired_tiles((home.x, home.z), 16, net.stream().drawn_radius());
    for message in &net.far().messages {
        if let FarToClient::Tile { key, .. } = message {
            assert!(chosen.contains(&key.key()), "{key:?} was not the server's");
        }
    }
}

/// ADR 0046 "Updates": breaking a column's top changes the tiles holding it at every level,
/// once the edit delay has passed; the client gets its tile again at the new revision, with
/// the new top, and a client far from the edit (the same player, moved 40 chunks away: the
/// harness has one client) gets the coarser tile holding it with the edit too.
#[test]
fn an_edit_reaches_the_far_view_as_a_newer_tile_at_every_level() {
    use game_server::tile_columns;
    use game_voxel::{BlockId, BlockPos, SUB_BLOCK_UNITS, Top};

    let mut net = Net::with(NetOptions {
        limits: StreamingLimits {
            interest: Interest::new(2, 1).unwrap(),
            ground_layers: 0,
            ..StreamingLimits::default()
        },
        far: FarLimits {
            max_radius: 48,
            edit_delay_ticks: 30,
            ..FarLimits::default()
        },
        tiles: Some(flat_tiles()),
        ..NetOptions::default()
    });
    net.own_player();
    // A column every level samples: x and z multiples of 16, near the spawn point.
    let spawn = net
        .server
        .world()
        .main_state::<SpawnPoint>()
        .unwrap()
        .0
        .block();
    let (x, z) = (spawn.x.div_euclid(16) * 16, spawn.z.div_euclid(16) * 16);
    let stand = |y: i32| {
        let corner = SubBlockPos::from_block(BlockPos::new(x, y, z));
        SubBlockPos::new(
            corner.x + SUB_BLOCK_UNITS / 2,
            corner.y,
            corner.z + SUB_BLOCK_UNITS / 2,
        )
    };
    let column = BlockPos::new(x, spawn.y, z).chunk();
    net.hold = Some(stand(spawn.y));
    net.step_until(|net| (-1..=1).all(|dy| net.server_has(column.offset(0, dy, 0))));
    let highest = |net: &Net, from: i32| {
        (spawn.y - 64..from)
            .rev()
            .map(|y| BlockPos::new(x, y, z))
            .find(|&pos| server_block(net, pos).is_some_and(|block| block != BlockId::AIR))
    };
    let top = highest(&net, spawn.y + 96).expect("ground under the column");
    net.hold = Some(stand(top.y + 1));
    net.far_view(48);
    net.step_until_or(|net| net.holds_far_view(), Net::describe_far);
    let near = TileKey::containing(1, x, z).unwrap();
    let sample = |key: TileKey| {
        let (ox, oz) = key.origin();
        (
            usize::try_from((x - ox) / key.cell()).unwrap(),
            usize::try_from((z - oz) / key.cell()).unwrap(),
        )
    };
    let (sx, sz) = sample(near);
    assert_eq!(net.far().held[&near], (0, flat_tiles_tile()));
    assert_eq!(net.far().held[&near].1.get(sx, sz), FLAT);

    break_and_save(&mut net, 1, top);
    let below = highest(&net, top.y).expect("a block under the top");
    let expected = Top {
        height: i16::try_from(below.y).unwrap(),
        block: server_block(&net, below).unwrap(),
    };
    let containing: Vec<TileKey> = (1..=4)
        .map(|level| TileKey::containing(level, x, z).unwrap())
        .collect();
    // Not before the delay: edits close together are one rebuild.
    assert!(
        containing
            .iter()
            .all(|&key| net.surface().revision(key) == 0)
    );
    net.step_until(|net| {
        containing
            .iter()
            .all(|&key| net.surface().revision(key) == 1)
    });
    net.step_until_or(
        |net| {
            net.far()
                .held
                .get(&near)
                .is_some_and(|(revision, _)| *revision == 1)
        },
        Net::describe_far,
    );
    assert_eq!(net.far().held[&near].1.get(sx, sz), expected);

    // 40 chunks away, the column is in a coarser tile of the far view, with the edit.
    let up = stand(top.y + 1);
    net.hold = Some(SubBlockPos::new(
        up.x + 40 * 32 * SUB_BLOCK_UNITS,
        up.y,
        up.z,
    ));
    let away = (column.x + 40, column.z);
    net.step_until_or(
        |net| net.tiles().centre() == Some(away) && net.holds_far_view(),
        Net::describe_far,
    );
    let tiles = net.tiles();
    let coarse = *tiles
        .desired()
        .iter()
        .find(|&&key| {
            let ((x0, z0), (x1, z1)) = tile_columns(key);
            (x0..=x1).contains(&column.x) && (z0..=z1).contains(&column.z)
        })
        .expect("the edited column is in the far view");
    assert!(coarse.level() >= 2, "{coarse:?}");
    let (revision, tile) = &net.far().held[&coarse];
    assert_eq!(*revision, 1);
    let (sx, sz) = sample(coarse);
    assert_eq!(tile.get(sx, sz), expected);
    assert!(
        !net.far().held.contains_key(&near),
        "the finer tile was replaced"
    );
}

/// The flat stand-in's tile.
fn flat_tiles_tile() -> SurfaceTile {
    SurfaceTile::from_fn(|_, _| FLAT)
}

/// The client asks for its far view once, when connected, usually while its join still loads
/// (as it asks for its view distance): the request is kept on the link's far view, inserted at
/// `Connected`, and applied and answered once the player spawns, never before.
#[test]
fn a_far_view_asked_during_the_join_is_answered_at_spawn() {
    let (mut net, manual) = Net::with_manual_player_loads(NetOptions {
        tiles: Some(flat_tiles()),
        ..NetOptions::default()
    });
    let load = loop {
        if let Some(load) = manual.next() {
            break load;
        }
        net.steps(1);
    };
    net.far_view(12);
    net.steps(10);
    assert!(net.far_answers().is_empty(), "no player yet");
    assert!(net.far().held.is_empty());
    assert_eq!(net.tiles().requests, 1, "kept on the link");
    load.answer(Ok(game_persistence::PlayerLookup::Absent));
    net.step_until(|net| !net.far_answers().is_empty());
    assert_eq!(net.far_answers(), [12]);
    net.step_until_or(|net| net.holds_far_view(), Net::describe_far);
}
