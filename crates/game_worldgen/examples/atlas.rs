//! Atlas worker. The local Python host owns HTTP, caching and process lifetime.
//! Keep the content loader shared with worldmap, including the pack merge order.
#[path = "worldmap/content.rs"]
mod content;

use std::error::Error;
use std::io::{self, BufRead, Write};
use std::path::Path;

use content::{Content, load_content, merged};
use game_worldgen::{GENERATOR_VERSION, WorldGenerator};

const SIDE: i32 = 64;
const LIMIT: i32 = 16_000_000;

fn climate(value: f32) -> [u8; 2] {
    ((value * 10_000.0).round() as i16).to_le_bytes()
}

// One extra sample on every edge keeps shading continuous between tiles.
fn tile(world: &WorldGenerator, x: i32, z: i32, step: i32, out: &mut Vec<u8>) {
    for row in -1..=SIDE {
        for col in -1..=SIDE {
            let at = world.estimate(x + col * step, z + row * step);
            out.push(at.biome.0);
            out.push(u8::from(at.course));
            out.extend(at.surface.to_le_bytes());
            out.extend(climate(at.climate.temperature));
            out.extend(climate(at.climate.humidity));
            out.extend(climate(at.climate.erosion));
        }
    }
}

// One real breached column per chunk. A centroid can lie outside the opening.
fn caves(world: &WorldGenerator, x: i32, z: i32, out: &mut Vec<u8>) {
    for cz in z.div_euclid(32) - 2..=z.div_euclid(32) + 2 {
        for cx in x.div_euclid(32) - 2..=x.div_euclid(32) + 2 {
            let mouth = (0..1024)
                .map(|i| (cx * 32 + i % 32, cz * 32 + i / 32))
                .filter(|&(a, b)| world.breached(a, b))
                .min_by_key(|&(a, b)| (a - x).pow(2) + (b - z).pow(2));
            if let Some((a, b)) = mouth {
                out.extend(a.to_le_bytes());
                out.extend(b.to_le_bytes());
            }
        }
    }
}

fn main() -> Result<(), Box<dyn Error>> {
    let packs: Vec<String> = std::env::args().skip(1).collect();
    let Content {
        registry,
        fluids,
        settings: base,
        fragments,
    } = load_content(Path::new("content"), &packs)?;
    let settings = merged(&base, &fragments, &registry)?;
    let mut pipe = io::stdout().lock();
    write!(pipe, "{GENERATOR_VERSION}\t{}", settings.sea_level)?;
    for biome in &settings.biomes {
        write!(pipe, "\t{}", biome.name)?;
    }
    writeln!(pipe)?;
    pipe.flush()?;

    let mut current = None;
    let mut out = Vec::new();
    for line in io::stdin().lock().lines() {
        let line = line?;
        let mut words = line.split_whitespace();
        let seed: u64 = words.next().ok_or("seed")?.parse()?;
        let x: i32 = words.next().ok_or("x")?.parse()?;
        let z: i32 = words.next().ok_or("z")?.parse()?;
        let step: i32 = words.next().ok_or("step")?.parse()?;
        if !(-LIMIT..=LIMIT).contains(&x) || !(-LIMIT..=LIMIT).contains(&z) {
            return Err("outside atlas bounds".into());
        }
        if current.as_ref().map(|(key, _)| *key) != Some(seed) {
            let world = WorldGenerator::with_fluids(seed, &settings, &registry, &fluids)?;
            current = Some((seed, world));
        }
        let (_, world) = current.as_ref().ok_or("no world")?;
        out.clear();
        match step {
            -1 => caves(world, x, z, &mut out),
            0 => {
                let at = world.column(x, z);
                out.push(at.biome.0);
                out.push(u8::from(at.course));
                out.extend(at.height.to_le_bytes());
                out.extend(at.level.to_le_bytes());
                out.push(u8::from(world.breached(x, z)));
            }
            1..=1024 => tile(world, x, z, step, &mut out),
            _ => return Err("invalid scale".into()),
        }
        pipe.write_all(&u32::try_from(out.len())?.to_le_bytes())?;
        pipe.write_all(&out)?;
        pipe.flush()?;
    }
    Ok(())
}
