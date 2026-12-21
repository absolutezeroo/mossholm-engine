//! Far view prototype P0 (`reports/Far field terrain LOD.md`): builds surface tiles around a
//! point by the two candidate paths and measures what the far view's budgets need, before
//! any format is fixed:
//!
//! - **exact**: each sample's top from `feature_tops` (terrain and features), its block read in
//!   the generated chunk holding that top (the honest cost with today's API);
//! - **estimated**: each sample's 2D surface (`estimate`) and its biome's top block, no chunk
//!   column sampled and no cache touched.
//!
//! For each level (a cell of 2^level blocks, a tile of 32 × 32 cells) it prints the build time
//! per tile, the tile's bytes (heights and a palette of top blocks, raw and zstd), how far the
//! estimate lies from the exact top, and the quads a heightfield mesh needs per cell (top runs
//! merged along rows, one side quad per step to a lower neighbour).
//!
//! ```text
//! cargo run --release -p game_worldgen --example far_tiles -- --seed 42 --center 0,0
//! ```
//!
//! Floats here are free of the generator's determinism rules: these are measurements.

use std::collections::BTreeMap;
use std::error::Error;
use std::fmt::Write as _;
use std::io::Write as _;
use std::time::Instant;

use game_content::WorldgenSettings;
use game_voxel::{BlockId, BlockPos, BlockRegistry, ChunkPos, ChunkStorage};
use game_worldgen::WorldGenerator;

const USAGE: &str = "\
far_tiles: far view prototype P0, surface tiles by the exact and the estimated path.

  --seed N        world seed (default 42)
  --center X,Z    block column the tiles are taken around (default 0,0)
  --tiles N       tiles measured per level, along +x from the centre (default 4)
  --levels A,B    levels measured, a cell of 2^level blocks (default 1,4)";

/// Samples per tile side.
const SIDE: usize = 32;

/// One tile: each sample's top height and top block, x fastest.
struct Tile {
    heights: Vec<i32>,
    blocks: Vec<BlockId>,
}

impl Tile {
    /// Heights as `u16` (offset by 256: the world spans -256..256), then a palette of the top
    /// blocks and one byte per sample: what a tile message would carry.
    fn encode(&self) -> Vec<u8> {
        let mut palette: Vec<BlockId> = self.blocks.clone();
        palette.sort_unstable_by_key(|b| b.0);
        palette.dedup();
        let mut bytes = Vec::with_capacity(SIDE * SIDE * 3 + palette.len() * 2 + 1);
        for &h in &self.heights {
            let h = u16::try_from(h + 256).unwrap_or(0);
            bytes.extend_from_slice(&h.to_le_bytes());
        }
        bytes.push(u8::try_from(palette.len()).unwrap_or(u8::MAX));
        for b in &palette {
            bytes.extend_from_slice(&b.0.to_le_bytes());
        }
        for b in &self.blocks {
            let index = palette.binary_search_by_key(&b.0, |p| p.0).unwrap_or(0);
            bytes.push(u8::try_from(index).unwrap_or(u8::MAX));
        }
        bytes
    }

    /// Quads of a heightfield mesh of the tile, in cells: top faces merged along rows while
    /// height and block stay equal, and one side quad toward each lower neighbour inside the
    /// tile (the tile's own border sides counted too, as a skirt would be).
    fn quads(&self) -> usize {
        let at = |x: usize, z: usize| self.heights[x + SIDE * z];
        let mut quads = 0;
        for z in 0..SIDE {
            let mut x = 0;
            while x < SIDE {
                let (h, b) = (at(x, z), self.blocks[x + SIDE * z]);
                while x < SIDE && at(x, z) == h && self.blocks[x + SIDE * z] == b {
                    x += 1;
                }
                quads += 1;
            }
        }
        for z in 0..SIDE {
            for x in 0..SIDE {
                let h = at(x, z);
                for (dx, dz) in [(-1, 0), (1, 0), (0, -1), (0, 1)] {
                    let (nx, nz) = (x as i64 + dx, z as i64 + dz);
                    let lower = if (0..SIDE as i64).contains(&nx) && (0..SIDE as i64).contains(&nz)
                    {
                        at(nx as usize, nz as usize) < h
                    } else {
                        true
                    };
                    quads += usize::from(lower);
                }
            }
        }
        quads
    }
}

/// The exact path: tops from `feature_tops`, each block read in its generated chunk.
fn exact_tile(generator: &WorldGenerator, origin: (i32, i32), cell: i32) -> Tile {
    let mut tops: BTreeMap<(i32, i32), Vec<i32>> = BTreeMap::new();
    let mut chunks: BTreeMap<ChunkPos, ChunkStorage> = BTreeMap::new();
    let mut heights = Vec::with_capacity(SIDE * SIDE);
    let mut blocks = Vec::with_capacity(SIDE * SIDE);
    for z in 0..SIDE as i32 {
        for x in 0..SIDE as i32 {
            let (bx, bz) = (origin.0 + x * cell, origin.1 + z * cell);
            let (chunk, local) = BlockPos::new(bx, 0, bz).split();
            let column = tops
                .entry((chunk.x, chunk.z))
                .or_insert_with(|| generator.feature_tops(chunk.x, chunk.z));
            let top = column[local.index() % (32 * 32)];
            let pos = BlockPos::new(bx, top, bz);
            let (holder, inside) = pos.split();
            let storage = chunks
                .entry(holder)
                .or_insert_with(|| generator.generate_chunk(holder));
            heights.push(top);
            blocks.push(storage.get(inside));
        }
    }
    Tile { heights, blocks }
}

/// The estimated path: each sample's 2D surface and its biome's top block.
fn estimated_tile(
    generator: &WorldGenerator,
    tops: &[BlockId],
    origin: (i32, i32),
    cell: i32,
) -> Tile {
    let mut heights = Vec::with_capacity(SIDE * SIDE);
    let mut blocks = Vec::with_capacity(SIDE * SIDE);
    for z in 0..SIDE as i32 {
        for x in 0..SIDE as i32 {
            let estimate = generator.estimate(origin.0 + x * cell, origin.1 + z * cell);
            heights.push(estimate.surface);
            blocks.push(
                tops.get(usize::from(estimate.biome.0))
                    .copied()
                    .unwrap_or(BlockId::AIR),
            );
        }
    }
    Tile { heights, blocks }
}

fn quantile(values: &mut [f64], q: f64) -> f64 {
    values.sort_by(f64::total_cmp);
    let index = ((values.len() - 1) as f64 * q).round() as usize;
    values.get(index).copied().unwrap_or(0.0)
}

fn main() -> Result<(), Box<dyn Error>> {
    let mut seed = 42_u64;
    let mut center = (0_i32, 0_i32);
    let mut tiles = 4_i32;
    let mut levels = (1_u32, 4_u32);
    let mut args = std::env::args().skip(1);
    let mut out = String::new();
    while let Some(flag) = args.next() {
        if flag == "--help" {
            std::io::stdout().write_all(USAGE.as_bytes())?;
            return Ok(());
        }
        let value = args.next().ok_or(format!("{flag} needs a value"))?;
        match flag.as_str() {
            "--seed" => seed = value.parse()?,
            "--center" => {
                let (x, z) = value.split_once(',').ok_or("--center takes X,Z")?;
                center = (x.trim().parse()?, z.trim().parse()?);
            }
            "--tiles" => tiles = value.parse()?,
            "--levels" => {
                let (a, b) = value.split_once(',').ok_or("--levels takes A,B")?;
                levels = (a.trim().parse()?, b.trim().parse()?);
            }
            _ => return Err(format!("unknown option {flag}\n\n{USAGE}").into()),
        }
    }
    let registry: BlockRegistry = game_content::test_support::shipped_registry();
    let settings: WorldgenSettings = game_content::load_worldgen(
        include_str!("../../../content/mossholm_survival/worldgen.ron"),
        &registry,
    )?;
    let tops: Vec<BlockId> = settings
        .biomes
        .iter()
        .map(|biome| registry.id_of(&biome.top).unwrap_or(BlockId::AIR))
        .collect();

    // The estimate's cost per sample, on a fresh generator (no cache matters to it).
    let generator = WorldGenerator::new(seed, &settings, &registry)?;
    let samples = 200_000;
    let started = Instant::now();
    let mut sink = 0_i64;
    for i in 0..samples {
        sink += i64::from(
            generator
                .estimate(center.0 + i * 7, center.1 - i * 3)
                .surface,
        );
    }
    let per_sample = started.elapsed().as_secs_f64() * 1e9 / f64::from(samples);
    writeln!(
        out,
        "estimate: {per_sample:.0} ns per sample ({sink} checksum)"
    )?;
    writeln!(
        out,
        "level cell  path       build ms/tile  raw B  zstd1 B  zstd3 B  quads/cell  |est-exact| mean p95 max"
    )?;

    for level in levels.0..=levels.1 {
        let cell = 1_i32 << level;
        let span = cell * SIDE as i32;
        let row = |name: &str, build: &dyn Fn((i32, i32)) -> Tile| -> (Vec<Tile>, String) {
            let mut built = Vec::new();
            let mut ms = 0.0;
            // A fresh generator per path: the exact path pays its cold chunk columns.
            for t in 0..tiles {
                let origin = (center.0 + t * span, center.1);
                let started = Instant::now();
                built.push(build(origin));
                ms += started.elapsed().as_secs_f64() * 1000.0;
            }
            let raw: usize = built.iter().map(|t| t.encode().len()).sum();
            let z1: usize = built
                .iter()
                .map(|t| zstd::bulk::compress(&t.encode(), 1).map_or(0, |b| b.len()))
                .sum();
            let z3: usize = built
                .iter()
                .map(|t| zstd::bulk::compress(&t.encode(), 3).map_or(0, |b| b.len()))
                .sum();
            let quads: usize = built.iter().map(Tile::quads).sum();
            let n = built.len().max(1);
            let line = format!(
                "{level:>5} {cell:>4}  {name:<9} {:>13.2}  {:>5}  {:>7}  {:>7}  {:>10.2}",
                ms / n as f64,
                raw / n,
                z1 / n,
                z3 / n,
                quads as f64 / (n * SIDE * SIDE) as f64
            );
            (built, line)
        };
        let exact_gen = WorldGenerator::new(seed, &settings, &registry)?;
        let (exact, line) = row("exact", &|origin| exact_tile(&exact_gen, origin, cell));
        writeln!(out, "{line}")?;
        let (estimated, line) = row("estimated", &|origin| {
            estimated_tile(&generator, &tops, origin, cell)
        });
        write!(out, "{line}")?;
        let mut errors: Vec<f64> = exact
            .iter()
            .zip(&estimated)
            .flat_map(|(a, b)| {
                a.heights
                    .iter()
                    .zip(&b.heights)
                    .map(|(x, y)| f64::from((x - y).abs()))
            })
            .collect();
        let mean = errors.iter().sum::<f64>() / errors.len().max(1) as f64;
        let p95 = quantile(&mut errors, 0.95);
        let max = errors.last().copied().unwrap_or(0.0);
        writeln!(out, "  {mean:>6.1} {p95:>5.0} {max:>5.0}")?;
    }
    std::io::stdout().write_all(out.as_bytes())?;
    Ok(())
}
