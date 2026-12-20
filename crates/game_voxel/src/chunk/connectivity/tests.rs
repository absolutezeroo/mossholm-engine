use proptest::prelude::*;

use super::*;
use crate::registry::{AIR_NAME, BlockDef, BlockFlags};

fn registry() -> BlockRegistry {
    let def = |name: &str, flags| BlockDef {
        name: name.to_owned(),
        flags,
        color: [0; 3],
    };
    BlockRegistry::new(vec![
        def(AIR_NAME, BlockFlags::default()),
        def("t:stone", BlockFlags::SOLID.union(BlockFlags::OPAQUE)),
        // Solid but see-through (glass, leaves).
        def("t:glass", BlockFlags::SOLID),
    ])
    .unwrap()
}

const STONE: BlockId = BlockId(1);
const GLASS: BlockId = BlockId(2);

fn chunk(open: impl Fn(u16, u16, u16) -> bool) -> ChunkStorage {
    ChunkStorage::from_fn(|at| {
        if open(at.x(), at.y(), at.z()) {
            BlockId::AIR
        } else {
            STONE
        }
    })
}

/// Which pairs of faces a brute force reaches: from each face's open cells, a flood.
fn brute(open: &[bool]) -> FaceConnectivity {
    let side = 32;
    let on = |i: usize, face: Face| {
        let (x, z, y) = (i % side, i / side % side, i / (side * side));
        match face {
            Face::NegX => x == 0,
            Face::PosX => x == side - 1,
            Face::NegY => y == 0,
            Face::PosY => y == side - 1,
            Face::NegZ => z == 0,
            Face::PosZ => z == side - 1,
        }
    };
    let mut bits = 0;
    for a in Face::ALL {
        let mut seen = vec![false; open.len()];
        let mut stack: Vec<usize> = (0..open.len()).filter(|&i| open[i] && on(i, a)).collect();
        for &i in &stack {
            seen[i] = true;
        }
        while let Some(i) = stack.pop() {
            let (x, z, y) = (i % side, i / side % side, i / (side * side));
            let mut next = Vec::new();
            if x > 0 {
                next.push(i - 1);
            }
            if x < side - 1 {
                next.push(i + 1);
            }
            if z > 0 {
                next.push(i - side);
            }
            if z < side - 1 {
                next.push(i + side);
            }
            if y > 0 {
                next.push(i - side * side);
            }
            if y < side - 1 {
                next.push(i + side * side);
            }
            for n in next {
                if open[n] && !seen[n] {
                    seen[n] = true;
                    stack.push(n);
                }
            }
        }
        for b in Face::ALL {
            if a != b && (0..open.len()).any(|i| seen[i] && on(i, b)) {
                bits |= pair_bit(a as usize, b as usize);
            }
        }
    }
    FaceConnectivity(bits)
}

#[test]
fn the_fifteen_pairs_have_fifteen_bits() {
    let mut all = 0_u16;
    for a in 0..6 {
        for b in a + 1..6 {
            let bit = pair_bit(a, b);
            assert_eq!(bit.count_ones(), 1);
            assert_eq!(all & bit, 0, "({a}, {b})");
            assert_eq!(bit, pair_bit(b, a));
            all |= bit;
        }
    }
    assert_eq!(all, FaceConnectivity::ALL.bits());
}

#[test]
fn air_sees_everywhere_and_stone_nowhere() {
    let registry = registry();
    let of = |id| face_connectivity(&ChunkStorage::Uniform(id), None, &registry);
    assert_eq!(of(BlockId::AIR), FaceConnectivity::ALL);
    assert_eq!(of(STONE), FaceConnectivity::NONE);
    // See-through solids let sight pass.
    assert_eq!(of(GLASS), FaceConnectivity::ALL);
    assert!(FaceConnectivity::NONE.connects(Face::NegX, Face::NegX));
}

/// A wall across the chunk at x = 16 parts west from east; a tube from the bottom to the top
/// through stone joins only those two faces; a sealed pocket joins none.
#[test]
fn a_wall_parts_its_sides_and_a_tube_joins_its_ends() {
    let registry = registry();
    let wall = face_connectivity(&chunk(|x, _, _| x != 16), None, &registry);
    assert!(!wall.connects(Face::NegX, Face::PosX));
    assert!(wall.connects(Face::NegX, Face::NegY) && wall.connects(Face::PosX, Face::PosZ));
    assert!(wall.connects(Face::NegY, Face::PosY));
    let tube = face_connectivity(&chunk(|x, _, z| (x, z) == (5, 9)), None, &registry);
    assert_eq!(
        tube,
        FaceConnectivity::from_bits(pair_bit(Face::NegY as usize, Face::PosY as usize))
    );
    let inside = |v: u16| (10..20).contains(&v);
    let pocket = face_connectivity(
        &chunk(|x, y, z| inside(x) && inside(y) && inside(z)),
        None,
        &registry,
    );
    assert_eq!(pocket, FaceConnectivity::NONE);
}

/// A second layer of air reads as the first part's cell.
#[test]
fn a_second_layer_of_air_reads_as_the_first() {
    let registry = registry();
    let blocks = chunk(|x, _, _| x != 16);
    let air = ChunkStorage::Uniform(BlockId::AIR);
    assert_eq!(
        face_connectivity(&blocks, Some(&air), &registry),
        face_connectivity(&blocks, None, &registry)
    );
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(24))]

    /// The flood equals a brute force on random caves: open spheres in stone.
    #[test]
    fn the_flood_equals_a_brute_force(
        spheres in proptest::collection::vec((0_i32..32, 0_i32..32, 0_i32..32, 1_i32..9), 0..10)
    ) {
        let open = |x: u16, y: u16, z: u16| spheres.iter().any(|&(cx, cy, cz, r)| {
            let (dx, dy, dz) = (i32::from(x) - cx, i32::from(y) - cy, i32::from(z) - cz);
            dx * dx + dy * dy + dz * dz <= r * r
        });
        let blocks = chunk(open);
        let cells: Vec<bool> = (0..CHUNK_VOLUME)
            .map(|i| {
                let at = LocalPos::from_index(i as u16).unwrap();
                open(at.x(), at.y(), at.z())
            })
            .collect();
        prop_assert_eq!(face_connectivity(&blocks, None, &registry()), brute(&cells));
    }
}
