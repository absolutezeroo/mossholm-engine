//! The sizes of known chunks' meshes, pinned.

use super::*;

/// How many quads each mesher makes of three fixed terrains: exact, so held like a golden
/// (`reports/Performance regression tooling.md`, stage 1). A change is a change of the
/// GPU's load per chunk (a merge rule lost multiplies the greedy quads): intended, with
/// its reason in the commit, or a regression. `(terrain, naive quads, greedy quads)`.
const MESH_SIZE_GOLDEN: &[(&str, usize, usize)] = &[
    // One grass top: the greedy mesher merges the whole layer.
    ("flat", 1024, 1),
    ("bumpy", 8704, 6592),
    // Every tunnel face has its own AO corners: nothing merges.
    ("tunnels", 18432, 18432),
    // Branches on stone (stems tapering 6 to 4, limbs along x and z),
    // drawn as boxes: a straight segment is one box through its cell (its four sides), and
    // merges with the next as wide; the stone merges into one quad.
    ("branches", 3152, 721),
];

#[test]
fn mesh_sizes_are_pinned() {
    let (registry, appearances) = (registry(), appearances());
    // Heights 8 to 23 from a fixed column hash: steps, side faces, AO strips.
    let bumpy_height = |x: i32, z: i32| {
        let h = (x.wrapping_mul(73_856_093) ^ z.wrapping_mul(19_349_663)).rem_euclid(16);
        8 + h
    };
    // A stem every 8 blocks on stone, tapering from 6 to 4, a limb along +x at y 14 and
    // one along -z at y 12, each thinning to 1.
    let branches = |p: BlockPos| {
        let (cx, cz) = (p.x.rem_euclid(8), p.z.rem_euclid(8));
        let taper = |from: i32| u16::try_from(from).unwrap_or(1);
        if p.y < 8 {
            STONE
        } else if cx == 3 && cz == 3 && p.y < 16 {
            coral(taper(6 - (p.y - 8) / 3))
        } else if p.y == 14 && cz == 3 && (4..7).contains(&cx) {
            coral(taper(7 - cx))
        } else if p.y == 12 && cx == 3 && (0..3).contains(&cz) {
            coral(taper(cz + 1))
        } else {
            BlockId::AIR
        }
    };
    let terrains: [(&str, Box<dyn Fn(BlockPos) -> BlockId>); 4] = [
        (
            "flat",
            Box::new(|p: BlockPos| match p.y {
                ..15 => STONE,
                15 => GRASS,
                _ => BlockId::AIR,
            }),
        ),
        (
            "bumpy",
            Box::new(move |p: BlockPos| {
                let top = bumpy_height(p.x, p.z);
                if p.y < top {
                    STONE
                } else if p.y == top {
                    GRASS
                } else {
                    BlockId::AIR
                }
            }),
        ),
        (
            "tunnels",
            Box::new(|p: BlockPos| {
                let open = [p.x, p.y, p.z]
                    .iter()
                    .filter(|c| c.rem_euclid(4) == 0)
                    .count();
                if open >= 2 { BlockId::AIR } else { STONE }
            }),
        ),
        ("branches", Box::new(branches)),
    ];
    let measured: Vec<(&str, usize, usize)> = terrains
        .iter()
        .map(|(name, block)| {
            let padded = PaddedChunk::sample(ChunkPos::new(0, 0, 0), block);
            let naive = mesh_naive(&padded, &registry, &appearances);
            let greedy = mesh_greedy(&padded, &registry, &appearances);
            (*name, quads(&naive), quads(&greedy))
        })
        .collect();
    for row in &measured {
        println!("{row:?}");
    }
    assert_eq!(
        measured, MESH_SIZE_GOLDEN,
        "the mesh sizes changed: see the printed table"
    );
}
