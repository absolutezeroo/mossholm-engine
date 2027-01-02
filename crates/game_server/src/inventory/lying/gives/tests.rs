//! What the blocks that went leave on the ground: how many stacks, with which tool, and that the stacks of a
//! container come out of it whole.

use crate::realm::{MainState as _, RealmBlocks, RealmChunk};
use game_sim::VoxelWorld;
use std::sync::{Arc, Mutex};

use bevy::ecs::system::RunSystemOnce as _;
use game_content::blocks::Way;
use game_persistence::{ChunkKey, OwedChunk, OwedGive, OwedWhat, RealmId, StoredStack};
use game_protocol::ItemId;
use game_voxel::{BlockId, Cell, ChunkStorage};

use super::super::tests::{
    BLOCK, BLOCKS, HERE, ITEMS, OTHER, U, game, join, lying, other_realm, recorded, sources, ticks,
};
use super::*;
use crate::inventory::lying::{LyingStacks, lie};
use crate::inventory::{SelectedSlot, StackData, improve, improving};
use crate::loot::tests::{rules_giving, shipped_rules};
use crate::lying::{Lying, LyingLimits};
use std::num::NonZeroU32;

const STONE: &str = "mossholm_survival:stone";
const COBBLE: &str = "mossholm_survival:cobblestone";
const PICK: &str = "mossholm_survival:wooden_pickaxe";
const CHEST: &str = "mossholm_survival:chest";
/// Where the blocks were: over the floor, far from every player.
const AT: BlockPos = BlockPos::new(5, 0, 5);

/// The floor of the other tests, in a world where blocks are paid for, with what the shipped packs give.
fn giving() -> App {
    let mut app = game();
    app.insert_resource(shipped_rules())
        .insert_main(EditHolds {
            blocks: [id(CHEST)].into(),
            ..EditHolds::default()
        })
        .init_main::<Containers>()
        .init_main::<FrameEdits>()
        .init_main::<OwedGives>()
        .init_resource::<Tick>()
        .add_systems(Update, give_blocks.before(lie));
    app
}

/// The state `name` says, or the default one of the block it names.
fn id(name: &str) -> BlockId {
    if let Some(state) = BLOCKS.id_of(name) {
        return state;
    }
    let block = BLOCKS.type_of(name).unwrap();
    BLOCKS.default_state(block).unwrap()
}

/// The block `name` of `pos` goes in the next tick.
fn goes(app: &mut App, pos: BlockPos, name: &str, way: Way, by: Option<Breaker>) {
    let cells = [Cell::single(id(name)), Cell::single(BlockId::AIR)];
    let mut frame = app.world_mut().main_state_mut::<FrameEdits>().unwrap();
    frame.went(&BLOCKS, pos, cells, way, by);
}

fn here(name: &str, count: u16) -> (ChunkPos, String, u16) {
    (HERE, name.to_owned(), count)
}

/// What the player holds of a tool decides, never what its client says alone.
#[test]
fn the_right_tool_in_the_hand_gives_and_a_claimed_one_does_not() {
    let pick = ITEMS.id_of(PICK);
    for (held, claimed, found) in [
        (Some(PICK), pick, vec![here(COBBLE, 1)]),
        // Mined as a hand does: the tool that did no work, and wears of none, gives nothing.
        (Some(PICK), None, vec![]),
        (Some(BLOCK), None, vec![]),
        (Some(BLOCK), pick, vec![]),
        (None, pick, vec![]),
    ] {
        let mut app = giving();
        let stacks: Vec<(u16, &str, u16)> = held.map(|name| (0, name, 1)).into_iter().collect();
        let player = join(&mut app, 1, 50 * U, &stacks);
        let by = Breaker {
            player,
            tool: claimed,
            at_once: false,
        };
        goes(&mut app, AT, STONE, Way::Broken, Some(by));
        ticks(&mut app, 1);
        assert_eq!(lying(&app), found, "holds {held:?}, claims {claimed:?}");
    }
}

/// No tool is at work on a block that goes at once: the one in the hand is what its list asks for.
#[test]
fn a_block_that_goes_at_once_looks_at_the_hand() {
    const AT_ONCE: &str = "mossholm_survival:slime_block";
    assert!(BLOCKS.mining(id(AT_ONCE)).is_none());
    for (held, found) in [(PICK, vec![here(OTHER, 1)]), (BLOCK, vec![])] {
        let mut app = giving();
        app.insert_resource(rules_giving(AT_ONCE, OTHER, 1, Some(PICK)));
        let player = join(&mut app, 1, 50 * U, &[(0, held, 1)]);
        let by = Breaker {
            player,
            tool: None,
            at_once: false,
        };
        goes(&mut app, AT, AT_ONCE, Way::Broken, Some(by));
        ticks(&mut app, 1);
        assert_eq!(lying(&app), found, "holds {held}");
    }
}

/// One that nobody broke asks for no tool.
#[test]
fn what_falls_gives_without_a_tool() {
    let mut app = giving();
    goes(&mut app, AT, STONE, Way::Unsupported, None);
    ticks(&mut app, 1);
    assert_eq!(lying(&app), [here(COBBLE, 1)]);
    ticks(&mut app, 1);
    assert_eq!(lying(&app), [here(COBBLE, 1)], "once");
}

/// What goes together is a stack or two, not one a block, and never more than a stack of its kind may be.
#[test]
fn what_falls_together_is_added_up() {
    let mut app = giving();
    for index in 0..128 {
        // Two cubes of 4 blocks a side, one over the other.
        let pos = BlockPos::new(4 + index % 4, index / 16, 4 + index / 4 % 4);
        goes(&mut app, pos, BLOCK, Way::Unsupported, None);
    }
    for _ in 0..200 {
        goes(
            &mut app,
            BlockPos::new(20, 0, 5),
            OTHER,
            Way::Unsupported,
            None,
        );
    }
    ticks(&mut app, 1);
    let made = recorded(&app);
    let made = made.iter().filter(|op| matches!(op, ItemOp::Create { .. }));
    let most = usize::from(ITEMS.get(ITEMS.id_of(OTHER).unwrap()).unwrap().max_stack);
    assert_eq!(made.count(), 2 + 200_usize.div_ceil(most));
    let lying = lying(&app);
    let sum = |name: &str| {
        let of = lying.iter().filter(|(_, kind, _)| kind == name);
        of.map(|&(_, _, count)| u32::from(count)).sum::<u32>()
    };
    assert_eq!((sum(BLOCK), sum(OTHER)), (128, 200));
}

/// A tick makes so many, and the rest comes in the next ones.
#[test]
fn a_great_fall_takes_a_few_ticks_and_loses_nothing() {
    let mut app = giving();
    app.insert_resource(LyingLimits {
        per_chunk: 4096,
        ..LyingLimits::default()
    });
    // A tool never stacks: each one is a stack.
    app.insert_resource(rules_giving(BLOCK, PICK, 600, None));
    goes(&mut app, AT, BLOCK, Way::Washed, None);
    for expected in [MADE_PER_TICK, 2 * MADE_PER_TICK, 600, 600] {
        ticks(&mut app, 1);
        assert_eq!(lying(&app).len(), expected);
    }
}

/// What a player breaks gives nothing in a mode that says so; a container's stacks are somebody's, and come out
/// all the same, and what goes by itself gives.
#[test]
fn a_mode_may_have_broken_blocks_give_nothing() {
    let mut app = giving();
    let player = join(&mut app, 1, 50 * U, &[(0, PICK, 1)]);
    let no_drops = game_content::modes::ModeRules {
        drops: false,
        ..Default::default()
    };
    crate::test_support::live_by(&mut app, player, no_drops);
    let by = |at_once| {
        Some(Breaker {
            player,
            tool: ITEMS.id_of(PICK),
            at_once,
        })
    };
    goes(&mut app, AT, STONE, Way::Broken, by(false));
    ticks(&mut app, 1);
    assert_eq!(lying(&app), []);
    let chest = BlockPos::new(20, 0, 5);
    holding(&mut app, chest);
    goes(&mut app, chest, CHEST, Way::Broken, by(true));
    ticks(&mut app, 1);
    assert_eq!(lying(&app), [here(BLOCK, 7), here(OTHER, 2)]);
    let mut app = giving();
    goes(&mut app, AT, STONE, Way::Unsupported, None);
    ticks(&mut app, 1);
    assert_eq!(lying(&app), [here(COBBLE, 1)]);
}

/// Broken at once by its player's mode, a block that takes time gives by what is in the hand, not by the tool
/// its client says.
#[test]
fn what_a_mode_breaks_at_once_gives_by_the_hand() {
    for (held, found) in [(PICK, vec![here(COBBLE, 1)]), (BLOCK, vec![])] {
        let mut app = giving();
        let player = join(&mut app, 1, 50 * U, &[(0, held, 1)]);
        let by = Breaker {
            player,
            tool: None,
            at_once: true,
        };
        goes(&mut app, AT, STONE, Way::Broken, Some(by));
        ticks(&mut app, 1);
        assert_eq!(lying(&app), found, "holds {held}");
    }
}

/// The container of `cell` was read, and holds two stacks.
fn holding(app: &mut App, cell: BlockPos) {
    let stacks = [(1, BLOCK, 7), (4, OTHER, 2)];
    let stored = stacks.map(|(slot, name, count)| StoredStack {
        item: ItemId::new(500 + u64::from(slot)).unwrap(),
        name: name.to_owned(),
        quantity: NonZeroU16::new(count).unwrap(),
        slot,
        wear: 0,
        data: None,
        inside: Vec::new(),
    });
    let inventory = Inventory::from_stored(stored.to_vec());
    let mut containers = app.world_mut().main_state_mut::<Containers>().unwrap();
    containers.hold(cell, inventory);
}

/// The very stacks, moved: none is made anew.
#[test]
fn a_container_that_goes_leaves_its_stacks_there() {
    let mut app = giving();
    holding(&mut app, AT);
    goes(&mut app, AT, CHEST, Way::Broken, None);
    ticks(&mut app, 1);
    // The chest itself comes with them.
    assert_eq!(
        lying(&app),
        [here(BLOCK, 7), here(OTHER, 2), here(CHEST, 1)]
    );
    let [container, block] = [LyingSource::Container, LyingSource::Block].map(Some);
    assert_eq!(sources(&app), [container, container, block]);
    let moved: Vec<u64> = (recorded(&app).iter())
        .filter_map(|op| match op {
            ItemOp::Move { from, .. } => {
                assert_eq!(from.at.owner, ItemOwner::Block(RealmId::MAIN, AT));
                Some(from.item.get())
            }
            _ => None,
        })
        .collect();
    assert_eq!(moved, [501, 504]);
    let containers = app.world().main_state::<Containers>().unwrap();
    assert_eq!(containers.get(AT).unwrap().iter().count(), 0);
}

/// One of its stacks that holds stacks comes out with them.
#[test]
fn what_a_container_held_keeps_what_is_inside() {
    let mut app = giving();
    let stack = |item: u64, inside: Vec<StoredStack>| StoredStack {
        item: ItemId::new(item).unwrap(),
        name: OTHER.to_owned(),
        quantity: NonZeroU16::MIN,
        slot: 0,
        wear: 0,
        data: None,
        inside,
    };
    let holder = stack(500, vec![stack(501, Vec::new())]);
    let mut containers = app.world_mut().main_state_mut::<Containers>().unwrap();
    containers.hold(AT, Inventory::from_stored(vec![holder]));
    goes(&mut app, AT, CHEST, Way::Changed, None);
    ticks(&mut app, 1);
    let stacks = app.world().main_state::<LyingStacks>().unwrap();
    assert_eq!(stacks.0[&HERE].inside_total(), 1);
}

/// One that something else than a player took away before it was read is read first.
#[test]
fn a_container_not_read_yet_spills_once_it_is() {
    let mut app = giving();
    goes(&mut app, AT, CHEST, Way::Changed, None);
    ticks(&mut app, 3);
    assert_eq!(lying(&app), [here(CHEST, 1)]);
    holding(&mut app, AT);
    ticks(&mut app, 1);
    assert_eq!(lying(&app).len(), 3);
}

/// One that stands there again keeps them.
#[test]
fn a_container_put_back_keeps_its_stacks() {
    let mut app = giving();
    holding(&mut app, AT);
    let mut world = app.world_mut().main_state_mut::<RealmBlocks>().unwrap();
    world.set_block(AT, id(CHEST));
    goes(&mut app, AT, CHEST, Way::Broken, None);
    ticks(&mut app, 2);
    assert_eq!(lying(&app), [here(CHEST, 1)]);
    let containers = app.world().main_state::<Containers>().unwrap();
    assert_eq!(containers.get(AT).unwrap().iter().count(), 2);
}

/// A frame that reached no journal gives nothing, then or later.
#[test]
fn a_frame_that_is_in_no_journal_gives_nothing() {
    let mut app = giving();
    app.world_mut()
        .main_state_mut::<FrameEdits>()
        .unwrap()
        .begin_settling();
    goes(&mut app, AT, STONE, Way::Unsupported, None);
    ticks(&mut app, 1);
    app.insert_main(FrameEdits::default());
    ticks(&mut app, 2);
    assert_eq!(lying(&app), []);
    assert!(recorded(&app).is_empty());
}

/// What lies in a chunk is known before anything joins it.
#[test]
fn it_waits_for_the_stacks_of_its_chunk_to_be_read() {
    let mut app = giving();
    goes(&mut app, AT, BLOCK, Way::Unsupported, None);
    ticks(&mut app, 1);
    // It leaves with a stack, and is back before that one is.
    app.world_mut()
        .main_state_mut::<Lying>()
        .unwrap()
        .unload(HERE);
    goes(&mut app, AT, STONE, Way::Unsupported, None);
    ticks(&mut app, 3);
    assert_eq!(lying(&app), []);
    // Written with the change of the block: a stop now loses nothing.
    assert_eq!(owed(&app), Some(&[gives(AT, COBBLE, 1)][..]));
    // However long that takes: nothing is given up.
    app.insert_resource(Tick(1_000_000));
    ticks(&mut app, 1);
    app.world_mut()
        .main_state_mut::<Lying>()
        .unwrap()
        .arrived(HERE);
    ticks(&mut app, 2);
    assert_eq!(lying(&app), [here(COBBLE, 1)]);
    // And owed no more in the batch that makes it.
    assert_eq!(owed(&app), Some(&[][..]));
}

/// What waits in one chunk, for ever if its stacks cannot be read, leaves the others their share.
#[test]
fn one_chunk_does_not_take_all_that_may_wait() {
    let id = |name| ITEMS.id_of(name).unwrap();
    let mut owed = OwedGives::default();
    let far = ChunkPos::new(3, 0, 0);
    for kind in [STONE, COBBLE, PICK] {
        for cube in 0..512 {
            let [x, y, z] = [cube % 8, cube / 8 % 8, cube / 64].map(|at| at * 4);
            owed.add(BlockPos::new(x, y, z), None, (id(kind), None), 1);
        }
    }
    owed.add(BlockPos::new(3 * 32, 0, 0), None, (id(STONE), None), 1);
    let piles = |chunk| owed.chunks[&chunk].piles.len();
    assert_eq!((piles(ChunkPos::new(0, 0, 0)), piles(far)), (1024, 1));
}

/// Stacks recorded without the lists they were made of would be made twice: nothing of that tick is saved.
#[test]
fn what_was_cut_short_stops_the_saves() {
    for cut in [false, true] {
        let mut app = giving();
        goes(&mut app, AT, STONE, Way::Unsupported, None);
        ticks(&mut app, 1);
        assert!(!app.world().main_state::<OwedGives>().unwrap().settling);
        app.world_mut()
            .main_state_mut::<OwedGives>()
            .unwrap()
            .settling = cut;
        app.world_mut().run_system_once(stop_if_cut_short).unwrap();
        assert_eq!(app.world().resource::<ChunkSaves>().halted(), cut);
    }
}

/// The list recorded for the chunk of the tests and not sent yet.
fn owed(app: &App) -> Option<&[OwedGive]> {
    app.world()
        .resource::<ChunkSaves>()
        .pending_owed(RealmChunk {
            realm: RealmId::MAIN,
            pos: HERE,
        })
}

fn gives(cell: BlockPos, name: &str, count: u32) -> OwedGive {
    OwedGive {
        local: cell.split().1,
        what: OwedWhat::Items {
            name: name.to_owned(),
            count: NonZeroU32::new(count).unwrap(),
            data: None,
        },
    }
}

fn container(cell: BlockPos) -> OwedGive {
    OwedGive {
        local: cell.split().1,
        what: OwedWhat::Container,
    }
}

/// The world opens again with this list for the chunk of the tests.
fn opened_with(app: &mut App, list: Vec<OwedGive>) {
    let chunk = ChunkKey::main(HERE).unwrap();
    let stored = vec![OwedChunk { chunk, list }];
    app.insert_main(OwedGives::stored_in(stored, &ITEMS));
}

/// What a player had no room for lies there, whatever the packs say the block gives.
#[test]
fn one_item_lies_where_its_player_had_no_room_for_it() {
    let mut app = giving();
    let left = ITEMS.id_of(COBBLE).unwrap();
    (app.world_mut().main_state_mut::<FrameEdits>().unwrap()).turned(
        AT,
        id(STONE),
        Gives::One(left),
    );
    ticks(&mut app, 1);
    assert_eq!(lying(&app), [here(COBBLE, 1)]);
    assert_eq!(sources(&app), [None], "the block did not give it");
}

/// The same item where a block went and a creature died: two stacks, each saying which, and a pile read back
/// from the world says nothing.
#[test]
fn a_block_and_a_creature_share_no_pile() {
    let mut app = giving();
    opened_with(&mut app, vec![gives(AT, OTHER, 3)]);
    let other = ITEMS.id_of(OTHER).unwrap();
    let mut owed = app.world_mut().main_state_mut::<OwedGives>().unwrap();
    for source in [LyingSource::Creature, LyingSource::Block] {
        owed.leaves((AT, source), Drawn::from([(other, 1)]), Vec::new());
        owed.leaves((AT, source), Drawn::from([(other, 1)]), Vec::new());
    }
    let [block, creature] = [LyingSource::Block, LyingSource::Creature].map(Some);
    assert_eq!(owed.sources_in(HERE), [None, block, creature]);
    assert_eq!(owed.piles_in(HERE), [2, 2, 3]);
    ticks(&mut app, 1);
    assert_eq!(
        lying(&app),
        [here(OTHER, 3), here(OTHER, 2), here(OTHER, 2)]
    );
    assert_eq!(sources(&app), [None, block, creature]);
}

/// Nothing is written for what is made in its own tick.
#[test]
fn what_is_made_at_once_is_never_owed() {
    let mut app = giving();
    holding(&mut app, AT);
    goes(&mut app, AT, CHEST, Way::Broken, None);
    goes(&mut app, AT, STONE, Way::Unsupported, None);
    ticks(&mut app, 1);
    assert_eq!(lying(&app).len(), 4);
    assert_eq!(owed(&app), None);
}

/// Each tick of a great fall writes what is left with what it made.
#[test]
fn what_a_tick_could_not_make_is_written_with_what_it_made() {
    let mut app = giving();
    app.insert_resource(LyingLimits {
        per_chunk: 4096,
        ..LyingLimits::default()
    });
    app.insert_resource(rules_giving(BLOCK, PICK, 600, None));
    goes(&mut app, AT, BLOCK, Way::Washed, None);
    let most = u32::try_from(MADE_PER_TICK).unwrap();
    for left in [600 - most, 600 - 2 * most] {
        ticks(&mut app, 1);
        assert_eq!(owed(&app), Some(&[gives(AT, PICK, left)][..]));
    }
    ticks(&mut app, 1);
    assert_eq!(owed(&app), Some(&[][..]));
}

/// What a run left owed is made by the next one, once, without drawing: no block gives any more there.
#[test]
fn what_a_stop_left_is_made_once_by_the_next_run() {
    let mut app = giving();
    app.world_mut().remove_resource::<LootRules>();
    let chest = BlockPos::new(20, 0, 5);
    opened_with(&mut app, vec![container(chest), gives(AT, OTHER, 3)]);
    holding(&mut app, chest);
    ticks(&mut app, 1);
    let mut found = lying(&app);
    found.sort();
    let mut expected = vec![here(BLOCK, 7), here(OTHER, 2), here(OTHER, 3)];
    expected.sort();
    assert_eq!(found, expected);
    assert_eq!(owed(&app), Some(&[][..]));
    ticks(&mut app, 3);
    assert_eq!(lying(&app).len(), 3);
    let made = recorded(&app);
    let made = made.iter().filter(|op| matches!(op, ItemOp::Create { .. }));
    assert_eq!(made.count(), 1);
}

/// It waits for its chunk however long that takes: its time begins there.
#[test]
fn what_a_stop_left_waits_for_its_chunk() {
    let mut app = giving();
    opened_with(&mut app, vec![gives(AT, OTHER, 3)]);
    let mut world = app.world_mut().main_state_mut::<RealmBlocks>().unwrap();
    world.remove_chunk(HERE);
    ticks(&mut app, 2);
    app.insert_resource(Tick(1_000_000));
    ticks(&mut app, 1);
    assert_eq!(lying(&app), []);
    let mut world = app.world_mut().main_state_mut::<RealmBlocks>().unwrap();
    world.insert_chunk(HERE, ChunkStorage::default());
    ticks(&mut app, 1);
    assert_eq!(lying(&app), [here(OTHER, 3)]);
}

/// An item whose pack is gone is owed still, beside what is made.
#[test]
fn an_item_the_content_lost_stays_owed() {
    let mut app = giving();
    let lost = gives(AT, "ns:gone", 5);
    opened_with(&mut app, vec![gives(AT, OTHER, 3), lost.clone()]);
    ticks(&mut app, 2);
    assert_eq!(lying(&app), [here(OTHER, 3)]);
    assert_eq!(owed(&app), Some(&[lost][..]));
}

/// A container that went and was not read before the stop is known to the next run.
#[test]
fn a_container_that_is_being_read_is_owed_until_it_is() {
    let mut app = giving();
    goes(&mut app, AT, CHEST, Way::Changed, None);
    ticks(&mut app, 2);
    assert_eq!(owed(&app), Some(&[container(AT)][..]));
    holding(&mut app, AT);
    ticks(&mut app, 1);
    assert_eq!(owed(&app), Some(&[][..]));
}

/// In a full chunk, what blocks give takes the place of what would go first.
#[test]
fn a_full_chunk_loses_what_would_go_first() {
    let mut app = giving();
    app.insert_resource(LyingLimits {
        per_chunk: 2,
        ..LyingLimits::default()
    });
    goes(&mut app, AT, BLOCK, Way::Unsupported, None);
    ticks(&mut app, 5);
    goes(
        &mut app,
        BlockPos::new(20, 0, 5),
        OTHER,
        Way::Unsupported,
        None,
    );
    ticks(&mut app, 5);
    goes(
        &mut app,
        BlockPos::new(20, 0, 20),
        STONE,
        Way::Unsupported,
        None,
    );
    ticks(&mut app, 1);
    let mut kinds: Vec<String> = lying(&app).into_iter().map(|(_, kind, _)| kind).collect();
    kinds.sort();
    assert_eq!(kinds, [OTHER, COBBLE]);
}

/// Of the two stacks a container leaves, the second lies past the settings' limit: it is never destroyed for
/// what a block gives, which could not take its place.
#[test]
fn what_lies_past_the_limit_makes_no_room() {
    let mut app = giving();
    app.insert_resource(LyingLimits {
        per_chunk: 1,
        ..LyingLimits::default()
    });
    holding(&mut app, AT);
    goes(&mut app, AT, CHEST, Way::Changed, None);
    ticks(&mut app, 1);
    let left = |app: &App| {
        let lying = app.world().main_state::<Lying>().unwrap();
        let mut items = lying.in_chunk(HERE).filter_map(|(_, id)| lying.get(id));
        items.any(|lies| lies.item.get() == 504)
    };
    assert!(left(&app));
    for _ in 0..3 {
        goes(&mut app, AT, STONE, Way::Unsupported, None);
        ticks(&mut app, 1);
    }
    assert!(left(&app));
}

/// What went in a chunk that is there no more lies there once it is back.
#[test]
fn a_chunk_that_left_is_owed_until_it_is_back() {
    let mut app = giving();
    goes(&mut app, AT, STONE, Way::Unsupported, None);
    let mut world = app.world_mut().main_state_mut::<RealmBlocks>().unwrap();
    world.remove_chunk(HERE);
    ticks(&mut app, 1);
    assert_eq!(lying(&app), []);
    assert_eq!(owed(&app), Some(&[gives(AT, COBBLE, 1)][..]));
    let mut world = app.world_mut().main_state_mut::<RealmBlocks>().unwrap();
    world.insert_chunk(HERE, ChunkStorage::default());
    ticks(&mut app, 2);
    assert_eq!(lying(&app), [here(COBBLE, 1)]);
}

/// A rule says two goings of a block it turns and has give: the data goes with what gives.
#[test]
fn what_a_turned_block_kept_goes_with_what_it_gives() {
    let mut app = giving();
    let kind = BLOCKS.block_type(id(COBBLE)).unwrap();
    let mut frame = app.world_mut().main_state_mut::<FrameEdits>().unwrap();
    frame.turned(AT, id(COBBLE), Gives::Nothing);
    frame.turned(AT, id(COBBLE), Gives::Own);
    frame.lose_data(AT, kind, &[7]);
    ticks(&mut app, 1);
    let carried: Vec<_> = (app.world().main_state::<LyingStacks>().unwrap().0.values())
        .flat_map(Inventory::iter)
        .map(|(_, held)| held.data.as_ref().map(|data| data.bytes().to_vec()))
        .collect();
    assert_eq!(carried, [Some(vec![7])]);
}

/// What mods kept on a block goes to the item of the block itself, and to no other thing it gives.
#[test]
fn what_a_block_kept_goes_with_its_own_item() {
    for (name, data) in [(COBBLE, Some(vec![7])), (STONE, None)] {
        let mut app = giving();
        let player = join(&mut app, 1, 50 * U, &[(0, PICK, 1)]);
        let by = Breaker {
            player,
            tool: ITEMS.id_of(PICK),
            at_once: false,
        };
        goes(&mut app, AT, name, Way::Broken, Some(by));
        let kind = BLOCKS.block_type(id(name)).unwrap();
        let mut frame = app.world_mut().main_state_mut::<FrameEdits>().unwrap();
        frame.lose_data(AT, kind, &[7]);
        ticks(&mut app, 1);
        assert_eq!(lying(&app), [here(COBBLE, 1)], "{name}");
        let carried: Vec<_> = (app.world().main_state::<LyingStacks>().unwrap().0.values())
            .flat_map(Inventory::iter)
            .map(|(_, held)| held.data.as_ref().map(|data| data.bytes().to_vec()))
            .collect();
        assert_eq!(carried, [data], "{name}");
    }
}

/// Each ore yields what is smelted, to the pickaxe that is good enough for it and to no lesser one.
#[test]
fn an_ore_asks_for_its_pickaxe() {
    let name = |path: &str| format!("mossholm_survival:{path}");
    for (ore, lesser, enough, gives) in [
        ("coal_ore", None, "wooden_pickaxe", "coal"),
        (
            "iron_ore",
            Some("golden_pickaxe"),
            "stone_pickaxe",
            "raw_iron",
        ),
        (
            "copper_ore",
            Some("wooden_pickaxe"),
            "copper_pickaxe",
            "raw_copper",
        ),
        (
            "gold_ore",
            Some("stone_pickaxe"),
            "iron_pickaxe",
            "raw_gold",
        ),
    ] {
        for (pick, good) in [(lesser, false), (Some(enough), true)] {
            let Some(pick) = pick.map(name) else {
                continue;
            };
            let mut app = giving();
            let player = join(&mut app, 1, 50 * U, &[(0, &pick, 1)]);
            let by = Breaker {
                player,
                tool: ITEMS.id_of(&pick),
                at_once: false,
            };
            goes(&mut app, AT, &name(ore), Way::Broken, Some(by));
            ticks(&mut app, 1);
            let lying = lying(&app);
            assert_eq!(lying.len(), usize::from(good), "{ore} with {pick}");
            assert!(lying.iter().all(|(_, item, _)| *item == name(gives)));
        }
    }
}

/// What the pickaxe that did the work carries has an ore give more: that of the hand, never of another one held, and not
/// to who broke it at once with something else in hand.
#[test]
fn an_improved_pickaxe_has_an_ore_give_more() {
    const COAL: &str = "mossholm_survival:coal";
    let files = [(
        "lucky.ron",
        r#"(on: ["mossholm_survival:wooden_pickaxe"], changes: [amount_given(first: 200)])"#,
    )];
    for (selected, found) in [(1, 3), (0, 1), (2, 3)] {
        let mut app = giving();
        improving(app.world_mut(), &files);
        // A plain one, the improved one, and a block in the hand: then the first that does the work is the improved one.
        let mut stacks = vec![(0, PICK, 1), (1, PICK, 1), (2, BLOCK, 1)];
        if selected == 2 {
            stacks.remove(0);
        }
        let player = join(&mut app, 1, 50 * U, &stacks);
        let asked = ("mossholm_survival:lucky", None);
        improve(app.world_mut(), player, 1, asked).unwrap();
        app.world_mut()
            .entity_mut(player)
            .insert(SelectedSlot(selected));
        let by = Breaker {
            player,
            tool: ITEMS.id_of(PICK),
            at_once: false,
        };
        goes(
            &mut app,
            AT,
            "mossholm_survival:coal_ore",
            Way::Broken,
            Some(by),
        );
        ticks(&mut app, 1);
        assert_eq!(lying(&app), [here(COAL, found)], "slot {selected}");
    }
}

/// The wood of a standing tree is no item: it gives logs, the thick pieces at least.
#[test]
fn a_tree_gives_logs_where_it_is_thick() {
    let log = "mossholm_survival:oak_log";
    for (radius, way, logs) in [
        (8, Way::Unsupported, 1),
        (4, Way::Broken, 1),
        (1, Way::Broken, 0),
    ] {
        let mut app = giving();
        let branch = format!("mossholm_survival:oak_branch[radius={radius}]");
        goes(&mut app, AT, &branch, way, None);
        ticks(&mut app, 1);
        let lying = lying(&app);
        let given = lying.iter().filter(|(_, item, _)| item == log);
        assert_eq!(given.count(), logs, "{radius}, {way:?}");
    }
}

/// What one was asked: the block, the way it went, who broke it with how many stacks in hand, the tool, and what the
/// block kept.
type Question = (
    BlockId,
    Way,
    Option<(u32, usize)>,
    Option<ItemTypeId>,
    Option<Vec<u8>>,
);

/// Takes away the cobblestone, gives three of [`OTHER`] and, of a broken block, 100 of [`BLOCK`] that carry a byte, and
/// notes what it was asked.
struct Changes(Arc<Mutex<Vec<Question>>>);

impl ChangesGives for Changes {
    fn change_gives(
        &mut self,
        _: &mut VoxelWorld,
        giving: &Giving<'_>,
        drawn: &mut Drawn,
    ) -> Vec<Carrying> {
        let breaker = giving.breaker;
        let breaker = breaker.map(|(player, holds)| (player.get(), holds.iter().count()));
        let data = giving.data.map(|data| data.to_vec());
        let question = (giving.block, giving.way, breaker, giving.tool, data);
        self.0.lock().unwrap().push(question);
        drawn.remove(&ITEMS.id_of(COBBLE).unwrap());
        drawn.insert(ITEMS.id_of(OTHER).unwrap(), 3);
        let more = Carrying {
            item: ITEMS.id_of(BLOCK).unwrap(),
            count: 100,
            data: Arc::from([9]),
        };
        let adds = giving.way == Way::Broken;
        adds.then_some(more).into_iter().collect()
    }
}

/// [`giving`], with whoever changes what blocks give, and what it was asked.
fn changing() -> (App, Arc<Mutex<Vec<Question>>>) {
    let mut app = giving();
    let asked = Arc::new(Mutex::new(Vec::new()));
    let judge = Changes(Arc::clone(&asked));
    app.insert_resource(GivesJudge(Some(Box::new(judge))));
    (app, asked)
}

/// What mods make of what a block gives is what lies there, whoever took it away, and what was kept on it goes with
/// its own item: not at all without one. What they add with data is made with it, in as many stacks as it takes.
#[test]
fn what_a_block_gives_may_be_changed_before_it_is_made() {
    let (mut app, asked) = changing();
    let player = join(&mut app, 1, 50 * U, &[(0, PICK, 1)]);
    let pick = ITEMS.id_of(PICK);
    let by = Breaker {
        player,
        tool: pick,
        at_once: false,
    };
    goes(&mut app, AT, COBBLE, Way::Broken, Some(by));
    let kind = BLOCKS.block_type(id(COBBLE)).unwrap();
    let mut frame = app.world_mut().main_state_mut::<FrameEdits>().unwrap();
    frame.lose_data(AT, kind, &[7]);
    ticks(&mut app, 1);
    let mut all = lying(&app);
    all.sort();
    let mut expected = [here(OTHER, 3), here(BLOCK, 99), here(BLOCK, 1)];
    expected.sort();
    assert_eq!(all, expected);
    let held = app.world().main_state::<LyingStacks>().unwrap().0.values();
    for (_, held) in held.flat_map(Inventory::iter) {
        let data = held.data.as_ref().map(StackData::bytes);
        let carries = (held.name == BLOCK).then_some(&[9][..]);
        assert_eq!(data, carries, "{}", held.name);
    }

    let far = BlockPos::new(20, 0, 5);
    goes(&mut app, far, STONE, Way::Unsupported, None);
    ticks(&mut app, 1);
    let others = lying(&app).into_iter().filter(|(_, item, _)| item == OTHER);
    assert_eq!(others.count(), 2);
    let expected = [
        (id(COBBLE), Way::Broken, Some((1, 1)), pick, Some(vec![7])),
        (id(STONE), Way::Unsupported, None, None, None),
    ];
    assert_eq!(*asked.lock().unwrap(), expected);
}

/// The wrong tool, a block turned into another, and what a player had no room for: nobody changes those.
#[test]
fn what_gives_nothing_by_the_rules_is_not_asked() {
    let (mut app, asked) = changing();
    let player = join(&mut app, 1, 50 * U, &[]);
    let by_hand = Breaker {
        player,
        tool: None,
        at_once: false,
    };
    goes(&mut app, AT, STONE, Way::Broken, Some(by_hand));
    let mut frame = app.world_mut().main_state_mut::<FrameEdits>().unwrap();
    frame.turned(AT, id(COBBLE), Gives::Nothing);
    frame.turned(AT, id(COBBLE), Gives::One(ITEMS.id_of(COBBLE).unwrap()));
    ticks(&mut app, 1);
    assert_eq!(lying(&app), [here(COBBLE, 1)]);
    assert_eq!(*asked.lock().unwrap(), []);
}

/// A second realm like that of [`giving`].
fn giving_too(app: &mut App) -> Entity {
    let (_, realm) = other_realm(app);
    let holds = EditHolds {
        blocks: [id(CHEST)].into(),
        ..EditHolds::default()
    };
    app.world_mut().entity_mut(realm).insert(holds);
    realm
}

/// The block `name` of [`AT`] goes in the next tick, in `realm`.
fn goes_in(app: &mut App, realm: Entity, name: &str) {
    let cells = [Cell::single(id(name)), Cell::single(BlockId::AIR)];
    let mut frame = app.world_mut().get_mut::<FrameEdits>(realm).unwrap();
    frame.went(&BLOCKS, AT, cells, Way::Unsupported, None);
}

/// The same cell of each goes in the same tick.
#[test]
fn a_block_gives_in_its_realm() {
    let mut app = giving();
    let realm = giving_too(&mut app);
    goes(&mut app, AT, STONE, Way::Unsupported, None);
    goes_in(&mut app, realm, BLOCK);
    ticks(&mut app, 1);
    assert_eq!(lying(&app), [here(COBBLE, 1)]);
    let there = &app.world().get::<LyingStacks>(realm).unwrap().0;
    let names: Vec<&str> = (there.values())
        .flat_map(|stacks| stacks.iter().map(|(_, held)| held.name.as_str()))
        .collect();
    assert_eq!(names, [BLOCK]);
}

/// Each leaves more stacks than a tick makes: two realms have no more of them made than one.
#[test]
fn the_realms_share_the_stacks_made_in_a_tick() {
    let mut app = giving();
    app.insert_resource(LyingLimits {
        per_chunk: 4096,
        ..LyingLimits::default()
    });
    app.insert_resource(rules_giving(BLOCK, PICK, 600, None));
    let realm = giving_too(&mut app);
    goes(&mut app, AT, BLOCK, Way::Washed, None);
    goes_in(&mut app, realm, BLOCK);
    let mut made = 0;
    while made < 1200 {
        ticks(&mut app, 1);
        let there = app.world().get::<Lying>(realm).unwrap().len_in(HERE);
        let now = lying(&app).len() + there;
        assert_eq!(now, (made + MADE_PER_TICK).min(1200));
        // The other one begins: both have some from the second tick on.
        assert!(made == 0 || there > 0 && there < now);
        made = now;
    }
}
