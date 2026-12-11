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

/// Climate point of a biome: `(temperature, humidity, erosion)`. Continentalness only
/// shapes the height; shores and sea floors get the shore block from the sea-level rule.
pub(crate) type Point = [f32; 3];

pub(crate) fn points(biomes: &[BiomeSettings]) -> Box<[Point]> {
    biomes
        .iter()
        .map(|b| [b.climate.temperature, b.climate.humidity, b.climate.erosion])
        .collect()
}

/// Surface blocks of one biome, resolved in the registry.
#[derive(Clone, Copy)]
pub(crate) struct Layers {
    pub(crate) top: BlockId,
    pub(crate) filler: BlockId,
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
            })
        })
        .collect()
}

/// The biome whose climate point is nearest (squared Euclidean distance); on a tie, the
/// first in the table, so the choice is deterministic.
pub(crate) fn nearest(points: &[Point], climate: &Climate) -> Biome {
    let at = [climate.temperature, climate.humidity, climate.erosion];
    let mut best = (f32::INFINITY, 0);
    for (i, point) in points.iter().enumerate() {
        let d: f32 = point.iter().zip(at).map(|(p, c)| (p - c) * (p - c)).sum();
        if d < best.0 {
            best = (d, i);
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
        for (i, &[temperature, humidity, erosion]) in points.iter().enumerate() {
            let climate = Climate {
                continentalness: 0.0,
                erosion,
                temperature,
                humidity,
            };
            assert_eq!(nearest(&points, &climate), Biome(i as u8));
        }
    }
}
