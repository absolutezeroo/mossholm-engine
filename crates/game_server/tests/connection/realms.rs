//! Two players at the same place of two realms of one server (ADR 0109), over real links and in a world that is kept: each
//! is shown its own realm, and nothing that happens in one is told, done or saved in the other. Both realms are the same
//! land: what would mix them up finds the same blocks at the same numbers.

use std::path::Path;
use std::sync::Arc;

use bevy::prelude::*;
use game_persistence::{RealmId, WriterThread};
use game_protocol::{CommandOutcome, Edit, EditResult, PlayerId, WorldToClient};
use game_server::{
    ChunkGenerator, ChunkSaves, InRealm, MainState as _, PackScript, Placing, PlayerInterest,
    RealmBlocks, RealmLand, SessionPlayer, SpawnPoint, TileGenerator, insert_scripts, open_land,
};
use game_sim::{EDIT_COOLDOWN_TICKS, SimPos};
use game_voxel::{BlockId, BlockPos};
use game_worldgen::WorldGenerator;
use lightyear::prelude::Replicated;
use lightyear::prelude::client::Disconnect;

use crate::items::{close, command, open, unconfirmed};
use crate::support::pair::{answer, request};
use crate::support::{
    CreaturesReceived, Guest, Net, Received, TempDir, WORLD_SEED, registry, send, server_block,
    worldgen,
};

fn beside() -> RealmId {
    RealmId::new(3).unwrap()
}

/// Opens the realm [`beside`] the main one, on the same land.
fn open_beside(net: &mut Net) -> Entity {
    let registry = registry();
    let fluids = game_content::test_support::shipped_fluids();
    let generator = || {
        let land = worldgen(&registry);
        Arc::new(WorldGenerator::with_fluids(WORLD_SEED, &land, &registry, &fluids).unwrap())
    };
    let world = net.server.world_mut();
    let spawn = *world.main_state::<SpawnPoint>().unwrap();
    let land = RealmLand {
        generator: ChunkGenerator::new(generator()),
        tiles: TileGenerator::new(generator()),
        spawn,
    };
    open_land(world, beside(), land)
}

/// The entity and the number of the player that is not `host`.
fn other(net: &mut Net, host: PlayerId) -> (Entity, PlayerId) {
    let world = net.server.world_mut();
    (world.query::<(Entity, &SessionPlayer)>().iter(world))
        .map(|(entity, session)| (entity, session.player))
        .find(|&(_, player)| player != host)
        .unwrap()
}

/// `guest` leaves, and its row is written.
fn leave(net: &mut Net, guest: &mut Guest, player: PlayerId) {
    let entity = guest.entity;
    guest.app.world_mut().trigger(Disconnect { entity });
    guest.step_until(net, "the guest leaves", |net, _| {
        net.server_players().len() == 1 && !unconfirmed(net, player)
    });
}

/// Two players in the world at `path`.
struct Apart {
    net: Net,
    writer: WriterThread,
    guest: Guest,
    /// The host's player, in the main realm, then the guest's, in the other.
    players: [PlayerId; 2],
    /// The entity of the guest's.
    there: Entity,
    /// That of its realm.
    realm: Entity,
    /// A cell of the ground beside where both stand.
    ground: BlockPos,
}

impl Apart {
    /// The guest was saved in the realm beside, or is the first time the world at `path` is opened.
    fn open(path: &Path) -> Self {
        if !path.exists() {
            let (mut net, writer, host) = open(path);
            let mut guest = Guest::join(&mut net);
            let (entity, player) = other(&mut net, host);
            let mut joined = net.server.world_mut().entity_mut(entity);
            joined.insert(InRealm(beside()));
            leave(&mut net, &mut guest, player);
            close(net, writer, host);
        }
        let (mut net, writer, host) = open(path);
        let realm = open_beside(&mut net);
        let mut guest = Guest::join(&mut net);
        let (there, player) = other(&mut net, host);
        let feet = net.server.world().get::<SimPos>(there).unwrap().0.block();
        let ground = BlockPos::new(feet.x + 1, feet.y - 1, feet.z);
        guest.step_until(
            &mut net,
            "both stand there, the land around them shown",
            |net, guest| {
                let world = net.server.world_mut();
                let placed = world.query::<&Placing>().iter(world).next().is_none();
                let shown = [&net.client, &guest.app].into_iter().all(|app| {
                    let held = &app.world().resource::<Received>().held;
                    held.contains(&ground.chunk())
                });
                placed && shown
            },
        );
        Self {
            net,
            writer,
            guest,
            players: [host, player],
            there,
            realm,
            ground,
        }
    }

    fn steps(&mut self, ticks: usize) {
        for _ in 0..ticks {
            self.guest.step(&mut self.net);
        }
    }

    /// What is in `cell` of the main realm, then of the other.
    fn blocks(&self, cell: BlockPos) -> [Option<BlockId>; 2] {
        let beside = self.net.server.world().get::<RealmBlocks>(self.realm);
        [server_block(&self.net, cell), beside.unwrap().block(cell)]
    }

    /// The host, or the guest, breaks the block of `cell`, which is granted.
    fn breaks(&mut self, is_guest: bool, seq: u32, cell: BlockPos) {
        self.steps(EDIT_COOLDOWN_TICKS as usize);
        let asked = request(&self.net, seq, Edit::Break { block: cell });
        let (app, client) = if is_guest {
            (&mut self.guest.app, self.guest.entity)
        } else {
            (&mut self.net.client, self.net.client_entity)
        };
        send(app, client, asked);
        let answered =
            |net: &Net, guest: &Guest| answer(if is_guest { &guest.app } else { &net.client }, seq);
        let what = "the break is answered";
        self.guest.step_until(&mut self.net, what, |net, guest| {
            answered(net, guest).is_some()
        });
        assert_eq!(answered(&self.net, &self.guest), Some(EditResult::Accepted));
    }

    /// Both leave, and the file closes with what they did.
    fn close(self) {
        let Self {
            mut net,
            writer,
            mut guest,
            players: [host, player],
            ground,
            ..
        } = self;
        guest.step_until(&mut net, "the two chunks are saved", |net, _| {
            let saves = net.server.world().resource::<ChunkSaves>();
            [RealmId::MAIN, beside()]
                .iter()
                .all(|&realm| !saves.of(realm).is_unconfirmed(ground.chunk()))
        });
        leave(&mut net, &mut guest, player);
        drop(guest);
        close(net, writer, host);
    }
}

/// The cells that `app` was told have changed.
fn changed(app: &App) -> Vec<BlockPos> {
    let messages = &app.world().resource::<Received>().messages;
    (messages.iter())
        .filter_map(|message| match message {
            WorldToClient::BlockChanged { pos, .. } => Some(*pos),
            _ => None,
        })
        .collect()
}

/// How many players `app` was sent, its own included.
fn players_known(app: &mut App) -> usize {
    let world = app.world_mut();
    let mut players = world.query_filtered::<(), (With<SimPos>, With<Replicated>)>();
    players.iter(world).count()
}

#[test]
fn what_happens_in_one_realm_is_neither_told_nor_done_in_the_other() {
    let temp = TempDir::new("realms-apart");
    let path = temp.path().join("world.sqlite");
    let mut two = Apart::open(&path);
    let world = two.net.server.world();
    assert_eq!(world.get::<InRealm>(two.there), Some(&InRealm(beside())));

    // At the same place, and neither sees the other.
    two.steps(10);
    let here = (two.net.server_players().into_iter())
        .map(|(player, _)| player)
        .find(|&player| player != two.there)
        .unwrap();
    let interest = two.net.server.world().resource::<PlayerInterest>();
    assert!(!interest.sees(here, two.there) && !interest.sees(two.there, here));
    assert_eq!(players_known(&mut two.net.client), 1);
    assert_eq!(players_known(&mut two.guest.app), 1);

    // Each breaks a block of its own realm.
    let ground = two.ground;
    let under = BlockPos::new(ground.x, ground.y - 1, ground.z);
    let [was, same] = two.blocks(ground);
    assert!(was.is_some_and(|block| block != BlockId::AIR) && was == same);
    let below = two.blocks(under)[0];
    two.breaks(false, 1, ground);
    assert_eq!(two.blocks(ground), [Some(BlockId::AIR), was]);
    two.breaks(true, 1, ground);
    assert_eq!(two.blocks(ground), [Some(BlockId::AIR); 2]);
    two.breaks(true, 2, under);
    assert_eq!(two.blocks(under), [below, Some(BlockId::AIR)]);

    // What is asked for in the main one is there, and shown there.
    let made = command(&mut two.net, 1, "creature hen 2");
    assert!(matches!(made, CommandOutcome::Done(_)), "{made:?}");
    let sound = command(&mut two.net, 2, "sound a:b");
    assert!(matches!(sound, CommandOutcome::Done(_)), "{sound:?}");
    two.steps(20);
    let creatures = |app: &App| app.world().resource::<CreaturesReceived>().0.len();
    assert!(creatures(&two.net.client) > 0);
    assert_eq!(creatures(&two.guest.app), 0);
    let heard = |app: &App| {
        let messages = &app.world().resource::<Received>().messages;
        (messages.iter())
            .filter(|message| matches!(message, WorldToClient::Sound(_)))
            .count()
    };
    assert_eq!([heard(&two.net.client), heard(&two.guest.app)], [1, 0]);
    assert_eq!(changed(&two.net.client), [ground]);
    assert_eq!(changed(&two.guest.app), [ground, under]);
    two.close();

    // And each has its own after a restart: the guest in its realm, the blocks as each left them.
    let mut two = Apart::open(&path);
    let world = two.net.server.world();
    assert_eq!(world.get::<InRealm>(two.there), Some(&InRealm(beside())));
    assert_eq!(two.blocks(ground), [Some(BlockId::AIR); 2]);
    assert_eq!(two.blocks(under), [below, Some(BlockId::AIR)]);
    two.steps(1);
    two.close();
}

/// A script hears of the main realm alone: of a player of another it is told no place, and it puts nobody back from there.
#[test]
fn a_script_is_told_no_place_of_another_realm() {
    let temp = TempDir::new("realms-script");
    let mut two = Apart::open(&temp.path().join("world.sqlite"));
    let guest = two.players[1].get();
    let script = PackScript {
        name: "ns:test".to_owned(),
        // The host's break alone is heard: each puts its block back, once what it asked is refused.
        source: format!(
            r#"local broken
            blocks.on_broken(function(event)
                assert(event.player ~= {guest})
                assert(players.position(event.player) ~= nil)
                assert(players.position({guest}) == nil)
                broken = event
                players.teleport({guest}, event.at)
            end)
            server.on_refused(function(event)
                assert(event.why == "the player is in another realm")
                blocks.set(broken.at, broken.block)
            end)"#
        ),
        data_version: 0,
    };
    insert_scripts(&mut two.net.server, &[script], &[]);
    let ground = two.ground;
    let was = two.blocks(ground)[0];
    let stood = *two.net.server.world().get::<SimPos>(two.there).unwrap();
    two.breaks(true, 1, ground);
    two.steps(20);
    assert_eq!(two.blocks(ground), [was, Some(BlockId::AIR)]);
    two.breaks(false, 1, ground);
    let what = "the script puts the block back";
    (two.guest).step_until(&mut two.net, what, |net, _| changed(&net.client).len() == 2);
    assert_eq!(two.blocks(ground), [was, Some(BlockId::AIR)]);
    let stands = two.net.server.world().get::<SimPos>(two.there).unwrap();
    assert_eq!(stands.0.x, stood.0.x);
    two.close();
}
