//! `cargo bench -p game_worldgen`: time to generate one chunk, by kind.

use std::collections::BTreeMap;
use std::sync::LazyLock;

use divan::{Bencher, black_box};
use game_content::{blocks::FluidRule, worldgen::WorldgenSettings};
use game_voxel::{BlockRegistry, ChunkPos, far::TileKey};
use game_worldgen::{TilePath, WorldGenerator};

static REGISTRY: LazyLock<BlockRegistry> =
    LazyLock::new(game_content::test_support::shipped_registry);

static FLUIDS: LazyLock<BTreeMap<String, FluidRule>> =
    LazyLock::new(game_content::test_support::shipped_fluids);

#[expect(clippy::expect_used, reason = "a bench without its fixture cannot run")]
static SETTINGS: LazyLock<WorldgenSettings> = LazyLock::new(|| {
    game_content::worldgen::load_worldgen(
        include_str!("../../../content/mossholm_survival/world/worldgen.ron"),
        &REGISTRY,
    )
    .expect("the core worldgen settings load")
});

#[expect(clippy::expect_used, reason = "a bench without its fixture cannot run")]
fn new_generator() -> WorldGenerator {
    WorldGenerator::with_fluids(42, &SETTINGS, &REGISTRY, &FLUIDS)
        .expect("the shipped packs have the worldgen blocks")
}

/// Shared generator: its column cache is warm after the first iteration.
static GENERATOR: LazyLock<WorldGenerator> = LazyLock::new(|| warmed(new_generator()));

/// The shipped settings with a forest of oaks on the plains: a tree in most 8-block
/// cells, denser than the shipped plains will be, to bound the cost from above.
#[expect(clippy::expect_used, reason = "a bench without its fixture cannot run")]
static FOREST: LazyLock<WorldgenSettings> = LazyLock::new(|| {
    let src = include_str!("../../../content/mossholm_survival/world/worldgen.ron");
    let forest = r#"
        features: (
            programs: {
                "bench:oak": [["uuuu[ee[u]]u[ww[u]]uu", "uuuuu[ss[u]]u[e]uu"]],
            },
            kinds: [(
                name: "bench:oak",
                programs: "bench:oak",
                stem: "mossholm_survival:oak_branch",
                taper: 3,
                limb_radius: 7,
                cover: Some((
                    block: "mossholm_survival:oak_leaves[placed=false]",
                    around: 3,
                    radius: 2,
                    height: 1,
                    skip: 0.4,
                )),
            )],
            placements: [(
                biome: "core:plains",
                salt: "bench:plains_oaks",
                cell: 8,
                spread: 3,
                chance: 0.9,
                groves: None,
                max_slope: 3,
                ground: ["mossholm_survival:grass_block"],
                kinds: [(kind: "bench:oak", weight: 1)],
            )],
        ),
    "#;
    game_content::worldgen::load_worldgen(
        &game_content::test_support::worldgen_with_features(src, forest),
        &REGISTRY,
    )
    .expect("the forest settings load")
});

#[expect(clippy::expect_used, reason = "a bench without its fixture cannot run")]
fn new_forest() -> WorldGenerator {
    WorldGenerator::with_fluids(42, &FOREST, &REGISTRY, &FLUIDS)
        .expect("the shipped packs have the forest's blocks")
}

static FOREST_GENERATOR: LazyLock<WorldGenerator> = LazyLock::new(|| warmed(new_forest()));

/// `generator` once it has found its watercourses, half a second of work: a server finds them once
/// at start-up, so no bench but `courses` counts it.
fn warmed(generator: WorldGenerator) -> WorldGenerator {
    generator.column(0, 0);
    generator
}

/// The whole world's watercourses: once at start-up.
#[divan::bench(sample_count = 10, sample_size = 1)]
fn courses(bencher: Bencher<'_, '_>) {
    bencher.bench_local(|| black_box(&*GENERATOR).courses());
}

fn main() {
    divan::main();
}

/// Mixed chunks crossing the surface, column data cached (layers, `set` per voxel, `compact`).
#[divan::bench(args = [ChunkPos::new(0, 0, 0), ChunkPos::new(-4, 0, 0), ChunkPos::new(3, 1, -9)])]
fn surface(bencher: Bencher<'_, '_>, pos: ChunkPos) {
    bencher.bench(|| GENERATOR.generate_chunk(black_box(pos)));
}

/// Same, on a fresh generator: includes the column data (climate, splines, biomes) that the
/// 32 vertical chunks of a column share. The generator is dropped outside the timing.
#[divan::bench(args = [ChunkPos::new(0, 0, 0), ChunkPos::new(-4, 0, 0), ChunkPos::new(3, 1, -9)])]
fn surface_cold(bencher: Bencher<'_, '_>, pos: ChunkPos) {
    bencher
        .with_inputs(|| new_generator().sharing_courses(&GENERATOR))
        .bench_local_values(|generator| {
            let chunk = generator.generate_chunk(black_box(pos));
            (generator, chunk)
        });
}

/// Uniform chunks: global early exit (high air, deep stone) and per-column early exit.
#[divan::bench(args = [ChunkPos::new(0, 8, 0), ChunkPos::new(0, -8, 0), ChunkPos::new(0, -1, 0)])]
fn uniform(bencher: Bencher<'_, '_>, pos: ChunkPos) {
    bencher.bench(|| GENERATOR.generate_chunk(black_box(pos)));
}

/// The world floor: bedrock with a hashed top, otherwise stone.
#[divan::bench]
fn bedrock(bencher: Bencher<'_, '_>) {
    bencher.bench(|| GENERATOR.generate_chunk(black_box(ChunkPos::new(-3, -16, 2))));
}

/// Surface chunks of a forest, its column data, anchors and merged view cached: the paste of
/// the trees on top of the terrain.
#[divan::bench(args = [ChunkPos::new(0, 0, 0), ChunkPos::new(-4, 0, 0), ChunkPos::new(3, 1, -9)])]
fn forest(bencher: Bencher<'_, '_>, pos: ChunkPos) {
    bencher.bench(|| FOREST_GENERATOR.generate_chunk(black_box(pos)));
}

/// Same on a fresh generator: the 3×3 chunk columns' data and anchors the view needs, the
/// worst case at the edge of explored land.
#[divan::bench(args = [ChunkPos::new(0, 0, 0), ChunkPos::new(-4, 0, 0), ChunkPos::new(3, 1, -9)])]
fn forest_cold(bencher: Bencher<'_, '_>, pos: ChunkPos) {
    bencher
        .with_inputs(|| new_forest().sharing_courses(&FOREST_GENERATOR))
        .bench_local_values(|generator| {
            let chunk = generator.generate_chunk(black_box(pos));
            (generator, chunk)
        });
}

/// The third frozen file (terrain, trees, every cave kind) with plain test blocks.
#[expect(clippy::expect_used, reason = "a bench without its fixture cannot run")]
fn new_caves() -> WorldGenerator {
    let settings =
        game_content::worldgen::parse_worldgen(include_str!("../tests/data/worldgen_caves.ron"))
            .expect("the frozen cave settings parse");
    let defs = [
        "mossholm:air",
        "mossholm_survival:stone",
        "mossholm_survival:dirt",
        "mossholm_survival:grass_block",
        "mossholm_survival:sand",
        "mossholm_survival:bedrock",
        "mossholm_survival:oak_log",
        "mossholm_survival:oak_leaves",
        "mossholm_survival:test_spike[half=bottom]",
        "mossholm_survival:test_spike[half=top]",
        "mossholm_survival:oak_branch[radius=1]",
        "mossholm_survival:oak_branch[radius=2]",
        "mossholm_survival:oak_branch[radius=3]",
        "mossholm_survival:oak_branch[radius=4]",
        "mossholm_survival:oak_branch[radius=5]",
        "mossholm_survival:oak_branch[radius=6]",
        "mossholm_survival:oak_branch[radius=7]",
        "mossholm_survival:oak_branch[radius=8]",
    ]
    .iter()
    .map(|name| game_voxel::registry::BlockDef {
        name: (*name).to_owned(),
        flags: if *name == "mossholm:air" {
            game_voxel::BlockFlags::default()
        } else {
            game_voxel::BlockFlags::SOLID.union(game_voxel::BlockFlags::OPAQUE)
        },
        color: [0; 3],
    })
    .collect();
    let registry = BlockRegistry::new(defs).expect("a valid registry");
    WorldGenerator::new(42, &settings, &registry).expect("the cave settings build")
}

static CAVE_GENERATOR: LazyLock<WorldGenerator> = LazyLock::new(new_caves);

/// Chunks in the caves' band, column data cached: lattices of every term, the proof, the
/// carving (a cave chunk; a deep one; one under the plains).
#[divan::bench(args = [ChunkPos::new(0, -2, 0), ChunkPos::new(3, -3, -9), ChunkPos::new(0, -5, 0)])]
fn caves(bencher: Bencher<'_, '_>, pos: ChunkPos) {
    bencher.bench(|| CAVE_GENERATOR.generate_chunk(black_box(pos)));
}

/// A far view tile by the estimated path (ADR 0046): 1,024 samples of the 2D noises and their
/// biome's top block, no chunk column sampled, so no cache matters (level 4: 512 blocks).
#[divan::bench]
fn far_tile_estimated(bencher: Bencher<'_, '_>) {
    #[expect(clippy::expect_used, reason = "a bench without its fixture cannot run")]
    let key = TileKey::new(4, 0, 0).expect("tile (0, 0) of level 4 is in the world");
    bencher.bench(|| GENERATOR.surface_tile(black_box(key), TilePath::Estimated));
}

/// A level 1 far view tile by the exact path on a fresh generator: its four chunk columns
/// sampled with their features and the chunks holding its tops generated, what a player
/// reaching new land costs the server per near tile.
#[divan::bench]
fn far_tile_exact(bencher: Bencher<'_, '_>) {
    #[expect(clippy::expect_used, reason = "a bench without its fixture cannot run")]
    let key = TileKey::new(1, 0, 0).expect("tile (0, 0) of level 1 is in the world");
    bencher
        .with_inputs(|| new_generator().sharing_courses(&GENERATOR))
        .bench_local_values(|generator| {
            let tile = generator.surface_tile(black_box(key), TilePath::Exact);
            (generator, tile)
        });
}
