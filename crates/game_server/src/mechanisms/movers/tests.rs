//! Which blocks that move stacks have something to do, and when: one with nothing to do is never asked again
//! until something it depends on changes.

use game_content::blocks::{LoadedPacks, PackSource, load_packs};
use game_content::test_support::{ENGINE_DIR, ENGINE_MANIFEST};

use super::updates::MAX_MOVERS_PER_CHUNK;
use super::*;
use crate::mechanisms::Mechanism;

const SCREEN: &str = r#"(slots: [
    (name: "in", count: 2, from: Block),
    (name: "out", count: 3, from: Block),
])"#;
/// The ticks between two moves of `belt` and `spout`.
const EVERY: u64 = 12;
const HERE: ChunkPos = ChunkPos::new(0, 0, 0);
const AT: BlockPos = BlockPos::new(5, 5, 5);

/// A block that holds stacks and does `components`.
fn block(properties: &str, components: &str, permutations: &str) -> String {
    format!(
        r#"(color: (1, 1, 1), properties: {{ {properties} }}, components: [
            interact(action: use), push(reaction: stays), {components}],
            permutations: [{permutations}])"#
    )
}

fn packs() -> LoadedPacks {
    let container = r#"container(screen: "mossholm:box")"#;
    let belt = block(
        "",
        &format!(
            r#"orientable(family: horizontal), {container},
               gathers(into: "in", from: [front], box: (0, 0, -3, 1, 0, -1))"#
        ),
        "",
    );
    let chest = block(
        "",
        r#"orientable(family: horizontal), container(screen: "mossholm:box", sides: [
            (from: [front], group: "in", may: [put]),
            (from: [front, up], group: "out", may: [put, take])])"#,
        "",
    );
    let spout = block(
        r#""on": bool, "wet": bool"#,
        container,
        r#"(when: { "on": true }, components: [throws(out_of: "out", to: [down], times: 2)])"#,
    );
    load_packs(&[PackSource {
        dir: ENGINE_DIR,
        manifest: ENGINE_MANIFEST,
        block_files: &[
            ("air.ron", "(solid: false, opaque: false, color: (0, 0, 0))"),
            ("belt.ron", belt.as_str()),
            ("chest.ron", chest.as_str()),
            ("spout.ron", spout.as_str()),
        ],
        tag_files: &[],
        item_files: &[],
        item_change_files: &[],
        projectile_files: &[],
        body_files: &[],
        body_change_files: &[],
        screen_files: &[("box.ron", SCREEN)],
        sky_files: &[],
        gauge_files: &[],
        gauge_change_files: &[],
        mode_files: &[],
        mode_change_files: &[],
        hand_files: &[],
    }])
    .unwrap()
}

struct World {
    registry: BlockRegistry,
    updates: MoverUpdates,
    now: u64,
}

impl World {
    fn new() -> Self {
        let loaded = packs();
        let mut updates = MoverUpdates::default();
        updates.follow(&Arc::new(MoverRules::new(
            &loaded.rules.movers,
            &loaded.registry,
        )));
        Self {
            registry: loaded.registry,
            updates,
            now: 100,
        }
    }

    fn id(&self, key: &str) -> BlockId {
        let mut ids = self.registry.ids();
        ids.find(|&id| self.registry.state_key(id).as_deref() == Some(key))
            .unwrap_or_else(|| panic!("no state `{key}`"))
    }

    fn set(&mut self, pos: BlockPos, key: &str) {
        let id = self.id(key);
        self.updates.settled(pos, Some(id));
    }

    /// So many ticks, in which every move ends as `went` says: when there was one, from now.
    fn goes(&mut self, ticks: u64, went: Went) -> Vec<(u64, Way)> {
        let mut made = Vec::new();
        for tick in 0..ticks {
            self.updates.plan(self.now);
            while let Some(one) = self.updates.due(self.now) {
                made.push((tick, one.1));
                self.updates.went(one, went, self.now);
            }
            self.now += 1;
        }
        made
    }
}

const BELT: &str = "mossholm:belt[facing=north]";
const ON: &str = "mossholm:spout[on=true,wet=false]";
const OFF: &str = "mossholm:spout[on=false,wet=false]";

#[test]
fn sides_and_boxes_turn_with_the_block() {
    let world = World::new();
    let rules = &world.updates.rules;
    let north = rules.moving(world.id(BELT), Way::Gathers).unwrap();
    assert_eq!(north.sides, [Face::NegZ]);
    let from = |x, z| BlockPos::new(AT.x + x, AT.y, AT.z + z);
    assert_eq!(north.cells(AT), Some((from(0, -3), from(1, -1))));
    let east = rules.moving(world.id("mossholm:belt[facing=east]"), Way::Gathers);
    let east = east.unwrap();
    assert_eq!(east.sides, [Face::PosX]);
    assert_eq!(east.cells(AT), Some((from(1, 0), from(3, 1))));
    assert_eq!(rules.moving(world.id(BELT), Way::Throws), None);
    assert_eq!(rules.moving(world.id(OFF), Way::Throws), None);

    let chest = world.id("mossholm:chest[facing=east]");
    let (first, others) = (0..2, 2..5);
    let every = [
        ((Face::PosX, true), vec![first, others.clone()]),
        ((Face::PosX, false), vec![others.clone()]),
        ((Face::PosY, true), vec![others]),
        ((Face::NegZ, true), vec![]),
    ];
    for ((face, put), slots) in every {
        assert_eq!(rules.slots(chest, face, put), slots, "{face:?} {put}");
    }
    assert!(rules.slots(world.id(BELT), Face::PosY, true).is_empty());
}

#[test]
fn one_goes_on_while_it_moves_and_sleeps_when_it_does_not() {
    let mut world = World::new();
    world.set(AT, BELT);
    let gathers = |ticks: &[u64]| -> Vec<(u64, Way)> {
        ticks.iter().map(|&tick| (tick, Way::Gathers)).collect()
    };
    assert_eq!(
        world.goes(2 * EVERY + 1, Went::Moved),
        gathers(&[EVERY, 2 * EVERY])
    );
    assert_eq!(world.goes(2 * EVERY, Went::Nothing), gathers(&[EVERY - 1]));
    assert!(world.updates.is_empty(), "it costs nothing");
    assert_eq!(world.goes(200, Went::Nothing), []);

    // What is not beside it, nor in its box.
    world.updates.changed(BlockPos::new(5, 7, 5));
    world.updates.stirred([BlockPos::new(5, 5, 6)]);
    assert!(world.updates.is_empty());
    // Its own stacks, those beside it, what lies in its box: each once, that long after.
    for told in 0..4 {
        match told {
            0 => world.updates.changed(AT),
            1 => world.updates.changed(BlockPos::new(5, 5, 4)),
            2 => world.updates.stirred([BlockPos::new(6, 5, 2)]),
            _ => world.updates.known(HERE),
        }
        assert_eq!(
            world.goes(2 * EVERY, Went::Nothing),
            gathers(&[EVERY]),
            "{told}"
        );
    }
    // Woken again and again, it goes no faster.
    let mut looks = 0;
    for _ in 0..3 * EVERY + 1 {
        world.updates.changed(AT);
        looks += world.goes(1, Went::Moved).len();
    }
    assert_eq!(looks, 3);
}

#[test]
fn what_cannot_be_done_yet_is_done_later() {
    let mut world = World::new();
    world.set(AT, BELT);
    let far = world.now + 100;
    let looks = world.goes(EVERY + 1, Went::Later(far));
    assert_eq!(looks, [(EVERY, Way::Gathers)]);
    let looks = world.goes(100, Went::Nothing);
    assert_eq!(looks, [(far - 100 - EVERY - 1, Way::Gathers)]);
    // Never faster than it goes.
    world.updates.changed(AT);
    world.goes(EVERY + 1, Went::Later(0));
    assert_eq!(world.goes(EVERY, Went::Nothing).len(), 1);
}

#[test]
fn one_that_throws_a_number_of_times_does_so_once_it_turns() {
    let mut world = World::new();
    let throws = [(0, Way::Throws), (EVERY, Way::Throws)];
    world.set(AT, OFF);
    assert_eq!(world.goes(50, Went::Moved), []);
    world.set(AT, ON);
    assert_eq!(world.goes(50, Went::Moved), throws, "the first at once");
    // Neither what is around it nor another part of its state is a turn.
    world.updates.changed(AT);
    world.set(AT, "mossholm:spout[on=true,wet=true]");
    assert_eq!(world.goes(50, Went::Moved), []);
    // A time that finds nothing is one.
    world.set(AT, OFF);
    world.set(AT, ON);
    assert_eq!(world.goes(50, Went::Nothing), throws);
    world.updates.changed(AT);
    assert_eq!(world.goes(50, Went::Moved), []);
    // One that could not be tried is not.
    world.set(AT, OFF);
    world.set(AT, ON);
    assert_eq!(world.goes(50, Went::Waits).len(), 1);
    world.updates.changed(AT);
    let left = world.goes(50, Went::Moved);
    assert_eq!(left.len(), 2, "both are left: {left:?}");
    // Turned back before its second.
    world.set(AT, OFF);
    world.set(AT, ON);
    assert_eq!(world.goes(1, Went::Moved).len(), 1);
    world.set(AT, OFF);
    assert_eq!(world.goes(50, Went::Moved), []);
}

#[test]
fn a_chunk_brings_its_blocks_and_takes_them_away() {
    let mut world = World::new();
    let (belt, on) = (world.id(BELT), world.id(ON));
    let mut blocks = ChunkStorage::default();
    // On the north edge, so that what is before it is another chunk's.
    let edge = BlockPos::new(5, 5, 0);
    blocks.set(edge.split().1, belt);
    blocks.set(AT.split().1, on);
    let rules = Arc::clone(&world.updates.rules);
    let moving = rules.scan(&blocks);
    assert_eq!(moving.len(), 2);
    assert_eq!(rules.scan(&ChunkStorage::default()), []);
    let block = |pos: BlockPos| Some(blocks.get(pos.split().1));
    world.updates.integrated(HERE, &moving, block);
    let looks = world.goes(50, Went::Nothing);
    assert_eq!(looks, [(EVERY, Way::Gathers)], "it had thrown before");

    let north = ChunkPos::new(0, 0, -1);
    world.updates.integrated(north, &[], block);
    assert_eq!(world.goes(50, Went::Nothing).len(), 1, "it may be there");
    world.updates.unloaded(north);
    world.updates.unloaded(HERE);
    world.updates.integrated(north, &[], block);
    world.updates.known(north);
    assert!(world.updates.is_empty());
    assert!(!world.updates.has_boxes());
}

#[test]
fn a_chunk_has_so_many_and_no_more() {
    let mut world = World::new();
    let cells = LocalPos::all().map(|at| HERE.block(at));
    // The box of those of the north edge is in the next chunk.
    let all = MAX_MOVERS_PER_CHUNK + 200;
    for pos in cells.take(all) {
        world.set(pos, BELT);
    }
    let dropped = usize::try_from(world.updates.dropped).unwrap();
    assert!(dropped > 0);
    let looks = world.goes(EVERY + 1, Went::Nothing).len();
    assert_eq!(looks, all - dropped);
}
