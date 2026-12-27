//! The store of creatures: who is stepped, who thinks, and that its lists agree.

use game_content::creatures::{CreatureSource, PackCreatures, load_creatures};
use game_content::test_support::{GAME_CREATURE_FILES, GAME_DIR, GAME_PACK_ID};
use game_voxel::{BlockId, ChunkStorage};

use super::*;

const U: i32 = SUB_BLOCK_UNITS;

/// The game's own content, as the server reads it.
pub(crate) struct Shipped {
    pub blocks: BlockRegistry,
    pub bodies: Bodies,
    pub creatures: PackCreatures,
    pub kinds: Kinds,
}

pub(crate) fn shipped() -> Shipped {
    shipped_and(&GAME_CREATURE_FILES[..])
}

/// The game's blocks and bodies, with the creatures of `files`.
pub(super) fn shipped_and<S: AsRef<str>>(files: &[(S, S)]) -> Shipped {
    let loaded = game_content::test_support::shipped();
    let source = CreatureSource {
        dir: GAME_DIR,
        manifest: loaded.manifest(GAME_PACK_ID).unwrap(),
        files,
    };
    let creatures = load_creatures(&[source], &loaded.bodies).unwrap();
    let bodies = Bodies::of_packs(&loaded.bodies).unwrap();
    Shipped {
        kinds: Kinds::new(&creatures, Some(&bodies)),
        blocks: loaded.registry,
        bodies,
        creatures,
    }
}

impl Shipped {
    pub fn land<'a>(&'a self, world: &'a VoxelWorld) -> Land<'a> {
        Land {
            world,
            blocks: &self.blocks,
            bodies: &self.bodies,
        }
    }

    pub fn stone(&self) -> BlockId {
        self.blocks.id_of("mossholm_survival:stone").unwrap()
    }

    /// One of `name` on the floor of [`field`] at the middle of the cell `(x, z)`.
    pub fn put(
        &self,
        creatures: &mut Creatures,
        world: &VoxelWorld,
        name: &str,
        x: i32,
        z: i32,
    ) -> CreatureId {
        let id = self.kinds.named(name).unwrap();
        let kind = (id, self.kinds.get(id).unwrap());
        creatures
            .make(kind, feet(x, 0, z), self.land(world), 100)
            .unwrap()
    }
}

pub(super) fn feet(x: i32, y: i32, z: i32) -> SubBlockPos {
    SubBlockPos::new(x * U + U / 2, y * U, z * U + U / 2)
}

/// Four chunks a side around the origin, whose floor is at height 0.
pub(crate) fn field() -> VoxelWorld {
    let stone = game_content::test_support::shipped_registry()
        .id_of("mossholm_survival:stone")
        .unwrap();
    let mut world = VoxelWorld::default();
    for (x, z) in (-2..2).flat_map(|x| (-2..2).map(move |z| (x, z))) {
        for y in -1..=0 {
            world.insert_chunk(ChunkPos::new(x, y, z), ChunkStorage::default());
        }
    }
    for (x, z) in (-64..64).flat_map(|x| (-64..64).map(move |z| (x, z))) {
        world.set_block(BlockPos::new(x, -1, z), stone);
    }
    world
}

/// Each list says the same as the creatures themselves.
fn agrees(creatures: &Creatures) {
    let there: usize = creatures.chunks.values().map(BTreeSet::len).sum();
    assert_eq!(there, creatures.all.len());
    assert!(creatures.chunks.values().all(|ids| !ids.is_empty()));
    let mut thinks = BTreeSet::new();
    for (&id, creature) in &creatures.all {
        assert_eq!(creature.chunk, creature.state.pos.block().chunk());
        assert!(creatures.chunks[&creature.chunk].contains(&id));
        thinks.extend(creature.thinks.map(|at| (at, id)));
    }
    assert_eq!(creatures.thinks, thinks);
    assert!(
        creatures
            .moving
            .keys()
            .all(|id| creatures.all.contains_key(id))
    );
}

/// Hears nothing: a tick whose news were told.
fn told(creatures: &mut Creatures) {
    creatures.changed.clear();
    creatures.gone.clear();
}

#[test]
fn a_creature_lives_by_itself_and_stays_on_its_ground() {
    let (shipped, world) = (shipped(), field());
    let mut creatures = Creatures::default();
    let names: Vec<String> = (shipped.creatures.iter())
        .map(|(name, _)| name.to_owned())
        .collect();
    let ids: Vec<CreatureId> = (names.iter().zip(-6..))
        .map(|(name, x)| shipped.put(&mut creatures, &world, name, 4 * x, 0))
        .collect();
    let from: Vec<_> = ids
        .iter()
        .map(|&id| creatures.get(id).unwrap().state.pos)
        .collect();
    let mut went = BTreeSet::new();
    for _ in 0..300 * TICK_HZ {
        creatures.tick(&shipped.kinds, shipped.land(&world), 100);
        agrees(&creatures);
        for (&id, from) in ids.iter().zip(&from) {
            let at = creatures.get(id).unwrap().state.pos;
            assert!(at.y >= 0, "{id:?} is under the floor");
            if (at.x - from.x).abs().max((at.z - from.z).abs()) > U / 2 {
                went.insert(id);
            }
        }
    }
    // Five minutes are enough for each to go somewhere.
    let stayed: Vec<_> = (ids.iter().zip(&names))
        .filter(|(id, _)| !went.contains(id))
        .collect();
    assert!(stayed.is_empty(), "{stayed:?}");
}

/// The same creatures in the same world do the same.
#[test]
fn what_they_do_comes_from_their_numbers_and_the_ticks() {
    let (shipped, world) = (shipped(), field());
    let run = || {
        let mut creatures = Creatures::default();
        for x in 0..5 {
            shipped.put(&mut creatures, &world, "rabbit", 3 * x, 0);
        }
        for _ in 0..600 {
            creatures.tick(&shipped.kinds, shipped.land(&world), 100);
        }
        creatures
    };
    let once = run();
    assert_eq!(once, run());
    let places: BTreeSet<_> = (once.all.values())
        .map(|creature| (creature.state.pos.x, creature.input.yaw))
        .collect();
    assert_eq!(places.len(), 5, "each has its own mind");
}

#[test]
fn one_that_stands_is_not_stepped_until_its_ground_changes() {
    let shipped = shipped_and(&[("statue.ron", r#"(body: "cow")"#)]);
    let mut world = field();
    let mut creatures = Creatures::default();
    let id = shipped.put(&mut creatures, &world, "statue", 0, 0);
    let ticks = |creatures: &mut Creatures, world: &VoxelWorld| {
        for _ in 0..40 {
            creatures.tick(&shipped.kinds, shipped.land(world), 100);
        }
    };
    ticks(&mut creatures, &world);
    assert_eq!(creatures.counts(), (1, 0));
    told(&mut creatures);
    ticks(&mut creatures, &world);
    assert!(
        creatures.changed.is_empty(),
        "nothing is told of one at rest"
    );

    // Far from it, then under it.
    creatures.wake_around([BlockPos::new(9, -1, 0)]);
    assert_eq!(creatures.counts(), (1, 0));
    for (x, z) in (-1..=1).flat_map(|x| (-1..=1).map(move |z| (x, z))) {
        let cell = BlockPos::new(x, -1, z);
        world.set_block(cell, BlockId::AIR);
        world.set_block(BlockPos::new(x, -2, z), shipped.stone());
        creatures.wake_around([cell]);
    }
    assert_eq!(creatures.counts(), (1, 1));
    ticks(&mut creatures, &world);
    assert_eq!(creatures.get(id).unwrap().state.pos, feet(0, -1, 0));
    assert_eq!(creatures.counts(), (1, 0));
    assert!(creatures.changed.contains(&id), "told where it stopped");
}

/// Past what is looked at cell by cell, all of the chunks that changed wake, and no other.
#[test]
fn many_changes_at_once_wake_their_chunks() {
    let shipped = shipped_and(&[("statue.ron", r#"(body: "cow")"#)]);
    let world = field();
    let mut creatures = Creatures::default();
    for x in [2, 28, -40] {
        shipped.put(&mut creatures, &world, "statue", x, 16);
    }
    for _ in 0..40 {
        creatures.tick(&shipped.kinds, shipped.land(&world), 100);
    }
    let cell = BlockPos::new(15, -1, 16);
    creatures.wake_around([cell]);
    assert_eq!(creatures.counts(), (3, 0));
    creatures.wake_around(std::iter::repeat_n(cell, MOST_LOOKED_AROUND + 1));
    assert_eq!(creatures.counts(), (3, 2));
}

/// Only those around the block put down are looked at.
#[test]
fn a_block_asks_the_creatures_around_it() {
    let (shipped, world) = (shipped(), field());
    let mut creatures = Creatures::default();
    shipped.put(&mut creatures, &world, "cow", 0, 0);
    let near = |x| {
        creatures
            .boxes_near(BlockPos::new(x, 0, 0), &shipped.kinds, &shipped.bodies)
            .count()
    };
    assert_eq!((near(0), near(-3), near(60)), (1, 1, 0));
    assert_eq!(near(i32::MAX), 0);
}

#[test]
fn one_far_from_every_player_waits_for_them() {
    let (shipped, world) = (shipped(), field());
    let mut creatures = Creatures::default();
    let id = shipped.put(&mut creatures, &world, "hen", 0, 0);
    let far = ChunkPos::new(6, 0, 0);
    creatures.look_who_lives(&[far], 5);
    agrees(&creatures);
    let was = creatures.get(id).unwrap().state;
    for _ in 0..900 {
        creatures.tick(&shipped.kinds, shipped.land(&world), 100);
    }
    assert_eq!(creatures.get(id).unwrap().state, was);
    assert_eq!(creatures.counts(), (1, 0));
    // However high the player is.
    creatures.look_who_lives(&[far, ChunkPos::new(3, 9, -4)], 5);
    agrees(&creatures);
    assert_eq!(creatures.counts(), (1, 1));
}

#[test]
fn past_the_cap_they_move_in_turn() {
    let shipped = shipped_and(&[(
        "runner.ron",
        r#"(body: "hen", does: [(name: "run", do: wander(within: 30, pace: run))])"#,
    )]);
    let world = field();
    let mut creatures = Creatures::default();
    let ids: Vec<_> = (0..6)
        .map(|x| shipped.put(&mut creatures, &world, "runner", 6 * x - 18, 0))
        .collect();
    let at = |creatures: &Creatures| -> Vec<_> {
        ids.iter()
            .map(|&id| creatures.get(id).unwrap().state.pos)
            .collect()
    };
    let from = at(&creatures);
    for _ in 0..90 {
        creatures.tick(&shipped.kinds, shipped.land(&world), 2);
    }
    for (from, to) in from.iter().zip(at(&creatures)) {
        assert_ne!(*from, to);
    }
}

#[test]
fn there_is_none_where_there_is_no_room_nor_past_the_most() {
    let (shipped, mut world) = (shipped(), field());
    let mut creatures = Creatures::default();
    let id = shipped.kinds.named("cow").unwrap();
    let kind = (id, shipped.kinds.get(id).unwrap());
    world.set_block(BlockPos::new(0, 1, 0), shipped.stone());
    let mut make = |x, most| creatures.make(kind, feet(x, 0, 0), shipped.land(&world), most);
    assert_eq!(make(0, 9), Err(NotMade::NoRoom));
    assert_eq!(make(900, 9), Err(NotMade::NoRoom));
    assert!(make(5, 1).is_ok());
    assert_eq!(make(9, 1), Err(NotMade::TooMany));
}

#[test]
fn a_chunk_that_leaves_takes_its_creatures() {
    let (shipped, world) = (shipped(), field());
    let mut creatures = Creatures::default();
    let gone = shipped.put(&mut creatures, &world, "cow", 5, 5);
    let stays = shipped.put(&mut creatures, &world, "cow", -5, 5);
    creatures.unload(ChunkPos::new(0, 0, 0));
    agrees(&creatures);
    assert!(creatures.get(gone).is_none() && creatures.get(stays).is_some());
    assert_eq!(creatures.gone, [gone]);
    assert!(!creatures.changed.contains(&gone));
}

#[test]
fn a_place_is_found_on_the_ground_near_the_one_asked_for() {
    let (shipped, mut world) = (shipped(), field());
    let kind = shipped
        .kinds
        .get(shipped.kinds.named("cow").unwrap())
        .unwrap();
    for y in 0..3 {
        world.set_block(BlockPos::new(4, y, 0), shipped.stone());
    }
    let near = |x, y| floor_near(shipped.land(&world), kind, BlockPos::new(x, y, 0));
    assert_eq!(near(0, 0), Some(feet(0, 0, 0)));
    assert_eq!(near(0, 7), Some(feet(0, 0, 0)));
    assert_eq!(near(4, 0), Some(feet(4, 3, 0)));
    assert_eq!(near(0, 20), None);
    assert_eq!(near(900, 0), None);
}
