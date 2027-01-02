//! Top-down PNG maps of the world generator, to tune `worldgen.ron` on pictures rather than
//! on walks (report "Voxel procedural generation design").
//!
//! ```text
//! cargo run --release -p game_worldgen --example worldmap -- --seed 42 --layer height
//! ```
//!
//! `land` reads the 2D noises alone (`Overview`). The other layers but `section`, `slice`, `view`
//! and `trees` read `WorldGenerator::column` only (no chunk is generated); `trees` also reads
//! `WorldGenerator::feature_tops`.
//! Floats here are free of the generator's determinism rules: the picture is not the world.
#![expect(
    clippy::disallowed_methods,
    reason = "a drawing and measuring tool: it reads the clock, and its floats reach no world"
)]

#[path = "worldmap/caves.rs"]
mod caves;
#[path = "worldmap/census.rs"]
mod census;
#[path = "worldmap/content.rs"]
mod content;
#[path = "worldmap/drawing.rs"]
mod drawing;
#[path = "worldmap/oblique.rs"]
mod oblique;

use std::collections::BTreeMap;
use std::error::Error;
use std::path::{Path, PathBuf};

use caves::walked;
use census::{census, climate_census, entrances};
use content::{Content, load_content, merged};
use drawing::{draw, image_of};
use game_content::{blocks::FluidRule, worldgen::WorldgenSettings};
use game_voxel::BlockRegistry;
use game_worldgen::{Overview, WorldGenerator};

#[path = "support/cells.rs"]
mod cells;
#[path = "support/journeys.rs"]
mod journeys;
#[path = "support/mouths.rs"]
mod mouths;
#[path = "support/provinces.rs"]
mod provinces;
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
                    highest) | biome | provinces (the countries of rock) | height (the fluid of the courses over it, darker where
                    it is deep) |
                    trees (the biomes, dark where a tree covers the column: use --scale 1) |
                    slice (horizontal cut at --y: blocks and fluids by map colour, cave air dark) |
                    section (vertical cut along x through the centre, y = 0 in the middle) |
                    view (the blocks themselves, features included, from above and from the
                    south, the sea clear: 2 pixels a block whatever --scale)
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
                    --center (each mouth once, its cell nearest its middle and the top there; R 0 to
                    256), then how many the edge cuts, how deep a body can walk from them, whether it
                    comes back, and the ores it sees on its way
  --report DIR      no image of a layer: draw and measure the whole world (seas, ponds, distance
                    to the sea, heights, biomes, cost) into DIR/report.md and one PNG a world,
                    for each of --seeds and, with --worldgen, the content's settings beside the
                    file's
  --seeds A,B       seeds of the report (default --seed alone)
  --content DIR     content folder: every pack in a folder named after it, the game
                    pack's worldgen.ron generating (default the repo's content/)
  --with ID         the land as this pack changes it too, by its world/worldgen/ files; once for
                    each pack (default the game pack's own land)";

#[derive(Clone, Copy, PartialEq, Debug)]
enum Layer {
    /// The land and the sea from the 2D noises alone.
    Land,
    /// The land with its watercourses and its hollows, drawn wide enough to be seen.
    Courses,
    Biome,
    /// The provinces of the rocks, the sea darker.
    Provinces,
    Height,
    /// One field of the settings, read alone.
    Field,
    /// The biomes, with the columns a feature covers drawn dark.
    Trees,
    /// A horizontal cut at a height (the caves' C0 preview).
    Slice,
    Section,
    /// The blocks seen from above and from the south, features included.
    View,
}

impl Layer {
    fn parse(name: &str) -> Option<Self> {
        Some(match name {
            "land" => Self::Land,
            "courses" => Self::Courses,
            "biome" => Self::Biome,
            "provinces" => Self::Provinces,
            "height" => Self::Height,
            "trees" => Self::Trees,
            "slice" => Self::Slice,
            "section" => Self::Section,
            "view" => Self::View,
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
    let mut with: Vec<String> = Vec::new();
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
            "--with" => with.push(value),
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
    } = load_content(&content, &with)?;
    let mut settings = merged(&base, &fragments, &registry)?;
    let mut compared = vec![("content".to_owned(), settings.clone())];
    if let Some(path) = worldgen {
        let src = std::fs::read_to_string(&path)
            .map_err(|e| format!("reading {}: {e}", path.display()))?;
        // The fragments on it too: only the game pack's file is replaced.
        settings = game_content::worldgen::load_worldgen(&src, &registry)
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
        // What a vein is in its own rock, and in each other.
        let rocks = settings.geology.iter().flat_map(|all| &all.rocks);
        let looks = rocks.flat_map(|rock| rock.veins.values());
        let veins = settings.veins.iter().map(|vein| &vein.block);
        let sought = veins.chain(looks).filter_map(|name| registry.id_of(name));
        let sought: Vec<_> = sought.collect();
        let found = mouths::around(|x, z| generator.breached(x, z), view.center, radius);
        let mut text = entrances(&generator, &found, radius);
        text += &walked(&generator, &registry, &sought, &found);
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
            let world = world_report::measure(label, &generator, settings, graph.octaves());
            image_of(&world.pixels, world.side).save(dir.join(format!("{name}-{seed}.png")))?;
            worlds.push(world);
        }
    }
    let path = dir.join("report.md");
    std::fs::write(&path, world_report::table(&worlds))?;
    eprintln!("wrote {}", path.display());
    Ok(())
}

#[cfg(test)]
#[path = "../tests/support/fnv.rs"]
mod fnv;

#[cfg(test)]
mod tests {
    use super::content::read_block_files;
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
        } = load_content(content, &[]).unwrap();
        // The land of the game alone, whatever packs are beside it.
        assert_eq!(merged(&settings, &fragments, &registry).unwrap(), settings);
        let gone = load_content(content, &["nowhere".to_owned()]);
        assert!(
            gone.err()
                .unwrap()
                .to_string()
                .contains("no pack `nowhere`")
        );
        // The add-on packs' blocks are there beside: the others are the shipped game's, in its order.
        let shipped = game_content::test_support::shipped_registry();
        let of_the_game = |(_, name, flags, color): (_, &str, _, _)| {
            let own = ["mossholm:", "mossholm_survival:"];
            (own.iter().any(|pack| name.starts_with(pack))).then(|| (name.to_owned(), flags, color))
        };
        assert_eq!(
            registry.iter().filter_map(of_the_game).collect::<Vec<_>>(),
            shipped.iter().filter_map(of_the_game).collect::<Vec<_>>()
        );
        assert!(registry.iter().count() > shipped.iter().count());
        assert!(registry.id_of(&settings.default_block).is_some());
    }

    /// Every layer of a 64×64 map for a fixed seed: the same pixels twice (fresh generators,
    /// so no cache is shared), and not a single flat colour.
    #[test]
    fn small_maps_are_deterministic() {
        let registry = game_content::test_support::shipped_registry();
        let fluids = game_content::test_support::shipped_fluids();
        let settings = game_content::worldgen::load_worldgen(
            include_str!("../../../content/mossholm_survival/world/worldgen.ron"),
            &registry,
        )
        .unwrap();
        for name in [
            "biome",
            "provinces",
            "height",
            "mossholm_survival:detail",
            "mossholm_survival:base_height",
            "trees",
            "slice",
            "section",
            "view",
        ] {
            let view = View {
                layer: Layer::parse(name).unwrap(),
                y: 0,
                center: (-100, 50),
                size: 64,
                // A biome is wider than 256 blocks, and a province.
                scale: if matches!(name, "biome" | "provinces") {
                    64
                } else {
                    4
                },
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
        let mut settings = game_content::worldgen::load_worldgen(
            include_str!("../../../content/mossholm_survival/world/worldgen.ron"),
            &registry,
        )
        .unwrap();
        // Without the lodes laid in the rock, the deep is one block.
        settings.veins.clear();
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
        let settings = game_content::worldgen::load_worldgen(
            include_str!("../../../content/mossholm_survival/world/worldgen.ron"),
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
