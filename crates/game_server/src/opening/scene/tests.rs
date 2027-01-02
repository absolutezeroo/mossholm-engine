//! The repository's scenes are laid as they are written, and their machines never stop.

use crate::realm::RealmChunk;
use game_sim::{LyingBody, step_lying};
use game_voxel::fluid::FluidState;
use game_voxel::motion::LyingMotion;

use super::*;
use crate::edit::test_game::Game;
use crate::mechanisms::FlowBudget;
use crate::open_world;
use crate::opening::open_world_database;
use crate::test_support::{TempDir, shipped_content, worlds_config};
use crate::world::ChunkGenerator;
use crate::world::acquire::{Acquired, SavedBlocks, acquire_blocking};

/// A scene of the repository.
fn shipped(name: &str) -> Scene {
    let scenes = concat!(env!("CARGO_MANIFEST_DIR"), "/../../perf/scenes");
    let text = std::fs::read_to_string(format!("{scenes}/{name}.ron")).unwrap();
    ron::from_str(&text).unwrap()
}

/// A scene of one station of one copy at the corner.
fn one(blocks: &[(char, &str)], layers: &[&[&str]]) -> Scene {
    let lines = |layer: &&[&str]| layer.iter().map(|&line| line.to_owned()).collect();
    Scene {
        ground: "mossholm_survival:stone".to_owned(),
        size: 1,
        height: 1,
        blocks: blocks
            .iter()
            .map(|&(letter, name)| (letter, format!("mossholm_survival:{name}")))
            .collect(),
        centre: (0, 0),
        stacks: BTreeMap::new(),
        stations: vec![Station {
            name: "one".to_owned(),
            at: (0, 0),
            copies: (1, 1),
            step: (1, 1),
            layers: layers.iter().map(lines).collect(),
        }],
    }
}

#[test]
fn a_pattern_stands_where_it_is_said() {
    let (registry, _) = shipped_content();
    let mut scene = one(
        &[('L', "oak_log"), ('W', "water")],
        &[&["L.", ".W"], &[".L"]],
    );
    scene.stations[0].at = (-3, 4);
    scene.stations[0].copies = (2, 1);
    scene.stations[0].step = (5, 5);
    let origin = ChunkPos::new(2, 1, -3);
    let (chunks, set) = scene.chunks(&registry, origin).unwrap();
    assert_eq!((chunks.len(), set), (8, 6));
    let corner = origin.block(LocalPos::default());
    let at = |x: i32, y: i32, z: i32| {
        let (chunk, local) = BlockPos::new(corner.x + x, corner.y + y, corner.z + z).split();
        let cells = &chunks[&chunk];
        let fluid = cells.fluids.as_ref().map_or(BlockId::AIR, |f| f.get(local));
        (cells.blocks.get(local), fluid)
    };
    let id = |name: &str| state_of(&registry, &format!("mossholm_survival:{name}")).unwrap();
    for x in [-3, 2] {
        assert_eq!(at(x, 0, 4), (id("oak_log"), BlockId::AIR));
        assert_eq!(at(x + 1, 0, 5), (BlockId::AIR, id("water")));
        assert_eq!(at(x + 1, 1, 4), (id("oak_log"), BlockId::AIR));
        assert_eq!(at(x, -1, 4), (id("stone"), BlockId::AIR));
        assert_eq!(at(x + 1, 0, 4), (BlockId::AIR, BlockId::AIR));
    }
    let source = FluidState {
        level: 0,
        falling: false,
    };
    assert_eq!(registry.fluid(id("water")), Some(source));
}

#[test]
fn what_cannot_be_laid_is_refused_with_its_station() {
    let (registry, _) = shipped_content();
    let refused = |scene: &Scene| {
        let error = scene.chunks(&registry, ChunkPos::new(0, 0, 0)).unwrap_err();
        format!("{error:#}")
    };
    let good = one(&[('L', "oak_log")], &[&["L"]]);
    let with = |change: fn(&mut Scene)| {
        let mut scene = good.clone();
        change(&mut scene);
        refused(&scene)
    };
    assert!(with(|s| s.stations[0].at = (32, 0)).contains("station `one`"));
    assert!(with(|s| s.stations[0].copies = (2, 0)).contains("copies"));
    assert!(
        with(|s| (s.stations[0].copies, s.stations[0].step) = ((2, 1), (0, 0))).contains("twice")
    );
    assert!(with(|s| s.stations[0].layers = vec![vec!["?".to_owned()]]).contains("`?`"));
    assert!(with(|s| s.size = 9).contains("chunks"));
    assert!(refused(&one(&[('L', "no_such")], &[])).contains("no block"));
    assert!(refused(&one(&[('L', "oak_log[facing=up]")], &[])).contains("no property"));
    assert!(refused(&one(&[('L', "oak_door[part=2]")], &[])).contains("no value"));
}

/// The first station of scene `name`, one copy of it, and the world it stands in: with the land beyond,
/// so that nothing waits for it.
fn one_copy(name: &str, stations: usize) -> (Scene, Game) {
    let mut scene = shipped(name);
    scene.stations.truncate(stations);
    for station in &mut scene.stations {
        station.copies = (1, 1);
    }
    let mut game = Game::with(game_content::test_support::shipped());
    game.flow = Some(FlowBudget::default());
    let origin = ChunkPos::new(0, 0, 0);
    let (chunks, _) = scene.chunks(&game.registry, origin).unwrap();
    let edge = scene.size + 1;
    for (x, z) in (-edge..edge).flat_map(|x| (-edge..edge).map(move |z| (x, z))) {
        for y in -1..scene.height {
            let pos = origin.offset(x, y, z);
            if !chunks.contains_key(&pos) {
                game.load(pos, ChunkStorage::default());
            }
        }
    }
    for (pos, cells) in chunks {
        game.load(pos, cells);
    }
    (scene, game)
}

/// The first copy of each of the first `stations`, over the time of several of its beats: what blinks
/// still blinks and what pushes still pushes at the end, so a run measures the same work whenever it
/// looks. `expected`: how many lamps and pistons there are.
fn never_stops(name: &str, stations: usize, expected: usize) {
    let (scene, mut game) = one_copy(name, stations);
    let (chunks, _) = scene
        .chunks(&game.registry, ChunkPos::new(0, 0, 0))
        .unwrap();
    let machines: Vec<(BlockPos, &str)> = chunks
        .iter()
        .flat_map(|(pos, cells)| {
            LocalPos::all().map(move |at| (pos.block(at), cells.blocks.get(at)))
        })
        .filter_map(|(pos, id)| {
            let block = game.registry.block_type(id)?;
            match game.registry.type_name(block)?.split_once(':')?.1 {
                "signal_lamp" => Some((pos, "lit")),
                "sticky_piston" => Some((pos, "extended")),
                _ => None,
            }
        })
        .collect();
    assert_eq!(machines.len(), expected);
    game.ticks(300);
    let mut seen = vec![[false; 2]; machines.len()];
    for _ in 0..300 {
        game.tick(&[]);
        for (seen, &(pos, property)) in seen.iter_mut().zip(&machines) {
            seen[usize::from(game.value(pos, property))] = true;
        }
    }
    for (seen, (pos, property)) in seen.iter().zip(&machines) {
        assert_eq!(seen, &[true; 2], "`{property}` at {pos:?}");
    }
}

/// Four lines of wire, four pistons, a gate, and three lamps in the dark.
#[test]
fn the_machines_never_stop() {
    never_stops("machines", usize::MAX, 12);
}

#[test]
fn the_lines_of_wire_never_stop() {
    never_stops("signals", 1, 4);
}

/// The lamp behind each toggle, and the four around it.
#[test]
fn the_lamps_never_stop() {
    never_stops("lamps", 1, 10);
}

#[test]
fn the_pistons_never_stop() {
    never_stops("pistons", 1, 4);
}

/// Its gate opens and closes, and the water comes and goes on the ground below.
#[test]
fn the_water_never_stops() {
    never_stops("water", 1, 1);
    let (scene, mut game) = one_copy("water", 1);
    let (x, z) = scene.stations[0].at;
    // Under the source, on the ground.
    let below = BlockPos::new(x + 5, 0, z + 1);
    game.ticks(300);
    let mut seen = [false; 2];
    for _ in 0..300 {
        game.tick(&[]);
        let (chunk, local) = below.split();
        let layer = game.world.fluid_layer(chunk);
        let wet = layer.is_some_and(|layer| layer.get(local) != BlockId::AIR);
        seen[usize::from(wet)] = true;
    }
    assert_eq!(seen, [true; 2]);
}

/// What a fan lifts comes back to it for ever, in its own chunk; the others rest where they were laid.
#[test]
fn the_items_go_round_for_ever() {
    let (scene, game) = one_copy("items", 1);
    let (_, pack) = shipped_content();
    let stacks = scene
        .stacks_of(&pack.content.items, ChunkPos::new(0, 0, 0))
        .unwrap();
    let step = |body: &LyingBody| {
        step_lying(&game.world, &game.registry, body, &LyingMotion::DEFAULT).unwrap()
    };
    let (mut round, mut resting) = (0, 0);
    for (chunk, (start, _)) in stacks
        .iter()
        .flat_map(|(chunk, stacks)| stacks.iter().map(move |stack| (chunk, stack)))
    {
        let mut body = LyingBody::still(*start);
        if start.y < SUB_BLOCK_UNITS {
            for _ in 0..60 {
                body = step(&body);
            }
            assert_eq!((body.at, step(&body)), (*start, body));
            resting += 1;
            continue;
        }
        let (mut up, mut turns) = (false, 0);
        for _ in 0..1_800 {
            body = step(&body);
            assert_eq!(body.cell().chunk(), *chunk, "{body:?}");
            if body.at.y > 9 * SUB_BLOCK_UNITS / 2 {
                turns += u32::from(!up);
                up = true;
            } else if body.at.y < 2 * SUB_BLOCK_UNITS {
                up = false;
            }
        }
        // A minute, a turn every three seconds or so.
        assert!((10..40).contains(&turns), "{turns} turns from {start:?}");
        round += 1;
    }
    assert_eq!((round, resting), (18, 15));
}

/// The whole of each scene can be laid, and the one for flights leaves the land alone.
#[test]
fn the_shipped_scenes_are_laid() {
    let (registry, pack) = shipped_content();
    let laid = |name: &str| {
        let scene = shipped(name);
        // North of the spawn and near it: all of it before a player who comes.
        let edge = scene.centre.1 + scene.size;
        assert!(scene.size == 0 || (-3..0).contains(&edge), "{name}: {edge}");
        let origin = ChunkPos::new(0, 0, 0);
        let stacks = scene.stacks_of(&pack.content.items, origin).unwrap();
        // Room is left for those that go from one chunk to the next.
        let most = stacks.values().map(Vec::len).max().unwrap_or(0);
        assert!(most < crate::lying::DEFAULT_LYING_PER_CHUNK as usize);
        let stacks: usize = stacks.values().map(Vec::len).sum();
        let (chunks, blocks) = scene.chunks(&registry, origin).unwrap();
        (chunks.len(), blocks, stacks)
    };
    let (chunks, blocks, stacks) = laid("machines");
    assert_eq!((chunks, stacks), (8 * 8 * 3, 0));
    assert!(blocks > 20_000, "{blocks}");
    for (name, blocks, stacks) in [
        ("signals", 23_520, 0),
        ("lamps", 9_856, 0),
        ("pistons", 12_096, 0),
        ("water", 3_528, 0),
        ("items", 16_128, 7_392),
    ] {
        assert_eq!(laid(name), (8 * 8 * 2, blocks, stacks), "{name}");
    }
    assert_eq!(laid("land"), (0, 0, 0));
}

/// A scene of one stack beside a block.
fn one_stack() -> Scene {
    let mut scene = one(&[('L', "oak_log")], &[&["LA"]]);
    let stack = LaidStack {
        item: "mossholm_survival:apple".to_owned(),
        count: NonZeroU16::new(3).unwrap(),
    };
    scene.stacks.insert('A', stack);
    scene
}

#[test]
fn a_stack_that_cannot_lie_is_refused() {
    let (registry, pack) = shipped_content();
    let origin = ChunkPos::new(0, 0, 0);
    let good = one_stack();
    // It lies in the middle of its cell, where no block is.
    let stacks = good.stacks_of(&pack.content.items, origin).unwrap();
    let half = SUB_BLOCK_UNITS / 2;
    let at = SubBlockPos::new(3 * half, 0, half);
    assert_eq!(stacks[&origin], [(at, &good.stacks[&'A'])]);
    assert_eq!(good.chunks(&registry, origin).unwrap().1, 1);
    let refused = |change: fn(&mut Scene)| {
        let mut scene = good.clone();
        change(&mut scene);
        let error = scene.stacks_of(&pack.content.items, origin).unwrap_err();
        format!("{error:#}")
    };
    assert!(
        refused(|s| s.stacks.get_mut(&'A').unwrap().item = "a:b".to_owned()).contains("no item")
    );
    assert!(
        refused(|s| s.stacks.get_mut(&'A').unwrap().count = NonZeroU16::MAX).contains("at most")
    );
    assert!(
        refused(|s| {
            let stack = s.stacks[&'A'].clone();
            s.stacks.insert('L', stack);
        })
        .contains("a block already")
    );
    assert!(refused(|s| s.stations[0].at = (31, 0)).contains("out of the scene"));
}

/// The server finds the stacks when it opens the world, and a second run does not lay them again.
#[test]
fn the_stacks_of_a_scene_are_saved_in_its_world() {
    let worlds = TempDir::new("scene", "stacks");
    let config = worlds_config(&worlds.0);
    let (registry, pack) = shipped_content();
    let opened = open_world(&config.world_to_open(), &registry, &pack).unwrap();
    let mut store = open_world_database(&config.world_store_settings(), opened, &registry).unwrap();
    let scene = one_stack();
    let laid = lay_scene(&mut store.world, &scene).unwrap();
    assert_eq!((laid.blocks, laid.stacks), (1, 1));
    // The writes of the scene are committed: the calls that made them waited.
    let rows = store.world.loads.0.load_realm_blocking(RealmId::MAIN);
    let stored = rows.unwrap().lying.into_iter().map(ChunkKey::pos);
    store.world.lying = crate::lying::Lying::stored_in(stored);
    assert!(!store.world.lying.ready(laid.origin.chunk()));
    let again = lay_scene(&mut store.world, &scene).unwrap_err();
    assert!(again.to_string().contains("already"), "{again:#}");
    store.closer.close().unwrap();
}

/// Written in a world, over the generated land: the server reads it back, as chunks somebody
/// built in.
#[test]
fn a_scene_is_saved_in_its_world() {
    let worlds = TempDir::new("scene", "saved");
    let config = worlds_config(&worlds.0);
    let (registry, pack) = shipped_content();
    let opened = open_world(&config.world_to_open(), &registry, &pack).unwrap();
    let mut store = open_world_database(&config.world_store_settings(), opened, &registry).unwrap();
    let scene = one(&[('L', "oak_log"), ('W', "water")], &[&["LW"]]);
    let laid = lay_scene(&mut store.world, &scene).unwrap();
    assert_eq!((laid.chunks, laid.blocks), (8, 2));
    // Again: over itself.
    assert_eq!(lay_scene(&mut store.world, &scene).unwrap(), laid);
    let (origin, _) = laid.origin.split();
    let (chunks, _) = scene.chunks(&store.world.registry, origin).unwrap();
    let never = ChunkGenerator::from_fn(|pos| panic!("generated {pos:?}"));
    let saved = SavedBlocks::of(std::sync::Arc::new(store.world.registry.clone()));
    for (pos, cells) in chunks {
        let acquired = acquire_blocking(
            RealmChunk::main(pos),
            Some(&store.world.loads.0),
            &never,
            &saved,
        );
        let Acquired::Loaded { chunk, .. } = acquired else {
            panic!("{pos:?} was not loaded");
        };
        assert_eq!(chunk, cells, "{pos:?}");
    }
    store.closer.close().unwrap();
}
