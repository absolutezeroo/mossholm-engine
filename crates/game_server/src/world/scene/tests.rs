//! The repository's scenes are laid as they are written, and their machines never stop.

use game_voxel::fluid::FluidState;

use super::*;
use crate::edit::test_game::Game;
use crate::open_world;
use crate::test_support::{TempDir, shipped_content, worlds_config};
use crate::world::acquire::{Acquired, SavedBlocks, acquire_blocking};
use crate::world::{ChunkGenerator, open_world_database};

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

/// The first copy of each machine, over the time of several of its beats: what blinks still blinks
/// and what pushes still pushes at the end, so a run measures the same work whenever it looks.
#[test]
fn the_machines_never_stop() {
    let mut scene = shipped("machines");
    for station in &mut scene.stations {
        station.copies = (1, 1);
    }
    let mut game = Game::with(game_content::test_support::shipped());
    let origin = ChunkPos::new(0, 0, 0);
    let (chunks, _) = scene.chunks(&game.registry, origin).unwrap();
    // The land beyond, so that no signal waits for it.
    let edge = scene.size + 1;
    for (x, z) in (-edge..edge).flat_map(|x| (-edge..edge).map(move |z| (x, z))) {
        for y in -1..scene.height {
            let pos = origin.offset(x, y, z);
            if !chunks.contains_key(&pos) {
                game.load(pos, ChunkStorage::default());
            }
        }
    }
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
    // Four lines of wire, four pistons, a gate, and three lamps in the dark.
    assert_eq!(machines.len(), 12);
    for (pos, cells) in chunks {
        game.load(pos, cells);
    }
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

/// The whole scene can be laid, and the one for flights leaves the land alone.
#[test]
fn the_shipped_scenes_are_laid() {
    let (registry, _) = shipped_content();
    let laid = |name: &str| {
        let scene = shipped(name);
        scene.chunks(&registry, ChunkPos::new(0, 0, 0)).unwrap()
    };
    let (chunks, blocks) = laid("machines");
    assert_eq!(chunks.len(), 8 * 8 * 3);
    assert!(blocks > 20_000, "{blocks}");
    let (chunks, blocks) = laid("land");
    assert_eq!((chunks.len(), blocks), (0, 0));
}

/// Written in a world, over the generated land: the server reads it back, as chunks somebody
/// built in.
#[test]
fn a_scene_is_saved_in_its_world() {
    let worlds = TempDir::new("scene", "saved");
    let config = worlds_config(&worlds.0);
    let (registry, pack) = shipped_content();
    let opened = open_world(&config, &registry, &pack).unwrap();
    let mut store = open_world_database(&config, opened, &registry).unwrap();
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
        let acquired = acquire_blocking(pos, Some(&store.world.loads.0), &never, &saved);
        let Acquired::Loaded { chunk, .. } = acquired else {
            panic!("{pos:?} was not loaded");
        };
        assert_eq!(chunk, cells, "{pos:?}");
    }
    store.closer.close().unwrap();
}
