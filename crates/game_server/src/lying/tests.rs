//! The store of lying stacks and their motion: what is stepped, what is woken, and that its lists agree.

use game_sim::VoxelWorld;
use game_voxel::{BlockRegistry, ChunkStorage, SUB_BLOCK_UNITS};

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

pub(super) fn lies(x: i32, y: i32, slot: u16) -> Lies {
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
    }
}

fn run(lying: &mut Lying, land: &(VoxelWorld, BlockRegistry), ticks: usize) -> Stepped {
    let mut all = Stepped::default();
    for _ in 0..ticks {
        let done = step(lying, (&land.0, &land.1), |_| true, 100);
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
        step(&mut lying, (&land.0, &land.1), |_| true, 4);
    }
    // Twenty steps over ten stacks: two each.
    assert!(
        ids.iter()
            .all(|&id| height(&lying, id) == height(&lying, ids[0]))
    );
    assert!(height(&lying, ids[0]) < 20 * U);
    // Nobody holds the chunk: they wait where they are.
    let before = height(&lying, ids[0]);
    step(&mut lying, (&land.0, &land.1), |_| false, 100);
    assert_eq!(height(&lying, ids[0]), before);
    assert_eq!(lying.moving.len(), 10);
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
    lying.join(one, NonZeroU16::new(6).unwrap(), Some(30));
    lying.remove(three, LyingEnd::Joined);
    agrees(&lying);
    assert_eq!(lying.ended(29, 10), [two]);
    lying.join(one, NonZeroU16::new(7).unwrap(), None);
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
