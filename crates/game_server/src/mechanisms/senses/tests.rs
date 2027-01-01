//! What blocks count, over whole ticks: what they show is what a count of everything would say, once
//! nothing moves; a lower count waits; and a world where nothing moves costs nothing.

use std::num::NonZeroU16;

use game_content::blocks::{LoadedPacks, PackSource, load_packs};
use game_content::test_support::{ENGINE_DIR, ENGINE_MANIFEST};
use game_protocol::{ItemId, LyingEnd, LyingId};
use game_sim::LyingBody;
use game_voxel::{ChunkPos, SUB_BLOCK_UNITS, SubBlockPos};
use proptest::prelude::*;

use super::updates::MAX_SENSED_PER_CHUNK;
use super::*;
use crate::edit::test_game::{FLOW, Game, START, at, body};
use crate::lying::{Gathered, Lies};

/// A block that is nothing in the way, with these components.
macro_rules! open {
    ($properties:literal, $components:literal) => {
        concat!(
            "(solid: false, opaque: false, color: (1, 1, 1), properties: { ",
            $properties,
            " }, components: [",
            $components,
            "])"
        )
    };
}

const BLOCKS: [(&str, &str); 14] = [
    ("air.ron", "(solid: false, opaque: false, color: (0, 0, 0))"),
    (
        // The players over it and around, five blocks wide.
        "eye.ron",
        open!(
            "\"level\": int(0, 3)",
            "senses(counts: players, box: (-2, 0, -2, 2, 2, 2), shows: \"level\")"
        ),
    ),
    (
        // As `eye`, but for how long it keeps what it counted.
        "quick.ron",
        open!(
            "\"level\": int(0, 3)",
            "senses(counts: players, box: (-2, 0, -2, 2, 2, 2), shows: \"level\", keeps_ms: 0)"
        ),
    ),
    (
        // The two cells before it.
        "ahead.ron",
        open!(
            "\"on\": bool",
            "orientable(family: horizontal),
             senses(counts: players, box: (0, 0, -2, 0, 0, -1), shows: \"on\", keeps_ms: 0)"
        ),
    ),
    (
        // Those who came from its front, in the three cells before it.
        "gate.ron",
        open!(
            "\"level\": int(0, 3)",
            "orientable(family: horizontal),
             senses(counts: players, came_by: [front], box: (0, 0, -3, 0, 1, -1), shows: \"level\",
                    keeps_ms: 0)"
        ),
    ),
    (
        // Those who go faster than five blocks a second.
        "dash.ron",
        open!(
            "\"on\": bool",
            "senses(counts: players, faster_than: 5, box: (-8, 0, -1, 7, 2, 1), shows: \"on\", keeps_ms: 0)"
        ),
    ),
    ("flow.ron", FLOW),
    ("oil.ron", FLOW),
    (
        // The fluid in the four cells over it, a step for each full one.
        "gauge.ron",
        open!(
            "\"level\": int(0, 4)",
            "senses(counts: fluid, box: (0, 1, 0, 0, 4, 0), shows: \"level\", each: 8, keeps_ms: 0)"
        ),
    ),
    (
        "oily.ron",
        open!(
            "\"level\": int(0, 15)",
            "senses(counts: fluid, only: [\"mossholm:oil\"], box: (0, 1, 0, 0, 4, 0), shows: \"level\",
                    keeps_ms: 0)"
        ),
    ),
    (
        "scale.ron",
        open!(
            "\"level\": int(0, 15)",
            "senses(counts: stacks, box: (-1, 0, -1, 1, 1, 1), shows: \"level\", keeps_ms: 0)"
        ),
    ),
    (
        "tally.ron",
        open!(
            "\"level\": int(0, 15)",
            "senses(counts: items, box: (-1, 0, -1, 1, 1, 1), shows: \"level\", each: 4, keeps_ms: 0)"
        ),
    ),
    (
        "picky.ron",
        open!(
            "\"level\": int(0, 15)",
            "senses(counts: stacks, only: [\"mossholm:gem\"], box: (-1, 0, -1, 1, 1, 1),
                    shows: \"level\", keeps_ms: 0)"
        ),
    ),
    (
        // As `eye`, with a property of something else.
        "wet.ron",
        open!(
            "\"level\": int(0, 3), \"wet\": bool",
            "senses(counts: players, box: (-2, 0, -2, 2, 2, 2), shows: \"level\")"
        ),
    ),
];

const HERE: ChunkPos = ChunkPos::new(0, 0, 0);
const WEST: ChunkPos = ChunkPos::new(-1, 0, 0);
/// How long a block keeps what it counted when it does not say, in ticks.
const KEPT: u32 = 15;

fn packs() -> LoadedPacks {
    let mut loaded = load_packs(&[PackSource {
        dir: ENGINE_DIR,
        manifest: ENGINE_MANIFEST,
        block_files: &BLOCKS,
        tag_files: &[],
        item_files: &[("gem.ron", "()"), ("ore.ron", "()")],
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
    // As the server does once it has read the tags of items.
    let tags = game_content::pack_rules::load_item_tags::<&str>(&[], &loaded).unwrap();
    loaded.rules.senses = game_content::blocks::load_sensed(&loaded, &tags).unwrap();
    loaded
}

/// Two empty chunks side by side, west and east of `x = 0`.
fn game() -> Game {
    let mut game = Game::with(packs());
    game.load(WEST, ChunkStorage::default());
    game.load(HERE, ChunkStorage::default());
    game
}

/// Ticks until nothing is left to judge, once what moved since the last one was seen.
fn rest(game: &mut Game) {
    game.tick(&[]);
    game.settle();
}

fn level(game: &Game) -> u16 {
    game.value(START, "level")
}

/// `count` items of `name` lying still in the middle of `pos`.
fn lay(game: &mut Game, pos: BlockPos, name: &str, count: u16) -> LyingId {
    let half = SUB_BLOCK_UNITS / 2;
    let SubBlockPos { x, y, z } = SubBlockPos::from_block(pos);
    let lies = Lies {
        at: (pos.chunk(), game.lying.free_slot(pos.chunk(), 256).unwrap()),
        item: ItemId::new(1).unwrap(),
        body: LyingBody::still(SubBlockPos::new(x + half, y, z + half)),
        kind: game.items.id_of(name),
        count: NonZeroU16::new(count).unwrap(),
        until: None,
        taken_from: 0,
        thrower: None,
        source: None,
        within: SUB_BLOCK_UNITS,
        stuck: None,
        improved: false,
        gathered: Gathered::default(),
    };
    game.lying.put(lies, true).unwrap()
}

#[test]
fn the_players_in_the_box_are_counted() {
    let mut game = game();
    game.tick(&[(START, "eye")]);
    rest(&mut game);
    assert_eq!(level(&game), 0);
    // The box ends two blocks off.
    game.bodies = vec![body(at(START.x + 3, START.y, START.z))];
    game.tick(&[]);
    assert_eq!(level(&game), 0, "beside it");
    game.bodies = vec![body(at(START.x + 2, START.y, START.z))];
    game.tick(&[]);
    assert_eq!(level(&game), 1, "at the tick it comes");
    game.bodies.push(body(START));
    game.bodies.push(body(at(START.x, START.y + 2, START.z)));
    game.tick(&[]);
    assert_eq!(level(&game), 3, "two in one tick");
    game.bodies.push(body(START));
    rest(&mut game);
    assert_eq!(level(&game), 3, "no more than its last value");
}

#[test]
fn a_body_across_the_edge_of_the_box_is_in_it() {
    let mut game = game();
    game.tick(&[(START, "eye")]);
    let mut near = body(at(START.x + 3, START.y, START.z));
    let into = near.min.x - SubBlockPos::from_block(at(START.x + 3, 0, 0)).x;
    near.min.x -= into;
    near.max.x -= into;
    game.bodies = vec![near];
    rest(&mut game);
    assert_eq!(level(&game), 0, "against it is not in it");
    near.min.x -= 1;
    near.max.x -= 1;
    game.bodies = vec![near];
    rest(&mut game);
    assert_eq!(level(&game), 1);
}

#[test]
fn a_lower_count_shows_once_it_lasted() {
    let mut game = game();
    game.tick(&[(START, "eye")]);
    game.bodies = vec![body(START)];
    rest(&mut game);
    // Gone from the game, or taken far away: it is nowhere near at that tick.
    game.bodies.clear();
    game.ticks(KEPT);
    assert_eq!(level(&game), 1, "kept");
    game.tick(&[]);
    assert_eq!(level(&game), 0);
    // Back before it was over: nothing ever showed.
    game.bodies = vec![body(START)];
    rest(&mut game);
    for _ in 0..5 {
        game.bodies.clear();
        game.ticks(KEPT - 1);
        assert_eq!(level(&game), 1);
        game.bodies = vec![body(START)];
        game.ticks(2);
        assert_eq!(level(&game), 1);
    }
    game.ticks(KEPT * 2);
    assert_eq!(level(&game), 1, "what waited was forgotten");
}

#[test]
fn the_box_turns_with_the_block() {
    for (facing, x, z) in [
        ("north", 0, -1),
        ("east", 1, 0),
        ("south", 0, 1),
        ("west", -1, 0),
    ] {
        let mut game = game();
        let name = format!("ahead[facing={facing}]");
        game.tick(&[(START, name.as_str())]);
        for (dx, dz) in [(0, -1), (1, 0), (0, 1), (-1, 0)] {
            for far in 1..=3 {
                game.bodies = vec![body(at(START.x + dx * far, START.y, START.z + dz * far))];
                rest(&mut game);
                let seen = (dx, dz) == (x, z) && far <= 2;
                assert_eq!(
                    game.value(START, "on"),
                    u16::from(seen),
                    "{facing}: {far} blocks to ({dx}, {dz})"
                );
            }
        }
    }
}

#[test]
fn only_those_who_came_by_the_side_it_says_are_counted() {
    for (facing, x, z) in [
        ("north", 0, -1),
        ("east", 1, 0),
        ("south", 0, 1),
        ("west", -1, 0),
    ] {
        // So far ahead of the block, so far to its side.
        let away = |ahead: i32, aside: i32| {
            let (dx, dz) = (x * ahead - z * aside, z * ahead + x * aside);
            body(at(START.x + dx, START.y, START.z + dz))
        };
        let name = format!("gate[facing={facing}]");
        for (way, seen) in [
            (vec![(5, 0), (4, 0), (3, 0), (2, 0), (1, 0)], 1),
            // From a side, then all along to its front and back.
            (vec![(2, 2), (2, 1), (2, 0), (3, 0), (1, 0)], 0),
            // Taken there from far away.
            (vec![(20, 0), (2, 0), (1, 0)], 0),
            // There before the block.
            (vec![(2, 0), (1, 0)], 0),
        ] {
            let mut game = game();
            game.bodies = vec![away(way[0].0, way[0].1)];
            game.tick(&[(START, name.as_str())]);
            for &(ahead, aside) in &way {
                game.bodies = vec![away(ahead, aside)];
                game.tick(&[]);
            }
            rest(&mut game);
            assert_eq!(level(&game), seen, "{facing}: {way:?}");
            game.bodies = vec![away(5, 0)];
            rest(&mut game);
            assert_eq!(level(&game), 0, "{facing}: gone");
        }
    }
}

#[test]
fn only_those_who_go_fast_enough_are_counted() {
    let mut game = game();
    game.tick(&[(START, "dash")]);
    let start = body(at(START.x - 4, START.y, START.z));
    let on = |game: &Game| game.value(START, "on");
    let mut far = 0;
    let mut go = |game: &mut Game, step: i32| {
        far += step;
        game.bodies = vec![start.translated(SubBlockPos::new(far, 0, 0))];
        game.tick(&[]);
    };
    // Five blocks a second are five units in thirty of a block.
    let limit = 5 * SUB_BLOCK_UNITS / 30;
    go(&mut game, 0);
    for _ in 0..5 {
        go(&mut game, limit);
        assert_eq!(on(&game), 0, "not faster");
    }
    go(&mut game, limit + 1);
    assert_eq!(on(&game), 1);
    go(&mut game, limit + 1);
    assert_eq!(on(&game), 1);
    // Stops where it is.
    go(&mut game, 0);
    assert_eq!(on(&game), 0);
    let compared = game.updates.senses.compared;
    for _ in 0..10 {
        go(&mut game, 0);
    }
    assert_eq!(game.updates.senses.compared, compared, "at rest");
    go(&mut game, limit * 2);
    assert_eq!(on(&game), 1, "at once, however long it stood");
    // Crouched, a body is lower and goes nowhere.
    go(&mut game, 0);
    let mut low = game.bodies[0];
    low.max.y -= SUB_BLOCK_UNITS / 2;
    game.bodies = vec![low];
    game.tick(&[]);
    assert_eq!(on(&game), 0);
}

/// `fluid` in the cell `pos`, or nothing, as a frame that writes it.
fn pour(game: &mut Game, pos: BlockPos, fluid: &str) {
    let fluid = game.id(fluid);
    game.world.set_fluid(pos, fluid).unwrap();
    game.tick(&[(pos, "air")]);
}

#[test]
fn the_fluid_in_the_box_is_counted_by_how_much_each_cell_holds() {
    let mut game = game();
    let oily = at(START.x + 1, START.y, START.z);
    game.tick(&[(START, "gauge"), (oily, "oily")]);
    let over = |pos: BlockPos, up: i32| at(pos.x, pos.y + up, pos.z);
    let shown = |game: &Game| [START, oily].map(|pos| game.value(pos, "level"));
    pour(&mut game, over(START, 1), "flow");
    pour(&mut game, over(oily, 1), "flow");
    rest(&mut game);
    assert_eq!(shown(&game), [1, 0], "a source; another fluid");
    pour(&mut game, over(oily, 2), "oil[fluid_level=5]");
    rest(&mut game);
    assert_eq!(shown(&game), [1, 3]);
    // Two that flowed half way make a cell; one that falls is full.
    pour(&mut game, over(START, 2), "flow[fluid_level=4]");
    pour(&mut game, over(START, 3), "flow[fluid_level=4]");
    rest(&mut game);
    assert_eq!(shown(&game), [2, 3]);
    pour(
        &mut game,
        over(START, 4),
        "flow[fluid_level=1,fluid_falling=true]",
    );
    rest(&mut game);
    assert_eq!(shown(&game), [3, 3]);
    pour(&mut game, over(START, 5), "flow");
    pour(&mut game, over(START, 1), "air");
    rest(&mut game);
    assert_eq!(shown(&game), [2, 3], "over its box; drained");
    let made = game.updates.senses.made;
    game.ticks(20);
    assert!(game.updates.senses.is_empty());
    assert_eq!(game.updates.senses.made, made);
}

#[test]
fn the_steps_of_what_is_full_say_empty_and_full_apart() {
    let loaded = packs();
    let rules = SenseRules::new(&loaded.rules.senses, &loaded.registry);
    let step = |name: &str, count: u64| {
        let kind = loaded.registry.type_of(name).unwrap();
        let state = loaded.registry.default_state(kind).unwrap();
        let tally = Tally {
            count,
            whole: Some(1000),
            known: true,
        };
        rules.sensor(state).unwrap().showing(tally).unwrap().0
    };
    // Fifteen steps, then one.
    for (count, steps) in [(0, 0), (1, 1), (999, 14), (1000, 15)] {
        assert_eq!(step("mossholm:scale", count), steps, "{count}");
    }
    for (count, steps) in [(0, 0), (1, 1), (999, 1), (1000, 1)] {
        assert_eq!(step("mossholm:dash", count), steps, "{count}");
    }
}

#[test]
fn stacks_and_the_items_they_hold_are_counted() {
    let mut game = game();
    let tally = at(START.x + 1, START.y, START.z);
    let picky = at(START.x + 1, START.y, START.z + 1);
    game.tick(&[(START, "scale"), (tally, "tally"), (picky, "picky")]);
    let shown = |game: &Game| [START, tally, picky].map(|pos| game.value(pos, "level"));
    let ore = lay(&mut game, START, "mossholm:ore", 7);
    rest(&mut game);
    assert_eq!(shown(&game), [1, 1, 0], "seven items make one step of four");
    let gem = lay(&mut game, START, "mossholm:gem", 1);
    rest(&mut game);
    assert_eq!(shown(&game), [2, 2, 1]);
    // Joined, then taken in part: as many stacks, other items.
    let waits = (0, None);
    game.lying
        .join(ore, NonZeroU16::new(60).unwrap(), (None, waits, None));
    rest(&mut game);
    assert_eq!(shown(&game), [2, 15, 1], "61 items: the last step");
    let to = SubBlockPos::from_block(START);
    game.lying.take(ore, to, 3);
    rest(&mut game);
    assert_eq!(shown(&game), [2, 1, 1]);
    game.lying.take(ore, to, 0);
    rest(&mut game);
    assert_eq!(shown(&game), [1, 0, 1]);
    game.lying.remove(gem, LyingEnd::Destroyed);
    rest(&mut game);
    assert_eq!(shown(&game), [0, 0, 0]);
}

#[test]
fn what_lies_in_a_chunk_not_read_yet_is_not_taken_for_gone() {
    let mut game = game();
    let edge = at(0, 5, 5);
    let over = at(-1, 5, 5);
    game.tick(&[(edge, "scale")]);
    lay(&mut game, over, "mossholm:ore", 1);
    rest(&mut game);
    assert_eq!(game.value(edge, "level"), 1);
    game.unload(WEST);
    let left = game.lying.unload(WEST);
    rest(&mut game);
    assert_eq!(game.value(edge, "level"), 1, "not known: as it was");
    game.load(WEST, ChunkStorage::default());
    game.lying.arrived(WEST);
    rest(&mut game);
    assert_eq!(game.value(edge, "level"), 1, "still not read");
    // Read, and somebody else's database had none there.
    assert_eq!(left.len(), 1);
    game.lying.read(WEST);
    rest(&mut game);
    assert_eq!(game.value(edge, "level"), 0);
}

#[test]
fn a_block_that_comes_back_counts_again() {
    let mut game = game();
    game.tick(&[(START, "quick")]);
    game.bodies = vec![body(START)];
    rest(&mut game);
    let blocks = game.unload(HERE);
    game.bodies.clear();
    rest(&mut game);
    assert_eq!(game.updates.senses.state(START), None, "nothing kept of it");
    game.load(HERE, blocks);
    assert_eq!(level(&game), 1, "as it was left");
    rest(&mut game);
    assert_eq!(level(&game), 0);
}

#[test]
fn a_block_gone_or_moved_is_forgotten() {
    let mut game = game();
    game.tick(&[(START, "quick")]);
    game.bodies = vec![body(START)];
    rest(&mut game);
    // As a push writes them: one cell and the next in one tick.
    let next = at(START.x + 1, START.y, START.z);
    game.tick(&[(START, "air"), (next, "quick")]);
    rest(&mut game);
    assert_eq!(game.updates.senses.state(START), None);
    assert_eq!(game.value(next, "level"), 1);
    game.tick(&[(next, "air")]);
    game.bodies.clear();
    rest(&mut game);
    assert_eq!(game.name(next), "air");
    assert!(!game.updates.senses.has_any());
}

#[test]
fn nothing_that_moves_costs_nothing() {
    let mut game = game();
    game.tick(&[(START, "eye"), (at(START.x, START.y + 1, START.z), "scale")]);
    game.bodies = vec![body(START)];
    lay(&mut game, START, "mossholm:ore", 1);
    rest(&mut game);
    let compared = game.updates.senses.compared;
    let made = game.updates.senses.made;
    for _ in 0..100 {
        game.tick(&[]);
        assert!(game.updates.senses.is_empty());
    }
    assert_eq!(game.updates.senses.made, made);
    assert_eq!(game.updates.senses.compared, compared, "nobody moved");
}

#[test]
fn a_block_whose_state_changes_goes_on_waiting() {
    let mut game = game();
    game.tick(&[(START, "wet")]);
    game.bodies = vec![body(START)];
    rest(&mut game);
    assert_eq!(level(&game), 1);
    game.bodies.clear();
    // Its other property turns all the time, faster than it lets go.
    for tick in 0..=KEPT {
        assert_eq!(level(&game), 1, "tick {tick}");
        let name = ["wet[level=1,wet=true]", "wet[level=1,wet=false]"][tick as usize % 2];
        game.tick(&[(START, name)]);
    }
    assert_eq!(level(&game), 0);
}

#[test]
fn a_change_put_off_does_not_shorten_what_a_lower_count_waits() {
    let mut game = game();
    game.tick(&[(START, "eye")]);
    game.bodies = vec![body(START)];
    rest(&mut game);
    assert_eq!(level(&game), 1);
    // A second one comes with no room to save it, and both leave.
    let caps = game.caps;
    (game.caps.global, game.caps.per_client) = (0, 0);
    let blocks = game.unload(HERE);
    game.residency = crate::world::ChunkResidency::default();
    game.load(HERE, blocks);
    game.bodies.push(body(START));
    game.tick(&[]);
    assert!(game.updates.senses.put_off > 0);
    game.bodies.clear();
    game.caps = caps;
    game.ticks(KEPT);
    assert_eq!(level(&game), 1, "kept as long as ever");
    game.tick(&[]);
    assert_eq!(level(&game), 0);
}

#[test]
fn no_room_to_save_a_change_puts_it_off() {
    let mut game = game();
    game.tick(&[(START, "eye")]);
    rest(&mut game);
    let caps = game.caps;
    (game.caps.global, game.caps.per_client) = (0, 0);
    // In a chunk that is not modified yet.
    let blocks = game.unload(HERE);
    game.residency = crate::world::ChunkResidency::default();
    game.load(HERE, blocks);
    game.bodies = vec![body(START)];
    game.ticks(3);
    assert_eq!(level(&game), 0);
    assert!(game.updates.senses.put_off > 0);
    game.caps = caps;
    rest(&mut game);
    assert_eq!(level(&game), 1, "made later");
}

#[test]
fn a_chunk_holds_so_many_boxes_and_no_more() {
    let mut game = game();
    let most = i32::try_from(MAX_SENSED_PER_CHUNK).unwrap();
    let place = |index: i32| at(4 + index % 20, 4 + index / 400, 4 + index / 20 % 20);
    let writes: Vec<(BlockPos, &str)> = (0..=most).map(|index| (place(index), "quick")).collect();
    game.tick(&writes);
    assert_eq!(game.updates.senses.dropped, 1);
    game.bodies = vec![body(place(most))];
    rest(&mut game);
    assert_eq!(
        game.value(place(most), "level"),
        0,
        "the last one counts nothing"
    );
    // One less elsewhere, and it is written again.
    game.tick(&[(place(0), "air"), (place(most), "air")]);
    game.tick(&[(place(most), "quick")]);
    rest(&mut game);
    assert_eq!(game.value(place(most), "level"), 1);
}

/// What happens in one step of the random test.
#[derive(Clone, Copy, Debug)]
enum Does {
    Walks(usize, BlockPos),
    Goes(usize),
    Lays(BlockPos, u16),
    Takes(usize),
    Writes(BlockPos, usize),
    /// Out of the world and back.
    Reloads(bool),
}

fn place() -> impl Strategy<Value = BlockPos> {
    (-6..6, 4..8, 4..10).prop_map(|(x, y, z)| at(x, y, z))
}

fn does() -> impl Strategy<Value = Does> {
    prop_oneof![
        4 => (0_usize..4, place()).prop_map(|(who, pos)| Does::Walks(who, pos)),
        1 => (0_usize..4).prop_map(Does::Goes),
        3 => (place(), 1_u16..20).prop_map(|(pos, count)| Does::Lays(pos, count)),
        2 => (0_usize..8).prop_map(Does::Takes),
        3 => (place(), 0_usize..5).prop_map(|(pos, block)| Does::Writes(pos, block)),
        1 => any::<bool>().prop_map(Does::Reloads),
    ]
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(32))]

    /// Whatever moves, comes, goes and loads, and however few count in a tick: once nothing moves, each block
    /// shows what a look at everything says.
    #[test]
    fn what_a_block_shows_is_what_is_there(
        steps in proptest::collection::vec((does(), 0_u32..3), 1..60),
        per_tick in 1_usize..4,
    ) {
        const NAMES: [&str; 5] = ["air", "eye", "quick", "scale", "tally"];
        let mut game = game();
        game.responses.per_tick = per_tick;
        // Nobody is ever gone from the middle of the list: somebody far away is nowhere near.
        let nowhere = body(at(1_000, 5, 5));
        game.bodies = vec![nowhere; 4];
        let mut laid: Vec<(LyingId, BlockPos, u16)> = Vec::new();
        let mut written: BTreeSet<BlockPos> = BTreeSet::new();
        for (does, ticks) in steps {
            match does {
                Does::Walks(who, pos) => game.bodies[who] = body(pos),
                Does::Goes(who) => game.bodies[who] = nowhere,
                Does::Lays(pos, count) => {
                    laid.push((lay(&mut game, pos, "mossholm:ore", count), pos, count));
                }
                Does::Takes(which) => {
                    if which < laid.len() {
                        let (id, ..) = laid.swap_remove(which);
                        game.lying.remove(id, LyingEnd::Destroyed).unwrap();
                    }
                }
                Does::Writes(pos, block) => {
                    game.tick(&[(pos, NAMES[block])]);
                    written.insert(pos);
                }
                Does::Reloads(west) => {
                    let chunk = if west { WEST } else { HERE };
                    let blocks = game.unload(chunk);
                    game.ticks(ticks);
                    game.load(chunk, blocks);
                }
            }
            game.ticks(ticks);
        }
        rest(&mut game);
        for pos in written {
            let name = game.name(pos);
            if name == "air" {
                continue;
            }
            let near = |at: BlockPos, side: i32, high: i32| {
                (at.x - pos.x).abs() <= side && (at.z - pos.z).abs() <= side
                    && (pos.y..=pos.y + high).contains(&at.y)
            };
            let stacks = laid.iter().filter(|(_, at, _)| near(*at, 1, 1));
            let expected = match name.as_str() {
                "scale" => stacks.count().min(15),
                "tally" => (stacks.map(|(.., count)| usize::from(*count)).sum::<usize>() / 4).min(15),
                // Cell by cell, where the block itself compares two boxes.
                _ => game.bodies.iter()
                    .filter(|body| body.cells().any(|at| near(at, 2, 2)))
                    .count()
                    .min(3),
            };
            prop_assert_eq!(usize::from(game.value(pos, "level")), expected, "{} at {:?}", name, pos);
        }
    }
}

#[test]
fn a_block_that_counts_nothing_has_no_rule() {
    let loaded = packs();
    let rules = SenseRules::new(&loaded.rules.senses, &loaded.registry);
    let picky = loaded.registry.type_of("mossholm:picky").unwrap();
    let picky = loaded.registry.default_state(picky).unwrap();
    let names = rules.sensor(picky).unwrap().takes.clone().unwrap();
    assert!(names.iter().eq(["mossholm:gem"]));
    assert_eq!(rules.sensor(BlockId::AIR), None);
    // A world whose content has no such block.
    let none = SenseRules::new(&Senses::new(), &loaded.registry);
    assert!(none.is_empty());
    assert_eq!(none.sensor(picky), None);
}
