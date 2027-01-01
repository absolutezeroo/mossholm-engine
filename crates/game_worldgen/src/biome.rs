//! Biomes: the nearest climate point in a small table (Voronoi, as in Luanti), read from
//! `worldgen.ron`. A biome only picks the surface layers; the terrain shape comes from
//! continuous noise and splines, so it stays seamless across biome borders. The biomes of the
//! land and those of the sea are two tables: how deep a column lies, by its 2D height, says which
//! is asked ([`Biomes::at`]).

use game_content::worldgen::BiomeSettings;
use game_voxel::{BlockId, BlockRegistry};

use crate::ground::{self, LayerStack};
use crate::{WorldGenError, block_id};

/// Biome of a column: its index in the settings' biome table (at most
/// `game_content::worldgen::MAX_BIOMES`). Its name: [`crate::WorldGenerator::biome_name`].
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Biome(pub u8);

/// Climate point of a biome, `(temperature, humidity, erosion)`, and its box's half widths
/// (zero: the point alone). Continentalness only shapes the height.
#[derive(Clone, Copy, Debug)]
struct Point {
    biome: Biome,
    at: [f32; 3],
    spread: [f32; 3],
    /// The sum of the half widths: a box inside another is the smaller.
    size: f32,
    /// How deep its ground lies under the sea, for a biome of the sea.
    depth: (i32, i32),
}

/// The biomes a column's is chosen from.
pub(crate) struct Biomes {
    land: Box<[Point]>,
    /// Those of the sea; none in a world without one.
    under: Box<[Point]>,
    /// By biome index: how far under the sea level its own shore goes.
    shores: Box<[i32]>,
}

impl Biomes {
    /// `sea`: whether there is one.
    pub(crate) fn new(biomes: &[BiomeSettings], sea: bool) -> Self {
        let point = |(i, b): (usize, &BiomeSettings)| {
            let spread = b.climate.spread.unwrap_or_default();
            Point {
                // At most `MAX_BIOMES` (256) entries (`game_content::worldgen::validate_worldgen`, run by
                // `WorldGenerator::new`), so the index fits.
                biome: Biome(u8::try_from(i).unwrap_or(u8::MAX)),
                at: [b.climate.temperature, b.climate.humidity, b.climate.erosion],
                spread: [spread.temperature, spread.humidity, spread.erosion],
                size: spread.temperature + spread.humidity + spread.erosion,
                depth: b.depth.map_or((0, 0), |depth| (depth.min, depth.max)),
            }
        };
        let points = |under: bool| {
            biomes
                .iter()
                .enumerate()
                .filter(|(_, b)| {
                    if under {
                        b.depth.is_some()
                    } else {
                        b.is_of_the_land()
                    }
                })
                .map(point)
                .collect()
        };
        Self {
            land: points(false),
            under: if sea { points(true) } else { Box::default() },
            shores: biomes
                .iter()
                .map(|b| b.shore.as_ref().map_or(0, |shore| shore.depth))
                .collect(),
        }
    }

    /// The land's biome of a climate, given in [`Climate::axes`]' order: what a column's is
    /// unless it lies deep enough under the sea.
    pub(crate) fn of_land(&self, climate: [f32; 3]) -> Biome {
        nearest(self.land.iter(), climate).unwrap_or(Biome(0))
    }

    /// Which biomes [`Self::of_land`] may give, by index, of a climate whose axes stay within `climate`.
    pub(crate) fn within(&self, climate: [(f32, f32); 3]) -> Box<[bool]> {
        // The least and the most each is away, worked out as `nearest` does.
        let away = |point: &Point| -> (f32, f32) {
            let axes = point.at.iter().zip(point.spread).zip(climate);
            let (least, most): (Vec<f32>, Vec<f32>) = axes
                .map(|((p, w), (low, high))| {
                    let out = |c: f32| ((p - c).abs() - w).max(0.0);
                    let (a, b) = (out(low), out(high));
                    let least = if low <= *p && *p <= high {
                        0.0
                    } else {
                        a.min(b)
                    };
                    (least * least, a.max(b) * a.max(b))
                })
                .unzip();
            (least.iter().sum(), most.iter().sum())
        };
        let aways: Vec<(f32, f32)> = self.land.iter().map(away).collect();
        // One of them is never farther than that: who always is holds nothing.
        let nearest = aways
            .iter()
            .map(|away| away.1)
            .fold(f32::INFINITY, f32::min);
        let mut may_be = vec![false; self.shores.len()];
        for (point, (least, _)) in self.land.iter().zip(aways) {
            if least <= nearest
                && let Some(may_be) = may_be.get_mut(usize::from(point.biome.0))
            {
                *may_be = true;
            }
        }
        may_be.into()
    }

    /// The biome of a column whose ground lies `depth` blocks under the sea (0 or less: over it):
    /// `land`, what the land is there, unless a biome of the sea holds that depth, past the shore of
    /// that one.
    pub(crate) fn at(&self, land: Biome, climate: [f32; 3], depth: i32) -> Biome {
        let shore = self.shores.get(usize::from(land.0)).copied().unwrap_or(0);
        if self.under.is_empty() || depth <= shore {
            return land;
        }
        let holds = |point: &&Point| (point.depth.0..=point.depth.1).contains(&depth);
        nearest(self.under.iter().filter(holds), climate).unwrap_or(land)
    }
}

/// Surface blocks of one biome, resolved in the registry.
pub(crate) struct Layers {
    pub(crate) top: BlockId,
    pub(crate) filler: BlockId,
    pub(crate) layers: LayerStack,
    /// Its own shore block, and how far below the sea level it goes.
    pub(crate) shore: Option<(BlockId, i32)>,
    /// A biome of the sea: its blocks cover its ground, however low.
    pub(crate) under: bool,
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
                layers: ground::resolve(&b.layers, registry)?,
                shore: match &b.shore {
                    Some(shore) => Some((block_id(registry, &shore.block)?, shore.depth)),
                    None => None,
                },
                under: b.depth.is_some(),
            })
        })
        .collect()
}

/// The biome whose climate box is nearest (squared Euclidean distance to the box, 0 inside
/// it; a point is a box of no width, where this is the distance to the point bit for bit:
/// `|x| × |x| == x × x`); on a tie (a climate inside both), the smaller box, so that a biome
/// added inside another's box shows, then the first in the table. `None` without any.
fn nearest<'a>(points: impl Iterator<Item = &'a Point>, at: [f32; 3]) -> Option<Biome> {
    let mut best = ((f32::INFINITY, f32::INFINITY), None);
    for point in points {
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
            best = ((d, point.size), Some(point.biome));
        }
    }
    best.1
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_point_selects_its_own_biome() {
        let biomes = Biomes::new(&crate::tests::settings().biomes, true);
        assert_eq!(biomes.land.len(), 3);
        for (i, point) in biomes.land.iter().enumerate() {
            assert_eq!(biomes.of_land(point.at), Biome(i as u8));
        }
    }

    /// No climate of a box gives a biome that is not named for it, and the climate of one biome names it alone.
    #[test]
    fn a_box_of_climates_names_its_biomes() {
        let mut settings = crate::tests::settings().biomes;
        settings[0].climate.spread = Some(game_content::worldgen::BiomeSpread {
            temperature: 0.3,
            humidity: 0.1,
            erosion: 0.0,
        });
        let biomes = Biomes::new(&settings, true);
        let along = |from: f32, width: f32, i: i32| from + width * i as f32 / 4.0;
        for i in 0..2000 {
            let from = [37, 53, 71].map(|step| (i * step % 200) as f32 / 100.0 - 1.0);
            let width = (i % 7) as f32 * 0.05;
            let named = biomes.within(from.map(|from| (from, from + width)));
            for j in 0..125 {
                let part = [j % 5, j / 5 % 5, j / 25];
                let at = std::array::from_fn(|axis| along(from[axis], width, part[axis]));
                let biome = biomes.of_land(at);
                assert!(named[usize::from(biome.0)], "{biome:?} at {at:?}");
            }
        }
        for point in &biomes.land {
            let named = biomes.within(point.at.map(|at| (at, at)));
            let count = named.iter().filter(|&&may_be| may_be).count();
            assert!(named[usize::from(point.biome.0)] && count == 1, "{point:?}");
        }
    }

    /// Boxes, each a biome by its place.
    fn table(boxes: &[([f32; 3], [f32; 3])]) -> Vec<Point> {
        let point = |(i, &(at, spread)): (usize, &([f32; 3], [f32; 3]))| Point {
            biome: Biome(i as u8),
            at,
            spread,
            size: spread.iter().sum(),
            depth: (0, 0),
        };
        boxes.iter().enumerate().map(point).collect()
    }

    /// A biome's box takes every climate inside it, even one nearer another
    /// biome's point, and outside it counts from its side.
    #[test]
    fn a_biome_box_takes_its_whole_region() {
        let points = table(&[
            ([0.0, 0.0, 0.0], [0.0; 3]),
            // Every temperature and humidity, erosion -0.6 to -0.4.
            ([0.0, 0.0, -0.5], [2.0, 2.0, 0.1]),
        ]);
        let nearest = |at| nearest(points.iter(), at).unwrap();
        // Nearer the first point, but inside the box.
        assert_eq!(nearest([0.0, 0.0, -0.41]), Biome(1));
        assert_eq!(nearest([1.0, -1.0, -0.6]), Biome(1));
        // Outside the box: the first point is nearer than the box's side at -0.4.
        assert_eq!(nearest([0.0, 0.0, -0.15]), Biome(0));
        assert_eq!(nearest([0.0, 0.0, -0.3]), Biome(1));
    }

    /// A box of no width is the point it was: the same biome, the same distance bit for bit,
    /// over a grid of climates (so a pack that adds no `spread` generates as before).
    #[test]
    fn a_box_of_no_width_is_its_point() {
        let biomes = Biomes::new(&crate::tests::settings().biomes, true);
        let old = |at: [f32; 3]| {
            let mut best = (f32::INFINITY, 0);
            for (i, point) in biomes.land.iter().enumerate() {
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
                    let c = [t as f32 * 0.05, h as f32 * 0.05, e as f32 * 0.1];
                    assert_eq!(biomes.of_land(c), old(c), "{c:?}");
                }
            }
        }
    }

    /// A mod's biome comes last in the table: inside a box already there, it still shows.
    #[test]
    fn a_biome_inside_a_wider_box_shows() {
        let points = table(&[[0.5; 3], [0.1; 3], [0.1; 3]].map(|spread| ([0.0; 3], spread)));
        let nearest = |at| nearest(points.iter(), at).unwrap();
        // Of two boxes of one size, the first.
        assert_eq!(nearest([0.05, 0.0, -0.1]), Biome(1));
        assert_eq!(nearest([0.3, 0.0, 0.0]), Biome(0));
    }

    /// Under the sea the biomes with a depth are asked, those that hold it, by climate; the land's
    /// go on everywhere else: on the land, down to their own shore, and where no other is.
    #[test]
    fn a_biome_of_the_sea_lies_as_deep_as_it_says() {
        let mut settings = crate::tests::settings().biomes;
        settings.truncate(2);
        let land = settings[0].clone();
        settings[1].climate = land.climate;
        settings[1].climate.temperature += 1.0;
        settings[1].shore = Some(game_content::worldgen::BiomeShore {
            block: land.top.clone(),
            depth: 6,
        });
        let sea = |temperature: f32, min, max| BiomeSettings {
            climate: game_content::worldgen::BiomeClimate {
                temperature,
                ..land.climate
            },
            shore: None,
            depth: Some(game_content::worldgen::Span { min, max }),
            ..land.clone()
        };
        let cold = land.climate.temperature;
        settings.extend([sea(cold, 3, 20), sea(cold + 1.0, 3, 20), sea(cold, 21, 40)]);
        let at = |t: f32| [cold + t, land.climate.humidity, land.climate.erosion];
        let biomes = Biomes::new(&settings, true);
        let found = |t, depth| biomes.at(biomes.of_land(at(t)), at(t), depth).0;
        for (depth, expected) in [
            (-30, 0),
            (0, 0),
            (2, 0),
            (3, 2),
            (20, 2),
            (21, 4),
            (40, 4),
            (41, 0),
        ] {
            assert_eq!(found(0.0, depth), expected, "{depth}");
        }
        // Where it is warm: the land's own shore first, and the only deep biome whatever its climate.
        for (depth, expected) in [(3, 1), (6, 1), (7, 3), (20, 3), (21, 4), (41, 1)] {
            assert_eq!(found(1.0, depth), expected, "{depth}");
        }
        // The land never takes one, nor does a world without a sea.
        let dry = Biomes::new(&settings, false);
        for t in [-1.0, 0.0, 0.4, 0.6, 1.0, 3.0] {
            assert!(biomes.of_land(at(t)).0 < 2);
            let land = biomes.of_land(at(t));
            assert_eq!(dry.at(land, at(t), 10), land);
        }
    }
}
