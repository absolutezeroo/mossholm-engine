use std::collections::HashMap;

use game_voxel::{BlockId, LocalPos};

use super::*;

/// A fluid giving light (the shipped lava's source).
fn glowing(registry: &BlockRegistry) -> BlockId {
    (0..registry.len())
        .filter_map(|raw| u16::try_from(raw).ok().map(BlockId))
        .find(|&id| {
            registry.is(id, game_voxel::BlockFlags::LIQUID)
                && registry.name(id).is_some_and(|name| name.contains("lava"))
        })
        .unwrap()
}

/// The shipped blocks and a red lamp.
fn registry() -> (Arc<BlockRegistry>, BlockId, BlockId) {
    let mut files: Vec<(&str, &str)> = game_content::test_support::GAME_BLOCK_FILES.to_vec();
    files.push((
        "test_lamp.ron",
        "(color: (1, 1, 1), components: [light(level: 15, color: (255, 0, 0))])",
    ));
    files.sort();
    let registry = game_content::test_support::shipped_with(&files)
        .unwrap()
        .registry;
    let lamp = registry.id_of("mossholm_survival:test_lamp").unwrap();
    let stone = registry.id_of("mossholm_survival:stone").unwrap();
    (Arc::new(registry), lamp, stone)
}

/// Today's direct calls on the main thread, the reference the events must reproduce.
struct Direct {
    light: LightWorld,
    world: VoxelWorld,
}

impl Direct {
    fn apply(&mut self, event: &LightEvent, registry: &BlockRegistry) {
        match event {
            LightEvent::Arrive {
                pos,
                blocks,
                seconds,
                fluids,
                sky,
            } => {
                if self.light.contains(*pos) {
                    self.light.leave(*pos, &WorldChunks(&self.world), registry);
                }
                match seconds {
                    Some(seconds) => {
                        self.world
                            .insert_chunk_with_parts(*pos, blocks.clone(), seconds.clone())
                    }
                    None => self.world.insert_chunk(*pos, blocks.clone()),
                };
                if let Some(fluids) = fluids {
                    self.world.insert_fluid_layer(*pos, fluids.clone());
                }
                self.light
                    .arrive(*pos, *sky, &WorldChunks(&self.world), registry);
            }
            LightEvent::SetSky { pos, sky } => {
                self.light
                    .set_sky(*pos, *sky, &WorldChunks(&self.world), registry);
            }
            LightEvent::Cell { pos, cell, fluid } => {
                if let Some(old) = self.world.cell(*pos) {
                    let old_fluid = self.world.fluid(*pos).unwrap_or(BlockId::AIR);
                    self.world.set_cell(*pos, *cell);
                    self.world.set_fluid(*pos, *fluid);
                    self.light.change(
                        *pos,
                        light_cell(registry, old, old_fluid),
                        &WorldChunks(&self.world),
                        registry,
                    );
                }
            }
            LightEvent::Leave { pos } => {
                self.light.leave(*pos, &WorldChunks(&self.world), registry);
                self.world.remove_chunk(*pos);
            }
        }
    }
}

/// A small fixed generator: the same "random" stream on every run.
struct Stream(u64);

impl Stream {
    fn next(&mut self, below: u64) -> u64 {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (self.0 >> 33) % below
    }

    fn local(&mut self) -> LocalPos {
        let mut axis = || u16::try_from(self.next(32)).unwrap();
        LocalPos::new(axis(), axis(), axis()).unwrap()
    }
}

/// The engine fed one ordered stream of events (arrivals, chunks sent again, cells written,
/// masks changed, departures, cells of chunks not held) holds after each the light today's
/// direct calls give, chunk for chunk; and each batch publishes exactly the chunks whose
/// light it changed, held or gone.
#[test]
fn an_event_stream_gives_the_light_of_the_direct_calls() {
    let (registry, lamp, stone) = registry();
    let glowing = glowing(&registry);
    let grid: Vec<ChunkPos> = (0..2)
        .flat_map(|x| (0..2).map(move |y| ChunkPos::new(x - 1, y, 0)))
        .collect();
    let mut engine = LightEngine::new(registry.clone());
    let mut direct = Direct {
        light: LightWorld::default(),
        world: VoxelWorld::default(),
    };
    let mut mirror: HashMap<ChunkPos, Arc<ChunkLight>> = HashMap::new();
    let mut stream = Stream(7);
    let mut through = 0;
    for step in 0..120 {
        let pos = grid[usize::try_from(stream.next(4)).unwrap()];
        let event = match stream.next(6) {
            0 | 1 => {
                let mut blocks = ChunkStorage::Uniform(if stream.next(2) == 0 {
                    BlockId::AIR
                } else {
                    stone
                });
                for _ in 0..stream.next(3) {
                    blocks.set(stream.local(), lamp);
                }
                // Step W5: a glowing fluid in some of its air.
                let mut wet = ChunkStorage::default();
                for _ in 0..stream.next(3) {
                    let local = stream.local();
                    if blocks.get(local) == BlockId::AIR {
                        wet.set(local, glowing);
                    }
                }
                let fluids = (wet != ChunkStorage::default()).then(|| Arc::new(wet));
                let sky = if stream.next(2) == 0 {
                    ColumnMask::FULL
                } else {
                    ColumnMask::EMPTY
                };
                LightEvent::Arrive {
                    pos,
                    blocks: Arc::new(blocks),
                    seconds: None,
                    fluids,
                    sky,
                }
            }
            2 | 3 => {
                let local = stream.local();
                let block = [BlockId::AIR, stone, lamp][usize::try_from(stream.next(3)).unwrap()];
                let wet = block == BlockId::AIR && stream.next(2) == 0;
                LightEvent::Cell {
                    pos: pos.block(local),
                    cell: Cell::single(block),
                    fluid: if wet { glowing } else { BlockId::AIR },
                }
            }
            4 => LightEvent::SetSky {
                pos,
                sky: if stream.next(2) == 0 {
                    ColumnMask::FULL
                } else {
                    ColumnMask::EMPTY
                },
            },
            _ => LightEvent::Leave { pos },
        };
        direct.apply(&event, &registry);
        engine.apply(event);
        through += 1;
        let result = engine.finish(through);
        assert_eq!(result.through, through);
        for (pos, light) in result.chunks {
            match light {
                Some(light) => mirror.insert(pos, light),
                None => mirror.remove(&pos),
            };
        }
        for &pos in &grid {
            assert_eq!(
                engine.light().chunk(pos),
                direct.light.chunk(pos),
                "step {step}: {pos:?}"
            );
            // The published mirror is the engine's light.
            assert_eq!(
                mirror.get(&pos).map(|light| &**light),
                direct.light.chunk(pos),
                "step {step}: the mirror of {pos:?}"
            );
        }
    }
}

/// A dark chunk arriving changes no cell's light, yet its light is published (a mesh needs
/// it); a departure publishes `None`; a cell of a chunk not held is never written.
#[test]
fn arrivals_and_departures_are_always_published() {
    let (registry, _, stone) = registry();
    let mut engine = LightEngine::new(registry);
    let pos = ChunkPos::new(0, -1, 0);
    engine.apply(LightEvent::Arrive {
        pos,
        blocks: Arc::new(ChunkStorage::Uniform(stone)),
        seconds: None,
        fluids: None,
        sky: ColumnMask::EMPTY,
    });
    let arrived = engine.finish(1);
    assert!(
        arrived
            .chunks
            .iter()
            .any(|(at, light)| *at == pos && light.is_some()),
        "the arrival's light is published"
    );
    engine.apply(LightEvent::Cell {
        pos: ChunkPos::new(5, 5, 5).block(LocalPos::default()),
        cell: Cell::single(stone),
        fluid: BlockId::AIR,
    });
    engine.apply(LightEvent::Leave { pos });
    let left = engine.finish(3);
    assert_eq!(left.through, 3);
    assert!(
        left.chunks
            .iter()
            .any(|(at, light)| *at == pos && light.is_none()),
        "the departure is published"
    );
    assert!(engine.light().is_empty());
}
