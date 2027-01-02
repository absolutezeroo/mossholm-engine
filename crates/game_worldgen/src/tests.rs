//! The generator as a whole, on the frozen settings of the goldens: the early exits, a column
//! read alone, the tops and the layers against the chunks generated.

use game_content::worldgen::WorldgenSettings;
use game_voxel::{ChunkStorage, LocalPos};

use super::*;

/// The points of the frozen settings' base height.
pub(crate) fn base_points(
    settings: &mut WorldgenSettings,
) -> &mut Vec<game_content::worldgen::SplinePoint> {
    match settings.fields.get_mut("core:base_height") {
        Some(game_content::worldgen::FieldNode::Spline { points, .. }) => points,
        other => panic!("core:base_height is no spline: {other:?}"),
    }
}

/// The frozen settings the golden hashes were computed with (`tests/data`).
pub(crate) fn settings() -> WorldgenSettings {
    game_content::worldgen::parse_worldgen(include_str!("../tests/data/worldgen.ron")).unwrap()
}

pub(crate) fn generator() -> WorldGenerator {
    WorldGenerator::new(42, &settings(), &registry()).unwrap()
}

/// The blocks the frozen settings name: air, then full opaque cubes.
pub(crate) fn registry() -> BlockRegistry {
    let defs = [
        "mossholm:air",
        "mossholm_survival:stone",
        "mossholm_survival:dirt",
        "mossholm_survival:grass_block",
        "mossholm_survival:sand",
        "mossholm_survival:bedrock",
    ]
    .iter()
    .enumerate()
    .map(|(i, name)| game_voxel::registry::BlockDef {
        name: (*name).to_owned(),
        flags: if i == 0 {
            game_voxel::BlockFlags::default()
        } else {
            game_voxel::BlockFlags::SOLID.union(game_voxel::BlockFlags::OPAQUE)
        },
        color: [0; 3],
    })
    .collect();
    BlockRegistry::new(defs).unwrap()
}

impl WorldGenerator {
    /// The top block of a column and the one right under it.
    pub(crate) fn layers(&self, column: &Column) -> (BlockId, BlockId) {
        let ground = self.ground(column);
        let block = |matter: Matter| matter.block().unwrap_or(self.blocks.default_block);
        (block(ground.top), block(ground.filler))
    }
}

/// The frozen settings, their first biome over layers as deep as they may be: two blocks of sand, then
/// dirt.
fn with_deep_layers() -> WorldGenerator {
    let mut settings = settings();
    settings.biomes[0].layers = stack(&[("sand", 2), ("dirt", 29)]);
    assert_eq!(settings.deepest_layers(), 32);
    WorldGenerator::new(42, &settings, &registry()).unwrap()
}

fn stack(layers: &[(&str, i32)]) -> Vec<game_content::worldgen::GroundLayer> {
    layers
        .iter()
        .map(|&(block, thick)| game_content::worldgen::GroundLayer {
            block: format!("mossholm_survival:{block}"),
            thick,
        })
        .collect()
}

/// Two lands that share their caches, with room for less than either asks: each chunk is the one its generator makes
/// alone. They take turns on the same columns, where a key without its generator would mix them up.
#[test]
fn generators_that_share_their_caches_make_the_same_chunks() {
    let caches = ColumnCaches::new(4);
    let of = |seed| WorldGenerator::new(seed, &settings(), &registry()).unwrap();
    let pairs = [42, 7].map(|seed| (of(seed), of(seed).sharing_columns(&caches)));
    for x in 0..4 {
        for (alone, shares) in &pairs {
            let pos = ChunkPos::new(x, 0, -x);
            assert_eq!(shares.generate_chunk(pos), alone.generate_chunk(pos));
        }
    }
    let held: usize = (pairs.iter())
        .map(|(_, shares)| shares.column_share().held)
        .sum();
    assert_eq!(held, 4);
    assert!(pairs.iter().all(|(alone, _)| alone.column_share().held > 2));
}

/// The biome-only path gives the biome and climate of the full sample, bit for bit: what
/// lets a feature candidate skip the land's height.
#[test]
fn a_biome_read_alone_is_the_columns() {
    let generator = generator();
    for i in 0..4_000 {
        let (x, z) = (i * 137 - 270_000, i * -211 + 400_000);
        let full = generator.sampler.estimate(x, z);
        assert_eq!(generator.sampler.land_biome(x, z), full.biome, "({x}, {z})");
        assert_eq!(generator.sampler.climate(x, z), full.climate, "({x}, {z})");
    }
}

/// The early exits never change a chunk: every uniform chunk they return is what the
/// full fill gives, across whole chunk columns (mountains, plains, sea floor).
#[test]
fn early_exits_agree_with_the_full_fill() {
    exits_agree(&generator());
}

/// Layers deeper than the settings' `surface_depth` hold those exits back as far as they go.
#[test]
fn early_exits_agree_with_deep_layers() {
    exits_agree(&with_deep_layers());
}

fn exits_agree(generator: &WorldGenerator) {
    let (mut exits, mut mixed) = (0, 0);
    for (cx, cz) in [(0, 0), (3, -9), (-4, 1), (-2, 4), (2, -2)] {
        let columns = generator.column_data(ChunkPos::new(cx, 0, cz));
        for cy in -6..6 {
            let pos = ChunkPos::new(cx, cy, cz);
            let fast = generator.generate_chunk(pos);
            assert_eq!(
                fast,
                generator.fill_chunk(pos, &columns, None, None).blocks,
                "{pos:?}"
            );
            match fast {
                ChunkStorage::Uniform(_) => exits += 1,
                _ => mixed += 1,
            }
        }
    }
    assert!(exits > 0 && mixed > 0, "{exits} uniform, {mixed} mixed");
}

/// A block column computed alone (its own four node columns over its
/// own band) is bit for bit the one its chunk column's lattice gives, over whole chunk
/// columns of plains, mountains with overhangs and sea floor, across negative coordinates.
#[test]
fn a_column_alone_is_the_lattices_column() {
    let generator = generator();
    for (cx, cz) in [(0, 0), (-1, -1), (-31, 7), (3, -9), (12, 40)] {
        let data = generator.column_data(ChunkPos::new(cx, 0, cz));
        for (i, expected) in data.columns.iter().enumerate() {
            let (x, z) = (cx * 32 + (i % 32) as i32, cz * 32 + (i / 32) as i32);
            let alone = generator.sampler.exact_column(x, z);
            assert_eq!(alone.height, expected.height, "({x}, {z})");
            assert_eq!(alone, *expected, "({x}, {z})");
        }
    }
}

/// The 2D estimate is the column's own climate and biome, and its surface lies within the
/// density's band around the real top (a survey can trust it without generating).
#[test]
fn an_estimate_agrees_with_its_column() {
    let generator = generator();
    for (x, z) in [(0, 0), (-966, 240), (517, -1033), (-31, 7), (4000, 4000)] {
        let estimate = generator.estimate(x, z);
        let column = generator.column(x, z);
        assert_eq!(estimate.climate, column.climate, "({x}, {z})");
        assert_eq!(estimate.biome, column.biome, "({x}, {z})");
        let (chunk, local) = BlockPos::new(x, 0, z).split();
        let data = generator.column_data(chunk);
        let shape = &data.shapes[local.index() % COLUMNS];
        assert_eq!(estimate.surface, shape.surface, "({x}, {z})");
        assert!(
            (shape.band_bottom() - 1..=shape.band_top()).contains(&column.height),
            "({x}, {z}): top {} outside the band around {}",
            column.height,
            estimate.surface
        );
    }
}

/// A column's top is the highest block the generator writes there: solid at the top,
/// air everywhere above it (the server's sky reads the tops for chunks never saved).
#[test]
fn column_tops_are_the_highest_generated_blocks() {
    let generator = generator();
    for (cx, cz) in [(0, 0), (3, -9), (-31, 7)] {
        let tops = generator.column_tops(cx, cz);
        assert_eq!(tops.len(), COLUMNS);
        for (lx, lz) in [(0_u16, 0_u16), (5, 17), (31, 31), (12, 3)] {
            let top = tops[usize::from(lx + 32 * lz)];
            let x = cx * 32 + i32::from(lx);
            let z = cz * 32 + i32::from(lz);
            assert_eq!(top, generator.column(x, z).height);
            let block = |y: i32| {
                let (chunk, local) = BlockPos::new(x, y, z).split();
                generator.generate_chunk(chunk).get(local)
            };
            assert_ne!(block(top), BlockId::AIR, "({x}, {top}, {z})");
            for y in top + 1..top + 70 {
                assert_eq!(block(y), BlockId::AIR, "({x}, {y}, {z})");
            }
        }
    }
}

/// The biomes of a chunk column are those of its columns, in their order.
#[test]
fn column_biomes_are_those_of_its_columns() {
    let generator = generator();
    for (cx, cz) in [(0, 0), (3, -9), (-31, 7)] {
        let biomes = generator.column_biomes(cx, cz);
        assert_eq!(biomes.len(), COLUMNS);
        for (at, biome) in (0..).zip(biomes) {
            let (x, z) = (cx * 32 + at % 32, cz * 32 + at / 32);
            assert_eq!(biome, generator.column(x, z).biome, "({x}, {z})");
        }
    }
}

/// Mountains get overhangs: column (-966, 240), in chunk column (-31, 7), has air under
/// its top solid block (seed 42: top at 11, air at -16).
#[test]
fn overhangs_exist() {
    let generator = generator();
    let columns = generator.column_data(ChunkPos::new(-31, 0, 7));
    let i = 26 + 32 * 16;
    let top = columns.columns[i].height;
    let solid = |y| columns.is_solid(i, -966, y, 240);
    assert!(solid(top) && !solid(top + 1));
    assert!(
        (top - 40..top).any(|y| !solid(y)),
        "no air under the top {top}"
    );
}

/// Surface layers follow the air above each block, under overhangs too: a solid block
/// right under air is the top block, one with air 2 to `surface_depth` blocks above is
/// filler, any other solid block is the default block.
#[test]
fn layers_follow_the_air_above_each_block() {
    let generator = generator();
    for pos in [
        ChunkPos::new(-31, 0, 7),
        ChunkPos::new(-31, -1, 7),
        ChunkPos::new(0, 0, 0),
        ChunkPos::new(3, 1, -9),
        ChunkPos::new(-1, 0, -1),
    ] {
        let columns = generator.column_data(pos);
        let chunk = generator.generate_chunk(pos);
        for local in LocalPos::all() {
            let i = local.index() % COLUMNS;
            let p = pos.block(local);
            let solid = |y| columns.is_solid(i, p.x, y, p.z);
            let (top, filler) = generator.layers(&columns.columns[i]);
            let expected = match (1..=generator.surface_depth).find(|&d| !solid(p.y + d)) {
                _ if !solid(p.y) => BlockId::AIR,
                Some(1) => top,
                Some(_) => filler,
                None => generator.blocks.default_block,
            };
            assert_eq!(chunk.get(local), expected, "{p:?}");
        }
    }
}

/// The layers of a biome lie under its top block, one after the other and under every air gap as the filler does,
/// with the rock after it; the other biomes and the shore keep their own.
#[test]
fn the_layers_of_a_biome_lie_under_its_top() {
    let generator = with_deep_layers();
    let id = |name: &str| {
        let name = format!("mossholm_survival:{name}");
        registry().id_of(&name).unwrap()
    };
    let (sand, dirt) = (id("sand"), id("dirt"));
    // Around the surface of a few places well inside the biome, then those of the test above.
    let inside = (0..2_000)
        // Never past the world's border, where all is air.
        .map(|i| (i * 31 - 30_000, i * -29 + 30_000))
        .map(|(x, z)| (generator.estimate(x, z), x, z))
        .filter(|(at, ..)| at.biome == Biome(0) && at.surface > generator.sea_level + 8)
        .map(|(at, x, z)| BlockPos::new(x, at.surface, z))
        .map(|at| at.split().0)
        .take(3);
    let others = [ChunkPos::new(-31, 0, 7), ChunkPos::new(3, 1, -9)];
    let (mut layers, mut elsewhere) = ([0; 4], 0);
    for pos in inside.chain(others) {
        let columns = generator.column_data(pos);
        let chunk = generator.generate_chunk(pos);
        for local in LocalPos::all() {
            let i = local.index() % COLUMNS;
            let p = pos.block(local);
            let solid = |y| columns.is_solid(i, p.x, y, p.z);
            if !solid(p.y) {
                continue;
            }
            let column = &columns.columns[i];
            let (top, filler) = generator.layers(column);
            let own = column.biome == Biome(0) && column.height > column.level + 1;
            let deepest = if own { 32 } else { generator.surface_depth };
            let expected = match (1..=deepest).find(|&d| !solid(p.y + d)) {
                Some(1) => top,
                Some(2..=3) if own => sand,
                Some(_) if own => dirt,
                Some(_) => filler,
                None => generator.blocks.default_block,
            };
            assert_eq!(chunk.get(local), expected, "{p:?}");
            if own {
                layers[[top, sand, dirt]
                    .iter()
                    .position(|&block| block == expected)
                    .unwrap_or(3)] += 1;
            } else {
                elsewhere += 1;
            }
        }
    }
    assert!(
        layers[..3].iter().all(|&blocks| blocks > 0) && elsewhere > 0,
        "{layers:?} {elsewhere}"
    );
}

/// What lies under a column, in order of who is asked: a surface rule's own, else the shore's, else the biome's
/// layers.
#[test]
fn a_rule_then_the_shore_come_before_the_layers_of_a_biome() {
    let mut settings = settings();
    settings.biomes[0].layers = stack(&[("sand", 2), ("stone", 3), ("dirt", 1)]);
    // Each takes one height, in the order of their names.
    let rule = |name: &str, filler: Option<&str>, layers: &[(&str, i32)]| {
        game_content::worldgen::SurfaceRule {
            name: format!("t:{name}"),
            priority: 0,
            biomes: Vec::new(),
            height: None,
            offset: None,
            slope: None,
            course: None,
            mask: None,
            top: "mossholm_survival:bedrock".to_owned(),
            filler: filler.map(|block| format!("mossholm_survival:{block}")),
            layers: stack(layers),
        }
    };
    settings.surface = vec![
        rule("a", None, &[]),
        rule("b", Some("dirt"), &[]),
        rule("c", None, &[("dirt", 1), ("sand", 8)]),
    ];
    assert_eq!(settings.deepest_layers(), 10);
    let registry = registry();
    let generator = WorldGenerator::new(42, &settings, &registry).unwrap();
    let (sea, filled) = (generator.sea_level, settings.surface_depth);
    let under = |height: i32, rule: Option<u8>| -> Vec<String> {
        let ground = generator.ground(&Column {
            height,
            biome: Biome(0),
            climate: generator.estimate(0, 0).climate,
            rule,
            level: sea,
            course: false,
        });
        let blocks = (1..=40).map_while(|depth| ground.at(depth));
        let names: Vec<String> = blocks
            .map(|block| {
                let name = registry.name(block).unwrap_or_default();
                name.trim_start_matches("mossholm_survival:").to_owned()
            })
            .collect();
        assert_eq!(names.len(), ground.depth as usize);
        names
    };
    let expected = |top: &str, layers: &[(&str, i32)]| -> Vec<String> {
        let blocks = layers
            .iter()
            .flat_map(|&(block, thick)| (0..thick).map(move |_| block));
        std::iter::once(top)
            .chain(blocks)
            .map(str::to_owned)
            .collect()
    };
    let own = [("sand", 2), ("stone", 3), ("dirt", 1)];
    assert_eq!(under(sea + 2, None), expected("grass_block", &own));
    assert_eq!(
        under(sea + 1, None),
        expected("sand", &[("sand", filled - 1)])
    );
    assert_eq!(under(sea + 2, Some(0)), expected("bedrock", &own));
    let filler = [("dirt", filled - 1)];
    assert_eq!(under(sea + 2, Some(1)), expected("bedrock", &filler));
    let layered = [("dirt", 1), ("sand", 8)];
    assert_eq!(under(sea + 2, Some(2)), expected("bedrock", &layered));
    assert_eq!(under(sea - 9, Some(2)), expected("bedrock", &layered));
}
