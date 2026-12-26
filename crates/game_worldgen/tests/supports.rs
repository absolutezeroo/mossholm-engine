//! ADR 0038: the generator never writes a block that does not stand. A generated chunk's
//! interior is not judged when it loads (a defect there would cost a save per chunk): this test
//! is what holds the rule, with the shipped pack and its `worldgen.ron`, across the chunks
//! around the spawn column, borders included (each judged against the generated neighbour).
//! The pack generates blocks needing a support in its seas alone, which `seas.rs` sweeps; plants on
//! the land (G4) will be seen here.

use std::collections::BTreeMap;

use game_voxel::{
    ChunkPos, ChunkStorage, Face,
    chunk::{SupportNeeds, scan_supports},
};
use game_worldgen::WorldGenerator;

const SEED: u64 = 42;

#[test]
fn generated_terrain_holds_no_block_without_its_support() {
    let registry = game_content::test_support::shipped_registry();
    let settings = game_content::worldgen::load_worldgen(
        include_str!("../../../content/mossholm_survival/worldgen.ron"),
        &registry,
    )
    .unwrap();
    let fluids = game_content::test_support::shipped_fluids();
    let generator = WorldGenerator::with_fluids(SEED, &settings, &registry, &fluids).unwrap();
    let needs = SupportNeeds::of(&registry);
    let surface = generator.column(0, 0).height;
    let centre = game_voxel::BlockPos::new(0, surface, 0).chunk();
    let mut chunks: BTreeMap<ChunkPos, ChunkStorage> = BTreeMap::new();
    let mut chunk = |pos: ChunkPos| {
        chunks
            .entry(pos)
            .or_insert_with(|| generator.generate_chunk(pos))
            .clone()
    };
    for dy in -1..=1 {
        for dz in -2..=2 {
            for dx in -2..=2 {
                let pos = centre.offset(dx, dy, dz);
                let storage = chunk(pos);
                let scan = scan_supports(&storage, None, &needs, &registry, true);
                assert!(
                    scan.unsupported.is_empty(),
                    "{pos:?}: {:?}",
                    scan.unsupported
                );
                for face in Face::ALL {
                    let neighbour = chunk(pos.adjacent(face));
                    for &local in scan.border(face) {
                        let block = storage.get(local);
                        let (_, across) = face.neighbor(pos.block(local)).split();
                        assert!(
                            registry.stands_on(block, neighbour.get(across)),
                            "{pos:?} {local:?} across {face:?}"
                        );
                    }
                }
            }
        }
    }
}
