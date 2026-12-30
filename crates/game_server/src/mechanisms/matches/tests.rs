//! Structures, over whole ticks: a core says that its structure is there exactly when a look at every cell
//! would, once nothing changes; what stands and what nobody builds cost nothing; and what is not loaded is
//! never taken for gone.

use proptest::prelude::*;

use super::updates::MAX_CORES_PER_CHUNK;
use super::*;
use crate::edit::Built;
use crate::edit::test_game::{FLOW, Game, START, at, body};
use game_voxel::ChunkPos;

const BLOCKS: [(&str, &str); 12] = [
    ("air.ron", "(solid: false, opaque: false, color: (0, 0, 0))"),
    ("brick.ron", "(color: (1, 1, 1))"),
    (
        // Whole, a wall of its own.
        "core.ron",
        "(color: (1, 1, 1), properties: { \"formed\": bool, \"lit\": bool }, components: [
            matches(structure: \"mossholm:hook\", property: \"formed\")])",
    ),
    ("flow.ron", FLOW),
    (
        "flower.ron",
        "(solid: false, opaque: false, color: (9, 0, 0), components: [requires_support(side: below)])",
    ),
    (
        "keeper.ron",
        "(color: (1, 1, 1), properties: { \"formed\": bool }, components: [
            matches(structure: \"mossholm:garden\", property: \"formed\")])",
    ),
    (
        "lamp.ron",
        "(color: (1, 1, 1), properties: { \"on\": bool })",
    ),
    (
        "rival.ron",
        "(color: (1, 1, 1), properties: { \"formed\": bool }, components: [
            matches(structure: \"mossholm:line\", property: \"formed\")])",
    ),
    (
        "spring.ron",
        "(color: (1, 1, 1), properties: { \"formed\": bool }, components: [
            matches(structure: \"mossholm:pool\", property: \"formed\")])",
    ),
    (
        "step.ron",
        "(color: (1, 1, 1), components: [orientable(family: horizontal)])",
    ),
    (
        "thin.ron",
        "(color: (1, 1, 1), properties: { \"formed\": bool }, components: [
            matches(structure: \"mossholm:line\", property: \"formed\")],
            permutations: [(when: { \"formed\": \"false\" }, components: [shape(collision: boxes([(0, 0, 0, 16, 2, 16)]))])],
            opaque: false)",
    ),
    (
        "tower.ron",
        "(color: (1, 1, 1), properties: { \"formed\": bool }, components: [
            matches(structure: \"mossholm:tower\", property: \"formed\")])",
    ),
];

const STRUCTURES: [(&str, &str); 5] = [
    (
        "garden.ron",
        r#"(keys: { "C": block(of: ["mossholm:keeper"]), "F": block(of: ["mossholm:flower"]) },
            layers: [["CF"]], core: "C")"#,
    ),
    (
        // A brick to the east, a step past it that looks north, nothing over the core.
        "hook.ron",
        r#"(keys: {
                "C": block(of: ["mossholm:core"]),
                "B": block(of: ["mossholm:brick", "mossholm:lamp"]),
                "S": block(of: ["mossholm:step"], when: { "facing": "north" }),
                ".": empty,
                " ": any,
            },
            layers: [["CBS"], [".  "]], core: "C")"#,
    ),
    (
        "line.ron",
        r#"(keys: {
                "C": block(of: ["mossholm:rival", "mossholm:thin"]),
                "B": block(of: ["mossholm:brick"]),
            },
            layers: [["CBB"]], core: "C", alone: true)"#,
    ),
    (
        "pool.ron",
        r#"(keys: { "C": block(of: ["mossholm:spring"]), "W": filled(by: ["mossholm:flow"]), "?": filled() },
            layers: [["CW?"]], core: "C", turns: false)"#,
    ),
    (
        "tower.ron",
        r#"(keys: { "C": block(of: ["mossholm:tower"]), "B": block(of: ["mossholm:brick"]) },
            layers: [["BBB", "BCB", "BBB"], ["BBB", "BBB", "BBB"], ["BBB", "BBB", "BBB"]], core: "C")"#,
    ),
];

const HERE: ChunkPos = ChunkPos::new(0, 0, 0);
const WEST: ChunkPos = ChunkPos::new(-1, 0, 0);
/// The way the hook goes, and where its step looks, for each quarter turn.
const TURNS: [(i32, i32, &str); 4] = [
    (1, 0, "north"),
    (0, -1, "west"),
    (-1, 0, "south"),
    (0, 1, "east"),
];

/// Two empty chunks side by side, west and east of `x = 0`.
fn game() -> Game {
    let mut game = Game::built(&BLOCKS, &STRUCTURES);
    game.load(WEST, ChunkStorage::default());
    game.load(HERE, ChunkStorage::default());
    game
}

fn is_formed(game: &Game, pos: BlockPos) -> bool {
    game.value(pos, "formed") == 1
}

fn east(pos: BlockPos, by: i32) -> BlockPos {
    at(pos.x + by, pos.y, pos.z)
}

/// The brick and the step of the hook of a core at `pos`, turned so many quarters.
fn hook(pos: BlockPos, quarters: usize) -> [(BlockPos, String); 2] {
    let (x, z, facing) = TURNS[quarters];
    [
        (at(pos.x + x, pos.y, pos.z + z), "brick".to_owned()),
        (
            at(pos.x + 2 * x, pos.y, pos.z + 2 * z),
            format!("step[facing={facing}]"),
        ),
    ]
}

/// One tick with these writes.
fn write(game: &mut Game, writes: &[(BlockPos, String)]) {
    let writes: Vec<(BlockPos, &str)> = writes.iter().map(|(pos, name)| (*pos, &**name)).collect();
    game.tick(&writes);
}

#[test]
fn a_structure_is_there_from_its_last_block_to_the_first_one_taken() {
    for quarters in 0..4 {
        let mut game = game();
        game.tick(&[(START, "core")]);
        let [brick, step] = hook(START, quarters);
        write(&mut game, std::slice::from_ref(&step));
        assert!(!is_formed(&game, START));
        write(&mut game, std::slice::from_ref(&brick));
        assert!(is_formed(&game, START), "at the tick of its last block");
        // One that will not do, and one that will.
        game.tick(&[(brick.0, "step")]);
        assert!(!is_formed(&game, START), "{quarters}: at that tick too");
        game.tick(&[(brick.0, "lamp")]);
        assert!(is_formed(&game, START));
        // Turned another way, a block is another.
        let wrong = TURNS[(quarters + 1) % 4].2;
        game.tick(&[(step.0, &format!("step[facing={wrong}]"))]);
        assert!(!is_formed(&game, START));
        write(&mut game, std::slice::from_ref(&step));
        assert!(is_formed(&game, START));
        // Something where nothing is to be, then in a cell it asks nothing of.
        let above = at(START.x, START.y + 1, START.z);
        game.tick(&[(above, "brick")]);
        assert!(!is_formed(&game, START));
        game.tick(&[(above, "air"), (east(above, 1), "brick")]);
        assert!(is_formed(&game, START));
        game.settle();
    }
}

#[test]
fn the_cells_of_a_structure_that_stands_are_given_by_letter_and_by_pages() {
    for quarters in 0..4 {
        let mut game = game();
        game.tick(&[(START, "core")]);
        let cells = |game: &Game, letter: Option<&str>, after, most| {
            let rules = &game.updates.matches.rules;
            rules.cells_standing(&game.world, START, (letter, after), most)
        };
        assert_eq!(cells(&game, None, None, 8), None, "not built");
        let [brick, step] = hook(START, quarters);
        write(&mut game, &[brick.clone(), step.clone()]);
        let all = cells(&game, None, None, 8).unwrap();
        assert_eq!(all[0], START, "{quarters}: the core first");
        assert_eq!(cells(&game, Some("B"), None, 8), Some(vec![brick.0]));
        assert_eq!(cells(&game, Some("S"), None, 8), Some(vec![step.0]));
        for none in ["Z", "BS", ""] {
            assert_eq!(
                cells(&game, Some(none), None, 8),
                Some(Vec::new()),
                "{none}"
            );
        }
        let first = cells(&game, None, None, 2).unwrap();
        let rest = cells(&game, None, first.last().copied(), 8).unwrap();
        assert_eq!([first, rest].concat(), all);
        let elsewhere = at(START.x, START.y + 5, START.z);
        assert_eq!(cells(&game, None, Some(elsewhere), 8), Some(Vec::new()));
        // As the world is now, before the core has looked again.
        game.world.set_block(brick.0, BlockId::AIR);
        assert_eq!(cells(&game, None, None, 8), None);
    }
}

#[test]
fn a_core_placed_last_finds_its_structure() {
    let mut game = game();
    write(&mut game, &hook(START, 2));
    game.tick(&[(START, "core")]);
    assert!(is_formed(&game, START));
    // Taken and put elsewhere, as a push does: it is another place.
    let next = at(START.x, START.y, START.z + 1);
    game.tick(&[(START, "air"), (next, "core[formed=true]")]);
    assert!(!is_formed(&game, next), "it said so of where it was");
    game.settle();
    assert_eq!(game.updates.matches.state(START), None);
}

#[test]
fn scripts_are_told_how_a_structure_stands_and_that_it_is_gone() {
    for quarters in 0..4 {
        let mut game = game();
        game.tick(&[(START, "core[lit=true]")]);
        let [brick, step] = hook(START, quarters);
        assert_eq!(game.tick(&[(step.0, &*step.1)]).take_built(), []);
        let built = game.tick(&[(brick.0, "brick")]).take_built();
        let there = Built {
            pos: START,
            was: game.id("core[lit=true]"),
            block: game.id("core[formed=true,lit=true]"),
            revision: game.messages.revision(HERE).unwrap(),
            stands: Some((u8::try_from(quarters).unwrap(), false)),
        };
        assert_eq!(built, [there]);
        // Its other property is no news.
        let lit = [(START, "core[formed=true,lit=false]")];
        assert_eq!(game.tick(&lit).take_built(), []);
        let gone = game.tick(&[(brick.0, "air")]).take_built();
        let [gone] = gone.as_slice() else {
            panic!("{gone:?}");
        };
        assert_eq!((gone.was, gone.block), (game.id(lit[0].1), game.id("core")));
        assert_eq!(gone.stands, None);
    }
}

#[test]
fn a_block_changed_and_put_back_in_one_tick_is_not_seen() {
    let mut game = game();
    game.tick(&[(START, "core")]);
    write(&mut game, &hook(START, 0));
    assert!(is_formed(&game, START));
    let made = game.updates.matches.made;
    game.tick(&[(east(START, 1), "air"), (east(START, 1), "brick")]);
    game.settle();
    assert_eq!(game.updates.matches.made, made);
    assert!(is_formed(&game, START));
}

#[test]
fn what_stands_and_what_nobody_builds_cost_nothing() {
    let mut game = game();
    let lone = at(START.x, START.y, START.z + 8);
    game.tick(&[(START, "core"), (lone, "core")]);
    write(&mut game, &hook(START, 0));
    game.tick(&[(east(START, 1), "lamp")]);
    game.settle();
    let looked = game.updates.matches.looked;
    for tick in 0..100 {
        // A lamp of its wall that blinks, its own light, and what is past the first wrong cell of the
        // other one.
        let lamp = ["lamp[on=true]", "lamp[on=false]"][tick % 2];
        let core = ["core[formed=true,lit=true]", "core[formed=true,lit=false]"][tick % 2];
        let far = ["air", "brick"][tick % 2];
        game.tick(&[(east(START, 1), lamp), (START, core), (east(lone, 2), far)]);
        assert!(is_formed(&game, START));
        assert!(!is_formed(&game, lone));
    }
    // The first wrong cell of each way, looked at again as the core itself is written.
    let more = game.updates.matches.looked - looked;
    assert!(more <= 400, "{more} cells for 100 ticks");
    game.settle();
    for _ in 0..100 {
        game.tick(&[]);
        assert!(game.updates.matches.is_empty());
    }
}

#[test]
fn a_support_lost_takes_its_structure_with_it() {
    let mut game = game();
    let flower = east(START, 1);
    let under = at(flower.x, flower.y - 1, flower.z);
    game.tick(&[(START, "keeper"), (under, "brick"), (flower, "flower")]);
    game.settle();
    assert!(is_formed(&game, START));
    // The flower goes as the blocks settle, after the cores had their look: the next tick sees it.
    game.tick(&[(under, "air")]);
    game.settle();
    assert_eq!(game.name(flower), "air");
    assert!(!is_formed(&game, START));
}

#[test]
fn fluids_are_asked_for_beside_blocks() {
    let mut game = game();
    game.tick(&[(START, "spring")]);
    let wet = |game: &mut Game, by: i32, name: &str| {
        // As a fluid's step has it: the cell's fluid alone.
        let (pos, fluid) = (east(START, by), game.id(name));
        game.world.set_fluid(pos, fluid).unwrap();
        game.updates.matches.changed(&game.world, pos);
        // No more than one: it flows meanwhile.
        game.tick(&[]);
    };
    wet(&mut game, 1, "flow");
    assert!(!is_formed(&game, START));
    wet(&mut game, 2, "flow");
    assert!(is_formed(&game, START));
    wet(&mut game, 1, "air");
    assert!(!is_formed(&game, START));
}

#[test]
fn a_part_not_loaded_is_not_taken_for_gone() {
    // The brick at `x = 0`, the step beyond the edge.
    let core = at(1, 5, 5);
    let [brick, step] = hook(core, 2);
    let mut game = game();
    game.tick(&[(core, "core")]);
    write(&mut game, &[brick.clone(), step.clone()]);
    assert!(is_formed(&game, core));

    let west = game.unload(WEST);
    game.settle();
    assert!(is_formed(&game, core), "as it was");
    let here = game.unload(HERE);
    game.load(HERE, here);
    game.settle();
    assert!(is_formed(&game, core), "its own chunk came back first");
    // What is there tells enough to say no, never enough to say yes.
    game.tick(&[(brick.0, "air")]);
    game.settle();
    assert!(!is_formed(&game, core));
    write(&mut game, &[brick]);
    game.settle();
    assert!(!is_formed(&game, core), "nobody can tell");
    game.load(WEST, west.clone());
    game.settle();
    assert!(is_formed(&game, core), "looked at again as the chunk comes");

    // And what came back is not what left.
    game.unload(WEST);
    let mut other = west;
    other.set(step.0.split().1, game.id("brick"));
    game.load(WEST, other);
    game.settle();
    assert!(!is_formed(&game, core));
}

#[test]
fn a_chunk_that_comes_back_changes_nothing_of_what_stands() {
    let mut game = game();
    game.tick(&[(START, "core")]);
    write(&mut game, &hook(START, 1));
    game.settle();
    let made = game.updates.matches.made;
    let blocks = game.unload(HERE);
    assert_eq!(
        game.updates.matches.state(START),
        None,
        "nothing kept of it"
    );
    assert!(game.updates.matches.is_empty());
    game.load(HERE, blocks);
    game.settle();
    assert!(is_formed(&game, START));
    assert_eq!(game.updates.matches.made, made);
}

#[test]
fn those_that_are_alone_share_no_block() {
    // Two lines that want the two bricks between them.
    let other = east(START, 3);
    let bricks = [(east(START, 1), "brick"), (east(START, 2), "brick")];
    let mut game = game();
    game.tick(&[(START, "rival"), (other, "rival")]);
    game.tick(&bricks);
    game.settle();
    let there = [START, other].map(|pos| is_formed(&game, pos));
    assert_eq!(there.into_iter().filter(|there| *there).count(), 1);

    // The one that was there first keeps them, whichever is the lowest.
    let mut game = game_of_two(other, START, &bricks);
    let told = game.updates.matches.told(&game.world, START).unwrap();
    assert_eq!(told.yields_to, Some(other));
    // Not for a chunk that goes and comes back.
    let blocks = game.unload(HERE);
    game.load(HERE, blocks);
    game.settle();
    assert_eq!(
        [START, other].map(|pos| is_formed(&game, pos)),
        [false, true]
    );
    // It goes: the other has them, at the next tick.
    game.tick(&[(other, "air")]);
    game.settle();
    assert!(is_formed(&game, START));
    // It stands no more by another block: likewise.
    let mut game = game_of_two(START, other, &bricks);
    game.tick(&[(east(START, 1), "air")]);
    game.settle();
    assert_eq!([START, other].map(|pos| is_formed(&game, pos)), [false; 2]);
    let own = [(east(other, 1), "brick"), (east(other, 2), "brick")];
    game.tick(&own);
    game.settle();
    assert_eq!(
        [START, other].map(|pos| is_formed(&game, pos)),
        [false, true]
    );
    game.tick(&[(east(START, 1), "brick")]);
    game.settle();
    assert!(is_formed(&game, START), "no block of theirs is the same");
}

#[test]
fn each_way_that_another_has_is_free_once_that_one_goes() {
    // Whole to the east and to the west, each taken by a core that was there first.
    let (left, right) = (east(START, -3), east(START, 3));
    let bricks: Vec<(BlockPos, &str)> = [-2, -1, 1, 2].map(|x| (east(START, x), "brick")).into();
    for gone in [left, right] {
        let mut game = game();
        game.tick(&[(left, "rival"), (right, "rival")]);
        game.tick(&bricks);
        game.settle();
        game.tick(&[(START, "rival")]);
        game.settle();
        let formed = [left, START, right].map(|pos| is_formed(&game, pos));
        assert_eq!(formed, [true, false, true]);
        game.tick(&[(gone, "air")]);
        game.settle();
        assert!(is_formed(&game, START), "without the one at {gone:?}");
    }
}

#[test]
fn one_that_yields_looks_again_when_what_it_yielded_to_is_not_there_any_more() {
    // The core of the first in the chunk to the west, its bricks and the second one to the east of it.
    let (first, second) = (at(-1, 5, 5), at(2, 5, 5));
    let bricks = [(at(0, 5, 5), "brick"), (at(1, 5, 5), "brick")];
    let mut game = game_of_two(first, second, &bricks);
    let mut west = game.unload(WEST);
    game.settle();
    assert!(!is_formed(&game, second), "it is only away");
    west.set(first.split().1, BlockId::AIR);
    game.load(WEST, west);
    game.settle();
    assert!(is_formed(&game, second));
}

#[test]
fn one_that_is_near_and_shares_nothing_takes_nothing() {
    // The first one's last brick is in a chunk that is away: nobody can tell of it.
    let first = at(1, 5, 5);
    let mut game = game();
    game.tick(&[
        (first, "rival"),
        (at(0, 5, 5), "brick"),
        (at(-1, 5, 5), "brick"),
    ]);
    game.settle();
    assert!(is_formed(&game, first));
    let (_, here) = (game.unload(WEST), game.unload(HERE));
    game.load(HERE, here);
    game.settle();
    assert!(is_formed(&game, first), "as it was");
    // Its box, turned any way, holds the bricks of the second one; none of its cells is one of them.
    let second = at(2, 5, 6);
    game.tick(&[
        (second, "rival"),
        (at(2, 5, 7), "brick"),
        (at(2, 5, 8), "brick"),
    ]);
    game.settle();
    assert!(is_formed(&game, second));
}

#[test]
fn a_core_that_nothing_suits_says_so_with_one_cell_a_tick() {
    let mut game = game();
    game.matches.cells = 1;
    game.tick(&[(START, "core[formed=true]")]);
    // Four ways, each wrong after the core.
    game.settle();
    assert!(!is_formed(&game, START));
    let looked = game.updates.matches.looked;
    assert!(looked <= 8, "{looked}: none of them twice");
}

/// `first` and its bricks, then `second`.
fn game_of_two(first: BlockPos, second: BlockPos, bricks: &[(BlockPos, &str)]) -> Game {
    let mut game = game();
    game.tick(&[(first, "rival")]);
    game.tick(bricks);
    game.settle();
    game.tick(&[(second, "rival")]);
    game.settle();
    assert_eq!(
        [first, second].map(|pos| is_formed(&game, pos)),
        [true, false]
    );
    game
}

#[test]
fn a_look_goes_on_where_the_tick_stopped_it() {
    let mut game = game();
    game.matches.cells = 1;
    game.tick(&[(START, "tower")]);
    game.fill(4..7, 5..8, 4..7, "brick");
    game.set(START, "tower");
    // Written behind the frames' back, but for the one it waits for.
    game.tick(&[(at(START.x - 1, START.y, START.z - 1), "brick")]);
    game.settle();
    assert!(is_formed(&game, START), "27 cells, one a tick");
    assert!(game.updates.matches.looked < 60);
}

#[test]
fn a_change_that_cannot_be_made_is_tried_again() {
    let mut game = game();
    game.tick(&[(START, "rival"), (east(START, 1), "brick")]);
    game.settle();
    let caps = game.caps;
    (game.caps.global, game.caps.per_client) = (0, 0);
    // Its last block comes with a chunk that is not modified yet, and there is no room for one more.
    let mut blocks = game.unload(HERE);
    blocks.set(east(START, 2).split().1, game.id("brick"));
    game.residency = crate::world::ChunkResidency::default();
    game.load(HERE, blocks);
    game.ticks(3);
    assert!(!is_formed(&game, START));
    assert!(game.updates.matches.put_off > 0);
    game.caps = caps;
    game.settle();
    assert!(is_formed(&game, START));

    // Whole, it would close on who stands in it.
    let mut game = self::game();
    game.bodies = vec![body(START)];
    let line = [
        (START, "thin"),
        (east(START, 1), "brick"),
        (east(START, 2), "brick"),
    ];
    game.tick(&line);
    game.ticks(20);
    assert!(!is_formed(&game, START));
    game.bodies.clear();
    game.settle();
    assert!(is_formed(&game, START));
}

#[test]
fn a_core_tells_what_it_misses_first() {
    let mut game = game();
    game.tick(&[(START, "core")]);
    let [brick, step] = hook(START, 1);
    write(&mut game, &[brick]);
    game.settle();
    let told = game.updates.matches.told(&game.world, START).unwrap();
    assert_eq!(told.plan.name, "mossholm:hook");
    assert!(told.stands.is_none());
    // The form that has the most, not the first one.
    let (cell, want) = told.missing.unwrap();
    assert_eq!((cell, want.letter), (step.0, 'S'));
    assert_eq!(want.named, ["mossholm:step"]);
    assert_eq!(
        (told.right, told.of),
        (3, 4),
        "its core, a brick and nothing over it"
    );
    write(&mut game, &[step]);
    game.settle();
    let told = game.updates.matches.told(&game.world, START).unwrap();
    assert_eq!(told.stands.map(|form| form.quarters), Some(1));
    assert_eq!(told.missing, None);
    assert_eq!(game.updates.matches.told(&game.world, east(START, 9)), None);
}

#[test]
fn a_chunk_holds_so_many_structures_and_no_more() {
    let mut game = game();
    let most = i32::try_from(MAX_CORES_PER_CHUNK).unwrap();
    let place = |index: i32| at(4 + index % 20, 4 + index / 400, 4 + index / 20 % 20);
    let cores: Vec<(BlockPos, &str)> = (0..=most).map(|index| (place(index), "core")).collect();
    game.tick(&cores);
    assert_eq!(game.updates.matches.dropped, 1);
    assert_eq!(game.updates.matches.state(place(most)), None);
    game.settle();
    // One less elsewhere, and it is written again.
    game.tick(&[(place(0), "air"), (place(most), "air")]);
    game.tick(&[(place(most), "core")]);
    assert!(game.updates.matches.state(place(most)).is_some());
}

/// What happens in one step of the random test.
#[derive(Clone, Copy, Debug)]
enum Does {
    Writes(BlockPos, usize),
    /// A core and what it wants.
    Builds(BlockPos, usize),
    Unloads(bool),
    Loads(bool),
}

fn place() -> impl Strategy<Value = BlockPos> {
    (-4..4, 5..7, 4..8).prop_map(|(x, y, z)| at(x, y, z))
}

fn does() -> impl Strategy<Value = Does> {
    prop_oneof![
        6 => (place(), 0_usize..9).prop_map(|(pos, block)| Does::Writes(pos, block)),
        2 => (place(), 0_usize..4).prop_map(|(pos, turn)| Does::Builds(pos, turn)),
        1 => any::<bool>().prop_map(Does::Unloads),
        1 => any::<bool>().prop_map(Does::Loads),
    ]
}

/// Whether a hook stands around the core at `pos`, by a look at each of its cells.
fn stands(game: &Game, pos: BlockPos) -> bool {
    let is = |pos: BlockPos, names: &[&str]| names.contains(&&*game.name(pos));
    let is_free = game.name(at(pos.x, pos.y + 1, pos.z)) == "air";
    is_free
        && (0..4).any(|quarters| {
            let [(brick, _), (step, state)] = hook(pos, quarters);
            is(brick, &["brick", "lamp"]) && game.world.block(step) == Some(game.id(&state))
        })
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(48))]

    /// Whatever is written, comes and goes, and however few cells a tick looks at: once nothing changes,
    /// each core says what a look at every cell does.
    #[test]
    fn what_a_core_says_is_what_is_there(
        steps in proptest::collection::vec((does(), 0_u32..3), 1..60),
        cells in 1_usize..12,
    ) {
        const NAMES: [&str; 9] = [
            "air", "brick", "lamp", "core", "core[formed=true]",
            "step[facing=north]", "step[facing=west]", "step[facing=south]", "step[facing=east]",
        ];
        let mut game = game();
        game.matches.cells = cells;
        let mut away: BTreeMap<ChunkPos, ChunkStorage> = BTreeMap::new();
        for (does, ticks) in steps {
            let writes: Vec<(BlockPos, String)> = match does {
                Does::Writes(pos, block) => vec![(pos, NAMES[block].to_owned())],
                Does::Builds(pos, quarters) => {
                    let mut all = vec![(pos, "core".to_owned())];
                    all.extend(hook(pos, quarters));
                    all
                }
                Does::Unloads(west) => {
                    let chunk = if west { WEST } else { HERE };
                    away.entry(chunk).or_insert_with(|| game.unload(chunk));
                    Vec::new()
                }
                Does::Loads(west) => {
                    let chunk = if west { WEST } else { HERE };
                    if let Some(blocks) = away.remove(&chunk) {
                        game.load(chunk, blocks);
                    }
                    Vec::new()
                }
            };
            let loaded: Vec<(BlockPos, String)> = writes
                .into_iter()
                .filter(|(pos, _)| !away.contains_key(&pos.chunk()))
                .collect();
            write(&mut game, &loaded);
            game.ticks(ticks);
        }
        for (chunk, blocks) in away {
            game.load(chunk, blocks);
        }
        game.settle();
        for x in -7..8 {
            for y in 5..7 {
                for z in 1..11 {
                    let pos = at(x, y, z);
                    if game.name(pos) == "core" {
                        prop_assert_eq!(is_formed(&game, pos), stands(&game, pos), "{:?}", pos);
                    }
                }
            }
        }
    }

    /// Those that are `alone`, over random writes: none has a block of another, and one that is not there
    /// though it is whole yields to one that is.
    #[test]
    fn no_block_is_of_two_that_are_alone(
        writes in proptest::collection::vec(
            (((3_i32..9), (3_i32..9)).prop_map(|(x, z)| at(x, 5, z)), 0_usize..5, 0_u32..2),
            1..80,
        ),
        cells in 1_usize..20,
    ) {
        const NAMES: [&str; 5] = ["air", "brick", "brick", "brick", "rival"];
        let mut game = game();
        game.matches.cells = cells;
        for (pos, name, ticks) in writes {
            game.tick(&[(pos, NAMES[name])]);
            game.ticks(ticks);
        }
        game.settle();
        let bricks = |pos: BlockPos, quarters: usize| {
            let (x, z, _) = TURNS[quarters];
            [1, 2].map(|by| at(pos.x + by * x, pos.y, pos.z + by * z))
        };
        let mut taken: Vec<BlockPos> = Vec::new();
        let mut others: Vec<BlockPos> = Vec::new();
        for (x, z) in (3..9).flat_map(|x| (3..9).map(move |z| (x, z))) {
            let pos = at(x, 5, z);
            if game.name(pos) != "rival" {
                continue;
            }
            if is_formed(&game, pos) {
                let (quarters, _) = game.updates.matches.stands(pos).unwrap();
                for brick in bricks(pos, quarters.into()) {
                    prop_assert_eq!(game.name(brick), "brick");
                    prop_assert!(!taken.contains(&brick), "{:?} is of two", brick);
                    taken.push(brick);
                }
            } else {
                others.push(pos);
            }
        }
        for pos in others {
            for quarters in 0..4 {
                let own = bricks(pos, quarters);
                let is_whole = own.iter().all(|&brick| game.name(brick) == "brick");
                prop_assert!(
                    !is_whole || own.iter().any(|brick| taken.contains(brick)),
                    "{:?} is whole and nobody has its bricks",
                    pos
                );
            }
        }
    }
}
