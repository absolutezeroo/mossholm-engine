//! The containers as scripts ask for them and change them, without a database: a shipped chest
//! beside a player holding ten blocks.

use crate::realm::{Main, MainState as _, RealmBlocks};
use std::num::NonZeroU16;
use std::sync::Arc;

use bevy::ecs::system::SystemId;
use game_persistence::{PlayerSession, StoredStack};
use game_protocol::{ItemId, PlayerId};
use game_sim::{Blocks, Bodies, Items, Tick};
use game_voxel::{ChunkPos, ChunkStorage};

use super::*;
use crate::edit::EditHolds;
use crate::inventory::{
    self, Changes, Inventory, InventoryLimits, ItemIds, ItemSystem, follow_content,
    serve_containers,
};
use crate::mechanisms::BlockContainers;
use crate::session::SessionPlayer;
use crate::world::ChunkSaves;

const CHEST: &str = "mossholm_survival:chest";
const BLOCK: &str = "mossholm_survival:amethyst_block";
const SCRIPT: &str = "ns:script";

fn chest() -> BlockPos {
    BlockPos::new(2, 1, 0)
}

#[derive(Clone, Copy)]
enum Ask {
    Nothing,
    Load(&'static str, BlockPos),
    Give(u32),
    Take(u32),
    Deposit(u32),
    Withdraw(u32),
}

struct Looked {
    told: Vec<(String, Event)>,
    done: Result<(), &'static str>,
}

fn look(
    In(ask): In<Ask>,
    mut containers: ScriptContainers<'_, '_>,
    mut items: ItemSystem<'_, '_>,
    types: Res<'_, Items>,
    world: Main<'_, '_, RealmBlocks>,
    players: Query<'_, '_, Entity, With<SessionPlayer>>,
) -> Looked {
    let told = containers.news();
    let kind = types.id_of(BLOCK).expect("a shipped item");
    let player = players.single().expect("one player");
    let mut changes = Changes::default();
    let done = match ask {
        Ask::Nothing => Ok(()),
        Ask::Load(script, cell) => containers.load(script, (RealmId::MAIN, cell), false, &world),
        Ask::Give(count) => containers.with(chest(), &world, &mut changes, |into, changes| {
            items.give_into(changes, into, kind, count, None)
        }),
        Ask::Take(count) => containers.with(chest(), &world, &mut changes, |from, changes| {
            items.take(changes, from, kind, count)
        }),
        Ask::Deposit(count) => containers.with(chest(), &world, &mut changes, |into, changes| {
            items.transfer(changes, player, into, kind, count, false)
        }),
        Ask::Withdraw(count) => containers.with(chest(), &world, &mut changes, |from, changes| {
            items.transfer(changes, player, from, kind, count, true)
        }),
    };
    // Made only when the whole of it is possible, as the scripts' commands are.
    let done = done.and_then(|()| items.commit(&mut changes));
    containers.commit(&mut changes);
    Looked { told, done }
}

struct Server {
    app: App,
    look: SystemId<In<Ask>, Looked>,
    player: Entity,
}

impl Server {
    fn new() -> Self {
        let shipped = game_content::test_support::shipped();
        let block = shipped.registry.id_of(CHEST).expect("the shipped chest");
        let mut world = VoxelWorld::default();
        world.insert_chunk(ChunkPos::new(0, 0, 0), ChunkStorage::Uniform(BlockId::AIR));
        world
            .set_block(chest(), block)
            .expect("in the loaded chunk");
        let mut app = App::new();
        app.insert_resource(BlockContainers(Arc::new(shipped.rules.containers.clone())))
            .insert_resource(PackScreens {
                inventory: None,
                defs: shipped.screens,
            })
            .insert_resource(Blocks(shipped.registry))
            .insert_resource(Items(shipped.items))
            .insert_resource(Bodies::default())
            .insert_main(RealmBlocks(world))
            .insert_resource(ItemIds::default())
            .insert_resource(InventoryLimits {
                slots: 36,
                ..InventoryLimits::default()
            })
            .init_resource::<ChunkSaves>()
            .init_resource::<Tick>()
            .init_main::<EditHolds>()
            .init_main::<Containers>()
            .init_resource::<ContainerBlocks>()
            .add_systems(Update, (follow_content, serve_containers).chain());
        let session = SessionPlayer {
            player: PlayerId::new(1).expect("not 0"),
            session: PlayerSession::FIRST,
        };
        let inventory = Inventory::from_stored(vec![StoredStack {
            item: ItemId::new(1000).expect("not 0"),
            name: BLOCK.to_owned(),
            quantity: NonZeroU16::new(10).expect("not 0"),
            slot: 0,
            wear: 0,
            data: None,
            inside: Vec::new(),
        }]);
        let player = app.world_mut().spawn((session, inventory)).id();
        app.update();
        let look = app.world_mut().register_system(look);
        Self { app, look, player }
    }

    fn ask(&mut self, ask: Ask) -> Looked {
        let world = self.app.world_mut();
        world
            .run_system_with(self.look, ask)
            .expect("the system runs")
    }

    fn done(&mut self, ask: Ask) -> Result<(), &'static str> {
        self.ask(ask).done
    }

    /// Asks for the chest and lets the server read it.
    fn loaded() -> Self {
        let mut server = Self::new();
        assert_eq!(server.done(Ask::Load(SCRIPT, chest())), Ok(()));
        server.app.update();
        server.ask(Ask::Nothing);
        server
    }

    /// What the player and the chest hold of the block.
    fn held(&self) -> (u32, u32) {
        let count = |inventory: &Inventory| inventory::plain(inventory, u16::MAX, BLOCK);
        let player = self.app.world().get::<Inventory>(self.player);
        let containers = self.app.world().main_state::<Containers>().unwrap();
        (
            count(player.expect("a player")),
            count(containers.get(chest()).expect("read")),
        )
    }

    fn may_break(&mut self) -> bool {
        let world = self.app.world_mut();
        let block = world.main_state::<RealmBlocks>().unwrap().cell(chest());
        let block = block.expect("loaded").first;
        world
            .main_state_mut::<EditHolds>()
            .unwrap()
            .may_break(block, chest())
    }
}

#[test]
fn a_script_is_told_once_that_the_stacks_it_asked_for_are_read() {
    let mut server = Server::new();
    assert_eq!(
        server.done(Ask::Give(1)),
        Err("its stacks are not read: load it first")
    );
    assert_eq!(server.done(Ask::Load(SCRIPT, chest())), Ok(()));
    assert_eq!(server.done(Ask::Load(SCRIPT, chest())), Ok(()));
    // Not before the server has read it.
    assert_eq!(server.ask(Ask::Nothing).told.len(), 0);
    server.app.update();
    let told = server.ask(Ask::Nothing).told;
    assert!(
        matches!(told.as_slice(), [(script, Event::ContainersLoaded(e))]
            if script == SCRIPT && (e.at.x, e.at.y, e.at.z) == (2, 1, 0)),
        "{told:?}"
    );
    assert_eq!(server.ask(Ask::Nothing).told.len(), 0);
}

#[test]
fn only_so_many_cells_are_waited_for_and_only_containers() {
    let mut server = Server::new();
    let air = Ask::Load(SCRIPT, BlockPos::new(3, 1, 0));
    assert_eq!(server.done(air), Err("no container there"));
    let away = Ask::Load(SCRIPT, BlockPos::new(100, 1, 0));
    assert_eq!(server.done(away), Err("the cell is not loaded"));
    for n in 0..MAX_WAITING {
        let script: &'static str = Box::leak(format!("ns:{n}").into_boxed_str());
        assert_eq!(server.done(Ask::Load(script, chest())), Ok(()));
    }
    assert_eq!(
        server.done(Ask::Load(SCRIPT, chest())),
        Err("too many containers are being read")
    );
}

#[test]
fn what_is_given_and_taken_is_whole() {
    let mut server = Server::loaded();
    assert!(server.may_break());
    assert_eq!(server.done(Ask::Give(5)), Ok(()));
    assert!(server.may_break(), "what it holds comes out");
    assert_eq!(server.done(Ask::Give(u32::MAX)), Err("no room for them"));
    assert_eq!(server.done(Ask::Take(6)), Err("fewer are held"));
    assert_eq!(server.held(), (10, 5));
    assert_eq!(server.done(Ask::Take(5)), Ok(()));
    assert_eq!(server.held(), (10, 0));
    assert!(server.may_break());
}

#[test]
fn what_is_moved_leaves_one_side_for_the_other() {
    let mut server = Server::loaded();
    assert_eq!(server.done(Ask::Deposit(11)), Err("fewer are held"));
    assert_eq!(server.done(Ask::Deposit(4)), Ok(()));
    assert_eq!(server.held(), (6, 4));
    assert_eq!(server.done(Ask::Withdraw(5)), Err("fewer are held"));
    assert_eq!(server.done(Ask::Withdraw(4)), Ok(()));
    assert_eq!(server.held(), (10, 0));
    assert!(server.may_break());
}
