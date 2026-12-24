//! What `--census`, `--entrances` and `--climate` count, as text.

use std::collections::BTreeMap;
use std::error::Error;

use game_voxel::{BlockId, CHUNK_VOLUME, ChunkPos, ChunkStorage, LocalPos};
use game_worldgen::WorldGenerator;

/// Per chunk layer over the chunk columns within `radius` of `center` (in chunks): how many
/// chunks are uniform, and the compressed sizes of the others (the bytes a chunk costs on the
/// wire and on disk). The caves' C0 baseline (`docs/specs/caves.md`).
/// The cave entrances around block `center`: per chunk column holding breached columns, the
/// middle of its mouth (their mean, rounded) and the terrain top there, then a count.
pub(super) fn entrances(generator: &WorldGenerator, center: (i32, i32), radius: i32) -> String {
    let (cx0, cz0) = (center.0.div_euclid(32), center.1.div_euclid(32));
    let mut lines = Vec::new();
    for cz in cz0 - radius..=cz0 + radius {
        for cx in cx0 - radius..=cx0 + radius {
            let breached: Vec<(i32, i32)> = (0..32 * 32)
                .map(|i| (cx * 32 + i % 32, cz * 32 + i / 32))
                .filter(|&(x, z)| generator.breached(x, z))
                .collect();
            if breached.is_empty() {
                continue;
            }
            let n = breached.len() as i32;
            let x = breached.iter().map(|p| p.0).sum::<i32>() / n;
            let z = breached.iter().map(|p| p.1).sum::<i32>() / n;
            let y = generator.column(x, z).height;
            lines.push(format!(
                "entrance at x {x}, z {z} (top {y}), {n} columns open"
            ));
        }
    }
    let side = 2 * radius + 1;
    lines.push(format!(
        "{} entrances over {side} x {side} chunk columns",
        lines.len()
    ));
    lines.join("\n") + "\n"
}

pub(super) fn census(
    generator: &WorldGenerator,
    center: (i32, i32),
    radius: i32,
    layers: (i32, i32),
) -> Result<String, Box<dyn Error>> {
    let (ccx, ccz) = (center.0.div_euclid(32), center.1.div_euclid(32));
    let mut out = String::from(
        "layer   chunks  uniform  uniform%   mixed p50   p95   max bytes   ms/chunk   air cells  fluid cells\n",
    );
    let (mut all_chunks, mut all_uniform, mut all_bytes) = (0_usize, 0_usize, 0_usize);
    for cy in (layers.0..=layers.1).rev() {
        let (mut uniform, mut sizes) = (0_usize, Vec::new());
        let mut chunks = 0;
        let (mut air_cells, mut fluid_cells) = (0_u64, 0_u64);
        let mut spent = std::time::Duration::ZERO;
        for cz in ccz - radius..=ccz + radius {
            for cx in ccx - radius..=ccx + radius {
                let started = std::time::Instant::now();
                let generated = generator.generate(ChunkPos::new(cx, cy, cz));
                spent += started.elapsed();
                let chunk = generated.blocks;
                let air = |layer: &ChunkStorage| {
                    LocalPos::all()
                        .filter(|&at| layer.get(at) == BlockId::AIR)
                        .count() as u64
                };
                air_cells += air(&chunk);
                fluid_cells += generated
                    .fluids
                    .as_ref()
                    .map_or(0, |fluids| CHUNK_VOLUME as u64 - air(fluids));
                chunks += 1;
                let bytes = chunk.encode_compressed()?.len();
                all_bytes += bytes;
                if matches!(chunk, ChunkStorage::Uniform(_)) {
                    uniform += 1;
                } else {
                    sizes.push(bytes);
                }
            }
        }
        let ms = spent.as_secs_f64() * 1000.0 / chunks as f64;
        sizes.sort_unstable();
        let at = |q: f64| {
            sizes
                .get(((sizes.len() as f64 - 1.0) * q).round() as usize)
                .copied()
                .unwrap_or(0)
        };
        out.push_str(&format!(
            "{cy:>5} {chunks:>8} {uniform:>8} {:>8.1}% {:>11} {:>5} {:>5} {:>13.3} {air_cells:>11} {fluid_cells:>12}\n",
            100.0 * uniform as f64 / chunks as f64,
            at(0.5),
            at(0.95),
            sizes.last().copied().unwrap_or(0),
            ms
        ));
        all_chunks += chunks;
        all_uniform += uniform;
    }
    out.push_str(&format!(
        "total {all_chunks} chunks, {:.1}% uniform, {all_bytes} compressed bytes ({:.0} per chunk)\n",
        100.0 * all_uniform as f64 / all_chunks.max(1) as f64,
        all_bytes as f64 / all_chunks.max(1) as f64
    ));
    Ok(out)
}

/// The climate survey (forests step F1a, `docs/specs/forests.md`): `side` × `side` block
/// columns `step` blocks apart around `center`, each read from its 2D noises alone
/// (`WorldGenerator::estimate`), land being a surface above `sea_level`. Prints the
/// quantiles of each climate value over the land and over every column, each biome's share
/// of the land, and the biome pairs that touch: neighbouring samples (right and below) on
/// land with two biomes, as a share of all such neighbour pairs.
pub(super) fn climate_census(
    generator: &WorldGenerator,
    sea_level: i32,
    center: (i32, i32),
    side: i32,
    step: u32,
) -> String {
    let step = i32::try_from(step).unwrap_or(i32::MAX);
    let origin = |c: i32| c - side / 2 * step;
    let samples: Vec<game_worldgen::ColumnEstimate> = (0..side)
        .flat_map(|j| (0..side).map(move |i| (i, j)))
        .map(|(i, j)| generator.estimate(origin(center.0) + i * step, origin(center.1) + j * step))
        .collect();
    let land = |e: &game_worldgen::ColumnEstimate| e.surface > sea_level;
    let side_u = side as usize;
    let mut out = format!(
        "climate census: {side} x {side} columns {step} blocks apart around {center:?} \
         ({} blocks across), sea level {sea_level}\n",
        i64::from(side) * i64::from(step)
    );
    let land_count = samples.iter().filter(|e| land(e)).count();
    out.push_str(&format!(
        "land {land_count} of {} columns ({:.1}%)\n\n",
        samples.len(),
        100.0 * land_count as f64 / samples.len().max(1) as f64
    ));
    const QUANTILES: [f64; 9] = [0.01, 0.05, 0.1, 0.25, 0.5, 0.75, 0.9, 0.95, 0.99];
    out.push_str(
        "value            over      p1     p5    p10    p25    p50    p75    p90    p95    p99\n",
    );
    let values: [(&str, fn(&game_worldgen::Climate) -> f32); 3] = [
        ("temperature", |c| c.temperature),
        ("humidity", |c| c.humidity),
        ("erosion", |c| c.erosion),
    ];
    for (name, value) in values {
        for (over, keep) in [("land", true), ("all", false)] {
            let mut list: Vec<f32> = samples
                .iter()
                .filter(|e| !keep || land(e))
                .map(|e| value(&e.climate))
                .collect();
            list.sort_by(f32::total_cmp);
            let at = |q: f64| {
                list.get(((list.len() as f64 - 1.0) * q).round() as usize)
                    .copied()
                    .unwrap_or(f32::NAN)
            };
            out.push_str(&format!("{name:<16} {over:<5}"));
            for q in QUANTILES {
                out.push_str(&format!(" {:>6.3}", at(q)));
            }
            out.push('\n');
        }
    }
    let name = |b: game_worldgen::Biome| {
        generator
            .biome_name(b)
            .map_or_else(|| format!("#{}", b.0), str::to_owned)
    };
    let mut shares: BTreeMap<String, usize> = BTreeMap::new();
    for e in samples.iter().filter(|e| land(e)) {
        *shares.entry(name(e.biome)).or_default() += 1;
    }
    out.push_str("\nbiome                                    share of land\n");
    let mut shares: Vec<(String, usize)> = shares.into_iter().collect();
    shares.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    for (biome, count) in &shares {
        out.push_str(&format!(
            "{biome:<40} {:>6.1}%\n",
            100.0 * *count as f64 / land_count.max(1) as f64
        ));
    }
    let mut pairs: BTreeMap<(String, String), usize> = BTreeMap::new();
    let mut neighbours = 0_usize;
    for j in 0..side_u {
        for i in 0..side_u {
            let a = &samples[j * side_u + i];
            for (di, dj) in [(1, 0), (0, 1)] {
                let (ni, nj) = (i + di, j + dj);
                if ni >= side_u || nj >= side_u {
                    continue;
                }
                let b = &samples[nj * side_u + ni];
                if !land(a) || !land(b) {
                    continue;
                }
                neighbours += 1;
                if a.biome != b.biome {
                    let (x, y) = (name(a.biome), name(b.biome));
                    let key = if x <= y { (x, y) } else { (y, x) };
                    *pairs.entry(key).or_default() += 1;
                }
            }
        }
    }
    out.push_str(
        "\nbiomes that touch                                          share of neighbour pairs\n",
    );
    let mut pairs: Vec<((String, String), usize)> = pairs.into_iter().collect();
    pairs.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    if pairs.is_empty() {
        out.push_str("(none)\n");
    }
    for ((a, b), count) in &pairs {
        out.push_str(&format!(
            "{:<58} {:>7.3}%\n",
            format!("{a} / {b}"),
            100.0 * *count as f64 / neighbours.max(1) as f64
        ));
    }
    out
}
