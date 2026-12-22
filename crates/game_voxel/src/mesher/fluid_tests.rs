//! The fluid layer in both meshers (ADR 0047, water step W3): which faces show, that the greedy
//! mesh draws the reference's surface, the sizes of a still sea, the buckets and their order.

use std::collections::BTreeMap;

use proptest::prelude::*;

use super::unit_faces::unit_faces;
use super::{
    ChunkBuckets, ChunkMesh, Neighbourhood, PaddedChunk, mesh_greedy, mesh_known_empty, mesh_naive,
};
use crate::appearance::{BlockAppearance, BlockAppearances, FaceFlags, FaceTexture, FluidLook};
use crate::chunk::storage::{BlockId, ChunkStorage};
use crate::fluid::test_registry::{CAPPED, CUBE, GLOWING, HALF, PASSABLE, registry};
use crate::light::ChunkCells;
use crate::spatial::coords::{BlockPos, ChunkPos, LocalPos};
use crate::spatial::raycast::Face;

const ORIGIN: ChunkPos = ChunkPos::new(0, 0, 0);
const AIR: BlockId = BlockId::AIR;

/// The capped fluid at `level`, falling or not (the test registry's state order).
const fn capped(level: u16, falling: bool) -> BlockId {
    BlockId(CAPPED.0 + level + if falling { 8 } else { 0 })
}

/// A layer per face and per block kind; the capped fluid is translucent, the glowing one not.
fn appearances() -> BlockAppearances {
    let kind = |id: u16| match id {
        4..20 => 4,
        20..36 => 5,
        36 => 6,
        other => other,
    };
    let look = |id: u16| BlockAppearance {
        faces: std::array::from_fn(|face| FaceTexture {
            layer: kind(id) * 10 + face as u16,
            flags: FaceFlags::default(),
        }),
        tint: [100, 150, 250],
        random_rotation: [false; 6],
    };
    let translucent = FluidLook {
        translucent: true,
        fog_color: [5, 5, 51],
        fog_distance: 60,
    };
    BlockAppearances::new((0..37).map(look).collect()).with_fluids(
        (0..37)
            .map(|id| (4..20).contains(&id).then_some(translucent))
            .collect(),
    )
}

/// The padded sample of the origin chunk where `cell` gives each block and fluid.
fn sample(cell: impl Fn(BlockPos) -> (BlockId, BlockId)) -> PaddedChunk {
    let layer = |second: bool| {
        Neighbourhood::collect(ORIGIN, |chunk| {
            Some(ChunkStorage::from_fn(|local| {
                let (block, fluid) = cell(chunk.block(local));
                if second { fluid } else { block }
            }))
        })
    };
    PaddedChunk::from_neighbourhood(&layer(false).borrowed()).with_fluids(&layer(true).borrowed())
}

fn sample_cells(cells: &[([i32; 3], BlockId, BlockId)]) -> PaddedChunk {
    let cells: BTreeMap<[i32; 3], (BlockId, BlockId)> = cells
        .iter()
        .map(|&(at, block, fluid)| (at, (block, fluid)))
        .collect();
    sample(|p| cells.get(&[p.x, p.y, p.z]).copied().unwrap_or((AIR, AIR)))
}

fn quads(mesh: &ChunkMesh) -> usize {
    mesh.indices.len() / 6
}

/// Both meshes, checked to draw the same unit faces.
fn meshes(padded: &PaddedChunk) -> (ChunkMesh, ChunkMesh) {
    let (registry, looks) = (registry(), appearances());
    let naive = mesh_naive(padded, &registry, &looks);
    let greedy = mesh_greedy(padded, &registry, &looks);
    let (drawn, expected) = (unit_faces(&greedy, &looks), unit_faces(&naive, &looks));
    assert_eq!(drawn.len(), expected.len());
    let different = drawn.iter().zip(&expected).find(|(a, b)| a != b);
    assert_eq!(different, None, "the first face that differs");
    assert!(quads(&greedy) <= quads(&naive));
    (naive, greedy)
}

/// The quads of `mesh` that draw a fluid facing `face`.
fn fluid_faces(mesh: &ChunkMesh, face: Face) -> usize {
    let normal = face.offset().map(|c| c as f32);
    (0..quads(mesh))
        .filter(|q| mesh.normals[q * 4] == normal && (4..36).contains(&mesh.blocks[q * 4].0))
        .count()
}

/// ADR 0047's confirmation: a 2×2×2 block of fluid is its 24 outer faces, whatever the levels
/// of its cells; another fluid beside it keeps the faces between them.
#[test]
fn faces_between_two_cells_of_one_fluid_are_never_drawn() {
    let block = |fluid: fn(usize) -> BlockId| -> Vec<([i32; 3], BlockId, BlockId)> {
        (0..8)
            .map(|i| {
                let at = [i & 1, i >> 1 & 1, i >> 2].map(|c| c as i32 + 5);
                (at, AIR, fluid(i))
            })
            .collect()
    };
    assert_eq!(quads(&meshes(&sample_cells(&block(|_| CAPPED))).0), 24);
    let levels = block(|i| capped(i as u16, i % 2 == 0));
    assert_eq!(quads(&meshes(&sample_cells(&levels)).0), 24);
    let two = [([5, 5, 5], AIR, CAPPED), ([6, 5, 5], AIR, GLOWING)];
    assert_eq!(quads(&meshes(&sample_cells(&two)).0), 12);
}

/// A surface stands at its level's height, a cell under the same fluid is full, and sides end
/// at the surface with their texture cut, not squeezed.
#[test]
fn a_surface_stands_at_its_height() {
    let column = [
        ([5, 5, 5], AIR, CAPPED),
        ([5, 6, 5], AIR, CAPPED),
        ([9, 5, 5], AIR, capped(4, false)),
    ];
    let (naive, _) = meshes(&sample_cells(&column));
    let highest = |x: f32, below: f32| {
        naive
            .positions
            .iter()
            .filter(|p| (x..=x + 1.0).contains(&p[0]) && p[1] <= below)
            .map(|p| p[1])
            .fold(f32::MIN, f32::max)
    };
    assert_eq!(highest(5.0, 6.0), 6.0, "under the same fluid: full");
    assert_eq!(highest(5.0, 7.0), 6.875);
    assert_eq!(highest(9.0, 7.0), 5.4375);
    for (position, (normal, uv)) in naive
        .positions
        .iter()
        .zip(naive.normals.iter().zip(&naive.uvs))
    {
        if normal[1] == 0.0 && position[0] >= 9.0 {
            assert_eq!(uv[1], 6.0 - position[1], "v runs down from the cell's top");
        }
    }
}

/// A block hides the sides and the bottom it covers, from the next cell or from the fluid's
/// own; the ground under a sea stays drawn, and the surface under a block too.
#[test]
fn blocks_hide_what_they_cover_and_stay_drawn_themselves() {
    // On the ground, against a wall, under a ceiling.
    let cells = [
        ([5, 5, 5], AIR, CAPPED),
        ([5, 4, 5], CUBE, AIR),
        ([6, 5, 5], CUBE, AIR),
        ([5, 6, 5], CUBE, AIR),
    ];
    let (naive, _) = meshes(&sample_cells(&cells));
    let shown = Face::ALL.map(|face| (face, fluid_faces(&naive, face)));
    for (face, count) in shown {
        let hidden = matches!(face, Face::NegY | Face::PosX);
        assert_eq!(count, usize::from(!hidden), "{face:?}");
    }
    // The cubes keep all their faces but none between themselves.
    assert_eq!(quads(&naive), 3 * 6 + 4);
    // An opaque bottom half in the fluid covers its own bottom only: drawn once there.
    let (naive, _) = meshes(&sample_cells(&[([5, 5, 5], HALF, CAPPED)]));
    assert_eq!(fluid_faces(&naive, Face::NegY), 0);
    assert_eq!(fluid_faces(&naive, Face::PosY), 1);
    assert_eq!(quads(&naive), 6 + 5);
    // A block without faces to hide (passable) hides none.
    let (naive, _) = meshes(&sample_cells(&[([5, 5, 5], PASSABLE, CAPPED)]));
    assert_eq!(quads(&naive), 12);
}

/// The surface takes the open air's light, not its own cell's capped sky; an emitting fluid is
/// never darker than what it emits.
#[test]
fn fluids_are_lit_from_in_front_and_by_themselves() {
    let light_of = |fluid: BlockId| {
        let padded = sample_cells(&[([5, 5, 5], AIR, fluid)])
            .with_light(ORIGIN, |p| [0, 0, 0, if p.y > 5 { 15 } else { 3 }]);
        let (naive, _) = meshes(&padded);
        let top = naive.normals.iter().position(|n| n[1] > 0.0).unwrap();
        naive.light[top]
    };
    assert_eq!(light_of(CAPPED), [0, 0, 0, 255]);
    assert_eq!(light_of(GLOWING), [255, 255, 255, 255]);
}

/// What a sea costs (`perf/budgets.json`, `sea-surface-quads`): its surface over the whole
/// chunk is one quad under even light, whatever stands on the ground below, and its deep draws
/// nothing.
#[test]
fn a_still_sea_is_one_quad_a_chunk() {
    let sea = sample(|p| match p.y {
        ..4 => (CUBE, AIR),
        4..20 => (AIR, CAPPED),
        _ => (AIR, AIR),
    });
    let (naive, greedy) = meshes(&sea);
    assert_eq!(
        (
            fluid_faces(&naive, Face::PosY),
            fluid_faces(&greedy, Face::PosY)
        ),
        (1024, 1)
    );
    // The ground's top is the only other quad.
    assert_eq!(quads(&greedy), 2);
    let deep = sample(|_| (AIR, CAPPED));
    assert!(mesh_greedy(&deep, &registry(), &appearances()).is_empty());
}

/// [`mesh_known_empty`] knows the deep of a sea and its floor, and never a chunk with a
/// surface, a shore or another fluid against it.
#[test]
fn the_deep_of_a_sea_is_known_empty() {
    let (air, cube) = (ChunkStorage::Uniform(AIR), ChunkStorage::Uniform(CUBE));
    let (sea, flowing, other) = (
        ChunkStorage::Uniform(CAPPED),
        ChunkStorage::Uniform(capped(2, false)),
        ChunkStorage::Uniform(GLOWING),
    );
    let cells = |blocks, fluids| ChunkCells {
        blocks,
        seconds: None,
        fluids,
    };
    let deep = cells(&air, Some(&sea));
    let known = |below: ChunkCells<'_>, above: ChunkCells<'_>, side: ChunkCells<'_>| {
        let neighbour = |face: Face| match face {
            Face::NegY => below,
            Face::PosY => above,
            _ => side,
        };
        let known = mesh_known_empty(deep, &registry(), |face| Some(neighbour(face)));
        let hood = |fluids: bool| {
            Neighbourhood::collect(ORIGIN, |chunk| {
                let of = if chunk == ORIGIN {
                    deep
                } else {
                    let face = Face::ALL.into_iter().find(|&f| ORIGIN.adjacent(f) == chunk);
                    face.map_or(deep, neighbour)
                };
                if fluids { of.fluids } else { Some(of.blocks) }
            })
        };
        let padded = PaddedChunk::from_neighbourhood(&hood(false)).with_fluids(&hood(true));
        let empty = mesh_greedy(&padded, &registry(), &appearances()).is_empty();
        assert!(empty || !known, "never called empty with a face to draw");
        known
    };
    let (ground, open) = (cells(&cube, None), cells(&air, None));
    assert!(known(deep, deep, deep));
    assert!(known(ground, deep, ground));
    assert!(
        known(deep, cells(&air, Some(&flowing)), deep),
        "one type, any level"
    );
    assert!(!known(deep, open, deep), "a surface");
    assert!(
        !known(deep, ground, deep),
        "a surface under a ceiling shows from the side"
    );
    assert!(!known(deep, deep, open), "a shore");
    assert!(!known(cells(&air, Some(&other)), deep, deep));
    assert!(
        !mesh_known_empty(deep, &registry(), |_| None),
        "unknown neighbours"
    );
    // Air beside a sea draws nothing: its fluid layer decides, not its neighbours'.
    assert!(mesh_known_empty(open, &registry(), |_| Some(deep)));
}

/// Translucent fluids go to their own bucket, opaque ones with the terrain; blended quads are
/// ordered so that, seen from where their fronts are, the nearer is drawn later.
#[test]
fn translucent_fluids_split_off_in_blending_order() {
    let mut cells = vec![([2, 2, 2], CUBE, AIR), ([20, 2, 2], AIR, GLOWING)];
    for i in [0, 4, 8] {
        cells.push(([5 + i, 5 + i, 5 + i], AIR, CAPPED));
    }
    let (_, greedy) = meshes(&sample_cells(&cells));
    let ChunkBuckets {
        opaque,
        cutout,
        translucent,
    } = greedy.split_buckets(&registry(), &appearances());
    assert!(cutout.is_empty());
    assert_eq!((quads(&opaque), quads(&translucent)), (12, 18));
    assert!(translucent.blocks.iter().all(|&block| block == CAPPED));
    assert!(opaque.blocks.contains(&GLOWING));
    let mut last: BTreeMap<[i32; 3], f32> = BTreeMap::new();
    for q in 0..quads(&translucent) {
        let normal = translucent.normals[q * 4];
        let along: f32 = (0..3)
            .map(|k| normal[k] * translucent.positions[q * 4][k])
            .sum();
        if let Some(before) = last.insert(normal.map(|c| c as i32), along) {
            assert!(before < along, "{normal:?}: {before} then {along}");
        }
    }
    assert_eq!(
        translucent.normals.last(),
        Some(&[0.0, 1.0, 0.0]),
        "tops last"
    );
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(48))]

    /// Blocks and fluids at random (every pair the layers allow, levels and falling at random,
    /// lit at random), over the chunk's border too: the greedy mesh is the reference's.
    #[test]
    fn random_fluids_draw_the_reference_surface(
        seed in any::<u64>(),
        corner in prop::array::uniform3(prop::sample::select(vec![-1, 12, 26])),
        wet in 1_u64..8,
        even in any::<bool>(),
    ) {
        let hash = |p: BlockPos, salt: u64| {
            let mut h = seed ^ salt;
            for c in [p.x, p.y, p.z] {
                h = (h ^ (c as u64)).wrapping_mul(0x9e37_79b9_7f4a_7c15);
                h ^= h >> 29;
            }
            h
        };
        let padded = sample(|p| {
            let inside = [p.x, p.y, p.z]
                .iter()
                .zip(corner)
                .all(|(c, from)| (from..from + 8).contains(c));
            if !inside {
                return (AIR, AIR);
            }
            let block = match hash(p, 1) % 8 {
                0 => CUBE,
                1 => HALF,
                2 => PASSABLE,
                _ => AIR,
            };
            let fluid = match hash(p, 2) % 16 {
                _ if block == CUBE || hash(p, 3) % 8 >= wet => AIR,
                0..12 => CAPPED,
                12 | 13 => BlockId(CAPPED.0 + (hash(p, 4) % 16) as u16),
                _ => GLOWING,
            };
            (block, fluid)
        });
        let padded = padded.with_light(ORIGIN, |p| {
            if even { [0, 0, 0, 15] } else { std::array::from_fn(|i| (hash(p, 5) >> (8 * i)) as u8 % 16) }
        });
        meshes(&padded);
    }
}

/// `LocalPos` is what `Neighbourhood` splits positions into: the sample reads the layers where
/// they are written.
#[test]
fn the_sample_reads_the_fluid_layer_in_place() {
    let padded = sample_cells(&[([31, 0, 7], AIR, CAPPED), ([32, 0, 7], AIR, GLOWING)]);
    assert_eq!(padded.fluid([31, 0, 7]), CAPPED);
    assert_eq!(padded.fluid([32, 0, 7]), GLOWING);
    assert_eq!(padded.fluid([0, 0, 0]), AIR);
    assert!(LocalPos::new(31, 0, 7).is_some());
}
