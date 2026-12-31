//! The fluid layer in both meshers (ADR 0047): which faces show, that the greedy
//! mesh draws the reference's surface, the sizes of a still sea, the buckets and their order.

use std::collections::BTreeMap;

use proptest::prelude::*;

use super::fluid::{Body, fluid_type};
use super::unit_faces::unit_faces;
use super::{
    ChunkBuckets, ChunkMesh, Neighbourhood, PaddedChunk, mesh_greedy, mesh_known_empty, mesh_naive,
};
use crate::BlockId;
use crate::appearance::{BlockAppearance, BlockAppearances, FaceFlags, FaceTexture, FluidLook};
use crate::chunk::storage::ChunkStorage;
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

/// The capped fluid's flow texture.
const FLOW: u16 = 99;

/// A layer per face and per block kind; the capped fluid is translucent and has a flow texture,
/// the glowing one neither.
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
        flow: Some(FLOW),
        ..FluidLook::default()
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

/// Cells walled in on every side, so that nothing pulls their surface down.
fn walled(cells: &[([i32; 3], BlockId)]) -> Vec<([i32; 3], BlockId, BlockId)> {
    let mut all = Vec::new();
    for &(at, fluid) in cells {
        for x in -1..=1 {
            for z in -1..=1 {
                all.push(([at[0] + x, at[1], at[2] + z], CUBE, AIR));
            }
        }
        all.push((at, AIR, fluid));
    }
    all
}

/// A surface stands at its level's height, a cell under the same fluid is full, and sides end
/// at the surface with their texture cut, not squeezed.
#[test]
fn a_surface_stands_at_its_height() {
    let mut column = walled(&[
        ([5, 5, 5], CAPPED),
        ([5, 6, 5], CAPPED),
        ([9, 5, 5], capped(4, false)),
    ]);
    // The lower one of two shows a side.
    column.push(([5, 5, 6], AIR, AIR));
    // Open on one side, two cells of one level: their sides show.
    column.push(([9, 5, 6], AIR, capped(4, false)));
    column.push(([8, 5, 6], CUBE, AIR));
    column.push(([10, 5, 6], CUBE, AIR));
    let (naive, _) = meshes(&sample_cells(&column));
    let fluid = |at: usize| naive.blocks[at] != CUBE;
    let highest = |x: f32, below: f32| {
        naive
            .positions
            .iter()
            .enumerate()
            .filter(|&(at, p)| fluid(at) && (x..=x + 1.0).contains(&p[0]) && p[1] <= below)
            .map(|(_, p)| p[1])
            .fold(f32::MIN, f32::max)
    };
    assert_eq!(highest(5.0, 6.0), 6.0, "under the same fluid: full");
    assert_eq!(highest(5.0, 7.0), 6.875);
    assert_eq!(highest(9.0, 7.0), 5.4375);
    let mut sides = 0;
    for (at, position) in naive.positions.iter().enumerate() {
        if naive.normals[at][1] == 0.0 && fluid(at) && position[0] >= 9.0 {
            let v = naive.uvs[at][1];
            assert_eq!(v, 6.0 - position[1], "v runs down from the cell's top");
            assert_eq!(naive.textures[at].layer, FLOW, "a side flows");
            assert_eq!(naive.textures[at].flags.flow(), None, "down as it stands");
            sides += 1;
        }
    }
    assert_eq!(sides, 4, "the open side");
}

/// A stream along +X from a source, between two walls: each cell leans towards the next, they
/// meet at one height, the texture runs along it, and its end is lower still.
#[test]
fn a_stream_leans_and_runs_downhill() {
    let mut cells: Vec<([i32; 3], BlockId, BlockId)> = (0..8)
        .map(|i| ([5 + i, 5, 5], AIR, capped(i as u16, false)))
        .collect();
    for x in 4..14 {
        cells.extend([([x, 5, 4], CUBE, AIR), ([x, 5, 6], CUBE, AIR)]);
        cells.push(([x, 4, 5], CUBE, AIR));
    }
    cells.push(([4, 5, 5], CUBE, AIR));
    let (naive, greedy) = meshes(&sample_cells(&cells));
    let tops = |mesh: &ChunkMesh| -> Vec<usize> {
        (0..quads(mesh))
            .filter(|q| mesh.normals[q * 4][1] > 0.0 && mesh.blocks[q * 4] != CUBE)
            .collect()
    };
    assert_eq!((tops(&naive).len(), tops(&greedy).len()), (8, 8));
    // The lowest and highest corner of each cell, along the stream.
    let mut before = f32::MAX;
    for q in tops(&naive) {
        let corners = &naive.positions[q * 4..q * 4 + 4];
        let west = corners[0][0].min(corners[2][0]);
        let at =
            |x: f32| -> Vec<f32> { corners.iter().filter(|p| p[0] == x).map(|p| p[1]).collect() };
        let (upper, lower) = (at(west), at(west + 1.0));
        assert_eq!((upper[0], lower[0]), (upper[1], lower[1]), "level across");
        // A source weighs ten times: less than a sixteenth to its first neighbour.
        let source = naive.blocks[q * 4] == CAPPED;
        assert!(
            upper[0] > lower[0] || (source && upper[0] == lower[0]),
            "leans at {west}"
        );
        assert!(
            before == f32::MAX || before == upper[0],
            "a crack at {west}"
        );
        before = lower[0];
        let texture = naive.textures[q * 4];
        assert_eq!((texture.layer, texture.flags.flow()), (FLOW, Some(12)));
    }
    assert!(before > 5.0, "above the ground");
}

/// A flow's direction fits the flags beside the others, and replaces the fixed quarter turns.
#[test]
fn a_flow_direction_round_trips_through_the_flags() {
    let flags = FaceFlags::TINTED.with_quarter_turns(3);
    assert_eq!(flags.flow(), None);
    for direction in 0..16 {
        let flowing = flags.with_flow(direction);
        assert_eq!(flowing.flow(), Some(direction));
        assert_eq!(flowing.quarter_turns(), direction >> 2);
        assert!(flowing.contains(FaceFlags::TINTED));
        assert_eq!(flowing.with_flow(5), flags.with_flow(5));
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

/// Under a ceiling wide enough that no open surface meets it, a source fills its cell: neither a
/// film of air nor a surface against the ceiling. At the edge of a ceiling that lies on the water,
/// it stays level with the water around.
#[test]
fn a_fluid_under_a_ceiling_reaches_it() {
    let over = |ceiling: std::ops::Range<i32>, top: i32| {
        sample(move |p| match p.y {
            10 if ceiling.contains(&p.x) && ceiling.contains(&p.z) => (CUBE, AIR),
            4..10 => (AIR, CAPPED),
            10.. if p.y < top => (AIR, CAPPED),
            _ => (AIR, AIR),
        })
    };
    // Drowned, five wide: nothing of the fluid shows but the sea's own top and bottom.
    let (naive, greedy) = meshes(&over(8..13, 20));
    for mesh in [&naive, &greedy] {
        let tops = (0..quads(mesh)).filter(|q| mesh.normals[q * 4][1] > 0.0);
        let mut wet = tops.filter(|q| (4..36).contains(&mesh.blocks[q * 4].0));
        assert!(wet.all(|q| mesh.positions[q * 4][1] > 19.0));
    }
    // On the water: level all around it, its fluid at the top only where no open water meets it.
    let blocks = registry();
    let padded = over(8..13, 10);
    let body = Body {
        padded: &padded,
        registry: &blocks,
        kind: fluid_type(&blocks, CAPPED).unwrap(),
    };
    assert_eq!(body.corners([7, 9, 10]), [[14; 2]; 2]);
    assert_eq!(body.corners([8, 9, 10]), [[14; 2], [16; 2]]);
    assert_eq!(body.corners([10, 9, 10]), [[16; 2]; 2]);
    meshes(&padded);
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
    // Told at once, and the same as cell by cell.
    let blocks = registry();
    let kind = fluid_type(&blocks, CAPPED).unwrap();
    let body = Body {
        padded: &sea,
        registry: &blocks,
        kind,
    };
    for at in [[0, 19, 0], [31, 19, 31], [7, 19, 12]] {
        assert!(body.is_still(at));
        assert_eq!((body.corners(at), body.flow(at)), ([[14; 2]; 2], None));
    }
    assert!(!body.is_still([7, 18, 12]), "a deep cell is full");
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
        ..
    } = greedy.split_buckets(&registry(), &appearances());
    assert!(cutout.is_empty());
    // A fluid's faces are seen from both sides.
    assert_eq!((quads(&opaque), quads(&translucent)), (12, 36));
    assert_eq!(
        translucent.positions.len(),
        18 * 4,
        "over the same vertices"
    );
    assert!(translucent.blocks.iter().all(|&block| block == CAPPED));
    assert!(opaque.blocks.contains(&GLOWING));
    let drawn = drawn_order(&translucent);
    let fronts = drawn.iter().filter(|(_, _, front)| *front).count();
    assert_eq!(fronts, 18, "each face once from each side");
    in_blending_order(&drawn);
}

/// The quads of `mesh` in the order they are drawn: the way each faces as it is wound, how far
/// along that way it is, and whether that is the front its normal gives it.
fn drawn_order(mesh: &ChunkMesh) -> Vec<([i32; 3], f32, bool)> {
    let quads = mesh.indices.as_chunks::<6>().0.iter();
    let quads = quads.map(|quad| {
        let [a, b, c] = [quad[0], quad[1], quad[2]].map(|i| mesh.positions[i as usize]);
        let [u, v]: [[f32; 3]; 2] = [b, c].map(|p| std::array::from_fn(|k| p[k] - a[k]));
        let normal = mesh.normals[quad[0] as usize];
        let wound: f32 = (0..3)
            .map(|k| {
                normal[k] * (u[(k + 1) % 3] * v[(k + 2) % 3] - u[(k + 2) % 3] * v[(k + 1) % 3])
            })
            .sum();
        let front = wound > 0.0;
        let faces = normal.map(|along| if front { along } else { -along });
        let along = (0..3).map(|k| faces[k] * a[k]).sum();
        (faces.map(|along| along as i32), along, front)
    });
    quads.collect()
}

/// Of the quads facing one way, the farther along it is drawn the later; those facing down come
/// first and those facing up last.
fn in_blending_order(drawn: &[([i32; 3], f32, bool)]) {
    let mut last: BTreeMap<[i32; 3], f32> = BTreeMap::new();
    for &(faces, along, _) in drawn {
        if let Some(before) = last.insert(faces, along) {
            assert!(before < along, "{faces:?}: {before} then {along}");
        }
    }
    let ends = [drawn.first(), drawn.last()].map(|end| end.map(|&(faces, ..)| faces));
    assert_eq!(ends, [Some([0, -1, 0]), Some([0, 1, 0])]);
}

/// A block whose look is translucent goes with the fluids, in one order with them, and shows its
/// fronts alone: a cube's far sides are not seen through its near ones.
#[test]
fn a_translucent_block_blends_from_its_front_alone() {
    let translucent = (0..37).map(|id| BlockId(id) == PASSABLE).collect();
    let looks = appearances().with_translucent(translucent);
    let cells = [
        ([2, 2, 2], CUBE, AIR),
        ([5, 5, 5], AIR, CAPPED),
        ([9, 9, 9], PASSABLE, AIR),
        ([13, 13, 13], AIR, CAPPED),
    ];
    let (_, greedy) = meshes(&sample_cells(&cells));
    let buckets = greedy.split_buckets(&registry(), &looks);
    assert!(buckets.cutout.is_empty());
    assert!(buckets.opaque.blocks.iter().all(|&block| block == CUBE));
    let drawn = drawn_order(&buckets.translucent);
    assert_eq!(drawn.len(), 6 + 2 * 12);
    in_blending_order(&drawn);
    let of_the_block = |quad: &&[u32; 6]| buckets.translucent.blocks[quad[0] as usize] == PASSABLE;
    let quads = buckets.translucent.indices.as_chunks::<6>().0;
    assert_eq!(quads.iter().filter(of_the_block).count(), 6, "no back face");
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(48))]

    /// Two cells of one fluid side by side agree on the corners they share, whatever stands
    /// around: a surface never cracks, nor at a chunk's border.
    #[test]
    fn neighbours_agree_on_their_corners(states in prop::collection::vec(0_u16..40, 48)) {
        let registry = registry();
        // Four by three columns, on both sides of the border at x = 32.
        let padded = sample(|p| {
            let (x, y, z) = (p.x - 30, p.y - 5, p.z - 5);
            if !(0..4).contains(&x) || !(0..3).contains(&z) || !(0..4).contains(&y) {
                return (AIR, AIR);
            }
            match states[(x + 4 * z + 12 * y) as usize] {
                state @ 0..16 => (AIR, BlockId(CAPPED.0 + state)),
                16..20 => (AIR, GLOWING),
                20..28 => (CUBE, AIR),
                28..32 => (HALF, CAPPED),
                _ => (AIR, AIR),
            }
        });
        let kind = fluid_type(&registry, CAPPED).unwrap();
        let body = Body { padded: &padded, registry: &registry, kind };
        let holds = |p| fluid_type(&registry, padded.fluid(p)) == Some(kind);
        for y in 5..8 {
            for z in 5..8 {
                for x in 30..32 {
                    // Only cells whose surroundings the sample holds.
                    let (here, east, south) = ([x, y, z], [x + 1, y, z], [x, y, z + 1]);
                    if !holds(here) {
                        continue;
                    }
                    let own = body.corners(here);
                    if body.is_still(here) {
                        prop_assert_eq!(own, [[body.level(here).unwrap(); 2]; 2]);
                        prop_assert_eq!(body.flow(here), None);
                    }
                    if x < 31 && holds(east) {
                        prop_assert_eq!(own[1], body.corners(east)[0], "{:?}", here);
                    }
                    if holds(south) {
                        let other = body.corners(south);
                        prop_assert_eq!([own[0][1], own[1][1]], [other[0][0], other[1][0]]);
                    }
                }
            }
        }
    }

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
            // A ceiling over the middle of it, beside the scattered blocks.
            let block = match hash(p, 1) % 8 {
                _ if p.y == corner[1] + 4 && (p.x + p.z).rem_euclid(8) < 5 => CUBE,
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
