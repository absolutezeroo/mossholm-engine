//! What one run of [`apply_edit_requests`] accepts, takes from who asks, and notes for the systems that come
//! after it: the tools, the stacks, the sounds and the blocks gone. Two players over a floor, no network: what
//! is written here is what the next systems wear, take and give.

use crate::realm::RealmBlocks;
use std::collections::BTreeMap;
use std::num::NonZeroU16;
use std::sync::Arc;

use bevy::ecs::system::RunSystemOnce as _;
use game_content::blocks::{LoadedPacks, Way};
use game_content::items::{ItemRegistry, Placing};
use game_content::modes::ModeRules;
use game_content::test_support::{shipped, shipped_recipes};
use game_persistence::{IdentityKey, IdentityProvider, PlayerSession, RealmId, StoredGrants};
use game_protocol::{ItemId, PlaceAim, SoundName, SoundStarted, StartsAt};
use game_sim::VoxelWorld;
use game_sim::{BodyMotion, EDIT_COOLDOWN_TICKS};
use game_voxel::{BlockId, Cell, ChunkPos, ChunkStorage, Face, ItemTypeId, SubBlockPos};
use lightyear::prelude::Lifetime;

use super::*;
use crate::edit::{
    AskingHand, AskingStack, BlockStock, Breaker, Carried, Did, EditLimits, Gives, Gone, HandStock,
    InUse, OwedUses, RoomStock, ToolStock, UseStock, WorkCost, Worked,
};
use crate::session::Cooldowns;
use crate::test_support::live_by;
use crate::world::{ChunkMessages, ChunkResidency, chunk_data};

const PICKAXE: &str = "mossholm_survival:wooden_pickaxe";
const AXE: &str = "mossholm_survival:wooden_axe";
const WATER: &str = "mossholm_survival:water[fluid_falling=false,fluid_level=0]";

/// A cell of the floor that both players reach, and the one over it.
pub(super) const FLOOR: BlockPos = BlockPos::new(2, 0, 1);
pub(super) const ABOVE: BlockPos = BlockPos::new(2, 1, 1);

/// The slot of the stack in each hand.
const SLOT: u16 = 4;

fn stack() -> ItemId {
    ItemId::new(7).unwrap()
}

/// The chunks around the origin: a floor of stone, and nothing else.
pub(super) fn floor(packs: &LoadedPacks) -> (RealmBlocks, ChunkMessages) {
    let stone = packs.registry.id_of("mossholm_survival:stone").unwrap();
    let mut world = VoxelWorld::default();
    let mut chunks = Vec::new();
    for x in -1..=1 {
        for y in -1..=1 {
            for z in -1..=1 {
                chunks.push(ChunkPos::new(x, y, z));
            }
        }
    }
    for &pos in &chunks {
        world.insert_chunk(pos, ChunkStorage::default());
    }
    for x in -4..=4 {
        for z in -4..=4 {
            world.set_block(BlockPos::new(x, 0, z), stone).unwrap();
        }
    }
    let mut messages = ChunkMessages::default();
    for pos in chunks {
        let message = chunk_data(pos, world.chunk(pos).unwrap()).unwrap();
        messages.0.insert(pos, message);
    }
    (RealmBlocks(world), messages)
}

/// Two players side by side on a floor of stone, each with its link, and nothing in their hands.
pub(super) struct Bench {
    pub app: App,
    pub packs: LoadedPacks,
    links: [Entity; 2],
    pub players: [Entity; 2],
    /// The number of the last edit asked.
    seq: u32,
}

impl Bench {
    pub fn new() -> Self {
        let packs = shipped();
        let (world, messages) = floor(&packs);
        let mut app = App::new();
        app.insert_main(world)
            .insert_main(messages)
            .insert_resource(Blocks(packs.registry.clone()))
            .insert_resource(Items(packs.items.clone()))
            .insert_resource(Recipes(shipped_recipes()))
            .insert_resource(Bodies::with_players(BodyMotion::DEFAULT))
            .insert_resource(ServerRights::builtin())
            .insert_resource(Tick(1_000))
            .init_main::<ChunkResidency>()
            .init_resource::<Sessions>()
            .init_main::<FrameEdits>()
            .init_resource::<EditJudge>()
            .init_main::<EditHolds>()
            .init_resource::<WorldLimits>()
            .init_resource::<MechanismLimits>()
            .init_resource::<ChunkSaves>()
            .init_main::<BlockUpdates>()
            .init_main::<MechanismTrace>();
        let [first, second] = [(1, 0), (2, 2)].map(|(raw, z)| join(&mut app, raw, z));
        Self {
            app,
            packs,
            links: [first.0, second.0],
            players: [first.1, second.1],
            seq: 0,
        }
    }

    pub fn block(&self, name: &str) -> BlockId {
        let registry = &self.packs.registry;
        let default = |kind| registry.default_state(kind);
        let kind = registry.type_of(name).and_then(default);
        registry.id_of(name).or(kind).unwrap()
    }

    fn item(&self, name: &str) -> ItemTypeId {
        self.packs.items.id_of(name).unwrap()
    }

    fn put(&mut self, pos: BlockPos, block: BlockId) {
        let mut world = self
            .app
            .world_mut()
            .main_state_mut::<RealmBlocks>()
            .unwrap();
        world.set_block(pos, block).unwrap();
    }

    pub fn at(&self, pos: BlockPos) -> BlockId {
        self.app
            .world()
            .main_state::<RealmBlocks>()
            .unwrap()
            .block(pos)
            .unwrap()
    }

    fn fluid(&self, pos: BlockPos) -> BlockId {
        self.app
            .world()
            .main_state::<RealmBlocks>()
            .unwrap()
            .fluid(pos)
            .unwrap()
    }

    /// `component` of the player `who`, in place of the one it has.
    fn give(&mut self, who: usize, component: impl Component) {
        let player = self.players[who];
        self.app.world_mut().entity_mut(player).insert(component);
    }

    fn of<C: Component>(&self, who: usize) -> &C {
        self.app.world().get::<C>(self.players[who]).unwrap()
    }

    /// Puts `left` of the item `name` in the hand of `who`, with `uses` left if it wears.
    fn hold(&mut self, who: usize, name: &str, left: u16, uses: Option<u16>) -> ItemTypeId {
        let kind = self.item(name);
        let held = InUse {
            slot: SLOT,
            item: stack(),
            kind,
            left,
            places: None,
            uses,
        };
        self.give(who, UseStock(Some(held)));
        let tools = uses.map(|uses| (kind, uses.into()));
        self.give(who, ToolStock(tools.into_iter().collect()));
        kind
    }

    /// `who` asks for `request`, `ago` ticks before this one.
    fn ask(&mut self, who: usize, request: HeldRequest, ago: u32) {
        let now = self.app.world().resource::<Tick>().0;
        let link = self.links[who];
        let mut held = self.app.world_mut().get_mut::<HeldEdits>(link).unwrap();
        let tick = Tick(now - ago);
        assert!(held.push(HeldEdit { tick, request }));
    }

    fn mine(&mut self, who: usize, block: BlockPos, tool: ItemTypeId) {
        let item = Some(tool);
        self.ask(who, HeldRequest::Mine { block, item }, 0);
    }

    fn edit_ago(&mut self, who: usize, edit: Edit, ago: u32) {
        self.seq += 1;
        let seq = self.seq;
        self.ask(who, HeldRequest::Edit { seq, edit }, ago);
    }

    pub fn edit(&mut self, who: usize, edit: Edit) {
        self.edit_ago(who, edit, 0);
    }

    /// Applies what is asked, and what the frame notes of it. The next run is an edit's cooldown later.
    pub fn run(&mut self) -> FrameEdits {
        let world = self.app.world_mut();
        world.run_system_once(apply_edit_requests).unwrap();
        world.resource_mut::<Tick>().0 += EDIT_COOLDOWN_TICKS;
        std::mem::take(&mut *world.main_state_mut::<FrameEdits>().unwrap())
    }

    /// `who` mines `block` with `tool`, then breaks it.
    fn break_with(&mut self, who: usize, block: BlockPos, tool: ItemTypeId) -> FrameEdits {
        self.mine(who, block, tool);
        self.run();
        self.edit(who, Edit::Break { block });
        self.run()
    }

    /// The first player as one that broke a block.
    fn breaker(&self, tool: Option<ItemTypeId>, at_once: bool) -> Option<Breaker> {
        Some(Breaker {
            player: self.players[0],
            tool,
            at_once,
        })
    }

    fn live_by(&mut self, rules: ModeRules) {
        live_by(&mut self.app, self.players[0], rules);
    }
}

/// The player `raw` and its link, standing at the column `(0, z)`: the link, then the player.
fn join(app: &mut App, raw: u32, z: i32) -> (Entity, Entity) {
    let player = PlayerId::new(raw).unwrap();
    let grants = StoredGrants {
        role: Some("player".to_owned()),
        capabilities: Vec::new(),
    };
    let server = app.world().resource::<ServerRights>();
    let rights = server.rights_with(IdentityProvider::DevClient, &grants, 0);
    let identity = IdentityKey::dev_client(raw.into());
    // A block is broken as soon as it was mined: how long that takes is not what is looked at here.
    let limits = EditLimits {
        mining_tolerance_ticks: u32::MAX,
        ..EditLimits::default()
    };
    let now = *app.world().resource::<Tick>();
    let link = (app.world_mut())
        .spawn((
            ClientOf,
            EditLimiter::new(now, &limits),
            LinkIdentity(identity.clone()),
            rights,
        ))
        .id();
    let entity = (app.world_mut())
        .spawn((
            SimPos(SubBlockPos::from_block(BlockPos::new(0, 1, z))),
            SessionPlayer {
                player,
                session: PlayerSession::FIRST,
            },
            ControlledBy {
                owner: link,
                lifetime: Lifetime::SessionBased,
            },
            PlayerAction::default(),
            (
                BlockStock::default(),
                HandStock::default(),
                AskingHand::default(),
            ),
            (ToolStock::default(), OwedUses::default()),
            (UseStock::default(), RoomStock::default()),
            Cooldowns::default(),
        ))
        .id();
    let mut sessions = app.world_mut().resource_mut::<Sessions>();
    sessions.mark_known(identity, player);
    sessions.mark_online(player, entity);
    (link, entity)
}

/// What a refusal leaves: its answer, and nothing for any system to do.
#[track_caller]
fn assert_refused(frame: &FrameEdits) {
    assert_eq!(frame.acks.len(), 1);
    assert!(frame.acks[0].2.is_some(), "accepted");
    assert!(frame.records.is_empty());
    assert!(frame.gone.is_empty());
    assert!(frame.placed.is_empty());
    assert!(frame.worked.is_empty());
    assert!(frame.tools_used.is_empty());
    assert!(frame.sounds.is_empty());
    assert!(frame.deeds.is_empty());
    assert!(frame.at_work.is_empty());
}

#[track_caller]
pub(super) fn assert_accepted(frame: &FrameEdits) {
    assert_eq!(frame.acks.len(), 1);
    assert_eq!(frame.acks[0].2, None, "refused");
}

/// `block` put on the top of `against`.
pub(super) fn place_on(against: BlockPos, block: BlockId) -> Edit {
    let face = Face::PosY;
    Edit::Place {
        against,
        face,
        block,
        aim: PlaceAim::at_face_centre(face),
    }
}

/// Both mined it with a tool at its last use and break it in the same frame: the first heard has the block and
/// owes the use, the other has nothing and owes nothing.
#[test]
fn one_of_two_breaks_of_a_block_is_taken_and_paid() {
    let mut bench = Bench::new();
    let stone = bench.at(FLOOR);
    let tool = bench.hold(0, PICKAXE, 1, Some(1));
    bench.hold(1, PICKAXE, 1, Some(1));
    for who in 0..2 {
        bench.mine(who, FLOOR, tool);
    }
    bench.run();
    for who in 0..2 {
        let act = bench.of::<PlayerAction>(who).act;
        assert!(matches!(act, Act::Mining { .. }), "{act:?}");
        bench.edit(who, Edit::Break { block: FLOOR });
    }
    let frame = bench.run();

    let [first, second] = bench.links;
    assert_eq!(frame.acks, [(first, 1, None), (second, 2, Some(FLOOR))]);
    assert_eq!(bench.at(FLOOR), BlockId::AIR);
    assert_eq!(frame.records.len(), 1);
    let gone = Gone {
        pos: FLOOR,
        block: stone,
        way: Way::Broken,
        by: bench.breaker(Some(tool), false),
        gives: Gives::Own,
    };
    assert_eq!(frame.gone, [gone]);
    assert_eq!(frame.tools_used, [(bench.players[0], tool)]);
    assert!(frame.placed.is_empty() && frame.worked.is_empty());
    assert!(frame.sounds.is_empty());
    let one = PlayerId::new(1).unwrap();
    let deeds: Vec<_> = (frame.deeds.iter())
        .map(|deed| (deed.did, deed.player, deed.pos))
        .collect();
    assert_eq!(deeds, [(Did::Broke, one, FLOOR)]);
    assert_eq!(frame.at_work, [one]);
    assert_eq!([0, 1].map(|who| bench.of::<OwedUses>(who).of(tool)), [1, 0]);
    let seen = [0, 1].map(|who| *bench.of::<PlayerAction>(who));
    assert_eq!(seen.map(|action| action.act), [Act::Nothing; 2]);
    assert_eq!(seen.map(|action| action.broken), [1, 0]);
}

/// The use owed counts at once, before any system took it: the next block is broken by hand. So is one whose
/// tool lost its last use to something else once it was mined.
#[test]
fn a_last_use_breaks_one_block() {
    let mut bench = Bench::new();
    let tool = bench.hold(0, PICKAXE, 1, Some(1));
    let frame = bench.break_with(0, FLOOR, tool);
    assert_eq!(frame.tools_used, [(bench.players[0], tool)]);

    let frame = bench.break_with(0, BlockPos::new(1, 0, 1), tool);
    assert_accepted(&frame);
    assert_eq!(frame.gone[0].by, bench.breaker(None, false));
    assert!(frame.tools_used.is_empty());
    assert_eq!(bench.of::<OwedUses>(0).of(tool), 1);

    let mut bench = Bench::new();
    let tool = bench.hold(0, PICKAXE, 1, Some(1));
    bench.mine(0, FLOOR, tool);
    bench.run();
    bench.give(0, ToolStock::default());
    bench.edit(0, Edit::Break { block: FLOOR });
    let frame = bench.run();
    assert_accepted(&frame);
    assert_eq!(frame.gone[0].by, bench.breaker(None, false));
    assert!(frame.tools_used.is_empty());
}

/// The mode says what a break costs, never what it was made with: that is what the block gives by.
#[test]
fn a_mode_may_have_tools_not_wear_or_blocks_go_at_once() {
    let mut bench = Bench::new();
    bench.live_by(ModeRules {
        free_items: true,
        ..ModeRules::default()
    });
    let tool = bench.hold(0, PICKAXE, 1, Some(1));
    let frame = bench.break_with(0, FLOOR, tool);
    assert_accepted(&frame);
    assert_eq!(frame.gone[0].by, bench.breaker(Some(tool), false));
    assert!(frame.tools_used.is_empty());
    assert_eq!(bench.of::<OwedUses>(0).of(tool), 0);

    let mut bench = Bench::new();
    bench.live_by(ModeRules {
        breaks_at_once: true,
        ..ModeRules::default()
    });
    bench.hold(0, PICKAXE, 1, Some(1));
    bench.edit(0, Edit::Break { block: FLOOR });
    let frame = bench.run();
    assert_accepted(&frame);
    assert_eq!(frame.gone[0].by, bench.breaker(None, true));
    assert!(frame.tools_used.is_empty());
}

/// An item that says so takes several for one block, reaches no further than it says, and goes on the blocks it names;
/// a refusal costs none of it.
#[test]
fn an_item_that_asks_something_to_place_its_block_is_held_to_it() {
    let mut bench = Bench::new();
    let block = bench.block("mossholm_survival:dirt");
    let kind = bench.item("mossholm_survival:dirt");
    let asks = |bench: &mut Bench, range, on: &str| {
        let types = (bench.packs.items.iter()).map(|(id, item)| {
            let mut item = item.clone();
            if id == kind {
                item.placing = Placing {
                    consumes: 3,
                    range,
                    on: vec![format!("mossholm_survival:{on}")],
                };
            }
            item
        });
        let items = ItemRegistry::new(types.collect(), &bench.packs.registry).unwrap();
        bench.app.insert_resource(Items(items));
    };
    let hand = |left| {
        AskingHand(Some(AskingStack {
            block,
            kind,
            left,
            each: 3,
            data: None,
        }))
    };
    // Others of the same block, which pay for nothing: the hand does.
    bench.give(0, BlockStock(BTreeMap::from([(block, 9)])));
    let refused = |bench: &mut Bench, left| {
        bench.give(0, hand(left));
        bench.edit(0, place_on(FLOOR, block));
        assert_refused(&bench.run());
        assert_eq!(*bench.of::<AskingHand>(0), hand(left));
        assert_eq!(bench.at(ABOVE), BlockId::AIR);
    };
    asks(&mut bench, None, "stone");
    refused(&mut bench, 2);
    asks(&mut bench, None, "sand");
    refused(&mut bench, 4);
    // More than two blocks from the eyes, past one block and the one left for the delay.
    asks(&mut bench, Some(game_voxel::SUB_BLOCK_UNITS), "stone");
    refused(&mut bench, 4);

    asks(&mut bench, None, "stone");
    bench.give(0, hand(4));
    bench.edit(0, place_on(FLOOR, block));
    let frame = bench.run();
    assert_accepted(&frame);
    assert_eq!(frame.placed, [(bench.players[0], block, true)]);
    assert_eq!(*bench.of::<AskingHand>(0), hand(1));
    assert_eq!(bench.of::<BlockStock>(0).0[&block], 9);
}

#[test]
fn a_placement_refused_costs_nothing_and_one_accepted_costs_its_block() {
    let mut bench = Bench::new();
    let block = bench.block("mossholm_survival:dirt");
    let left = |bench: &Bench| bench.of::<BlockStock>(0).0.get(&block).copied();
    // It has none.
    bench.edit(0, place_on(FLOOR, block));
    assert_refused(&bench.run());

    // Somebody stands there.
    bench.give(0, BlockStock(BTreeMap::from([(block, 1)])));
    let mut there = SubBlockPos::from_block(ABOVE);
    there.x += game_voxel::SUB_BLOCK_UNITS / 2;
    there.z += game_voxel::SUB_BLOCK_UNITS / 2;
    let away = *bench.of::<SimPos>(1);
    bench.give(1, SimPos(there));
    bench.edit(0, place_on(FLOOR, block));
    assert_refused(&bench.run());
    assert_eq!(left(&bench), Some(1));
    assert_eq!(bench.of::<PlayerAction>(0).used, 0);
    assert_eq!(bench.at(ABOVE), BlockId::AIR);

    bench.give(1, away);
    bench.edit(0, place_on(FLOOR, block));
    let frame = bench.run();
    assert_accepted(&frame);
    assert_eq!(frame.placed, [(bench.players[0], block, false)]);
    assert!(frame.gone.is_empty() && frame.worked.is_empty());
    assert_eq!(left(&bench), Some(0));
    assert_eq!(bench.of::<PlayerAction>(0).used, 1);
    assert_eq!(bench.at(ABOVE), block);

    // It has none left, whatever the item system did not take yet.
    bench.put(ABOVE, BlockId::AIR);
    bench.edit(0, place_on(FLOOR, block));
    assert_refused(&bench.run());
}

/// The block that was there and the one put in its place in the same frame each have their own data: the first's
/// goes with it, the second's stays.
#[test]
fn a_block_placed_with_its_data_follows_what_was_there() {
    let mut bench = Bench::new();
    let block = bench.block("mossholm_survival:stone");
    let kind = bench.packs.registry.block_type(block).unwrap();
    let [old, new]: [Arc<[u8]>; 2] = [vec![1].into(), vec![2, 3].into()];
    bench.put(ABOVE, block);
    let mut table = BlockData::default();
    let mut saves = bench.app.world_mut().resource_mut::<ChunkSaves>();
    table.set(
        ABOVE,
        kind,
        Some(old.clone()),
        &mut saves.of_mut(RealmId::MAIN),
    );
    bench.app.insert_main(table);
    let carried = |left| {
        let data = new.clone();
        HandStock(Some(Carried { block, left, data }))
    };
    bench.give(0, carried(1));

    // No room for its data, where the block itself would fit: nothing is taken.
    let free = BlockPos::new(1, 0, 1);
    assert_eq!(bench.at(Face::PosY.neighbor(free)), BlockId::AIR);
    bench.app.insert_resource(BlockDataLimits {
        block_bytes: 1,
        ..BlockDataLimits::default()
    });
    bench.edit(0, place_on(free, block));
    assert_refused(&bench.run());
    assert_eq!(*bench.of::<HandStock>(0), carried(1));

    bench.app.insert_resource(BlockDataLimits::default());
    bench.edit_ago(0, Edit::Break { block: ABOVE }, EDIT_COOLDOWN_TICKS);
    bench.edit(0, place_on(FLOOR, block));
    let frame = bench.run();
    assert!(frame.acks.iter().all(|(.., refused)| refused.is_none()));
    assert_eq!(frame.records.len(), 2);
    assert_eq!(frame.placed, [(bench.players[0], block, true)]);
    assert_eq!(*bench.of::<HandStock>(0), carried(0));
    let gone: Vec<_> = (frame.data_gone.iter())
        .map(|gone| (gone.pos, gone.data.clone()))
        .collect();
    assert_eq!(gone, [(ABOVE, old)]);
    let world = bench.app.world();
    let kept = (world.main_state::<BlockData>().unwrap()).get(
        world.main_state::<RealmBlocks>().unwrap(),
        &bench.packs.registry,
        ABOVE,
    );
    assert_eq!(kept, Some(new));
}

/// Each block worked costs a use, and nothing is worked once there is none.
#[test]
fn a_block_worked_costs_a_use() {
    let mut bench = Bench::new();
    let before = bench.block("mossholm_survival:coarse_dirt");
    let after = bench.block("mossholm_survival:dirt");
    bench.hold(0, "mossholm_survival:wooden_hoe", 1, Some(2));
    let press = Edit::Interact {
        block: FLOOR,
        face: Face::PosY,
        hit: PlaceAim::at_face_centre(Face::PosY).hit,
        expected: before,
    };
    for (left, used) in [(Some(1), 1), (None, 2)] {
        bench.put(FLOOR, before);
        bench.edit(0, press);
        let frame = bench.run();
        assert_accepted(&frame);
        let worked = Worked {
            player: bench.players[0],
            stack: (SLOT, stack()),
            cost: WorkCost::Uses(1),
            block: (FLOOR, before),
            gives: None,
        };
        assert_eq!(frame.worked, [worked]);
        assert!(frame.gone.is_empty() && frame.tools_used.is_empty());
        assert_eq!(bench.at(FLOOR), after);
        let uses = bench.of::<UseStock>(0).0.and_then(|held| held.uses);
        assert_eq!(uses, left);
        assert_eq!(bench.of::<PlayerAction>(0).used, used);
        // One that was worked was not opened.
        assert!(
            bench
                .app
                .world()
                .main_state::<EditHolds>()
                .unwrap()
                .used
                .is_empty()
        );
    }
    bench.put(FLOOR, before);
    bench.edit(0, press);
    assert_refused(&bench.run());
}

/// What `who` holds becomes another item, heard where the fluid was; not without room for it.
#[test]
fn a_fluid_taken_is_heard_and_paid() {
    let mut bench = Bench::new();
    let water = bench.block(WATER);
    let full = bench.item("mossholm_survival:water_bucket");
    bench.hold(0, "mossholm_survival:bucket", 2, None);
    let mut world = bench
        .app
        .world_mut()
        .main_state_mut::<RealmBlocks>()
        .unwrap();
    world.set_fluid(ABOVE, water).unwrap();
    let scoop = Edit::Scoop {
        cell: ABOVE,
        expected: water,
    };
    bench.edit(0, scoop);
    assert_refused(&bench.run());
    assert_eq!(bench.fluid(ABOVE), water);

    bench.give(
        0,
        RoomStock {
            free: 1,
            ..RoomStock::default()
        },
    );
    bench.edit(0, scoop);
    let frame = bench.run();
    assert_accepted(&frame);
    assert_eq!(frame.worked, [exchanged_for(&bench, full, water)]);
    assert_eq!(frame.sounds, [splash()]);
    assert!(frame.gone.is_empty());
    assert_eq!(bench.of::<UseStock>(0).0.unwrap().left, 1);
    assert_eq!(bench.of::<RoomStock>(0).free, 0);
    assert_eq!(bench.fluid(ABOVE), BlockId::AIR);
}

/// What the fluid washes away goes, by nobody's hand. Where items are free it is heard, and costs nothing.
#[test]
fn a_fluid_poured_washes_what_is_there() {
    for free_items in [false, true] {
        let mut bench = Bench::new();
        bench.live_by(ModeRules {
            free_items,
            ..ModeRules::default()
        });
        let [water, washed] = [WATER, "mossholm_survival:cobweb"].map(|name| bench.block(name));
        let empty = bench.item("mossholm_survival:bucket");
        bench.hold(0, "mossholm_survival:water_bucket", 1, None);
        bench.put(ABOVE, washed);
        let pour = Edit::Pour {
            against: FLOOR,
            face: Face::PosY,
            fluid: water,
        };
        bench.edit(0, pour);
        let frame = bench.run();
        assert_accepted(&frame);
        assert_eq!((bench.at(ABOVE), bench.fluid(ABOVE)), (BlockId::AIR, water));
        let gone = Gone {
            pos: ABOVE,
            block: washed,
            way: Way::Washed,
            by: None,
            gives: Gives::Own,
        };
        assert_eq!(frame.gone, [gone]);
        assert_eq!(frame.sounds, [splash()]);
        let paid = (!free_items).then(|| exchanged_for(&bench, empty, water));
        assert_eq!(frame.worked, Vec::from_iter(paid));
        assert_eq!(bench.of::<UseStock>(0).0.is_some(), free_items);
    }
}

/// One of the stack in the hand of the first player became `kind`, by the `fluid` of the cell above the floor.
fn exchanged_for(bench: &Bench, kind: ItemTypeId, fluid: BlockId) -> Worked {
    Worked {
        player: bench.players[0],
        stack: (SLOT, stack()),
        cost: WorkCost::Taken(NonZeroU16::MIN, Some(kind)),
        block: (ABOVE, fluid),
        gives: None,
    }
}

fn splash() -> SoundStarted {
    SoundStarted {
        sound: SoundName::new("mossholm:splash_small").unwrap(),
        at: StartsAt::Block(ABOVE),
    }
}

/// A block of two cells, one in each of two chunks, is one block: placed for one item, broken for one use, and
/// one of its cells alone gives something.
#[test]
fn a_block_across_two_chunks_is_paid_once() {
    let mut bench = Bench::new();
    let door = bench.block("mossholm_survival:oak_door");
    let [under, lower, upper] = [30, 31, 32].map(|y| BlockPos::new(2, y, 1));
    assert_ne!(lower.chunk(), upper.chunk());
    let stone = bench.at(FLOOR);
    bench.put(under, stone);
    let feet = SubBlockPos::from_block(BlockPos::new(0, 31, 1));
    bench.give(0, SimPos(feet));
    bench.give(0, BlockStock(BTreeMap::from([(door, 1)])));
    bench.edit(0, place_on(under, door));
    let frame = bench.run();
    assert_accepted(&frame);
    let written: Vec<_> = frame.records.iter().map(|record| record.pos).collect();
    assert_eq!(written, [lower, upper]);
    assert_eq!(frame.touched.len(), 2);
    assert_eq!(frame.placed, [(bench.players[0], door, false)]);
    assert_eq!(frame.deeds.len(), 1);
    assert_eq!(bench.of::<PlayerAction>(0).used, 1);

    let tool = bench.hold(0, AXE, 1, Some(9));
    let mut frame = bench.break_with(0, upper, tool);
    assert_accepted(&frame);
    assert_eq!([lower, upper].map(|pos| bench.at(pos)), [BlockId::AIR; 2]);
    frame.gone.sort_by_key(|gone| gone.pos.y);
    let gave: Vec<_> = (frame.gone.iter())
        .map(|gone| (gone.pos, gone.gives.clone(), gone.by))
        .collect();
    let by = bench.breaker(Some(tool), false);
    assert_eq!(gave, [(lower, Gives::Own, by), (upper, Gives::Nothing, by)]);
    assert_eq!(frame.tools_used, [(bench.players[0], tool)]);
    assert_eq!(bench.of::<OwedUses>(0).of(tool), 1);
    assert_eq!(bench.of::<PlayerAction>(0).broken, 1);
}

/// What a break brings down comes after it, was nobody's work and wears nothing.
#[test]
fn what_a_break_brings_down_comes_after_it() {
    let mut bench = Bench::new();
    let rules = CollapseRules::new(&bench.packs.rules.collapse, &bench.packs.registry);
    bench.app.insert_resource(rules);
    let trunk = bench.block("mossholm_survival:oak_branch[radius=8]");
    let over = Face::PosY.neighbor(ABOVE);
    for pos in [ABOVE, over] {
        bench.put(pos, trunk);
    }
    let tool = bench.hold(0, AXE, 1, Some(9));
    let frame = bench.break_with(0, ABOVE, tool);
    assert_accepted(&frame);
    assert_eq!(bench.at(over), BlockId::AIR);
    let gone: Vec<_> = (frame.gone.iter())
        .map(|gone| (gone.pos, gone.way, gone.by))
        .collect();
    let cut = (ABOVE, Way::Broken, bench.breaker(Some(tool), false));
    assert_eq!(gone, [cut, (over, Way::Unsupported, None)]);
    let empty = Cell::single(BlockId::AIR);
    let left = [ABOVE, over].map(|pos| {
        bench
            .app
            .world()
            .main_state::<RealmBlocks>()
            .unwrap()
            .cell(pos)
    });
    assert_eq!(left, [Some(empty); 2]);
    assert_eq!(frame.tools_used, [(bench.players[0], tool)]);
    assert_eq!(bench.of::<PlayerAction>(0).broken, 1);
}
