//! The layers as pictures: maps from above, a field alone, a section and a slice, with their
//! colours.

use std::collections::BTreeMap;
use std::error::Error;

use game_content::worldgen::WorldgenSettings;
use game_voxel::{BlockId, BlockPos, BlockRegistry, ChunkPos};
use game_worldgen::{Column, FieldSampler, Generated, Overview, WorldGenerator, shade};
use image::{Rgb, RgbImage};

use super::oblique::oblique;
use super::{Layer, View, world_report};

/// The layer `name` of `view`, a field of the settings included.
pub(super) fn draw(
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
        Layer::View => oblique(generator, registry, sea_level, view),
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
        Layer::Provinces => provinces(generator, settings, view),
        _ => top_down(
            generator,
            &biome_colors(settings, registry),
            sea_level,
            view,
        ),
    }
}

/// `pixels`, row by row, as an image `side` wide.
pub(super) fn image_of(pixels: &[[u8; 3]], side: u32) -> RgbImage {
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
            // Drawn above, by `Overview`, `provinces`, `field_map`, `section`, `slice` and `oblique`, never
            // here.
            Layer::Land
            | Layer::Provinces
            | Layer::Courses
            | Layer::Field
            | Layer::Height
            | Layer::Section
            | Layer::View
            | Layer::Slice => MISSING,
        };
        Rgb(color)
    })
}

/// The provinces of the rocks, each of its colour (printed as a legend on stderr), darker under the sea.
fn provinces(generator: &WorldGenerator, settings: &WorldgenSettings, view: View) -> RgbImage {
    let provinces = settings.geology.iter().flat_map(|all| &all.provinces);
    let names: Vec<&str> = provinces.map(|province| province.name.as_str()).collect();
    let colors = legend("province", &names);
    RgbImage::from_fn(view.size, view.size, |px, py| {
        let (x, z) = (view.world(view.center.0, px), view.world(view.center.1, py));
        let own = generator.province(x, z);
        let own = names.iter().position(|&name| Some(name) == own);
        let color = own.and_then(|own| colors.get(own)).copied();
        let color = color.unwrap_or(MISSING);
        let is_land = generator.estimate(x, z).surface > settings.sea_level;
        Rgb(if is_land {
            color
        } else {
            mix(color, [8, 24, 80], 0.6)
        })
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

pub(super) const WATER: [u8; 3] = [52, 110, 190];
/// Air below its column's top: a cave (the slice layer).
const CAVE: [u8; 3] = [24, 20, 30];
/// A column a tree covers (the trees layer).
const TREE: [u8; 3] = [24, 72, 28];
pub(super) const SKY: [u8; 3] = [200, 225, 250];
/// Above or below the world's height.
const OUTSIDE: [u8; 3] = [40, 40, 40];
/// A block without a colour.
pub(super) const MISSING: [u8; 3] = [255, 0, 255];

/// The biome layer's colour of each biome, indexed like the settings' table (`Biome(i)` is
/// entry `i`): the map colour of its top block, so the map follows the content (a mod's
/// biome included) instead of a list of names. Biomes with the same top block look alike.
/// One colour per biome, distinct whatever their surface blocks (many biomes share a top
/// block: coloured by it, every grassy biome looked alike and a patchwork of them could not be
/// seen), printed as a legend on stderr.
fn biome_colors(settings: &WorldgenSettings, _registry: &BlockRegistry) -> Vec<[u8; 3]> {
    let names: Vec<&str> = settings.biomes.iter().map(|b| b.name.as_str()).collect();
    legend("biome", &names)
}

/// A colour for each of `names`, all distinct up to 16, printed on stderr.
fn legend(kind: &str, names: &[&str]) -> Vec<[u8; 3]> {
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
    let colors = names.iter().enumerate().map(|(i, name)| {
        let color = PALETTE[i % PALETTE.len()];
        eprintln!("{kind} {name}: rgb{color:?}");
        color
    });
    colors.collect()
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

pub(super) fn mix(a: [u8; 3], b: [u8; 3], t: f32) -> [u8; 3] {
    let t = t.clamp(0.0, 1.0);
    [0, 1, 2].map(|i| (f32::from(a[i]) + (f32::from(b[i]) - f32::from(a[i])) * t).round() as u8)
}
