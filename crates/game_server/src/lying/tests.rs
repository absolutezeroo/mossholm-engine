//! The store of lying stacks and their motion: what is stepped, what is woken, and that its lists agree.

use game_content::items::ItemRegistry;
use game_sim::VoxelWorld;
use game_voxel::{BlockRegistry, ChunkStorage, SUB_BLOCK_UNITS};

use super::motion::Stepped;
use super::*;

const U: i32 = SUB_BLOCK_UNITS;

/// Two chunks side by side whose floor is at height 0.
pub(super) fn land() -> (VoxelWorld, BlockRegistry) {
    let blocks = game_content::test_support::shipped_registry();
    let stone = blocks.id_of("mossholm_survival:stone").unwrap();
    let mut world = VoxelWorld::default();
    for x in 0..=1 {
        for y in -1..=0 {
            world.insert_chunk(ChunkPos::new(x, y, 0), ChunkStorage::default());
        }
    }
    for z in 0..32 {
        for x in 0..64 {
            world.set_block(BlockPos::new(x, -1, z), stone);
        }
    }
    (world, blocks)
}

pub(crate) fn lies(x: i32, y: i32, slot: u16) -> Lies {
    let half = U / 2;
    let body = LyingBody::still(SubBlockPos::new(x * U + half, y * U, 16 * U + half));
    Lies {
        at: (body.cell().chunk(), slot),
        item: ItemId::new(u64::from(slot) + 1).unwrap(),
        body,
        kind: Some(ItemTypeId(1)),
        count: NonZeroU16::new(3).unwrap(),
        until: Some(900),
        taken_from: 0,
        thrower: None,
        source: None,
        within: SUB_BLOCK_UNITS,
        stuck: None,
        improved: false,
        gathered: Gathered::default(),
    }
}

fn run(lying: &mut Lying, land: &(VoxelWorld, BlockRegistry), ticks: usize) -> Stepped {
    let mut all = Stepped::default();
    for _ in 0..ticks {
        let done = step(
            lying,
            (&land.0, &land.1, &ItemRegistry::default()),
            |_| true,
            &mut 100,
        );
        all.crossings.extend(done.crossings);
        all.rested.extend(done.rested);
        agrees(lying);
    }
    all
}

/// Each list says the same as the stacks themselves.
fn agrees(lying: &Lying) {
    let cells: BTreeSet<_> = (lying.stacks.iter())
        .map(|(&id, lies)| (lies.body.cell(), id))
        .collect();
    assert_eq!(lying.cells, cells);
    let ends: BTreeSet<_> = (lying.stacks.iter())
        .filter_map(|(&id, lies)| Some((lies.until?, id)))
        .collect();
    assert_eq!(lying.ends, ends);
    let slots: usize = lying.chunks.values().map(BTreeMap::len).sum();
    assert_eq!(slots, lying.stacks.len());
    assert!(lying.chunks.values().all(|slots| !slots.is_empty()));
    for (&id, lies) in &lying.stacks {
        let (chunk, slot) = lies.at;
        assert_eq!(lying.chunks[&chunk][&slot], id);
        assert_eq!(lies.body.cell().chunk(), chunk);
    }
    let gone = |id: &LyingId| !lying.stacks.contains_key(id);
    assert!(!lying.moving.keys().any(gone));
    for (&chunk, parked) in &lying.parked {
        assert!(!parked.is_empty());
        for id in parked.keys() {
            assert_eq!(lying.stacks[id].at.0, chunk);
            assert!(!lying.moving.contains_key(id));
        }
    }
}

#[test]
fn what_rests_is_stepped_no_more_until_a_cell_near_it_changes() {
    let mut land = land();
    let mut lying = Lying::default();
    let id = lying.put(lies(5, 3, 0), true).unwrap();
    let done = run(&mut lying, &land, 200);
    assert_eq!(done.rested, [id]);
    assert!(lying.moving.is_empty());
    assert_eq!(lying.get(id).unwrap().body.at.y, 0);

    // Far from it: it sleeps on. A neighbour that changes nothing for it: nobody is told of anything.
    lying.happened.clear();
    lying.wake_around([BlockPos::new(20, 0, 16)]);
    assert!(lying.moving.is_empty());
    lying.wake_around([BlockPos::new(6, 0, 16)]);
    assert_eq!(lying.moving.len(), 1);
    assert_eq!(run(&mut lying, &land, 5).rested, []);
    assert!(lying.is_still(id));
    assert_eq!(lying.happened, []);

    // Its floor goes: it falls into the hole, said to move once and to rest once.
    let hole = BlockPos::new(5, -1, 16);
    land.0.set_block(hole, game_voxel::BlockId::AIR);
    let under = BlockPos::new(5, -2, 16);
    let stone = land.1.id_of("mossholm_survival:stone").unwrap();
    land.0.set_block(under, stone);
    lying.wake_around([hole]);
    let done = run(&mut lying, &land, 100);
    // Into the chunk below, which is for others to make its own.
    assert_eq!(done.crossings.first().unwrap().to, ChunkPos::new(0, -1, 0));
    lying.cross(done.crossings[0], 7);
    agrees(&lying);
    assert_eq!(run(&mut lying, &land, 100).rested, [id]);
    assert_eq!(lying.get(id).unwrap().at, (ChunkPos::new(0, -1, 0), 7));
    let said: Vec<_> = lying.happened.iter().collect();
    assert!(
        matches!(
            said.as_slice(),
            [
                Happened::In(_, LyingEvent::Moves { .. }),
                Happened::Crossed { .. },
                Happened::In(_, LyingEvent::Rests { .. }),
            ]
        ),
        "{said:?}"
    );
}

/// Its watchers draw it pointing the way it flew until they are told of it again.
#[test]
fn one_no_longer_stuck_is_told_even_where_it_stays() {
    let mut land = land();
    let mut lying = Lying::default();
    let cell = BlockPos::new(6, 0, 16);
    let stone = land.1.id_of("mossholm_survival:stone").unwrap();
    land.0.set_block(cell, stone);
    let mut stuck = lies(5, 0, 0);
    let points = game_protocol::Points { yaw: 0, pitch: 0 };
    stuck.stuck = Some(Stuck { cell, points });
    let id = lying.put(stuck, true).unwrap();
    run(&mut lying, &land, 5);
    assert!(lying.is_still(id));
    lying.happened.clear();

    land.0.set_block(cell, game_voxel::BlockId::AIR);
    lying.wake_around([cell]);
    run(&mut lying, &land, 5);
    assert!(lying.is_still(id) && lying.get(id).unwrap().stuck.is_none());
    let said: Vec<_> = lying.happened.iter().collect();
    assert!(
        matches!(
            said.as_slice(),
            [
                Happened::In(_, LyingEvent::Moves { .. }),
                Happened::In(_, LyingEvent::Rests { .. }),
            ]
        ),
        "{said:?}"
    );
}

#[test]
fn a_crossing_refused_leaves_it_on_its_side() {
    let land = land();
    let mut lying = Lying::default();
    let mut thrown = lies(31, 1, 0);
    thrown.body.vel.x = U / 4;
    let id = lying.put(thrown, true).unwrap();
    let mut crossing = None;
    for _ in 0..20 {
        let done = run(&mut lying, &land, 1);
        if let Some(&found) = done.crossings.first() {
            crossing = Some(found);
            break;
        }
    }
    assert_eq!(crossing.unwrap().to, ChunkPos::new(1, 0, 0));
    lying.stop(crossing.unwrap());
    let done = run(&mut lying, &land, 100);
    assert_eq!((done.crossings, done.rested), (Vec::new(), vec![id]));
    let lies = lying.get(id).unwrap();
    assert_eq!((lies.at.0, lies.body.at.y), (ChunkPos::new(0, 0, 0), 0));
}

#[test]
fn a_tick_moves_so_many_and_each_in_turn() {
    let land = land();
    let mut lying = Lying::default();
    let ids: Vec<_> = (0_u16..10)
        .map(|n| lying.put(lies(i32::from(n) + 1, 20, n), false).unwrap())
        .collect();
    let height = |lying: &Lying, id| lying.get(id).unwrap().body.at.y;
    for _ in 0..5 {
        step(
            &mut lying,
            (&land.0, &land.1, &ItemRegistry::default()),
            |_| true,
            &mut 4,
        );
    }
    // Twenty steps over ten stacks: two each.
    assert!(
        ids.iter()
            .all(|&id| height(&lying, id) == height(&lying, ids[0]))
    );
    assert!(height(&lying, ids[0]) < 20 * U);
    // Nobody holds the chunk: they wait where they are.
    let before = height(&lying, ids[0]);
    step(
        &mut lying,
        (&land.0, &land.1, &ItemRegistry::default()),
        |_| false,
        &mut 100,
    );
    assert_eq!(height(&lying, ids[0]), before);
    agrees(&lying);
    // They take no turn from those of a chunk somebody holds, and none is taken for one at rest.
    assert!(lying.moving.is_empty() && !lying.is_still(ids[0]));
    let beside = lying.put(lies(40, 20, 0), false).unwrap();
    let held = |chunk: ChunkPos| chunk.x == 1;
    for _ in 0..4 {
        step(
            &mut lying,
            (&land.0, &land.1, &ItemRegistry::default()),
            held,
            &mut 1,
        );
    }
    assert!(height(&lying, beside) < 20 * U);
    assert_eq!(height(&lying, ids[0]), before);
    // One that goes, and one a change beside it would wake: parked until somebody comes.
    lying.remove(ids[9], LyingEnd::Late);
    lying.wake_around([lying.get(ids[0]).unwrap().body.cell()]);
    agrees(&lying);
    step(
        &mut lying,
        (&land.0, &land.1, &ItemRegistry::default()),
        |_| true,
        &mut 100,
    );
    agrees(&lying);
    assert!(lying.parked.is_empty());
    assert!(ids[..9].iter().all(|&id| height(&lying, id) < before));
}

/// The chunk below has no room: it waits above, moving no more, and goes on once something left it.
#[test]
fn one_a_full_chunk_below_refused_goes_on_once_there_is_room() {
    let mut land = land();
    land.0
        .set_block(BlockPos::new(5, -1, 16), game_voxel::BlockId::AIR);
    let mut lying = Lying::default();
    let below = ChunkPos::new(0, -1, 0);
    let there = lying.put(lies(9, -2, 0), false).unwrap();
    let id = lying.put(lies(5, 1, 0), true).unwrap();
    let falls = |lying: &mut Lying| {
        (0..100).find_map(|_| {
            let done = run(lying, &land, 1);
            done.crossings.into_iter().find(|found| found.id == id)
        })
    };
    let crossing = falls(&mut lying).unwrap();
    assert_eq!(crossing.to, below);
    lying.stop(crossing);
    assert!(lying.is_still(id));
    assert_eq!(falls(&mut lying), None);
    lying.remove(there, LyingEnd::Late);
    assert!(!lying.is_still(id));
    let crossing = falls(&mut lying).unwrap();
    lying.cross(crossing, 0);
    agrees(&lying);
}

#[test]
fn it_ends_in_time_and_a_longer_time_wins() {
    let mut lying = Lying::default();
    let [one, two, three] = [(0, 10), (1, 20), (2, 30)].map(|(slot, until)| {
        let lies = Lies {
            until: Some(until),
            ..lies(4, 0, slot)
        };
        lying.put(lies, false).unwrap()
    });
    assert_eq!(lying.ended(9, 10), []);
    assert_eq!(lying.ended(20, 10), [one, two]);
    assert_eq!(lying.ended(20, 1), [one]);
    lying.join(
        one,
        NonZeroU16::new(6).unwrap(),
        (Some(30), (0, None), None),
    );
    lying.remove(three, LyingEnd::Joined);
    agrees(&lying);
    assert_eq!(lying.ended(29, 10), [two]);
    lying.join(one, NonZeroU16::new(7).unwrap(), (None, (0, None), None));
    assert_eq!(lying.ended(u64::MAX, 10), [two]);
    // A slot is of one, and is free again once it went.
    assert_eq!(lying.put(lies(4, 0, 0), false), None);
    assert_eq!(lying.free_slot(ChunkPos::new(0, 0, 0), 3), Some(2));
    assert_eq!(lying.free_slot(ChunkPos::new(0, 0, 0), 2), None);
    assert_eq!(lying.unload(ChunkPos::new(0, 0, 0)).len(), 2);
    agrees(&lying);
}

#[test]
fn who_threw_it_waits_longer() {
    let thrower = PlayerId::FIRST;
    let thrown = Lies {
        taken_from: 15,
        thrower: Some((thrower, 60)),
        ..lies(4, 0, 0)
    };
    let may = |player, now| thrown.may_be_taken_by(player, now);
    assert!(!may(PlayerId::new(2).unwrap(), 14) && may(PlayerId::new(2).unwrap(), 15));
    assert!(!may(thrower, 59) && may(thrower, 60));
}

/// One made of two has a source only when both had the same: never a wrong one.
#[test]
fn two_that_join_keep_the_source_they_share() {
    use LyingSource::{Block, Creature, Player};
    let joined = |one, other| {
        let mut lying = Lying::default();
        lying.read(ChunkPos::new(0, 0, 0));
        let lies = Lies {
            source: one,
            ..lies(4, 0, 0)
        };
        let id = lying.put(lies, false).unwrap();
        lying.join(id, NonZeroU16::new(6).unwrap(), (None, (0, None), other));
        lying.get(id).unwrap().source
    };
    assert_eq!(joined(Some(Block), Some(Block)), Some(Block));
    assert_eq!(joined(Some(Block), Some(Creature)), None);
    assert_eq!(joined(Some(Player), None), None);
    assert_eq!(joined(None, Some(Player)), None);
    assert_eq!(joined(None, None), None);
}

/// The later of each, and only one thrower is remembered: two that both still wait are kept apart.
#[test]
fn two_that_become_one_keep_the_later_waits() {
    let [one, two] = [1, 2].map(|number| PlayerId::new(number).unwrap());
    let thrown = |taken_from, thrower| Lies {
        taken_from,
        thrower,
        ..lies(4, 0, 0)
    };
    let (first, more) = (thrown(15, Some((one, 60))), thrown(45, Some((one, 90))));
    let others = thrown(20, Some((two, 65)));
    assert_eq!(first.waits_with(&more, 50), Some((45, Some((one, 90)))));
    assert_eq!(more.waits_with(&first, 50), Some((45, Some((one, 90)))));
    assert_eq!(first.waits_with(&others, 59), None);
    // The first has waited: only the other is remembered.
    assert_eq!(first.waits_with(&others, 60), Some((20, Some((two, 65)))));
    assert_eq!(others.waits_with(&first, 65), Some((20, None)));
    let given = thrown(30, None);
    assert_eq!(given.waits_with(&first, 0), Some((30, Some((one, 60)))));
}

/// Many changes at once wake whole chunks, and few only what is beside them.
#[test]
fn a_flood_of_changes_wakes_the_chunk() {
    let mut lying = Lying::default();
    let far = lying.put(lies(2, 0, 0), false).unwrap();
    lying.moving.clear();
    let line = |most: i32| (0..most).map(|n| BlockPos::new(20 + n % 8, 0, n / 8));
    lying.wake_around(line(100));
    assert!(lying.moving.is_empty());
    lying.wake_around((0..2).flat_map(|_| line(200)));
    assert_eq!(lying.moving.keys().collect::<Vec<_>>(), [&far]);
}

/// A field is switched on, off, goes with its chunk and comes back: what it reaches wakes each time, nothing
/// else does, and a field that changes nothing costs nothing.
#[test]
fn a_field_wakes_what_it_reaches_as_it_comes_and_as_it_goes() {
    let (mut world, blocks) = land();
    let id = |state: &str| {
        let name = format!("mossholm_survival:pull_crystal[powered={state},repels=false]");
        blocks.id_of(&name).unwrap()
    };
    world.follow_fields(&blocks);
    // In one chunk, what it draws in the other.
    let core = BlockPos::new(30, 1, 16);
    world.set_block(core, id("false"));
    let mut lying = Lying::default();
    let near = lying.put(lies(34, 0, 0), true).unwrap();
    let far = lying.put(lies(50, 0, 1), true).unwrap();
    let mut land = (world, blocks.clone());
    run(&mut lying, &land, 50);
    let woken = |lying: &mut Lying, world: &VoxelWorld, changed: &[BlockPos]| {
        lying.wake_drawn(world, changed.iter().copied());
        let ids: Vec<_> = lying.moving.keys().copied().collect();
        lying.moving.clear();
        ids
    };
    assert_eq!(woken(&mut lying, &land.0, &[core]), []);
    land.0.set_block(core, id("true"));
    assert_eq!(woken(&mut lying, &land.0, &[core]), [near]);
    assert_eq!(
        woken(&mut lying, &land.0, &[core]),
        [],
        "nothing changed since"
    );
    // Its chunk leaves the memory, and comes back.
    let chunk = core.chunk();
    let blocks_there = land.0.shared_chunk(chunk).unwrap().clone();
    land.0.remove_chunk(chunk);
    lying.unload(chunk);
    assert_eq!(woken(&mut lying, &land.0, &[]), [near]);
    land.0.insert_chunk(chunk, blocks_there);
    lying.arrived(chunk);
    assert_eq!(woken(&mut lying, &land.0, &[]), [near]);
    land.0.set_block(core, id("false"));
    assert_eq!(woken(&mut lying, &land.0, &[core]), [near]);
    assert!(lying.fields.is_empty() && lying.is_still(far));
}

/// Many at once: no stack each of them reaches is forgotten, whatever is woken besides.
#[test]
fn many_fields_at_once_wake_all_they_reach() {
    let (mut world, blocks) = land();
    let on = "mossholm_survival:pull_crystal[powered=true,repels=false]";
    let on = blocks.id_of(on).unwrap();
    world.follow_fields(&blocks);
    let mut lying = Lying::default();
    for (x, slot) in (0..64).step_by(4).zip(0..) {
        lying.put(lies(x, 0, slot), true).unwrap();
    }
    lying.moving.clear();
    let cells: Vec<_> = (0..64)
        .flat_map(|x| [10, 22].map(|z| BlockPos::new(x, 0, z)))
        .collect();
    for &cell in &cells {
        world.set_block(cell, on);
    }
    lying.wake_drawn(&world, cells);
    assert_eq!(lying.moving.len(), lying.stacks.len());
}
