//! Top-down PNG maps of the world generator, to tune `worldgen.ron` on pictures rather than
//! on walks (report "Voxel procedural generation design", step T1).
//!
//! ```text
//! cargo run --release -p game_worldgen --example worldmap -- --seed 42 --layer height
//! ```
//!
//! `land` reads the 2D noises alone (`Overview`). The other layers but `section`, `slice` and
//! `trees` read `WorldGenerator::column` only (no chunk is generated); `trees` also reads
//! `WorldGenerator::feature_tops`.
//! Floats here are free of the generator's determinism rules: the picture is not the world.
#![expect(
    clippy::disallowed_methods,
    reason = "a drawing and measuring tool: it reads the clock, and its floats reach no world"
)]

use std::collections::BTreeMap;
use std::error::Error;
use std::path::{Path, PathBuf};

use game_content::{FluidRule, WorldgenSettings};
use game_voxel::{
    BlockId, BlockPos, BlockRegistry, CHUNK_VOLUME, ChunkPos, ChunkStorage, LocalPos,
};
use game_worldgen::{Column, FieldSampler, Generated, Overview, WorldGenerator, shade};
use image::{Rgb, RgbImage};

#[path = "support/world_report.rs"]
mod world_report;

const USAGE: &str = "\
worldmap: top-down PNG map of a region of the world generator.

  --seed N          world seed (default 42)
  --center X,Z      block column at the centre of the image (default 0,0)
  --size N          image side, in pixels (default 512)
  --scale N         blocks per pixel (default 4)
  --layer L         land (the height layer from the 2D noises alone: a map of the whole world in
                    a moment, --size 1024 --scale 64) |
                    courses (the land with its watercourses and hollows, each drawn a pixel wide
                    or more) |
                    a field of the settings, by name (ns:field: blue at its lowest, red at its
                    highest) | biome | height (the fluid of the courses over it, darker where
                    it is deep) |
                    trees (the biomes, dark where a tree covers the column: use --scale 1) |
                    slice (horizontal cut at --y: blocks and fluids by map colour, cave air dark) |
                    section (vertical cut along x through the centre, y = 0 in the middle)
                    (default biome)
  --y N             height of the slice layer (default 0)
  --out PATH        PNG to write (default worldmap-<layer>.png)
  --worldgen FILE   generate with these settings instead of the game pack's worldgen.ron
                    (checked against the content's blocks)
  --census R        no image: count uniform chunks and compressed sizes per chunk layer over
                    the (2R + 1)² chunk columns around --center (the caves' C0 baseline)
  --layers LO,HI    chunk layers the census counts (default -8,4)
  --climate N       no image: survey N x N block columns, --scale blocks apart, around
                    --center, from their 2D noises only (forests step F1a): quantiles of each
                    climate value over land and over all, each biome's share of the land,
                    and how often two biomes touch (N 1 to 4096)
  --entrances R     no image: list the cave entrances of the (2R + 1)² chunk columns around
                    --center (each mouth's middle and its top; R 0 to 256)
  --report DIR      no image of a layer: draw and measure the whole world (seas, ponds, distance
                    to the sea, heights, biomes, cost) into DIR/report.md and one PNG a world,
                    for each of --seeds and, with --worldgen, the content's settings beside the
                    file's
  --seeds A,B       seeds of the report (default --seed alone)
  --content DIR     content folder: every pack in a folder named after it, the game
                    pack's worldgen.ron generating (default the repo's content/)";

#[derive(Clone, Copy, PartialEq, Debug)]
enum Layer {
    /// The land and the sea from the 2D noises alone.
    Land,
    /// The land with its watercourses and its hollows, drawn wide enough to be seen.
    Courses,
    Biome,
    Height,
    /// One field of the settings, read alone.
    Field,
    /// The biomes, with the columns a feature covers (step W5) drawn dark.
    Trees,
    /// A horizontal cut at a height (the caves' C0 preview).
    Slice,
    Section,
}

impl Layer {
    fn parse(name: &str) -> Option<Self> {
        Some(match name {
            "land" => Self::Land,
            "courses" => Self::Courses,
            "biome" => Self::Biome,
            "height" => Self::Height,
            "trees" => Self::Trees,
            "slice" => Self::Slice,
            "section" => Self::Section,
            name if name.contains(':') => Self::Field,
            _ => return None,
        })
    }
}

/// What to draw: `size × size` pixels of `scale × scale` blocks around `center`.
#[derive(Clone, Copy, Debug)]
struct View {
    layer: Layer,
    /// The slice layer's height.
    y: i32,
    center: (i32, i32),
    size: u32,
    scale: u32,
}

impl View {
    /// World coordinate of pixel `p` along an axis centred on `c`.
    fn world(&self, c: i32, p: u32) -> i32 {
        let half = i64::from(self.size / 2);
        let offset = (i64::from(p) - half) * i64::from(self.scale);
        // Clamped: a huge view saturates at the i32 range instead of wrapping.
        (i64::from(c) + offset).clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32
    }
}

fn main() -> Result<(), Box<dyn Error>> {
    let mut seed = 42;
    let mut view = View {
        layer: Layer::Biome,
        y: 0,
        center: (0, 0),
        size: 512,
        scale: 4,
    };
    let mut layer_name = "biome".to_owned();
    let mut out = None;
    let mut worldgen = None;
    let mut report = None;
    let mut seeds: Vec<u64> = Vec::new();
    let mut census_radius = None;
    let mut entrances_radius = None;
    let mut climate_side = None;
    let mut layers = (-8, 4);
    let mut content = PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/../../content"));

    let mut args = std::env::args().skip(1);
    while let Some(flag) = args.next() {
        if flag == "--help" || flag == "-h" {
            eprintln!("{USAGE}");
            return Ok(());
        }
        let value = args
            .next()
            .ok_or(format!("{flag} needs a value\n\n{USAGE}"))?;
        match flag.as_str() {
            "--seed" => seed = value.parse()?,
            "--center" => {
                let (x, z) = value.split_once(',').ok_or("--center takes X,Z")?;
                view.center = (x.trim().parse()?, z.trim().parse()?);
            }
            "--size" => view.size = value.parse()?,
            "--scale" => view.scale = value.parse()?,
            "--layer" => {
                view.layer = Layer::parse(&value).ok_or(format!("unknown layer {value}"))?;
                layer_name = value;
            }
            "--out" => out = Some(PathBuf::from(value)),
            "--y" => view.y = value.parse()?,
            "--worldgen" => worldgen = Some(PathBuf::from(value)),
            "--report" => report = Some(PathBuf::from(value)),
            "--seeds" => {
                seeds = value
                    .split(',')
                    .map(|seed| seed.trim().parse())
                    .collect::<Result<_, _>>()?;
            }
            "--census" => census_radius = Some(value.parse::<i32>()?),
            "--entrances" => entrances_radius = Some(value.parse::<i32>()?),
            "--climate" => climate_side = Some(value.parse::<i32>()?),
            "--layers" => {
                let (lo, hi) = value.split_once(',').ok_or("--layers takes LO,HI")?;
                layers = (lo.trim().parse()?, hi.trim().parse()?);
            }
            "--content" => content = PathBuf::from(value),
            _ => return Err(format!("unknown option {flag}\n\n{USAGE}").into()),
        }
    }
    if !(1..=8192).contains(&view.size) || !(1..=65536).contains(&view.scale) {
        return Err("--size must be 1 to 8192 and --scale 1 to 65536".into());
    }

    let Content {
        registry,
        fluids,
        settings: base,
        fragments,
    } = load_content(&content)?;
    let mut settings = merged(&base, &fragments, &registry)?;
    let mut compared = vec![("content".to_owned(), settings.clone())];
    if let Some(path) = worldgen {
        let src = std::fs::read_to_string(&path)
            .map_err(|e| format!("reading {}: {e}", path.display()))?;
        // The other packs' fragments on it too: only the game pack's file is replaced.
        settings = game_content::load_worldgen(&src, &registry)
            .and_then(|other| merged(&other, &fragments, &registry))
            .map_err(|e| format!("{}: {e}", path.display()))?;
        let name = path.file_stem().unwrap_or_default().to_string_lossy();
        compared.push((name.into_owned(), settings.clone()));
    }
    if let Some(dir) = report {
        if seeds.is_empty() {
            seeds.push(seed);
        }
        return write_report(&dir, &compared, &seeds, &registry, &fluids);
    }
    let generator = WorldGenerator::with_fluids(seed, &settings, &registry, &fluids)?;
    if let Some(radius) = entrances_radius {
        if !(0..=256).contains(&radius) {
            return Err("--entrances takes 0 to 256".into());
        }
        let text = entrances(&generator, view.center, radius);
        std::io::Write::write_all(&mut std::io::stdout(), text.as_bytes())?;
        return Ok(());
    }
    if let Some(side) = climate_side {
        if !(1..=4096).contains(&side) {
            return Err("--climate takes 1 to 4096".into());
        }
        let text = climate_census(
            &generator,
            settings.sea_level,
            view.center,
            side,
            view.scale,
        );
        std::io::Write::write_all(&mut std::io::stdout(), text.as_bytes())?;
        return Ok(());
    }
    if let Some(radius) = census_radius {
        if !(0..=64).contains(&radius) || layers.0 > layers.1 {
            return Err("--census takes 0 to 64, --layers LO <= HI".into());
        }
        let text = census(&generator, view.center, radius, layers)?;
        std::io::Write::write_all(&mut std::io::stdout(), text.as_bytes())?;
        return Ok(());
    }

    let started = std::time::Instant::now();
    if matches!(view.layer, Layer::Land | Layer::Courses) && view.size > Overview::MAX_SIDE {
        return Err(format!(
            "--layer {layer_name} takes --size up to {}",
            Overview::MAX_SIDE
        )
        .into());
    }
    let image = draw(seed, &generator, &registry, &settings, &layer_name, view)?;
    let out = out
        .unwrap_or_else(|| PathBuf::from(format!("worldmap-{}.png", layer_name.replace(':', "-"))));
    if let Some(dir) = out.parent().filter(|d| !d.as_os_str().is_empty()) {
        std::fs::create_dir_all(dir)?;
    }
    image.save(&out)?;
    eprintln!(
        "wrote {} ({layer_name}, seed {seed}, {} px at {} blocks/px around {:?}, {} ms)",
        out.display(),
        view.size,
        view.scale,
        view.center,
        started.elapsed().as_millis()
    );
    Ok(())
}

/// `--report`: every settings of `compared` on every seed, measured into `dir`.
fn write_report(
    dir: &Path,
    compared: &[(String, WorldgenSettings)],
    seeds: &[u64],
    registry: &BlockRegistry,
    fluids: &BTreeMap<String, FluidRule>,
) -> Result<(), Box<dyn Error>> {
    std::fs::create_dir_all(dir)?;
    let mut worlds = Vec::new();
    for (name, settings) in compared {
        let graph = settings
            .field_graph()
            .map_err(|e| format!("the fields do not hold: {e:?}"))?;
        for &seed in seeds {
            let generator = WorldGenerator::with_fluids(seed, settings, registry, fluids)?;
            let label = format!("{name}, seed {seed}");
            let world =
                world_report::measure(label, &generator, settings.sea_level, graph.octaves());
            image_of(&world.pixels, world.side).save(dir.join(format!("{name}-{seed}.png")))?;
            worlds.push(world);
        }
    }
    let path = dir.join("report.md");
    std::fs::write(&path, world_report::table(&worlds))?;
    eprintln!("wrote {}", path.display());
    Ok(())
}

/// The layer `name` of `view`, a field of the settings included.
fn draw(
    seed: u64,
    generator: &WorldGenerator,
    registry: &BlockRegistry,
    settings: &WorldgenSettings,
    name: &str,
    view: View,
) -> Result<RgbImage, Box<dyn Error>> {
    if view.layer != Layer::Field {
        return Ok(render(generator, registry, settings, view));
    }
    let field = FieldSampler::new(seed, settings, name)
        .map_err(|e| format!("the fields do not hold: {e:?}"))?
        .ok_or_else(|| {
            let names: Vec<&str> = settings.fields.keys().map(String::as_str).collect();
            format!("no field `{name}`; there are: {}", names.join(", "))
        })?;
    Ok(field_map(&field, view))
}

fn render(
    generator: &WorldGenerator,
    registry: &BlockRegistry,
    settings: &WorldgenSettings,
    view: View,
) -> RgbImage {
    let sea_level = settings.sea_level;
    match view.layer {
        Layer::Section => section(generator, registry, sea_level, view),
        Layer::Slice => slice(generator, registry, sea_level, view),
        Layer::Land | Layer::Courses => {
            let overview = Overview {
                center: view.center,
                side: view.size,
                scale: view.scale,
            };
            let mut pixels = overview.draw(generator);
            if view.layer == Layer::Courses
                && let Some(courses) = generator.courses()
            {
                world_report::draw_courses(&mut pixels, &overview, &courses);
            }
            image_of(&pixels, view.size)
        }
        _ => top_down(
            generator,
            &biome_colors(settings, registry),
            sea_level,
            view,
        ),
    }
}

/// `pixels`, row by row, as an image `side` wide.
fn image_of(pixels: &[[u8; 3]], side: u32) -> RgbImage {
    RgbImage::from_fn(side, side, |x, y| {
        let i = y as usize * side as usize + x as usize;
        Rgb(pixels.get(i).copied().unwrap_or(MISSING))
    })
}

fn top_down(
    generator: &WorldGenerator,
    biome_colors: &[[u8; 3]],
    sea_level: i32,
    view: View,
) -> RgbImage {
    let n = view.size as usize;
    let (cx, cz) = view.center;
    let columns: Vec<Column> = (0..view.size)
        .flat_map(|py| (0..view.size).map(move |px| (px, py)))
        .map(|(px, py)| generator.column(view.world(cx, px), view.world(cz, py)))
        .collect();
    if view.layer == Layer::Height {
        // A course is seen from above: its fluid, darker where it is deep.
        let top = |c: &Column| if c.course { c.level } else { c.height };
        let heights: Vec<i32> = columns.iter().map(|c| top(c) - sea_level).collect();
        let mut pixels = shade(&heights, n, view.scale);
        for (pixel, column) in pixels.iter_mut().zip(&columns).filter(|(_, c)| c.course) {
            let depth = (column.level - column.height).clamp(0, 12) as f32 / 12.0;
            *pixel = mix(WATER, [8, 24, 80], depth);
        }
        return image_of(&pixels, view.size);
    }
    let at = |px: usize, py: usize| &columns[py * n + px];
    // Whether a feature covers each pixel's column: its highest generated block is above its
    // terrain top. Read per chunk column, only for the trees layer.
    let covered: Vec<bool> = if view.layer == Layer::Trees {
        let mut tops: BTreeMap<(i32, i32), Vec<i32>> = BTreeMap::new();
        (0..view.size)
            .flat_map(|py| (0..view.size).map(move |px| (px, py)))
            .zip(&columns)
            .map(|((px, py), column)| {
                let (x, z) = (view.world(cx, px), view.world(cz, py));
                let (chunk, local) = BlockPos::new(x, 0, z).split();
                let top = tops
                    .entry((chunk.x, chunk.z))
                    .or_insert_with(|| generator.feature_tops(chunk.x, chunk.z))
                    .get(local.index())
                    .copied()
                    .unwrap_or(column.height);
                top > column.height
            })
            .collect()
    } else {
        Vec::new()
    };
    RgbImage::from_fn(view.size, view.size, |px, py| {
        let (px, py) = (px as usize, py as usize);
        let column = at(px, py);
        let underwater = column.course || column.height <= sea_level;
        let color = match view.layer {
            Layer::Biome => {
                let color = biome_colors
                    .get(usize::from(column.biome.0))
                    .copied()
                    .unwrap_or(MISSING);
                if underwater {
                    mix(color, WATER, 0.5)
                } else {
                    color
                }
            }
            Layer::Trees => {
                let color = biome_colors
                    .get(usize::from(column.biome.0))
                    .copied()
                    .unwrap_or(MISSING);
                if covered.get(py * n + px).copied().unwrap_or(false) {
                    TREE
                } else if underwater {
                    mix(color, WATER, 0.5)
                } else {
                    color
                }
            }
            // Drawn above, by `Overview`, `field_map`, `section` and `slice`, never here.
            Layer::Land
            | Layer::Courses
            | Layer::Field
            | Layer::Height
            | Layer::Section
            | Layer::Slice => MISSING,
        };
        Rgb(color)
    })
}

/// A field alone, from its lowest possible value to its highest.
fn field_map(field: &FieldSampler, view: View) -> RgbImage {
    let (low, high) = field.bounds();
    let half = ((high - low) / 2.0).max(f32::MIN_POSITIVE);
    RgbImage::from_fn(view.size, view.size, |px, py| {
        let value = field.at(view.world(view.center.0, px), view.world(view.center.1, py));
        Rgb(diverging((value - low) / half - 1.0))
    })
}

/// Vertical cut: x across, y up, through the view's centre column `z`.
fn section(
    generator: &WorldGenerator,
    registry: &BlockRegistry,
    sea_level: i32,
    view: View,
) -> RgbImage {
    let (cx, cz) = view.center;
    let mut chunks: BTreeMap<ChunkPos, Generated> = BTreeMap::new();
    RgbImage::from_fn(view.size, view.size, |px, py| {
        // Pixel rows go down, y goes up: row size/2 is y = 0.
        let y = -view.world(0, py);
        let pos = BlockPos::new(view.world(cx, px), y, cz);
        let (chunk, local) = pos.split();
        let generated = chunks
            .entry(chunk)
            .or_insert_with(|| generator.generate(chunk));
        let block = generated.blocks.get(local);
        let fluid = generated.fluids.as_ref().map(|fluids| fluids.get(local));
        let color = if !pos.is_in_world() {
            OUTSIDE
        } else if let Some(fluid) = fluid.filter(|&fluid| fluid != BlockId::AIR) {
            registry.color(fluid).unwrap_or(MISSING)
        } else if block == BlockId::AIR {
            if y < generator.column(pos.x, pos.z).height {
                CAVE
            } else if y <= sea_level {
                WATER
            } else {
                SKY
            }
        } else {
            registry.color(block).unwrap_or(MISSING)
        };
        Rgb(color)
    })
}

/// A horizontal cut at `view.y`: each column's block there by its map colour; air below the
/// column's top (a cave) dark, above it sky or sea.
fn slice(
    generator: &WorldGenerator,
    registry: &BlockRegistry,
    sea_level: i32,
    view: View,
) -> RgbImage {
    let (cx, cz) = view.center;
    let mut chunks: BTreeMap<ChunkPos, Generated> = BTreeMap::new();
    RgbImage::from_fn(view.size, view.size, |px, py| {
        let (x, z) = (view.world(cx, px), view.world(cz, py));
        let pos = BlockPos::new(x, view.y, z);
        let (chunk, local) = pos.split();
        let generated = chunks
            .entry(chunk)
            .or_insert_with(|| generator.generate(chunk));
        let block = generated.blocks.get(local);
        let fluid = generated.fluids.as_ref().map(|fluids| fluids.get(local));
        let color = if !pos.is_in_world() {
            OUTSIDE
        } else if let Some(fluid) = fluid.filter(|&fluid| fluid != BlockId::AIR) {
            registry.color(fluid).unwrap_or(MISSING)
        } else if block == BlockId::AIR {
            if view.y < generator.column(x, z).height {
                CAVE
            } else if view.y <= sea_level {
                WATER
            } else {
                SKY
            }
        } else {
            registry.color(block).unwrap_or(MISSING)
        };
        Rgb(color)
    })
}

/// Per chunk layer over the chunk columns within `radius` of `center` (in chunks): how many
/// chunks are uniform, and the compressed sizes of the others (the bytes a chunk costs on the
/// wire and on disk). The caves' C0 baseline (`docs/specs/caves.md`).
/// The cave entrances around block `center`: per chunk column holding breached columns, the
/// middle of its mouth (their mean, rounded) and the terrain top there, then a count.
fn entrances(generator: &WorldGenerator, center: (i32, i32), radius: i32) -> String {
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

fn census(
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
fn climate_census(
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

const WATER: [u8; 3] = [52, 110, 190];
/// Air below its column's top: a cave (the slice layer).
const CAVE: [u8; 3] = [24, 20, 30];
/// A column a tree covers (the trees layer).
const TREE: [u8; 3] = [24, 72, 28];
const SKY: [u8; 3] = [200, 225, 250];
/// Above or below the world's height.
const OUTSIDE: [u8; 3] = [40, 40, 40];
/// A block without a colour.
const MISSING: [u8; 3] = [255, 0, 255];

/// The biome layer's colour of each biome, indexed like the settings' table (`Biome(i)` is
/// entry `i`): the map colour of its top block, so the map follows the content (a mod's
/// biome included) instead of a list of names. Biomes with the same top block look alike.
/// One colour per biome, distinct whatever their surface blocks (many biomes share a top
/// block: coloured by it, every grassy biome looked alike and a patchwork of them could not be
/// seen), printed as a legend on stderr.
fn biome_colors(settings: &WorldgenSettings, _registry: &BlockRegistry) -> Vec<[u8; 3]> {
    const PALETTE: [[u8; 3]; 16] = [
        [120, 200, 80],
        [230, 210, 140],
        [150, 150, 150],
        [40, 120, 40],
        [200, 230, 120],
        [20, 70, 30],
        [110, 80, 40],
        [240, 240, 250],
        [200, 170, 70],
        [0, 160, 110],
        [240, 140, 190],
        [90, 60, 140],
        [200, 90, 40],
        [60, 140, 200],
        [170, 40, 60],
        [130, 200, 200],
    ];
    settings
        .biomes
        .iter()
        .enumerate()
        .map(|(i, biome)| {
            let color = PALETTE[i % PALETTE.len()];
            eprintln!("biome {}: rgb{color:?}", biome.name);
            color
        })
        .collect()
}

/// Blue (-1), white (0), red (+1).
fn diverging(v: f32) -> [u8; 3] {
    const STOPS: [(f32, [u8; 3]); 3] = [
        (-1.0, [59, 76, 192]),
        (0.0, [221, 221, 221]),
        (1.0, [180, 4, 38]),
    ];
    ramp(&STOPS, v)
}

fn ramp(stops: &[(f32, [u8; 3])], v: f32) -> [u8; 3] {
    let Some(&(_, first)) = stops.first() else {
        return [0; 3];
    };
    let mut color = first;
    for w in stops.windows(2) {
        let ((x0, c0), (x1, c1)) = (w[0], w[1]);
        if v >= x1 {
            color = c1;
        } else if v > x0 {
            color = mix(c0, c1, (v - x0) / (x1 - x0));
        }
    }
    color
}

fn mix(a: [u8; 3], b: [u8; 3], t: f32) -> [u8; 3] {
    let t = t.clamp(0.0, 1.0);
    [0, 1, 2].map(|i| (f32::from(a[i]) + (f32::from(b[i]) - f32::from(a[i])) * t).round() as u8)
}

/// Every pack of `content` (ADR 0039: the engine pack and the packs on it, each in the folder
/// named after it), loaded together as the server loads them, and the game pack's
/// `worldgen.ron` checked against their registry; then the packs' `worldgen/` fragments, in load
/// order.
fn load_content(content: &Path) -> Result<Content, Box<dyn Error>> {
    let read = |path: &Path| {
        std::fs::read_to_string(path).map_err(|e| format!("reading {}: {e}", path.display()))
    };
    let ids = game_content::pack_folders(folder_entries(content)?).map_err(|errors| {
        let list: String = errors.iter().map(|e| format!("\n  - {e}")).collect();
        format!("{}:{list}", content.display())
    })?;
    let mut files = Vec::with_capacity(ids.len());
    for id in &ids {
        let dir = content.join(id);
        let optional = |folder: &str| {
            let path = dir.join(folder);
            if path.is_dir() {
                read_block_files(&path)
            } else {
                Ok(Vec::new())
            }
        };
        files.push((
            dir.display().to_string(),
            read(&dir.join("pack.ron"))?,
            optional("blocks")?,
            optional("block_tags")?,
        ));
    }
    let sources: Vec<game_content::PackSource<'_, String>> = files
        .iter()
        .map(
            |(dir, manifest, block_files, tag_files)| game_content::PackSource {
                dir,
                manifest,
                block_files,
                tag_files,
            },
        )
        .collect();
    let loaded = game_content::load_packs(&sources)?;
    let game = loaded.game_pack()?;
    let settings = game_content::load_worldgen(
        &read(&content.join(&game.id).join("worldgen.ron"))?,
        &loaded.registry,
    )?;
    let mut fragments = Vec::new();
    for manifest in &loaded.manifests {
        let folder = content.join(&manifest.id).join("worldgen");
        if folder.is_dir() {
            for (name, text) in read_block_files(&folder)? {
                fragments.push(Fragment {
                    pack: manifest.id.clone(),
                    file: game_content::fragment_file(&manifest.id, &name)?,
                    text,
                });
            }
        }
    }
    Ok(Content {
        registry: loaded.registry,
        fluids: loaded.fluids,
        settings,
        fragments,
    })
}

/// What [`load_content`] reads.
struct Content {
    registry: BlockRegistry,
    /// By block type name.
    fluids: BTreeMap<String, FluidRule>,
    /// The game pack's own file.
    settings: WorldgenSettings,
    fragments: Vec<Fragment>,
}

/// One `worldgen/` file of a pack.
struct Fragment {
    pack: String,
    file: String,
    text: String,
}

/// `base` with the packs' fragments, as a new world is made with.
fn merged(
    base: &WorldgenSettings,
    fragments: &[Fragment],
    registry: &BlockRegistry,
) -> Result<WorldgenSettings, game_content::LoadError> {
    let sources: Vec<game_content::FragmentSource<'_>> = fragments
        .iter()
        .map(|f| game_content::FragmentSource {
            pack: &f.pack,
            file: &f.file,
            text: &f.text,
        })
        .collect();
    game_content::merge_worldgen(base, &sources, registry)
}

/// The `(file name, is a folder)` pairs of `dir`, unsorted and unfiltered (the rule is
/// [`game_content::folder_listing`]'s, or [`game_content::pack_folders`]'s).
fn folder_entries(dir: &Path) -> Result<Vec<(String, bool)>, String> {
    let listing = |e: std::io::Error| format!("listing {}: {e}", dir.display());
    let mut entries = Vec::new();
    for entry in std::fs::read_dir(dir).map_err(listing)? {
        let entry = entry.map_err(listing)?;
        let name = entry.file_name().to_string_lossy().into_owned();
        entries.push((name, entry.path().is_dir()));
    }
    Ok(entries)
}

/// The `(file name, contents)` pairs of a pack's `blocks/` folder, for
/// [`game_content::load_packs`], which validates the names: the entries
/// [`game_content::folder_listing`] keeps (no dotfiles, a subfolder as `name/` with empty
/// contents, sorted), each file read.
fn read_block_files(dir: &Path) -> Result<Vec<(String, String)>, String> {
    game_content::folder_listing(folder_entries(dir)?)
        .into_iter()
        .map(|(name, is_dir)| -> Result<(String, String), String> {
            if is_dir {
                return Ok((name, String::new()));
            }
            let path = dir.join(&name);
            let contents = std::fs::read_to_string(&path)
                .map_err(|e| format!("reading {}: {e}", path.display()))?;
            Ok((name, contents))
        })
        .collect()
}

#[cfg(test)]
#[path = "../tests/support/fnv.rs"]
mod fnv;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn block_listing_is_sorted_skips_dotfiles_and_reports_subfolders() {
        let dir = std::env::temp_dir().join(format!("worldmap_blocks_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("wood")).unwrap();
        for (name, contents) in [
            ("stone.ron", "s"),
            (".stone.ron.swp", "x"),
            ("air.ron", "a"),
        ] {
            std::fs::write(dir.join(name), contents).unwrap();
        }
        let files = read_block_files(&dir);
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(
            files.unwrap(),
            [
                ("air.ron".to_owned(), "a".to_owned()),
                ("stone.ron".to_owned(), "s".to_owned()),
                ("wood/".to_owned(), String::new()),
            ]
        );
    }

    /// The default `--content`, the repository's content folder, loads every pack together
    /// (ADR 0039) with the registry the server plays with and the game pack's settings.
    #[test]
    fn the_repository_content_folder_loads_every_pack() {
        let content = Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../content"));
        let Content {
            registry,
            settings,
            fragments,
            ..
        } = load_content(content).unwrap();
        assert!(merged(&settings, &fragments, &registry).is_ok());
        assert_eq!(registry, game_content::test_support::shipped_registry());
        assert!(registry.id_of(&settings.default_block).is_some());
    }

    /// Every layer of a 64×64 map for a fixed seed: the same pixels twice (fresh generators,
    /// so no cache is shared), and not a single flat colour.
    #[test]
    fn small_maps_are_deterministic() {
        let registry = game_content::test_support::shipped_registry();
        let fluids = game_content::test_support::shipped_fluids();
        let settings = game_content::load_worldgen(
            include_str!("../../../content/mossholm_survival/worldgen.ron"),
            &registry,
        )
        .unwrap();
        for name in [
            "biome",
            "height",
            "mossholm_survival:detail",
            "mossholm_survival:base_height",
            "trees",
            "slice",
            "section",
        ] {
            let view = View {
                layer: Layer::parse(name).unwrap(),
                y: 0,
                center: (-100, 50),
                size: 64,
                // A biome is wider than 256 blocks.
                scale: if name == "biome" { 64 } else { 4 },
            };
            let hashes: Vec<u64> = (0..2)
                .map(|_| {
                    let generator =
                        WorldGenerator::with_fluids(42, &settings, &registry, &fluids).unwrap();
                    let image = draw(42, &generator, &registry, &settings, name, view).unwrap();
                    assert_eq!(image.dimensions(), (64, 64));
                    let first = image.get_pixel(0, 0);
                    assert!(image.pixels().any(|p| p != first), "{name}: flat image");
                    fnv::fnv1a_64(image.as_raw())
                })
                .collect();
            assert_eq!(hashes[0], hashes[1], "{name}");
        }
    }
}

#[cfg(test)]
mod census_tests {
    use super::*;

    /// The census counts every chunk of its area and layer range, uniform or not, the same on
    /// two fresh generators.
    #[test]
    fn the_census_counts_every_chunk_of_its_area() {
        let registry = game_content::test_support::shipped_registry();
        let fluids = game_content::test_support::shipped_fluids();
        let settings = game_content::load_worldgen(
            include_str!("../../../content/mossholm_survival/worldgen.ron"),
            &registry,
        )
        .unwrap();
        let run = || {
            let generator = WorldGenerator::with_fluids(42, &settings, &registry, &fluids).unwrap();
            census(&generator, (0, 0), 1, (-11, -9)).unwrap()
        };
        let text = run();
        // 3 layers of 3 × 3 chunk columns.
        assert!(text.contains("total 27 chunks"), "{text}");
        // Deep stone at layer -11, under the caves: every chunk uniform.
        assert!(
            text.lines()
                .any(|l| l.trim_start().starts_with("-11") && l.contains("100.0%")),
            "{text}"
        );
        let numbers = |t: &str| {
            t.lines()
                .map(|l| l.split_whitespace().take(3).collect::<Vec<_>>().join(" "))
                .collect::<Vec<_>>()
        };
        assert_eq!(numbers(&text), numbers(&run()));
    }

    /// The climate census reads every sample, its land shares sum to the whole land, and it
    /// is the same on two fresh generators (no cache, no order).
    #[test]
    fn the_climate_census_shares_cover_the_land() {
        let registry = game_content::test_support::shipped_registry();
        let fluids = game_content::test_support::shipped_fluids();
        let settings = game_content::load_worldgen(
            include_str!("../../../content/mossholm_survival/worldgen.ron"),
            &registry,
        )
        .unwrap();
        let run = || {
            let generator = WorldGenerator::with_fluids(42, &settings, &registry, &fluids).unwrap();
            climate_census(&generator, settings.sea_level, (0, 0), 64, 64)
        };
        let text = run();
        assert_eq!(text, run());
        assert!(text.contains("64 x 64 columns 64 blocks apart"), "{text}");
        let share = |line: &str| -> Option<f64> {
            line.trim_end()
                .strip_suffix('%')?
                .split_whitespace()
                .last()?
                .parse()
                .ok()
        };
        let section: Vec<&str> = text
            .split("share of land\n")
            .nth(1)
            .unwrap()
            .split("\n\n")
            .next()
            .unwrap()
            .lines()
            .collect();
        assert!(!section.is_empty(), "{text}");
        let total: f64 = section.iter().filter_map(|l| share(l)).sum();
        assert!((total - 100.0).abs() < 0.5, "{total}: {text}");
        for quantile_row in ["temperature      land", "humidity         all"] {
            assert!(text.contains(quantile_row), "{text}");
        }
    }
}
