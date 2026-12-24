//! The sample of a chunk and its border, its corners' light, and the chunks known empty without
//! meshing them.

use super::*;

/// A cell shown otherwise reads as if its chunk held that: in the chunk, on its border, in a
/// layer the chunks do without; nothing past the border.
#[test]
fn a_shown_cell_reads_as_if_it_were_there() {
    let chunk = ChunkPos::new(0, -1, 0);
    let sample = |stones: &[BlockPos], lamp: Option<BlockPos>| {
        PaddedChunk::sample(chunk, |p| {
            if stones.contains(&p) {
                STONE
            } else {
                BlockId::AIR
            }
        })
        .with_light(chunk, |p| {
            if lamp == Some(p) {
                [9, 0, 0, 0]
            } else {
                [0; 4]
            }
        })
    };
    let (inside, border) = (BlockPos::new(3, -20, 4), BlockPos::new(-1, 0, 32));
    let shown = |pos, first, light| ShownCell {
        pos,
        cell: Cell::single(first),
        fluid: BlockId::AIR,
        light,
    };
    let padded = sample(&[inside], None).showing(
        chunk,
        &[
            shown(inside, BlockId::AIR, [9, 0, 0, 0]),
            shown(border, STONE, [0; 4]),
            shown(BlockPos::new(3, 1, 4), STONE, [0; 4]),
            shown(BlockPos::new(-2, -20, 4), STONE, [0; 4]),
        ],
    );
    assert!(padded == sample(&[border], Some(inside)));

    let mixed = ShownCell {
        cell: Cell {
            first: STONE,
            second: GLASS,
        },
        fluid: UNKNOWN,
        ..shown(inside, STONE, [0; 4])
    };
    let padded = sample(&[], None).showing(chunk, &[mixed]);
    let (there, beside) = ([3, 12, 4], [4, 12, 4]);
    assert_eq!(
        (padded.cell(there), padded.fluid(there)),
        (mixed.cell, UNKNOWN)
    );
    let air = Cell::single(BlockId::AIR);
    assert_eq!(
        (padded.cell(beside), padded.fluid(beside)),
        (air, BlockId::AIR)
    );
}

proptest::proptest! {
    // Each case checks thousands of faces: a few cases suffice.
    #![proptest_config(proptest::prelude::ProptestConfig::with_cases(32))]
    /// The fused `corner_shading` gives exactly what `corner_aos` and `corner_lights`
    /// give, for every face of every cell of a random lit chunk (half the cells opaque,
    /// light levels 0 to 15 per channel), its borders included.
    #[test]
    fn fused_corner_shading_equals_the_reference(
        seed in proptest::prelude::any::<u64>(),
    ) {
        let hash = |p: BlockPos, salt: u64| {
            let mut h = seed ^ salt;
            for c in [p.x, p.y, p.z] {
                h = (h ^ (c as u64)).wrapping_mul(0x9e37_79b9_7f4a_7c15);
                h ^= h >> 29;
            }
            h
        };
        let chunk = ChunkPos::new(0, 0, 0);
        let padded = PaddedChunk::sample(chunk, |p| {
            if hash(p, 1) % 2 == 0 { STONE } else { BlockId::AIR }
        })
        .with_light(chunk, |p| {
            let h = hash(p, 2);
            std::array::from_fn(|i| ((h >> (8 * i)) % 16) as u8)
        });
        let opaque = |p: [i32; 3]| padded.get(p) == STONE;
        // The same blocks, every open cell at one light, the stone cells at random ones.
        let even_padded = PaddedChunk::sample(chunk, |p| {
            if hash(p, 1) % 2 == 0 { STONE } else { BlockId::AIR }
        })
        .with_light(chunk, |p| {
            if hash(p, 1) % 2 == 0 {
                let h = hash(p, 3);
                std::array::from_fn(|i| ((h >> (8 * i)) % 16) as u8)
            } else {
                [(seed % 16) as u8, 3, 9, 15]
            }
        });
        proptest::prop_assert!(even_padded.uniform_light(opaque).is_some());
        proptest::prop_assert!(padded.uniform_light(opaque).is_none());
        for axes in &FACES {
            for x in -1..=32 {
                for y in [-1, 0, 7, 31, 32] {
                    for z in [-1, 0, 13, 32] {
                        let front = [x, y, z];
                        // Every corner cell must lie in the 34³ sample.
                        let inside = (-1..=1).all(|su| (-1..=1).all(|sv| {
                            let c = add(front, add(scale(axes.u, su), scale(axes.v, sv)));
                            c.iter().all(|&k| (-1..=32).contains(&k))
                        }));
                        if !inside {
                            continue;
                        }
                        let fused = corner_shading(axes, front, opaque, &padded, None);
                        // The uniform shortcut on a sample whose open cells share one light,
                        // for a face's front cell, which is never opaque (the face would be
                        // hidden).
                        if !opaque(front) {
                        let even = corner_shading(axes, front, opaque, &even_padded, even_padded.uniform_light(opaque));
                        proptest::prop_assert_eq!(
                            even,
                            (corner_aos(axes, front, opaque), corner_lights(axes, front, opaque, &even_padded)),
                            "uniform {:?} at {:?}", axes.face, front
                        );
                        }
                        let reference = (
                            corner_aos(axes, front, opaque),
                            corner_lights(axes, front, opaque, &padded),
                        );
                        proptest::prop_assert_eq!(fused, reference, "{:?} at {:?}", axes.face, front);
                    }
                }
            }
        }
    }
}

/// The owned neighbourhood reads exactly what the world reads, at every cell of the
/// padded sample (and air past it), around a chunk with negative coordinates and with one
/// neighbour missing.
#[test]
fn neighbourhood_reads_like_the_world() {
    let center = ChunkPos::new(-1, 0, -3);
    let mut world: BTreeMap<ChunkPos, ChunkStorage> = BTreeMap::new();
    for (i, pos) in center.neighbourhood().into_iter().enumerate() {
        if i == 4 {
            continue; // one missing neighbour: air
        }
        let mut chunk = ChunkStorage::default();
        // A different block per chunk at its corners and centre, so a wrong index shows.
        for c in [
            [0, 0, 0],
            [31, 31, 31],
            [0, 31, 0],
            [31, 0, 31],
            [16, 16, 16],
        ] {
            let local = LocalPos::new(c[0], c[1], c[2]).unwrap();
            chunk.set(local, BlockId(1 + i as u16));
        }
        world.insert(pos, chunk);
    }
    let read_world = |p: BlockPos| {
        let (chunk, local) = p.split();
        world.get(&chunk).map_or(BlockId::AIR, |c| c.get(local))
    };
    let hood = Neighbourhood::collect(center, |pos| world.get(&pos).cloned());
    let borrowed = Neighbourhood::collect(center, |pos| world.get(&pos));
    let shared = Neighbourhood::collect(center, |pos| {
        world.get(&pos).cloned().map(std::sync::Arc::new)
    });
    assert_eq!(hood.center(), center);
    let origin = center.block(LocalPos::default());
    for y in -2..PADDED {
        for z in -2..PADDED {
            for x in -2..PADDED {
                let p = BlockPos::new(origin.x + x, origin.y + y, origin.z + z);
                assert_eq!(hood.block(p), read_world(p), "{p:?}");
                assert_eq!(borrowed.block(p), read_world(p), "{p:?}");
                assert_eq!(shared.block(p), read_world(p), "{p:?}");
            }
        }
    }
    let far = BlockPos::new(origin.x + 70, origin.y, origin.z);
    assert_eq!(hood.block(far), BlockId::AIR);
    // The non-generic sampling entry point, owned, shared or borrowed, reads what the
    // world reads.
    let expected = PaddedChunk::sample(center, read_world);
    assert!(PaddedChunk::from_neighbourhood(&hood.borrowed()) == expected);
    assert!(PaddedChunk::from_neighbourhood(&shared.borrowed()) == expected);
    assert!(PaddedChunk::from_neighbourhood(&borrowed) == expected);
}

/// `mesh_known_empty` on chunk (0,0,0) whose storage is `center`, with `faces` across its
/// 6 faces and `others` in its 20 edge and corner neighbours, checked against meshing it.
fn known_empty(center: ChunkStorage, faces: ChunkStorage, others: ChunkStorage) -> bool {
    let registry = registry();
    let origin = ChunkPos::new(0, 0, 0);
    let hood = Neighbourhood::collect(origin, |pos| {
        let manhattan = pos.x.abs() + pos.y.abs() + pos.z.abs();
        Some(match manhattan {
            0 => center.clone(),
            1 => faces.clone(),
            _ => others.clone(),
        })
    });
    let known = mesh_known_empty(dry(&center), &registry, |_| Some(dry(&faces)));
    let mesh = mesh_greedy(
        &PaddedChunk::from_neighbourhood(&hood.borrowed()),
        &registry,
        &appearances(&[]),
    );
    // Conservative: never "empty" for a chunk with faces.
    assert!(!known || mesh.is_empty(), "known empty but meshed");
    known
}

#[test]
fn uniform_chunks_known_empty_without_meshing() {
    let (air, stone, glass) = (
        ChunkStorage::Uniform(BlockId::AIR),
        ChunkStorage::Uniform(STONE),
        ChunkStorage::Uniform(GLASS),
    );
    let mut pocket = stone.clone();
    pocket.set(LocalPos::new(16, 16, 16).unwrap(), BlockId::AIR);
    // All air: empty whatever the neighbours hold.
    assert!(known_empty(air.clone(), stone.clone(), stone.clone()));
    assert!(known_empty(air.clone(), glass.clone(), air.clone()));
    // Buried opaque: only the face neighbours matter.
    assert!(known_empty(stone.clone(), stone.clone(), stone.clone()));
    assert!(known_empty(stone.clone(), stone.clone(), air.clone()));
    assert!(!known_empty(stone.clone(), air.clone(), stone.clone()));
    // A non-opaque face neighbour shows the faces behind it.
    assert!(!known_empty(stone.clone(), glass.clone(), stone.clone()));
    // Not uniform, or not opaque: meshed (glass in stone happens to be empty: conservative).
    assert!(!known_empty(pocket, stone.clone(), stone.clone()));
    assert!(!known_empty(glass, stone.clone(), stone.clone()));
    // A missing face neighbour reads as air.
    assert!(!mesh_known_empty(dry(&stone), &registry(), |_| None));
    // Unknown ids are opaque, as in the meshers.
    let unknown = ChunkStorage::Uniform(UNKNOWN);
    assert!(mesh_known_empty(dry(&unknown), &registry(), |_| Some(dry(
        &unknown
    ))));
}
