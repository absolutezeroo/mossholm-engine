//! What the veins lay in the rock: the ores `worldmap --entrances` looks for and those Atlas counts.

use game_content::worldgen::WorldgenSettings;
use game_voxel::{BlockId, BlockRegistry};

/// Each ore by the name of its block, in the order of the settings, with every block it is laid as: its own, and its look
/// in each rock.
pub fn ores(settings: &WorldgenSettings, registry: &BlockRegistry) -> Vec<(String, Vec<BlockId>)> {
    let rocks = settings.geology.as_ref().map(|geology| &geology.rocks);
    let mut found: Vec<(String, Vec<BlockId>)> = Vec::new();
    for vein in &settings.veins {
        // Several kinds of veins may lay one ore.
        if found.iter().any(|(name, _)| *name == vein.block) {
            continue;
        }
        let looks = rocks
            .into_iter()
            .flatten()
            .filter_map(|rock| rock.veins.get(&vein.block));
        let blocks = std::iter::once(&vein.block).chain(looks);
        let blocks = blocks.filter_map(|name| registry.id_of(name)).collect();
        found.push((vein.block.clone(), blocks));
    }
    found
}
