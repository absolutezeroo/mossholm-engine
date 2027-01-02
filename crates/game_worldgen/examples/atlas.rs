//! Atlas worker. The local Python host owns HTTP, caching and process lifetime.
//! It shares with worldmap the content loader, the pack merge order included, the mouths of caves, the list of
//! the ores and the look of a cut. What each request answers is in `tools/atlas/README.md`.
//!
//! Its arguments are packs, and `--worldgen FILE`, which takes the place of the game pack's own.
#![expect(
    clippy::disallowed_methods,
    reason = "a drawing and measuring tool: it reads the clock, and its floats reach no world"
)]

#[path = "support/cells.rs"]
mod cells;
#[path = "worldmap/content.rs"]
mod content;
#[path = "atlas/cut.rs"]
mod cut;
#[path = "atlas/finds.rs"]
mod finds;
#[path = "atlas/lives.rs"]
mod lives;
#[path = "support/mouths.rs"]
mod mouths;
#[path = "support/ores.rs"]
mod ores;
#[path = "support/patches.rs"]
mod patches;
#[path = "atlas/region.rs"]
mod region;
#[path = "atlas/sheds.rs"]
mod sheds;
#[path = "support/ways.rs"]
mod ways;

use std::error::Error;
use std::io::{self, BufRead, Write};
use std::path::Path;

use content::{Content, load_content, merged, merged_from};
use cut::{Plane, cut};
use finds::finds;
use game_content::worldgen::ProvinceSettings;
use game_voxel::{BlockPos, WORLD_MAX_Y, WORLD_MIN_Y};
use game_worldgen::{GENERATOR_VERSION, WorldGenerator};
use lives::{lives, load_creatures, told};
use ores::ores;
use region::region;
use sheds::sheds;

/// The first word said: another one when a request or an answer changes, and the host refuses this worker.
const FORMAT: &str = "atlas4";
const SIDE: i32 = 64;
const LIMIT: i32 = 16_000_000;
/// The province of a place that has none.
const NO_PROVINCE: u8 = u8::MAX;

fn climate(value: f32) -> [u8; 2] {
    ((value * 10_000.0).round() as i16).to_le_bytes()
}

/// The province of block column `(x, z)`, by its place among `provinces`.
fn province(world: &WorldGenerator, provinces: &[ProvinceSettings], x: i32, z: i32) -> u8 {
    let own = world.province(x, z);
    own.and_then(|own| provinces.iter().position(|province| province.name == own))
        .and_then(|own| u8::try_from(own).ok())
        .unwrap_or(NO_PROVINCE)
}

// One extra sample on every edge keeps shading continuous between tiles.
fn tile(
    world: &WorldGenerator,
    provinces: &[ProvinceSettings],
    (x, z, step): (i32, i32, i32),
    out: &mut Vec<u8>,
) {
    for row in -1..=SIDE {
        for col in -1..=SIDE {
            let (x, z) = (x + col * step, z + row * step);
            let at = world.estimate(x, z);
            out.push(at.biome.0);
            out.push(u8::from(at.course));
            out.extend(at.surface.to_le_bytes());
            out.extend(climate(at.climate.temperature));
            out.extend(climate(at.climate.humidity));
            out.extend(climate(at.climate.erosion));
            out.push(province(world, provinces, x, z));
        }
    }
}

fn spot(
    world: &WorldGenerator,
    provinces: &[ProvinceSettings],
    (x, z): (i32, i32),
    out: &mut Vec<u8>,
) {
    let at = world.column(x, z);
    out.push(at.biome.0);
    out.push(u8::from(at.course));
    out.extend(at.height.to_le_bytes());
    out.extend(at.level.to_le_bytes());
    out.push(u8::from(world.breached(x, z)));
    out.push(province(world, provinces, x, z));
}

// The mouths of the 5 x 5 chunks around, the nearest first, 13 bytes each.
fn caves(world: &WorldGenerator, x: i32, z: i32, out: &mut Vec<u8>) -> Result<(), Box<dyn Error>> {
    let mut found = mouths::around(|a, b| world.breached(a, b), (x, z), 2);
    found.sort_by_key(|mouth| (mouth.at.0 - x).pow(2) + (mouth.at.1 - z).pow(2));
    for mouth in found {
        out.extend(mouth.at.0.to_le_bytes());
        out.extend(mouth.at.1.to_le_bytes());
        out.extend(u32::try_from(mouth.cells)?.to_le_bytes());
        out.push(u8::from(mouth.censored));
    }
    Ok(())
}

fn main() -> Result<(), Box<dyn Error>> {
    let (mut packs, mut other) = (Vec::new(), None);
    let mut words = std::env::args().skip(1);
    while let Some(word) = words.next() {
        if word == "--worldgen" {
            other = Some(words.next().ok_or("--worldgen needs a file")?);
        } else {
            packs.push(word);
        }
    }
    let Content {
        registry,
        fluids,
        settings: base,
        fragments,
    } = load_content(Path::new("content"), &packs)?;
    let settings = match other {
        Some(path) => merged_from(Path::new(&path), &fragments, &registry)?,
        None => merged(&base, &fragments, &registry)?,
    };
    let provinces = settings.geology.as_ref();
    let provinces = provinces
        .map(|geology| geology.provinces.as_slice())
        .unwrap_or_default();
    let biomes: Vec<&str> = settings.biomes.iter().map(|b| b.name.as_str()).collect();
    let ores = ores(&settings, &registry);
    let laid: Vec<&str> = ores.iter().map(|(name, _)| name.as_str()).collect();
    let creatures = load_creatures(Path::new("content"), &packs)?;
    let spawns: Vec<_> = creatures.spawns().collect();
    let living: Vec<String> = spawns.iter().map(|&spawn| told(spawn)).collect();
    let countries: Vec<&str> = provinces.iter().map(|p| p.name.as_str()).collect();
    let mut pipe = io::stdout().lock();
    writeln!(
        pipe,
        "{FORMAT}\t{GENERATOR_VERSION}\t{}\t{WORLD_MIN_Y}\t{WORLD_MAX_Y}\t{}\t{}\t{}\t{}",
        settings.sea_level,
        biomes.join(","),
        countries.join(","),
        laid.join(","),
        living.join(",")
    )?;
    pipe.flush()?;

    let made = |seed| WorldGenerator::with_fluids(seed, &settings, &registry, &fluids);
    let mut current = None;
    let mut out = Vec::new();
    for line in io::stdin().lock().lines() {
        let line = line?;
        let mut words = line.split_whitespace();
        let kind = words.next().ok_or("kind")?;
        let seed: u64 = words.next().ok_or("seed")?.parse()?;
        let asked: Vec<i32> = words.map(str::parse).collect::<Result<_, _>>()?;
        if asked.iter().any(|at| !(-LIMIT..=LIMIT).contains(at)) {
            return Err("outside atlas bounds".into());
        }
        if current.as_ref().map(|(key, _)| *key) != Some(seed) {
            current = Some((seed, made(seed)?));
        }
        let (_, world) = current.as_ref().ok_or("no world")?;
        out.clear();
        match (kind, asked.as_slice()) {
            ("tile", &[x, z, step @ 1..=1024]) => tile(world, provinces, (x, z, step), &mut out),
            ("spot", &[x, z]) => spot(world, provinces, (x, z), &mut out),
            ("mouths", &[x, z]) => caves(world, x, z, &mut out)?,
            ("cut", &[x, y, z, plane @ 0..=1]) => {
                let plane = if plane == 0 {
                    Plane::AlongX
                } else {
                    Plane::AlongZ
                };
                let at = (BlockPos::new(x, y, z), plane);
                cut(world, &registry, settings.sea_level, at, &mut out)?;
            }
            ("region", &[x, z]) => region(world, made(seed)?, &ores, (x, z), &mut out),
            ("sheds", &[]) => sheds(world, &mut out)?,
            ("finds", &[]) => out.extend(finds(world, &settings).into_bytes()),
            ("lives", &[which]) => {
                let which = usize::try_from(which)?;
                let spawn = *spawns.get(which).ok_or("no such creatures")?;
                lives(world, &settings, seed, spawn, &mut out)?;
            }
            _ => return Err(format!("no such request: {line}").into()),
        }
        pipe.write_all(&u32::try_from(out.len())?.to_le_bytes())?;
        pipe.write_all(&out)?;
        pipe.flush()?;
    }
    Ok(())
}
