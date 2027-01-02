//! Two players at the same place of two realms of one server (ADR 0109), over real links and in a world that is kept: each
//! is shown its own realm, and nothing that happens in one is told, done or saved in the other. Both realms are the same
//! land: what would mix them up finds the same blocks at the same numbers.

use std::path::Path;
use std::sync::Arc;

use bevy::prelude::*;
use game_content::realms::{RealmNames, RealmSource, load_realms};
use game_content::worldgen::WorldBiomes;
use game_persistence::{RealmId, WriterThread};
use game_protocol::{CommandOutcome, Edit, EditResult, PlayerId, WorldToClient};
use game_server::{
    ChunkGenerator, ChunkSaves, InRealm, LandColumns, LandMaker, MainState as _, PackScript,
    Placing, PlayerInterest, RealmBlocks, RealmLand, RealmLimits, RealmName, RealmState,
    SessionPlayer, SpawnPoint, TileGenerator, WorldLimits, WorldRealms, insert_scripts, open_land,
    open_realm,
};
use game_sim::{EDIT_COOLDOWN_TICKS, SimPos, Tick};
use game_voxel::{BlockId, BlockPos, CHUNK_SIZE, LandEdge};
use game_worldgen::WorldGenerator;
use lightyear::prelude::Replicated;
use lightyear::prelude::client::Disconnect;

use crate::items::{close, command, open, unconfirmed};
use crate::passage::lines;
use crate::support::pair::{answer, request};
use crate::support::{
    CreaturesReceived, Guest, Net, Received, TempDir, WORLD_SEED, registry, send, server_block,
    worldgen,
};

/// The first that the world's database makes.
fn beside() -> RealmId {
    RealmId::new(1).unwrap()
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
        edge: LandEdge::WORLD,
    };
    open_land(world, beside(), land)
}

/// The entity and the number of the player that is not `host`.
pub(crate) fn other(net: &mut Net, host: PlayerId) -> (Entity, PlayerId) {
    let world = net.server.world_mut();
    (world.query::<(Entity, &SessionPlayer)>().iter(world))
        .map(|(entity, session)| (entity, session.player))
        .find(|&(_, player)| player != host)
        .unwrap()
}

/// `guest` leaves, and its row is written.
pub(crate) fn leave(net: &mut Net, guest: &mut Guest, player: PlayerId) {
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
            // For its name and its number, which are kept: the land below is opened in its place.
            describe_arena(&mut net, 40);
            net.step_until(|net| arena(net).is_some());
            assert_eq!(arena(&mut net), Some(beside()));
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

/// A script whose pack does not say `realms: true` hears of the main realm alone: of a player of another it is told no place, and it puts nobody back from there.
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
        realms: false,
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

/// To a script whose pack does not say `realms: true`, a creature of another realm is one that is not there: it is not told that there
/// is one.
#[test]
fn a_script_is_told_of_no_creature_of_another_realm() {
    let temp = TempDir::new("realms-creature");
    let mut two = Apart::open(&temp.path().join("world.sqlite"));
    let script = |name: &str, realms, source: &str| PackScript {
        name: name.to_owned(),
        source: source.to_owned(),
        data_version: 0,
        realms,
    };
    let scripts = [
        script(
            "ns:knows",
            true,
            r#"blocks.on_broken(function(event)
                local at = event.at
                if at.realm then creatures.spawn("mossholm_survival:hen", { x = at.x, y = at.y + 1, z = at.z, realm = at.realm }) end
            end)"#,
        ),
        // Numbers are counted from 1, in all the realms together.
        script(
            "lone:test",
            false,
            r#"local who, said = nil, {}
            blocks.on_broken(function(event)
                who = event.player
                for id = 1, 9 do creatures.remove(id) end
            end)
            server.on_refused(function(event)
                if not said[event.why] then players.tell(who, event.why) end
                said[event.why] = true
            end)"#,
        ),
    ];
    insert_scripts(&mut two.net.server, &scripts, &[]);
    let ground = two.ground;
    two.breaks(true, 1, ground);
    let what = "the guest is told of the creature";
    (two.guest).step_until(&mut two.net, what, |_, guest| {
        !guest
            .app
            .world()
            .resource::<CreaturesReceived>()
            .0
            .is_empty()
    });
    two.breaks(false, 1, ground);
    let what = "the host is told why nothing goes";
    (two.guest).step_until(&mut two.net, what, |net, _| !lines(net).is_empty());
    two.steps(20);
    assert_eq!(lines(&two.net), ["the creature is gone"]);
    two.close();
}

/// A script whose pack knows of realms hears where each thing happens, and what it does is done there and nowhere else: the same
/// numbers are another place, for a block, for what is kept on it and for an area.
#[test]
fn a_script_that_knows_of_realms_acts_in_the_one_it_names() {
    let temp = TempDir::new("realms-knows");
    let mut two = Apart::open(&temp.path().join("world.sqlite"));
    let script = PackScript {
        name: "ns:test".to_owned(),
        // Each puts its own back, the guest's in an area where nobody breaks any more.
        source: r#"blocks.on_broken(function(event)
                local at = event.at
                assert(players.position(event.player).realm == at.realm)
                assert(blocks.get(at) == "mossholm:air")
                local there = at.realm and realms.players(at.realm) or realms.players()
                assert(#there == 1 and there[1] == event.player)
                local elsewhere = { x = at.x, y = at.y, z = at.z }
                if not at.realm then elsewhere.realm = 1 end
                assert(blocks.get(elsewhere) == event.block, "the other is whole")
                blocks.set(at, event.block)
                if at.realm then areas.protect("here", at, at, {}) end
                blocks.set({ x = at.x, y = at.y, z = at.z, realm = 77 }, event.block)
            end)
            server.on_refused(function(event)
                assert(event.at.realm == 77 and event.why == "that realm is not open", event.why)
            end)"#
            .to_owned(),
        data_version: 0,
        realms: true,
    };
    insert_scripts(&mut two.net.server, &[script], &[]);
    let ground = two.ground;
    let was = two.blocks(ground);
    two.breaks(true, 1, ground);
    let what = "the guest's is put back";
    (two.guest).step_until(&mut two.net, what, |_, guest| {
        changed(&guest.app).len() == 2
    });
    assert_eq!(two.blocks(ground), was);
    assert_eq!(
        changed(&two.net.client),
        [],
        "the host is told nothing of it"
    );
    // The area is there, and not here.
    two.steps(EDIT_COOLDOWN_TICKS as usize);
    let asked = request(&two.net, 2, Edit::Break { block: ground });
    send(&mut two.guest.app, two.guest.entity, asked);
    let what = "the guest's second break is answered";
    (two.guest).step_until(&mut two.net, what, |_, guest| {
        answer(&guest.app, 2).is_some()
    });
    assert_ne!(answer(&two.guest.app, 2), Some(EditResult::Accepted));
    two.breaks(false, 1, ground);
    let what = "the host's is put back";
    (two.guest).step_until(&mut two.net, what, |net, _| changed(&net.client).len() == 2);
    assert_eq!(two.blocks(ground), was);
    assert_eq!(changed(&two.guest.app).len(), 2, "nor is the guest of this");
    two.close();
}

/// The realm `mymod:arena`, a flat land whose ground is at `ground`, is one that the server may open.
pub(crate) fn describe_arena(net: &mut Net, ground: i32) {
    describe_arena_that(net, ground, "");
}

/// The same, whose file `says` this besides.
pub(crate) fn describe_arena_that(net: &mut Net, ground: i32, says: &str) {
    let registry = registry();
    let loaded = game_content::test_support::shipped();
    let manifest = game_content::pack::parse_manifest(
        r#"(id: "mymod", version: "1.0.0", api_version: 1,
            depends: [(id: "mossholm_survival", version: "*")])"#,
    )
    .unwrap();
    let file = format!(
        r#"(generation: flat(top: {ground}, layers: [(block: "mossholm_survival:stone", thick: 9)]){says})"#
    );
    let source = RealmSource {
        dir: "content/mymod",
        manifest: &manifest,
        files: &[("arena.ron", file.as_str())],
        lands: &[],
        plans: &[],
        changes: &[],
    };
    let names = RealmNames {
        registry: &registry,
        skies: &loaded.skies,
        dangers: &loaded.rules.dangers,
        modes: &loaded.modes,
        statuses: &loaded.rules.statuses,
        scripts: &game_content::realms::RealmScripts::default(),
    };
    let realms = load_realms(&[source], names).unwrap();
    let maker = LandMaker {
        registry: Arc::new(registry.clone()),
        items: loaded.items.clone(),
        fluids: game_content::test_support::shipped_fluids(),
        skies: loaded.skies.clone(),
        biomes: WorldBiomes::default(),
        columns: LandColumns::new(1),
    };
    let realms = WorldRealms::new(&realms, WORLD_SEED, maker).unwrap();
    let limits = RealmLimits {
        idle_ticks: 600,
        ..RealmLimits::default()
    };
    net.server.insert_resource(realms).insert_resource(limits);
}

/// Somebody asks for the arena: its number once it is open.
pub(crate) fn arena(net: &mut Net) -> Option<RealmId> {
    let world = net.server.world_mut();
    let (limits, now) = (*world.resource::<RealmLimits>(), *world.resource::<Tick>());
    let of = RealmName::only("mymod:arena");
    let state = world
        .resource_mut::<WorldRealms>()
        .ask(&of, &limits, now)
        .unwrap();
    match state {
        RealmState::Open(number) => Some(number),
        RealmState::Opening => None,
    }
}

/// What is in `cell` of the arena; `None` while it is not open, or its chunk not loaded.
pub(crate) fn in_arena(net: &mut Net, cell: BlockPos) -> Option<BlockId> {
    let world = net.server.world_mut();
    let (number, _) = world.resource::<WorldRealms>().open().next()?;
    // The entity of a realm that is open is the one it is opened on.
    let realm = open_realm(world, number);
    world.get::<RealmBlocks>(realm)?.block(cell)
}

/// The realm opens while the server runs, closes behind its last player, and has what was done there when it opens again.
#[test]
fn a_realm_closes_behind_its_last_player_and_opens_as_it_was_left() {
    let temp = TempDir::new("realms-closes");
    let (mut net, writer, host) = open(&temp.path().join("world.sqlite"));
    let here = net.server_players()[0].0;
    let feet = net.server.world().get::<SimPos>(here).unwrap().0.block();
    // It ends one chunk further than where they stand, at least.
    let chunks = (feet.x.abs().max(feet.z.abs()) / CHUNK_SIZE + 2) as u16;
    let extent = i32::from(chunks) * CHUNK_SIZE;
    describe_arena_that(&mut net, feet.y - 1, &format!(", extent: {extent}"));
    net.step_until(|net| arena(net).is_some());
    let number = arena(&mut net).unwrap();

    // The guest is saved there as it leaves, and comes back there.
    let mut guest = Guest::join(&mut net);
    let (entity, player) = other(&mut net, host);
    let mut joined = net.server.world_mut().entity_mut(entity);
    joined.insert(InRealm(number));
    leave(&mut net, &mut guest, player);
    drop(guest);
    net.step_until(|net| arena(net).is_some());
    let mut guest = Guest::join(&mut net);
    let ground = BlockPos::new(feet.x + 1, feet.y - 1, feet.z);
    let stands = |net: &mut Net, guest: &Guest| {
        arena(net);
        let held = &guest.app.world().resource::<Received>().held;
        let world = net.server.world_mut();
        let placed = world.query::<&Placing>().iter(world).next().is_none();
        placed && held.contains(&ground.chunk()) && in_arena(net, ground).is_some()
    };
    guest.step_until(&mut net, "the guest stands in the arena", stands);
    let (entity, _) = other(&mut net, host);
    assert_eq!(
        net.server.world().get::<InRealm>(entity),
        Some(&InRealm(number))
    );
    // Its client is told where it is before anything of that land, though it never was elsewhere.
    let told = guest.app.world().resource::<Received>().realms();
    let told: Vec<_> = told.iter().map(|told| (told.epoch, told.edge)).collect();
    assert_eq!(told, [(1, Some(chunks))]);
    let stone = in_arena(&mut net, ground);
    // There is nothing past its edge.
    let beyond = BlockPos::new(extent, ground.y, 0);
    assert_ne!(in_arena(&mut net, beyond), stone);
    assert_ne!(stone, Some(BlockId::AIR));
    let asked = request(&net, 1, Edit::Break { block: ground });
    let link = guest.entity;
    send(&mut guest.app, link, asked);
    guest.step_until(&mut net, "the guest breaks a block", |net, _| {
        in_arena(net, ground) == Some(BlockId::AIR)
    });
    let in_main = server_block(&net, ground);

    // For as long as somebody is there, though nobody asks for it.
    for _ in 0..100 {
        guest.step(&mut net);
    }
    assert_eq!(in_arena(&mut net, ground), Some(BlockId::AIR));
    leave(&mut net, &mut guest, player);
    drop(guest);
    let mut limits = net.server.world_mut().resource_mut::<WorldLimits>();
    limits.unload_delay_ticks = 5;
    net.server
        .world_mut()
        .resource_mut::<RealmLimits>()
        .idle_ticks = 20;
    let open = |net: &Net| net.server.world().resource::<WorldRealms>().open().count();
    net.step_until(|net| open(net) == 0);

    // Nobody asks for it but the guest, who joins: it opens for them.
    let mut guest = Guest::join(&mut net);
    assert_eq!(open(&net), 1);
    guest.step_until(&mut net, "the guest is there again", stands);
    assert_eq!(arena(&mut net), Some(number));
    assert_eq!(in_arena(&mut net, ground), Some(BlockId::AIR));
    let beside = BlockPos::new(ground.x + 1, ground.y, ground.z);
    assert_eq!(in_arena(&mut net, beside), stone);
    assert_eq!(server_block(&net, ground), in_main);
    leave(&mut net, &mut guest, player);
    drop(guest);
    close(net, writer, host);
}
