//! Biomes: the nearest climate point in a small table (Voronoi, as in Luanti). A biome only
//! picks the surface layers; the terrain shape comes from continuous noise and splines, so
//! it stays seamless across biome borders.

use game_voxel::{BlockId, BlockRegistry};

use crate::{MissingBlock, block_id, climate::Climate};

/// Biome of a column. The discriminant indexes `BIOMES`.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Biome {
    Plains,
    Desert,
    Mountains,
}

struct BiomeDef {
    biome: Biome,
    /// Climate point: `(temperature, humidity, erosion)`. Continentalness only shapes the
    /// height; shores and sea floors get sand from the sea-level rule.
    point: [f32; 3],
    /// Top block, then the filler blocks under it, by name.
    top: &'static str,
    filler: &'static str,
}

/// In `Biome` order. W4 moves this table to `worldgen.ron`.
const BIOMES: [BiomeDef; 3] = [
    BiomeDef {
        biome: Biome::Plains,
        point: [0.0, 0.1, 0.2],
        top: "core:grass",
        filler: "core:dirt",
    },
    BiomeDef {
        biome: Biome::Desert,
        point: [0.45, -0.4, 0.2],
        top: "core:sand",
        filler: "core:sand",
    },
    BiomeDef {
        biome: Biome::Mountains,
        point: [-0.1, 0.0, -0.5],
        top: "core:stone",
        filler: "core:stone",
    },
];

/// Surface blocks of one biome, resolved in the registry.
#[derive(Clone, Copy)]
pub(crate) struct Layers {
    pub(crate) top: BlockId,
    pub(crate) filler: BlockId,
}

/// Every biome's layers, indexed by `Biome as usize`.
pub(crate) fn resolve_layers(
    registry: &BlockRegistry,
) -> Result<[Layers; BIOMES.len()], MissingBlock> {
    let mut layers = [Layers {
        top: BlockId::AIR,
        filler: BlockId::AIR,
    }; BIOMES.len()];
    for (out, def) in layers.iter_mut().zip(&BIOMES) {
        *out = Layers {
            top: block_id(registry, def.top)?,
            filler: block_id(registry, def.filler)?,
        };
    }
    Ok(layers)
}

/// The biome whose climate point is nearest (squared Euclidean distance); on a tie, the
/// first in the table, so the choice is deterministic.
pub(crate) fn nearest(climate: &Climate) -> Biome {
    let at = [climate.temperature, climate.humidity, climate.erosion];
    let mut best = (f32::INFINITY, Biome::Plains);
    for def in &BIOMES {
        let d: f32 = def
            .point
            .iter()
            .zip(at)
            .map(|(p, c)| (p - c) * (p - c))
            .sum();
        if d < best.0 {
            best = (d, def.biome);
        }
    }
    best.1
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn table_is_in_biome_order() {
        for (i, def) in BIOMES.iter().enumerate() {
            assert_eq!(def.biome as usize, i);
        }
    }

    #[test]
    fn each_point_selects_its_own_biome() {
        for def in &BIOMES {
            let [temperature, humidity, erosion] = def.point;
            let climate = Climate {
                continentalness: 0.0,
                erosion,
                temperature,
                humidity,
            };
            assert_eq!(nearest(&climate), def.biome);
        }
    }
}
