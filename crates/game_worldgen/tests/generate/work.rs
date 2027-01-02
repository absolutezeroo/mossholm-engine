//! What generating costs, counted where the work happens and pinned like a golden.

use game_content::worldgen::{Span, VeinHeights, VeinRadius, VeinSettings, VeinShare};
use game_voxel::{BlockPos, ChunkPos, WORLD_MAX_Y};
use game_worldgen::{GenerationWork, WorldGenerator};

use super::{
    SEED, cave_generator, floor_chunk, full_registry, generator, settings, tree_generator,
};

/// The frozen terrain with a vein in every cube of rock.
#[expect(clippy::unwrap_used, reason = "test fixture: a panic fails the test")]
fn vein_generator() -> WorldGenerator {
    let mut settings = settings();
    settings.veins = vec![VeinSettings {
        salt: "test:veins".into(),
        block: "mossholm_survival:sand".into(),
        into: Vec::new(),
        cell: 32,
        chance: 1.0,
        heights: VeinHeights::Level(vec![VeinShare { at: 0, share: 1.0 }]),
        length: Span { min: 6, max: 20 },
        radius: VeinRadius { min: 1.5, max: 3.0 },
        taper: 0.6,
        rise: 1.0,
        y_scale: 1.5,
        fill: 0.8,
        shells: Vec::new(),
        hollow: None,
        region: None,
        mask: None,
        biomes: Vec::new(),
    }];
    WorldGenerator::new(SEED, &settings, &full_registry()).unwrap()
}

/// What generating costs, counted where the work happens (`WorldGenerator::work`), per
/// scenario from a fresh generator (empty caches) on one thread: exact on every machine, so
/// held like a golden (`reports/Performance regression tooling.md`, stage 1). A change here
/// is a change of how much work a chunk takes: check it is intended, and say why in the
/// commit, as for a golden hash. The cold cost of trees shows as nine chunk columns sampled
/// for one surface chunk.
#[expect(clippy::expect_used, reason = "test fixture: a panic fails the test")]
fn work_scenarios() -> Vec<(&'static str, GenerationWork)> {
    // The surface chunk at x = z = 0, found with a throwaway generator so the measured one
    // starts cold.
    let surface_of =
        |generator: WorldGenerator| BlockPos::new(0, generator.column(0, 0).height, 0).chunk();
    let mut scenarios = Vec::new();
    // A cold surface chunk of plain terrain.
    let surface = surface_of(generator(SEED));
    let terrain = generator(SEED);
    let _ = terrain.generate_chunk(surface);
    scenarios.push(("terrain_surface_cold", terrain.work()));
    // The whole chunk column of that terrain, floor to sky: which exit each chunk takes.
    let terrain = generator(SEED);
    for y in floor_chunk().y..=BlockPos::new(0, WORLD_MAX_Y - 1, 0).chunk().y {
        let _ = terrain.generate_chunk(ChunkPos::new(0, y, 0));
    }
    scenarios.push(("terrain_chunk_column", terrain.work()));
    // A cold surface chunk with trees.
    let surface = surface_of(tree_generator());
    let trees = tree_generator();
    let _ = trees.generate_chunk(surface);
    scenarios.push(("trees_surface_cold", trees.work()));
    // A cold chunk in the caves' band, below every terrain top (the caves' file has trees).
    let caves = cave_generator();
    let _ = caves.generate_chunk(ChunkPos::new(0, -2, 0));
    scenarios.push(("caves_band_cold", caves.work()));
    // A cold deep chunk of rock and its veins.
    let veins = vein_generator();
    let _ = veins.generate_chunk(ChunkPos::new(0, -8, 0));
    scenarios.push(("veins_deep_cold", veins.work()));
    // The far view (ADR 0046): an estimated tile reads no chunk column, an exact level 1 tile
    // samples four of them, with trees, and generates no chunk.
    let far = tree_generator();
    let key =
        game_voxel::far::TileKey::new(1, 0, 0).expect("tile (0, 0) of level 1 is in the world");
    let _ = far.surface_tile(key, game_worldgen::TilePath::Estimated);
    scenarios.push(("far_tile_estimated", far.work()));
    let far = tree_generator();
    let _ = far.surface_tile(key, game_worldgen::TilePath::Exact);
    scenarios.push(("far_tile_exact", far.work()));
    scenarios
}

/// GOLDEN (work counts): update only for an intended change of how much work generation
/// does, with the reason in the commit. `(scenario, work)`.
const WORK_GOLDEN: &[(&str, GenerationWork)] = &[
    (
        "terrain_surface_cold",
        GenerationWork {
            chunks: 1,
            uniform_by_world_bounds: 0,
            uniform_by_column_bounds: 0,
            uniform_by_feature_view: 0,
            filled: 1,
            column_samples: 1,
            feature_anchor_draws: 0,
            biome_samples: 0,
            anchor_columns: 0,
            feature_views: 0,
            cave_fields: 0,
            entrance_draws: 0,
            breached_tops: 0,
            vein_draws: 0,
            veined: 0,
            rock_columns: 0,
            tile_estimates: 0,
            tile_anchors: 0,
            exact_tiles: 0,
        },
    ),
    (
        "terrain_chunk_column",
        GenerationWork {
            chunks: 32,
            uniform_by_world_bounds: 21,
            uniform_by_column_bounds: 9,
            uniform_by_feature_view: 0,
            filled: 2,
            column_samples: 1,
            feature_anchor_draws: 0,
            biome_samples: 0,
            anchor_columns: 0,
            feature_views: 0,
            cave_fields: 0,
            entrance_draws: 0,
            breached_tops: 0,
            vein_draws: 0,
            veined: 0,
            rock_columns: 0,
            tile_estimates: 0,
            tile_anchors: 0,
            exact_tiles: 0,
        },
    ),
    // The trees' view draws the anchors of the 3×3 chunk columns around, but samples only its own chunk column: a neighbour's candidate reads its biome from
    // the 2D noises once its chance passed (61 of 144), then its own block column and its four
    // neighbours alone (150 block columns here, against nine chunk columns of 1,024 before).
    (
        "trees_surface_cold",
        GenerationWork {
            chunks: 1,
            uniform_by_world_bounds: 0,
            uniform_by_column_bounds: 0,
            uniform_by_feature_view: 0,
            filled: 1,
            column_samples: 1,
            feature_anchor_draws: 9,
            biome_samples: 61,
            anchor_columns: 150,
            feature_views: 1,
            cave_fields: 0,
            entrance_draws: 0,
            breached_tops: 0,
            vein_draws: 0,
            veined: 0,
            rock_columns: 0,
            tile_estimates: 0,
            tile_anchors: 0,
            exact_tiles: 0,
        },
    ),
    // A chunk below every terrain top samples only its own chunk column: no tree reaches it
    // (it lies under `solid_up_to`), so neither the neighbours nor the trees' view are needed.
    (
        "caves_band_cold",
        GenerationWork {
            chunks: 1,
            uniform_by_world_bounds: 0,
            uniform_by_column_bounds: 0,
            uniform_by_feature_view: 0,
            filled: 1,
            column_samples: 1,
            feature_anchor_draws: 0,
            biome_samples: 0,
            anchor_columns: 0,
            feature_views: 0,
            cave_fields: 1,
            entrance_draws: 1,
            breached_tops: 0,
            vein_draws: 0,
            veined: 0,
            rock_columns: 0,
            tile_estimates: 0,
            tile_anchors: 0,
            exact_tiles: 0,
        },
    ),
    // A deep chunk with veins reads no noise and no block column: the cubes around it are drawn,
    // and their veins laid in plain rock.
    (
        "veins_deep_cold",
        GenerationWork {
            chunks: 1,
            uniform_by_world_bounds: 0,
            uniform_by_column_bounds: 0,
            uniform_by_feature_view: 0,
            filled: 0,
            column_samples: 0,
            feature_anchor_draws: 0,
            biome_samples: 0,
            anchor_columns: 0,
            feature_views: 0,
            cave_fields: 0,
            entrance_draws: 0,
            breached_tops: 0,
            vein_draws: 1,
            veined: 1,
            rock_columns: 0,
            tile_estimates: 0,
            tile_anchors: 0,
            exact_tiles: 0,
        },
    ),
    // The far view (ADR 0046): an estimated tile is its 1,024 samples of 2D noise, nothing
    // else; an exact level 1 tile samples its four chunk columns and draws their trees,
    // without generating one of the seven chunks holding its tops.
    (
        "far_tile_estimated",
        GenerationWork {
            chunks: 0,
            uniform_by_world_bounds: 0,
            uniform_by_column_bounds: 0,
            uniform_by_feature_view: 0,
            filled: 0,
            column_samples: 0,
            feature_anchor_draws: 0,
            biome_samples: 0,
            anchor_columns: 0,
            feature_views: 0,
            cave_fields: 0,
            entrance_draws: 0,
            breached_tops: 0,
            vein_draws: 0,
            veined: 0,
            rock_columns: 0,
            tile_estimates: 1024,
            tile_anchors: 2759,
            exact_tiles: 0,
        },
    ),
    (
        "far_tile_exact",
        GenerationWork {
            chunks: 0,
            uniform_by_world_bounds: 0,
            uniform_by_column_bounds: 0,
            uniform_by_feature_view: 0,
            filled: 0,
            column_samples: 4,
            feature_anchor_draws: 16,
            biome_samples: 114,
            anchor_columns: 150,
            feature_views: 4,
            cave_fields: 0,
            entrance_draws: 0,
            breached_tops: 0,
            vein_draws: 0,
            veined: 0,
            rock_columns: 0,
            tile_estimates: 0,
            tile_anchors: 0,
            exact_tiles: 1,
        },
    ),
];

#[test]
fn generation_work_is_pinned() {
    let measured = work_scenarios();
    for (name, work) in &measured {
        println!("{name}: {work:?}");
    }
    assert_eq!(
        measured, WORK_GOLDEN,
        "the work changed: see the printed table"
    );
}
