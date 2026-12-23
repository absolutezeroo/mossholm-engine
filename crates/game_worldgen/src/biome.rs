//! Biomes: the nearest climate point in a small table (Voronoi, as in Luanti), read from
//! `worldgen.ron`. A biome only picks the surface layers; the terrain shape comes from
//! continuous noise and splines, so it stays seamless across biome borders.

use game_content::BiomeSettings;
use game_voxel::{BlockId, BlockRegistry};

use crate::climate::Climate;
use crate::{WorldGenError, block_id};

/// Biome of a column: its index in the settings' biome table (at most
/// `game_content::MAX_BIOMES`). Its name: [`crate::WorldGenerator::biome_name`].
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Biome(pub u8);

/// Climate point of a biome, `(temperature, humidity, erosion)`, and its box's half widths
/// (forests stage F7; zero: the point alone). Continentalness only shapes the height; shores
/// and sea floors get the shore block from the sea-level rule.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Point {
    at: [f32; 3],
    spread: [f32; 3],
    /// The sum of the half widths: a box inside another is the smaller.
    size: f32,
}

pub(crate) fn points(biomes: &[BiomeSettings]) -> Box<[Point]> {
    biomes
        .iter()
        .map(|b| {
            let spread = b.climate.spread.unwrap_or_default();
            Point {
                at: [b.climate.temperature, b.climate.humidity, b.climate.erosion],
                spread: [spread.temperature, spread.humidity, spread.erosion],
                size: spread.temperature + spread.humidity + spread.erosion,
            }
        })
        .collect()
}

/// Surface blocks of one biome, resolved in the registry.
#[derive(Clone, Copy)]
pub(crate) struct Layers {
    pub(crate) top: BlockId,
    pub(crate) filler: BlockId,
    /// Its own shore block, and how far below the sea level it goes.
    pub(crate) shore: Option<(BlockId, i32)>,
}

/// Every biome's layers, in settings order (`Biome(i)` is entry `i`).
pub(crate) fn resolve_layers(
    biomes: &[BiomeSettings],
    registry: &BlockRegistry,
) -> Result<Box<[Layers]>, WorldGenError> {
    biomes
        .iter()
        .map(|b| {
            Ok(Layers {
                top: block_id(registry, &b.top)?,
                filler: block_id(registry, &b.filler)?,
                shore: match &b.shore {
                    Some(shore) => Some((block_id(registry, &shore.block)?, shore.depth)),
                    None => None,
                },
            })
        })
        .collect()
}

/// The biome whose climate box is nearest (squared Euclidean distance to the box, 0 inside
/// it; a point is a box of no width, where this is the distance to the point bit for bit:
/// `|x| × |x| == x × x`); on a tie (a climate inside both), the smaller box, so that a biome
/// added inside another's box shows, then the first in the table.
pub(crate) fn nearest(points: &[Point], climate: &Climate) -> Biome {
    nearest_to(
        points,
        [climate.temperature, climate.humidity, climate.erosion],
    )
}

/// [`nearest`] from the three climate values a biome depends on, in [`Point::at`]'s order.
pub(crate) fn nearest_to(points: &[Point], at: [f32; 3]) -> Biome {
    let mut best = ((f32::INFINITY, f32::INFINITY), 0);
    for (i, point) in points.iter().enumerate() {
        let d: f32 = point
            .at
            .iter()
            .zip(point.spread)
            .zip(at)
            .map(|((p, w), c)| {
                let out = ((p - c).abs() - w).max(0.0);
                out * out
            })
            .sum();
        // The distance, then the size.
        if (d, point.size) < best.0 {
            best = ((d, point.size), i);
        }
    }
    // At most `MAX_BIOMES` (256) entries (`game_content::validate_worldgen`, run by
    // `WorldGenerator::new`), so the index fits.
    Biome(u8::try_from(best.1).unwrap_or(u8::MAX))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_point_selects_its_own_biome() {
        let points = points(&crate::tests::settings().biomes);
        assert_eq!(points.len(), 3);
        for (i, point) in points.iter().enumerate() {
            let [temperature, humidity, erosion] = point.at;
            let climate = Climate {
                erosion,
                temperature,
                humidity,
            };
            assert_eq!(nearest(&points, &climate), Biome(i as u8));
        }
    }

    fn climate(temperature: f32, humidity: f32, erosion: f32) -> Climate {
        Climate {
            erosion,
            temperature,
            humidity,
        }
    }

    /// Forests stage F7: a biome's box takes every climate inside it, even one nearer another
    /// biome's point, and outside it counts from its side.
    #[test]
    fn a_biome_box_takes_its_whole_region() {
        let point = |at: [f32; 3], spread: [f32; 3]| Point {
            at,
            spread,
            size: spread.iter().sum(),
        };
        let points = [
            point([0.0, 0.0, 0.0], [0.0; 3]),
            // Every temperature and humidity, erosion -0.6 to -0.4.
            point([0.0, 0.0, -0.5], [2.0, 2.0, 0.1]),
        ];
        // Nearer the first point, but inside the box.
        assert_eq!(nearest(&points, &climate(0.0, 0.0, -0.41)), Biome(1));
        assert_eq!(nearest(&points, &climate(1.0, -1.0, -0.6)), Biome(1));
        // Outside the box: the first point is nearer than the box's side at -0.4.
        assert_eq!(nearest(&points, &climate(0.0, 0.0, -0.15)), Biome(0));
        assert_eq!(nearest(&points, &climate(0.0, 0.0, -0.3)), Biome(1));
    }

    /// A box of no width is the point it was: the same biome, the same distance bit for bit,
    /// over a grid of climates (so a pack that adds no `spread` generates as before).
    #[test]
    fn a_box_of_no_width_is_its_point() {
        let points = points(&crate::tests::settings().biomes);
        let old = |c: &Climate| {
            let at = [c.temperature, c.humidity, c.erosion];
            let mut best = (f32::INFINITY, 0);
            for (i, point) in points.iter().enumerate() {
                let d: f32 = point
                    .at
                    .iter()
                    .zip(at)
                    .map(|(p, c)| (p - c) * (p - c))
                    .sum();
                if d < best.0 {
                    best = (d, i);
                }
            }
            Biome(best.1 as u8)
        };
        for t in -20..=20 {
            for h in -20..=20 {
                for e in -10..=10 {
                    let c = climate(t as f32 * 0.05, h as f32 * 0.05, e as f32 * 0.1);
                    assert_eq!(nearest(&points, &c), old(&c), "{c:?}");
                }
            }
        }
    }

    /// A mod's biome comes last in the table: inside a box already there, it still shows.
    #[test]
    fn a_biome_inside_a_wider_box_shows() {
        let point = |spread: [f32; 3]| Point {
            at: [0.0; 3],
            spread,
            size: spread.iter().sum(),
        };
        let points = [point([0.5; 3]), point([0.1; 3]), point([0.1; 3])];
        // Of two boxes of one size, the first.
        assert_eq!(nearest(&points, &climate(0.05, 0.0, -0.1)), Biome(1));
        assert_eq!(nearest(&points, &climate(0.3, 0.0, 0.0)), Biome(0));
    }
}
