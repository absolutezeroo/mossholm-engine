//! A generated world read cell by cell, each cell judged: what needs a support has it (ADR 0038), and no
//! source has anywhere to go (INV-33).

use std::collections::BTreeMap;

use game_voxel::{BlockId, BlockPos, BlockRegistry, Cell, ChunkPos, Face};
use game_worldgen::{Generated, WorldGenerator};

/// Generated chunks, each made once.
pub struct Cells<'w> {
    generator: &'w WorldGenerator,
    registry: &'w BlockRegistry,
    chunks: BTreeMap<ChunkPos, Generated>,
}

impl<'w> Cells<'w> {
    pub fn of(generator: &'w WorldGenerator, registry: &'w BlockRegistry) -> Self {
        Self {
            generator,
            registry,
            chunks: BTreeMap::new(),
        }
    }

    /// The block at `pos` and the fluid beside it in the cell, air for none.
    fn at(&mut self, pos: BlockPos) -> (BlockId, BlockId) {
        let (chunk, local) = pos.split();
        let generator = self.generator;
        let generated = self
            .chunks
            .entry(chunk)
            .or_insert_with(|| generator.generate(chunk));
        let fluid = generated.fluids.as_ref();
        (
            generated.blocks.get(local),
            fluid.map_or(BlockId::AIR, |fluids| fluids.get(local)),
        )
    }

    /// What [`Self::at`] gives, once sure that it stands and that it flows nowhere; `place` is for the message.
    pub fn at_rest(&mut self, at: BlockPos, place: &str) -> (BlockId, BlockId) {
        let registry = self.registry;
        let (block, fluid) = self.at(at);
        if let Some(need) = registry.required_support(block) {
            let under = self.at(need.face.neighbor(at)).0;
            assert!(
                registry.stands_on(block, under),
                "{place} {at:?}: {:?} on {:?}",
                registry.name(block),
                registry.name(under)
            );
        }
        if fluid != BlockId::AIR {
            assert!(
                registry.fits_fluid(Cell::single(block), fluid),
                "{place} {at:?}"
            );
            // What already runs down a step thins out where it may: the server's own rules judge it
            // (`game_server`'s `mechanisms::flow` tests).
            let source = registry.fluid(fluid).is_some_and(|state| state.is_source());
            for face in Face::ALL
                .into_iter()
                .filter(|&face| source && face != Face::PosY)
            {
                let (beside, wet) = self.at(face.neighbor(at));
                assert!(
                    wet != BlockId::AIR || !registry.fits_fluid(Cell::single(beside), fluid),
                    "{place} {at:?} flows across {face:?}"
                );
            }
        }
        (block, fluid)
    }
}
