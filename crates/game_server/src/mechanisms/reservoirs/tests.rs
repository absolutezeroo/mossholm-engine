//! Which blocks that keep a fluid have something to do, and when, and what their rules say of each side and
//! of each quantity: one with nothing to do is never asked again until something it depends on changes.

use game_content::blocks::{LoadedPacks, PackSource, load_packs, load_reservoirs};
use game_content::test_support::{ENGINE_DIR, ENGINE_MANIFEST};
use game_voxel::{BlockPos, ChunkPos};

use super::updates::MAX_RESERVOIRS_PER_CHUNK;
use super::*;
use crate::edit::test_game::FLOW;
use crate::mechanisms::Mechanism;

/// The ticks between two moves of `pump`.
const EVERY: u64 = 12;
const HERE: ChunkPos = ChunkPos::new(0, 0, 0);
const AT: BlockPos = BlockPos::new(5, 5, 5);

const TANK: &str = r#"(color: (1, 1, 1), properties: { "level": int(0, 3) }, components: [
    push(reaction: stays), reservoir(holds: 4000, shows: "level", accepts: ["mossholm:flow"])])"#;
const VALVE: &str = r#"(color: (1, 1, 1), properties: { "on": bool }, components: [
    orientable(family: horizontal), push(reaction: stays), reservoir(holds: 1000, sides: [
        (from: [front], may: [put]), (from: [front, up], may: [take])])],
    permutations: [(when: { "on": true }, components: [
        draws(from: [front]), drains(to: [back, down], amount: 100, every_s: 1)])])"#;
const PUMP: &str = r#"(color: (1, 1, 1), components: [
    push(reaction: stays), reservoir(holds: 1000), draws(from: [down], sources: true)])"#;

fn packs() -> LoadedPacks {
    let mut loaded = load_packs(&[PackSource {
        dir: ENGINE_DIR,
        manifest: ENGINE_MANIFEST,
        block_files: &[
            ("air.ron", "(solid: false, opaque: false, color: (0, 0, 0))"),
            ("flow.ron", FLOW),
            ("pump.ron", PUMP),
            ("tank.ron", TANK),
            ("valve.ron", VALVE),
        ],
        tag_files: &[],
        item_files: &[],
        item_change_files: &[],
        projectile_files: &[],
        body_files: &[],
        body_change_files: &[],
        screen_files: &[],
        sky_files: &[],
        gauge_files: &[],
        gauge_change_files: &[],
        mode_files: &[],
        mode_change_files: &[],
        hand_files: &[],
    }])
    .unwrap();
    loaded.rules.reservoirs = load_reservoirs(&loaded).unwrap();
    loaded
}

struct World {
    registry: BlockRegistry,
    updates: ReservoirUpdates,
    now: u64,
}

impl World {
    fn new() -> Self {
        let loaded = packs();
        let rules = ReservoirRules::new(&loaded.rules.reservoirs, &loaded.registry);
        let mut updates = ReservoirUpdates::default();
        updates.follow(&Arc::new(rules));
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

const BARE: &str = "mossholm:pump";
const ON: &str = "mossholm:valve[facing=east,on=true]";
const OFF: &str = "mossholm:valve[facing=east,on=false]";

#[test]
fn sides_turn_with_the_block() {
    let world = World::new();
    let rules = &world.updates.rules;
    let own = rules.reservoir(world.id(ON)).unwrap();
    assert_eq!(own.way(Way::Draws).unwrap().sides, [Face::PosX]);
    let drains = own.way(Way::Drains).unwrap();
    assert_eq!(drains.sides, [Face::NegX, Face::NegY]);
    assert_eq!((drains.amount, drains.sources), (100, false));
    // Two entries speak of the front: each side lets what any of them says.
    let lets = |face| [own.lets(face, true), own.lets(face, false)];
    assert_eq!(lets(Face::PosX), [true, true]);
    assert_eq!(lets(Face::PosY), [false, true]);
    assert_eq!(lets(Face::NegX), [false, false]);
    let off = rules.reservoir(world.id(OFF)).unwrap();
    assert!(Way::ALL.into_iter().all(|way| off.way(way).is_none()));
    // Nothing said: both ways by every side.
    let pump = rules.reservoir(world.id(BARE)).unwrap();
    assert!(
        Face::ALL
            .into_iter()
            .all(|face| pump.lets(face, true) && pump.lets(face, false))
    );
    assert_eq!(rules.source("mossholm:flow"), Some(flow(&world.registry)));
    assert_eq!(rules.source(BARE), None);
}

/// The source of `flow`.
fn flow(registry: &BlockRegistry) -> BlockId {
    let mut ids = registry.ids();
    ids.find(|&id| registry.fluid(id) == Some(SOURCE)).unwrap()
}

#[test]
fn it_has_room_for_one_fluid_and_no_more_than_it_holds() {
    let world = World::new();
    let rules = &world.updates.rules;
    let tank = rules.reservoir(world.id("mossholm:tank[level=0]")).unwrap();
    let flow = "mossholm:flow";
    assert_eq!(tank.room(None, flow), 4_000);
    assert_eq!(tank.room(Some((flow, 3_900)), flow), 100);
    // A content update made it smaller than what it holds: nothing more goes in, nothing is lost.
    assert_eq!(tank.room(Some((flow, 9_000)), flow), 0);
    assert_eq!(tank.room(None, "mossholm:other"), 0, "it takes one alone");
    let pump = rules.reservoir(world.id(BARE)).unwrap();
    assert_eq!(pump.room(None, "mossholm:other"), 1_000);
    assert_eq!(pump.room(Some((flow, 1)), "mossholm:other"), 0);
}

#[test]
fn the_level_is_empty_or_full_only_when_it_is() {
    let world = World::new();
    let rules = &world.updates.rules;
    let tank = rules.reservoir(world.id("mossholm:tank[level=0]")).unwrap();
    let shows = |amount| tank.showing(amount).unwrap().0;
    let steps = [0, 1, 1_999, 2_000, 3_999, 4_000, 9_000].map(shows);
    assert_eq!(steps, [0, 1, 1, 2, 2, 3, 3]);
    let full = tank.showing(4_000).unwrap().1;
    assert_eq!(full, world.id("mossholm:tank[level=3]"));
    let pump = rules.reservoir(world.id(BARE)).unwrap();
    assert_eq!(pump.showing(500), None);
}

#[test]
fn one_goes_on_while_it_moves_and_sleeps_when_it_does_not() {
    let mut world = World::new();
    world.set(AT, BARE);
    let draws = |ticks: &[u64]| -> Vec<(u64, Way)> {
        ticks.iter().map(|&tick| (tick, Way::Draws)).collect()
    };
    let moves = world.goes(2 * EVERY + 1, Went::Moved);
    assert_eq!(moves, draws(&[EVERY, 2 * EVERY]));
    assert_eq!(world.goes(2 * EVERY, Went::Nothing), draws(&[EVERY - 1]));
    assert!(world.updates.is_empty(), "it costs nothing");
    assert_eq!(world.goes(200, Went::Nothing), []);
    world.updates.changed(BlockPos::new(5, 7, 5));
    assert!(world.updates.is_empty(), "not beside it");
    for told in [AT, BlockPos::new(5, 4, 5)] {
        world.updates.changed(told);
        assert_eq!(world.goes(2 * EVERY, Went::Nothing), draws(&[EVERY]));
    }
    // Woken again and again, it goes no faster.
    let mut looks = 0;
    for _ in 0..3 * EVERY + 1 {
        world.updates.changed(AT);
        looks += world.goes(1, Went::Moved).len();
    }
    assert_eq!(looks, 3);
    let far = world.now + 100;
    world.updates.changed(AT);
    world.goes(EVERY + 1, Went::Later(far));
    let left = far - world.now;
    assert_eq!(world.goes(100, Went::Nothing), draws(&[left]));
}

#[test]
fn a_state_that_does_the_same_keeps_its_date_and_another_forgets_it() {
    let mut world = World::new();
    world.set(AT, ON);
    world.goes(5, Went::Moved);
    // Written again as it was: what a change around it does.
    world.set(AT, ON);
    let looks = world.goes(EVERY, Went::Moved);
    assert_eq!(looks, [(EVERY - 5, Way::Draws)]);
    world.set(AT, OFF);
    assert!(world.updates.is_empty());
    assert_eq!(world.goes(50, Went::Moved), []);
    world.set(AT, ON);
    world.updates.settled(AT, None);
    assert!(world.updates.is_empty(), "broken");
}

#[test]
fn a_chunk_brings_its_blocks_and_takes_them_away() {
    let mut world = World::new();
    let mut blocks = ChunkStorage::default();
    // On the bottom, so that what is under it is another chunk's.
    let edge = BlockPos::new(5, 0, 5);
    blocks.set(edge.split().1, world.id(BARE));
    blocks.set(AT.split().1, world.id("mossholm:tank[level=0]"));
    // It does nothing in this state, and is no less a reservoir.
    blocks.set(BlockPos::new(9, 9, 9).split().1, world.id(OFF));
    let rules = Arc::clone(&world.updates.rules);
    let keeping = rules.scan(&blocks);
    assert_eq!(keeping.len(), 2);
    assert_eq!(rules.scan(&ChunkStorage::default()), []);
    let block = |pos: BlockPos| Some(blocks.get(pos.split().1));
    world.updates.integrated(HERE, &keeping, block);
    assert_eq!(world.updates.next_unseen(world.now), Some(AT));
    assert_eq!(world.updates.next_unseen(world.now), None);
    assert_eq!(world.goes(50, Went::Nothing).len(), 1);

    let under = ChunkPos::new(0, -1, 0);
    world.updates.integrated(under, &[], block);
    assert_eq!(world.goes(50, Went::Nothing).len(), 1, "it may be there");
    world.updates.put_off(AT, world.now + 5);
    world.updates.unloaded(HERE);
    world.updates.integrated(under, &[], block);
    assert!(world.updates.is_empty());
}

/// Those that wait longest come first, wherever they stand; one put off is looked at once, at its date, however
/// often what it holds changes meanwhile.
#[test]
fn levels_are_shown_in_the_order_they_changed() {
    let mut world = World::new();
    let (low, high) = (AT, BlockPos::new(9, 9, 9));
    let tank = "mossholm:tank[level=0]";
    world.set(high, tank);
    world.goes(1, Went::Nothing);
    world.updates.plan(world.now);
    world.set(low, tank);
    assert_eq!(world.updates.next_unseen(world.now), Some(high));
    assert_eq!(world.updates.next_unseen(world.now), Some(low));
    assert_eq!(world.updates.next_unseen(world.now), None);

    world.updates.put_off(low, world.now + 5);
    world.updates.changed(low);
    world.updates.changed(low);
    assert_eq!(world.updates.next_unseen(world.now), None);
    assert_eq!(world.updates.next_unseen(world.now + 5), Some(low));
    assert!(world.updates.is_empty());
}

#[test]
fn a_chunk_has_so_many_and_no_more() {
    let mut world = World::new();
    let all = MAX_RESERVOIRS_PER_CHUNK + 200;
    for local in LocalPos::all().take(all) {
        world.set(HERE.block(local), BARE);
    }
    assert_eq!(world.updates.dropped, 200);
    let looks = world.goes(EVERY + 1, Went::Nothing).len();
    assert_eq!(looks, MAX_RESERVOIRS_PER_CHUNK);
}
