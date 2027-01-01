//! ADR 0038: the generator never writes a block that does not stand. A generated chunk's
//! interior is not judged when it loads (a defect there would cost a save per chunk): this test
//! is what holds the rule, with the shipped pack and its `worldgen.ron`, across the chunks
//! around the spawn column, borders included (each judged against the generated neighbour).
//! What stands in its seas is swept by `seas.rs`, the plants of its land here.

use std::collections::{BTreeMap, BTreeSet};

use game_voxel::{
    BlockPos, BlockRegistry, ChunkPos, ChunkStorage, Face, LocalPos,
    chunk::{SupportNeeds, scan_supports},
};
use game_worldgen::WorldGenerator;

const SEED: u64 = 42;

/// The shipped land, its chunks as they are asked for.
struct Land {
    registry: BlockRegistry,
    needs: SupportNeeds,
    generator: WorldGenerator,
    chunks: BTreeMap<ChunkPos, ChunkStorage>,
}

#[expect(clippy::unwrap_used, reason = "test helper: the shipped packs load")]
fn land() -> Land {
    let registry = game_content::test_support::shipped_registry();
    let settings = game_content::worldgen::load_worldgen(
        include_str!("../../../content/mossholm_survival/world/worldgen.ron"),
        &registry,
    )
    .unwrap();
    let fluids = game_content::test_support::shipped_fluids();
    Land {
        needs: SupportNeeds::of(&registry),
        generator: WorldGenerator::with_fluids(SEED, &settings, &registry, &fluids).unwrap(),
        registry,
        chunks: BTreeMap::new(),
    }
}

impl Land {
    fn chunk(&mut self, pos: ChunkPos) -> ChunkStorage {
        let generator = &self.generator;
        let chunk = self.chunks.entry(pos);
        chunk
            .or_insert_with(|| generator.generate_chunk(pos))
            .clone()
    }

    /// Every block of the chunk `pos` that needs a support has it.
    fn assert_all_stand(&mut self, pos: ChunkPos) {
        let storage = self.chunk(pos);
        let scan = scan_supports(&storage, None, &self.needs, &self.registry, true);
        assert!(
            scan.unsupported.is_empty(),
            "{pos:?}: {:?}",
            scan.unsupported
        );
        for face in Face::ALL {
            let neighbour = self.chunk(pos.adjacent(face));
            for &local in scan.border(face) {
                let block = storage.get(local);
                let (_, across) = face.neighbor(pos.block(local)).split();
                assert!(
                    self.registry.stands_on(block, neighbour.get(across)),
                    "{pos:?} {local:?} across {face:?}"
                );
            }
        }
    }
}

#[test]
fn generated_terrain_holds_no_block_without_its_support() {
    let mut land = land();
    let surface = land.generator.column(0, 0).height;
    let centre = BlockPos::new(0, surface, 0).chunk();
    for dy in -1..=1 {
        for dz in -2..=2 {
            for dx in -2..=2 {
                land.assert_all_stand(centre.offset(dx, dy, dz));
            }
        }
    }
}

/// Plants grow in each biome of the land where something is strewn, and stand there.
#[test]
fn the_land_has_its_plants_and_they_stand() {
    /// Chunk columns looked at in each biome.
    const PLACES: usize = 8;
    let mut land = land();
    let strewn = [
        "core:plains",
        "core:desert",
        "core:cherry_grove",
        "core:forest",
        "core:birch_forest",
        "core:dark_forest",
        "core:taiga",
        "core:snowy_taiga",
        "core:savanna",
        "core:jungle",
        "mossholm_survival:snowy_peaks",
        "mossholm_survival:alpine_forest",
        "mossholm_survival:alpine_meadow",
        "mossholm_survival:foothills",
    ];
    // Over the world, one block column every 400.
    let mut places: BTreeMap<&str, Vec<(i32, i32)>> = BTreeMap::new();
    for z in (-20_000..=20_000).step_by(400) {
        for x in (-20_000..=20_000).step_by(400) {
            let estimate = land.generator.estimate(x, z);
            let name = land.generator.biome_name(estimate.biome);
            // Well over the sea, whose coasts are bare.
            if let Some(&name) = strewn.iter().find(|&&one| Some(one) == name)
                && estimate.surface > 8
            {
                places.entry(name).or_default().push((x, z));
            }
        }
    }
    let mut without = BTreeSet::new();
    for (name, all) in &places {
        let mut plants = 0;
        for &(x, z) in all.iter().step_by(all.len().div_ceil(PLACES)) {
            let ground = land.generator.column(x, z).height;
            let chunk = BlockPos::new(x, ground, z).chunk();
            for pos in [chunk, chunk.offset(0, 1, 0)] {
                land.assert_all_stand(pos);
                let storage = land.chunk(pos);
                let cells = (0..=u16::MAX).map_while(LocalPos::from_index);
                plants += cells
                    .filter(|&local| land.registry.required_support(storage.get(local)).is_some())
                    // Not what hangs in a cave under them.
                    .filter(|&local| {
                        let at = pos.block(local);
                        at.y > land.generator.column(at.x, at.z).height
                    })
                    .count();
            }
        }
        if plants == 0 {
            without.insert(*name);
        }
    }
    assert_eq!(places.len(), strewn.len(), "a biome is not on the map");
    assert!(without.is_empty(), "nothing grows in {without:?}");
}
