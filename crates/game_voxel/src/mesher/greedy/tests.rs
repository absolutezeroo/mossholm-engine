//! The greedy mesher against the naive one, face by face, what it merges and never merges, and the
//! size of its meshes.

mod buried;
mod counted;
mod lit;
mod merging;
mod sides;
mod sizes;

use super::*;
use crate::appearance::BlockAppearance;
use crate::light::Light;
use crate::mesher::fixtures::{OPAQUE, sample_blocks};
use crate::mesher::unit_faces::{UnitFace, unit_faces};
use crate::mesher::{ChunkBuckets, mesh_naive};
use crate::registry::BlockFlags;
use crate::spatial::coords::{BlockPos, ChunkPos, LocalPos};
use crate::spatial::face::Face;
use proptest::prelude::*;

const STONE: BlockId = BlockId(1);
/// Looks exactly like stone (another id): merges with it.
const STONE_TWIN: BlockId = BlockId(2);
/// Stone's textures and flags with another tint: never merges with stone.
const RED_STONE: BlockId = BlockId(3);
/// Tinted top, randomly rotated top and bottom, like the shipped packs' grass.
const GRASS: BlockId = BlockId(4);
/// Not opaque: hides nothing and darkens nothing.
const GLASS: BlockId = BlockId(5);
/// A bottom slab, opaque: drawn as its box, hides only the face under it.
const SLAB: BlockId = BlockId(6);
/// Stairs (two boxes), opaque: hide their bottom and their back.
const STAIRS: BlockId = BlockId(7);
/// Past the end of the registry and of the appearances: opaque, missing texture.
const UNKNOWN: BlockId = BlockId(99);
/// Leaves (ADR 0022 stage D): the glass's look, in the cutout bucket.
const LEAVES: BlockId = BlockId(8);

/// Two branching types, `test:coral` then `test:vine`, radius 1 to 8 each
/// (`fixtures::shaped_registry_with_branches`).
const fn coral(radius: u16) -> BlockId {
    BlockId(8 + radius)
}

const fn vine(radius: u16) -> BlockId {
    BlockId(16 + radius)
}

const PALETTE: [BlockId; 13] = [
    STONE,
    STONE_TWIN,
    RED_STONE,
    GRASS,
    GLASS,
    SLAB,
    STAIRS,
    UNKNOWN,
    LEAVES,
    coral(3),
    coral(8),
    vine(2),
    vine(5),
];

fn registry() -> BlockRegistry {
    crate::mesher::fixtures::shaped_registry_with_branches(
        &[
            ("test:stone", OPAQUE, None),
            ("test:stone_twin", OPAQUE, None),
            ("test:red_stone", OPAQUE, None),
            ("test:grass", OPAQUE, None),
            ("test:glass", BlockFlags::SOLID, None),
            (
                "test:slab",
                OPAQUE,
                Some(vec![crate::shape::Box16 {
                    min: [0; 3],
                    max: [16, 8, 16],
                }]),
            ),
            (
                "test:stairs",
                OPAQUE,
                Some(vec![
                    crate::shape::Box16 {
                        min: [0; 3],
                        max: [16, 8, 16],
                    },
                    crate::shape::Box16 {
                        min: [0, 8, 8],
                        max: [16, 16, 16],
                    },
                ]),
            ),
            // ADR 0022 stage D: leaves, looking exactly like the glass, in the cutout bucket.
            (
                "test:leaves",
                BlockFlags::SOLID.union(BlockFlags::CUTOUT),
                None,
            ),
        ],
        &["test:coral", "test:vine"],
    )
}

fn appearances() -> BlockAppearances {
    let plain = |layer: u16| FaceTexture {
        layer,
        flags: FaceFlags::default(),
    };
    let mut rotating = [false; 6];
    rotating[Face::PosY as usize] = true;
    rotating[Face::NegY as usize] = true;
    // A layer per face, so a face drawn with another face's data shows.
    let stone = BlockAppearance {
        faces: std::array::from_fn(|i| plain(10 + i as u16)),
        tint: [255; 3],
        random_rotation: rotating,
    };
    let red_stone = BlockAppearance {
        tint: [200, 40, 40],
        ..stone
    };
    let mut grass = BlockAppearance {
        faces: [plain(20); 6],
        tint: [90, 180, 60],
        random_rotation: rotating,
    };
    grass.faces[Face::PosY as usize] = FaceTexture {
        layer: 21,
        flags: FaceFlags::TINTED,
    };
    grass.faces[Face::NegY as usize] = plain(22);
    let glass = BlockAppearance {
        faces: [plain(1); 6],
        ..BlockAppearance::MISSING
    };
    let slab = BlockAppearance {
        faces: std::array::from_fn(|i| plain(30 + i as u16)),
        tint: [180, 170, 160],
        random_rotation: rotating,
    };
    let stairs = BlockAppearance {
        faces: std::array::from_fn(|i| plain(40 + i as u16)),
        ..slab
    };
    // Branches: upright layers 50 + face (coral) and 80 + face (vine), lying along x 60
    // and 90, lying along z 70 and 100.
    let looks = |base: u16| BlockAppearance {
        faces: std::array::from_fn(|i| plain(base + i as u16)),
        ..BlockAppearance::MISSING
    };
    let mut blocks = vec![
        BlockAppearance::MISSING,
        stone,
        stone,
        red_stone,
        grass,
        glass,
        slab,
        stairs,
        glass,
    ];
    let mut lying = vec![None; blocks.len()];
    for (upright, along_x, along_z) in [(50, 60, 70), (80, 90, 100)] {
        for _ in 1..=8 {
            blocks.push(looks(upright));
            lying.push(Some(Box::new([looks(along_x), looks(along_z)])));
        }
    }
    BlockAppearances::new(blocks).with_lying(lying)
}

/// The layers of the quads whose centre satisfies `at`.
fn layers_where(mesh: &ChunkMesh, at: impl Fn([f32; 3]) -> bool) -> Vec<u16> {
    (0..quads(mesh))
        .filter(|quad| {
            let corners = &mesh.positions[quad * 4..quad * 4 + 4];
            let centre =
                std::array::from_fn(|axis| corners.iter().map(|c| c[axis]).sum::<f32>() / 4.0);
            at(centre)
        })
        .map(|quad| mesh.textures[quad * 4].layer)
        .collect()
}

fn quads(mesh: &ChunkMesh) -> usize {
    mesh.positions.len() / 4
}

/// Meshes `chunk` of a world made of `blocks` (world positions, air elsewhere) with both
/// meshers, and checks that the greedy mesh draws exactly the naive one: same unit faces
/// with the same attributes (`unit_faces` also checks the winding), never more quads.
/// Returns (naive, greedy).
fn assert_same_surface(chunk: ChunkPos, blocks: &[([i32; 3], BlockId)]) -> (ChunkMesh, ChunkMesh) {
    let padded = sample_blocks(chunk, blocks);
    let (registry, appearances) = (registry(), appearances());
    let naive = mesh_naive(&padded, &registry, &appearances);
    let greedy = mesh_greedy(&padded, &registry, &appearances);
    assert_same_faces(
        &unit_faces(&greedy, &appearances),
        &unit_faces(&naive, &appearances),
    );
    assert!(quads(&greedy) <= quads(&naive));
    assert_same_from_afar(padded, &registry, appearances);
    (naive, greedy)
}

/// `looks`, the holes of the leaves closed from afar.
fn filled_leaves(looks: BlockAppearances) -> BlockAppearances {
    let last = usize::from(LEAVES.0);
    looks.with_filled_afar((0..=last).map(|id| id == last).collect())
}

/// The two meshers agree on `padded` with the leaves' holes closed too, from afar then everywhere.
fn assert_same_from_afar(padded: PaddedChunk, registry: &BlockRegistry, looks: BlockAppearances) {
    let looks = filled_leaves(looks);
    let mut padded = padded.from_afar(&looks);
    for everywhere in [false, true] {
        if everywhere {
            padded = padded.filled_everywhere(&looks);
        }
        let naive = mesh_naive(&padded, registry, &looks);
        let greedy = mesh_greedy(&padded, registry, &looks);
        assert_same_faces(&unit_faces(&greedy, &looks), &unit_faces(&naive, &looks));
        assert!(quads(&greedy) <= quads(&naive));
    }
}

/// Equal sorted face lists, with a short report of the differences instead of two dumps
/// of thousands of faces.
fn assert_same_faces(greedy: &[UnitFace], naive: &[UnitFace]) {
    if greedy == naive {
        return;
    }
    let only_in = |a: &[UnitFace], b: &[UnitFace]| -> Vec<UnitFace> {
        a.iter()
            .filter(|f| b.binary_search(f).is_err())
            .take(4)
            .cloned()
            .collect()
    };
    panic!(
        "greedy draws {} unit faces, naive {}\nonly in greedy: {:#?}\nonly in naive: {:#?}",
        greedy.len(),
        naive.len(),
        only_in(greedy, naive),
        only_in(naive, greedy),
    );
}

/// World positions of chunk (0, 0, 0) are its local positions.
const ORIGIN: ChunkPos = ChunkPos::new(0, 0, 0);

fn stone_at(positions: impl IntoIterator<Item = [i32; 3]>) -> Vec<([i32; 3], BlockId)> {
    positions.into_iter().map(|p| (p, STONE)).collect()
}

/// Every cell of the box `min..max` (exclusive), x fastest.
fn cuboid(min: [i32; 3], max: [i32; 3]) -> impl Iterator<Item = [i32; 3]> {
    (min[1]..max[1]).flat_map(move |y| {
        (min[2]..max[2]).flat_map(move |z| (min[0]..max[0]).map(move |x| [x, y, z]))
    })
}

/// Ground with a wall, a pit and a pillar: AO gradients at their feet only merge into
/// strips along the wall, and the open ground around still merges.
#[test]
fn ground_with_wall_pit_and_pillar() {
    let mut blocks: Vec<_> = cuboid([-1, 3, -1], [33, 4, 33])
        .filter(|p| !(10..13).contains(&p[0]) || !(20..24).contains(&p[2]))
        .map(|p| (p, GRASS))
        .collect();
    blocks.extend(stone_at(cuboid([4, 4, 8], [22, 6, 9])));
    blocks.extend(stone_at(cuboid([28, 4, 28], [29, 9, 29])));
    let (naive, greedy) = assert_same_surface(ORIGIN, &blocks);
    assert!(quads(&greedy) * 10 < quads(&naive), "{}", quads(&greedy));
}

/// Stairs climbing along +X, then along -Z: every face direction and AO strips on steps.
#[test]
fn stairs() {
    let mut blocks = Vec::new();
    for step in 0..8 {
        blocks.extend(stone_at(cuboid([4 + step, 0, 2], [5 + step, step + 1, 10])));
        blocks.extend(stone_at(cuboid(
            [14, 0, 20 - step],
            [22, step + 1, 21 - step],
        )));
    }
    assert_same_surface(ORIGIN, &blocks);
}

#[test]
fn glass_and_unknown_blocks() {
    let mut blocks = stone_at(cuboid([0, 0, 0], [16, 2, 16]));
    blocks.extend(cuboid([2, 2, 2], [6, 5, 3]).map(|p| (p, GLASS)));
    blocks.extend(cuboid([8, 2, 2], [12, 3, 6]).map(|p| (p, UNKNOWN)));
    blocks.extend([([3, 2, 6], GLASS), ([3, 3, 6], UNKNOWN), ([9, 3, 9], GLASS)]);
    let (_, greedy) = assert_same_surface(ORIGIN, &blocks);
    assert!(greedy.blocks.contains(&UNKNOWN) && greedy.blocks.contains(&GLASS));
}

/// A chunk with negative coordinates, blocks on all six borders and in its neighbours:
/// border faces are culled and darkened by the neighbours, and blocks of the one-block
/// shell add occlusion but no faces.
#[test]
fn chunk_borders_with_neighbours() {
    let chunk = ChunkPos::new(-1, -2, 3);
    let origin = chunk.block(LocalPos::default());
    let world = |p: [i32; 3]| [origin.x + p[0], origin.y + p[1], origin.z + p[2]];
    // A fixed pattern over the chunk's edges and the cells just past them.
    let blocks: Vec<_> = cuboid([-2; 3], [34; 3])
        .filter(|p| p.iter().any(|&c| !(2..30).contains(&c)))
        .filter(|p| (p[0] * 7 + p[1] * 3 + p[2] * 5).rem_euclid(5) < 2)
        .map(|p| (world(p), PALETTE[(p[0] + 2 * p[2]).rem_euclid(6) as usize]))
        .collect();
    assert_same_surface(chunk, &blocks);
    // Only the shell: occlusion and nothing to mesh.
    let shell: Vec<_> = blocks
        .iter()
        .copied()
        .filter(|(p, _)| {
            let local = [p[0] - origin.x, p[1] - origin.y, p[2] - origin.z];
            local.iter().any(|&c| !(0..32).contains(&c))
        })
        .collect();
    let (naive, greedy) = assert_same_surface(chunk, &shell);
    assert!(naive.is_empty() && greedy.is_empty());
}

#[test]
fn face_keys_round_trip() {
    let texture = FaceTexture {
        layer: 0xbeef,
        flags: FaceFlags(0xa5),
    };
    let lights = [[255, 0, 17, 34], [1, 2, 3, 4], [0; 4], [255; 4]];
    let key = FaceKey::new(texture, [1, 2, 3], [3, 0, 2, 1], lights, [false; 2]);
    assert_eq!(key.texture(), texture);
    assert_eq!(key.aos(), [3, 0, 2, 1]);
    assert_eq!(key.lights(), lights);
    assert_ne!(
        key,
        FaceKey::new(texture, [1, 2, 4], [3, 0, 2, 1], lights, [false; 2])
    );
    // So does the mesh each is drawn in.
    for bucket in [[true, false], [false, true]] {
        let other = FaceKey::new(texture, [1, 2, 3], [3, 0, 2, 1], lights, bucket);
        assert_ne!(key, other);
        assert_eq!((other.texture(), other.aos()), (key.texture(), key.aos()));
    }
    // Light alone keeps two faces apart (ADR 0042).
    assert_ne!(
        key,
        FaceKey::new(texture, [1, 2, 3], [3, 0, 2, 1], [[255; 4]; 4], [false; 2])
    );
}

/// Random blocks of the palette in an 8³ box at a corner or in the middle of a chunk
/// (crossing into the neighbours at a corner), at a random density.
fn random_box() -> impl Strategy<Value = (ChunkPos, Vec<([i32; 3], BlockId)>)> {
    (
        prop::sample::select(vec![ORIGIN, ChunkPos::new(-1, -2, 3)]),
        prop::array::uniform3(prop::sample::select(vec![-1, 12, 26])),
        0u32..=100,
        prop::collection::vec((0u32..100, 0..PALETTE.len()), 512),
    )
        .prop_map(|(chunk, corner, density, cells)| {
            let origin = chunk.block(LocalPos::default());
            let blocks = cuboid([0; 3], [8; 3])
                .zip(cells)
                .filter(|&(_, (roll, _))| roll < density)
                .map(|(p, (_, kind))| {
                    let world = [
                        origin.x + corner[0] + p[0],
                        origin.y + corner[1] + p[1],
                        origin.z + corner[2] + p[2],
                    ];
                    (world, PALETTE[kind])
                })
                .collect();
            (chunk, blocks)
        })
}

/// A 12 × 12 heightmap (heights 0..6) of one block kind per column, at the chunk's low
/// corner (crossing into the neighbours): terrain-like steps, AO strips and merges.
fn random_terrain() -> impl Strategy<Value = (ChunkPos, Vec<([i32; 3], BlockId)>)> {
    (
        prop::sample::select(vec![ORIGIN, ChunkPos::new(-1, -2, 3)]),
        prop::collection::vec((0i32..6, 0..PALETTE.len()), 144),
    )
        .prop_map(|(chunk, columns)| {
            let origin = chunk.block(LocalPos::default());
            let mut blocks = Vec::new();
            for (i, (height, kind)) in columns.into_iter().enumerate() {
                let (x, z) = (i as i32 % 12 - 2, i as i32 / 12 - 2);
                for y in -1..height {
                    let world = [origin.x + x, origin.y + y, origin.z + z];
                    blocks.push((world, PALETTE[kind]));
                }
            }
            (chunk, blocks)
        })
}

/// A light field like the engine's: each lamp (world cell, colour levels) one level less
/// per cell of Manhattan distance, the largest per channel; sky 15 from world `y` 4 up.
fn lit_field(lamps: &[([i32; 3], [u8; 3])]) -> impl Fn(BlockPos) -> Light + '_ {
    move |p: BlockPos| {
        let mut light = [0, 0, 0, if p.y >= 4 { 15 } else { 0 }];
        for &(at, color) in lamps {
            let distance = (p.x - at[0]).abs() + (p.y - at[1]).abs() + (p.z - at[2]).abs();
            let fall = u8::try_from(distance.min(15)).unwrap();
            for (channel, level) in light.iter_mut().zip(color) {
                *channel = (*channel).max(level.saturating_sub(fall));
            }
        }
        light
    }
}

/// [`assert_same_surface`] with the light of `lamps` (ADR 0042).
fn assert_same_lit_surface(
    chunk: ChunkPos,
    blocks: &[([i32; 3], BlockId)],
    lamps: &[([i32; 3], [u8; 3])],
) -> (ChunkMesh, ChunkMesh) {
    let padded = sample_blocks(chunk, blocks).with_light(chunk, lit_field(lamps));
    let (registry, appearances) = (registry(), appearances());
    let naive = mesh_naive(&padded, &registry, &appearances);
    let greedy = mesh_greedy(&padded, &registry, &appearances);
    assert_same_faces(
        &unit_faces(&greedy, &appearances),
        &unit_faces(&naive, &appearances),
    );
    assert!(quads(&greedy) <= quads(&naive));
    assert_same_flat(sample_blocks(chunk, blocks).with_light(chunk, lit_field(lamps)));
    assert_same_from_afar(padded, &registry, appearances);
    (naive, greedy)
}

/// The two meshers agree on `padded` under a flat light too, where each face has one light and no
/// darkened corner. Returns the greedy mesh.
fn assert_same_flat(padded: PaddedChunk) -> ChunkMesh {
    let padded = padded.with_flat_light();
    let (registry, appearances) = (registry(), appearances());
    let naive = mesh_naive(&padded, &registry, &appearances);
    let greedy = mesh_greedy(&padded, &registry, &appearances);
    assert_same_faces(
        &unit_faces(&greedy, &appearances),
        &unit_faces(&naive, &appearances),
    );
    assert!(greedy.ao.iter().all(|&ao| ao == 3));
    let quads = greedy.light.chunks(4);
    assert!(
        quads
            .into_iter()
            .all(|q| q.iter().all(|light| *light == q[0]))
    );
    greedy
}

/// A wall on the ground darkens its foot and cuts the ground in strips. Under a flat light the
/// same faces are drawn, their corners open, in fewer quads; and each keeps the light of the cell
/// it looks into.
#[test]
fn a_flat_light_draws_the_same_faces_in_fewer_quads() {
    let mut blocks: Vec<_> = cuboid([-1, 3, -1], [33, 4, 33])
        .map(|p| (p, GRASS))
        .collect();
    blocks.extend(stone_at(cuboid([4, 4, 8], [22, 6, 9])));
    let (naive, smooth) = assert_same_surface(ORIGIN, &blocks);
    let flat = assert_same_flat(sample_blocks(ORIGIN, &blocks));
    assert!(
        smooth.ao.iter().any(|&ao| ao < 3),
        "the wall's foot is dark"
    );
    assert!(quads(&flat) < quads(&smooth), "{}", quads(&flat));
    let cells = |mesh: &ChunkMesh| unit_faces(mesh, &appearances()).len();
    assert_eq!(cells(&flat), cells(&naive));

    // One lamp over an even ground: a smooth light changes along a face, a flat one never does.
    let ground: Vec<_> = blocks[..34 * 34].to_vec();
    let lit =
        sample_blocks(ORIGIN, &ground).with_light(ORIGIN, lit_field(&[([9, 5, 9], [12, 0, 0])]));
    let flat = assert_same_flat(lit);
    let over = flat.positions.iter().zip(&flat.normals).zip(&flat.light);
    let brightest = over
        .filter(|((_, normal), _)| normal[1] > 0.0)
        .map(|(_, light)| light[0])
        .max();
    assert_eq!(brightest, Some(11 * 17), "the cell under the lamp");
}

fn random_lamps() -> impl Strategy<Value = Vec<([i32; 3], [u8; 3])>> {
    prop::collection::vec(
        (
            (-4i32..36, -4i32..12, -4i32..36),
            (0u8..=15, 0u8..=15, 0u8..=15),
        )
            .prop_map(|((x, y, z), (r, g, b))| ([x, y, z], [r, g, b])),
        0..4,
    )
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]

    #[test]
    fn random_boxes_draw_the_naive_surface((chunk, blocks) in random_box()) {
        assert_same_surface(chunk, &blocks);
    }

    /// ADR 0042: with coloured lamps and a sky, the greedy mesh draws exactly the naive
    /// one, light included (lamps placed in chunk-local cells of the origin chunk).
    #[test]
    fn random_lit_terrain_draws_the_naive_surface(
        (chunk, blocks) in random_terrain(),
        lamps in random_lamps(),
    ) {
        let origin = chunk.block(LocalPos::default());
        let lamps: Vec<([i32; 3], [u8; 3])> = lamps
            .into_iter()
            .map(|(at, color)| ([origin.x + at[0], origin.y + at[1], origin.z + at[2]], color))
            .collect();
        assert_same_lit_surface(chunk, &blocks, &lamps);
    }

    #[test]
    fn random_terrain_draws_the_naive_surface((chunk, blocks) in random_terrain()) {
        assert_same_surface(chunk, &blocks);
    }
}
