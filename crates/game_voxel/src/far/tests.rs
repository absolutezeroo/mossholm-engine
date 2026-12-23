use std::collections::BTreeMap;

use proptest::prelude::*;

use super::*;
use crate::appearance::BlockAppearances;
use crate::mesher::{SurfaceSlice, mesh_surface_tile};

const A: BlockId = BlockId(1);
const B: BlockId = BlockId(2);

fn tile(heights: &[i16], blocks: &[BlockId]) -> SurfaceTile {
    SurfaceTile::from_fn(|sx, sz| {
        let i = sx + TILE_SAMPLES * sz;
        Top {
            height: heights[i % heights.len()],
            block: blocks[i % blocks.len()],
        }
    })
}

fn key(level: u8) -> TileKey {
    TileKey::new(level, -3, 2).unwrap()
}

/// Tiles exist only at far view levels and inside the world; a block column's tile is found
/// with Euclidean division, negative coordinates included.
#[test]
fn keys_are_bounded_and_found_from_negative_columns() {
    assert!(TileKey::new(0, 0, 0).is_none());
    assert!(TileKey::new(MAX_TILE_LEVEL + 1, 0, 0).is_none());
    // Level 4: 512 blocks a tile, 64 tiles across the world from -32 to 31.
    assert!(TileKey::new(4, -64, 0).is_some());
    assert!(TileKey::new(4, 63, 0).is_some());
    assert!(TileKey::new(4, 64, 0).is_none());
    assert!(TileKey::new(4, -65, 0).is_none());
    let key = TileKey::containing(1, -1, 64).unwrap();
    assert_eq!((key.x(), key.z()), (-1, 1));
    assert_eq!(key.origin(), (-64, 64));
    assert_eq!(key.sample_column(1, 2), (-62, 68));
    assert_eq!((key.cell(), key.span()), (2, 64));
}

/// A coarse sample keeps the higher top; a column with no block never wins.
#[test]
fn the_highest_top_wins_and_empty_columns_never_do() {
    let low = Top {
        height: 3,
        block: A,
    };
    let high = Top {
        height: 9,
        block: B,
    };
    assert_eq!(low.highest(high), high);
    assert_eq!(high.highest(low), high);
    assert_eq!(high.highest(Top::EMPTY), high);
    assert_eq!(Top::EMPTY.highest(low), low);
}

/// Each malformed field is its own typed error; nothing panics.
#[test]
fn malformed_tiles_are_typed_errors() {
    let bytes = tile(&[5], &[A, B]).encode();
    assert_eq!(SurfaceTile::decode(&[]), Err(TileDecodeError::Truncated));
    let mut wrong = bytes.clone();
    wrong[0] = 9;
    assert_eq!(
        SurfaceTile::decode(&wrong),
        Err(TileDecodeError::Version(9))
    );
    let mut high = bytes.clone();
    high[1..3].copy_from_slice(&(WORLD_MAX_Y as i16).to_le_bytes());
    assert_eq!(SurfaceTile::decode(&high), Err(TileDecodeError::Height));
    let mut index = bytes.clone();
    *index.last_mut().unwrap() = 7;
    assert_eq!(SurfaceTile::decode(&index), Err(TileDecodeError::Index));
    let mut long = bytes.clone();
    long.push(0);
    assert_eq!(SurfaceTile::decode(&long), Err(TileDecodeError::Trailing));
    let mut empty_palette = bytes;
    let at = 1 + TILE_SAMPLE_COUNT * 2;
    empty_palette[at..at + 2].copy_from_slice(&0_u16.to_le_bytes());
    assert_eq!(
        SurfaceTile::decode(&empty_palette),
        Err(TileDecodeError::Palette(0))
    );
    assert_eq!(
        SurfaceTile::decode_compressed(&[1, 2, 3]),
        Err(TileDecodeError::Compression)
    );
}

fn heights() -> impl Strategy<Value = Vec<i16>> {
    prop::collection::vec(-40_i16..40, TILE_SAMPLE_COUNT)
}

fn blocks() -> impl Strategy<Value = Vec<BlockId>> {
    prop::collection::vec(
        prop_oneof![
            Just(BlockId::AIR),
            Just(A),
            Just(B),
            (3_u16..400).prop_map(BlockId)
        ],
        TILE_SAMPLE_COUNT,
    )
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]

    /// Every tile round-trips, raw and compressed, its palette narrow or wide.
    #[test]
    fn tiles_round_trip(heights in heights(), blocks in blocks()) {
        let tile = tile(&heights, &blocks);
        prop_assert_eq!(&SurfaceTile::decode(&tile.encode()).unwrap(), &tile);
        prop_assert_eq!(&SurfaceTile::decode_compressed(&tile.encode_compressed()).unwrap(), &tile);
        prop_assert!(tile.encode().len() <= MAX_ENCODED_TILE_LEN);
    }

    /// Arbitrary bytes never panic, raw or compressed.
    #[test]
    fn arbitrary_bytes_never_panic(bytes in prop::collection::vec(any::<u8>(), 0..7000)) {
        let _ = SurfaceTile::decode(&bytes);
        let _ = SurfaceTile::decode_compressed(&bytes);
    }

    /// A tile of ours with some bytes changed or its end cut (audit A38): refused, or a tile
    /// that round-trips and that the client can mesh.
    #[test]
    fn damaged_tiles_are_refused_or_drawn(
        heights in heights(),
        blocks in blocks(),
        changes in prop::collection::vec((any::<prop::sample::Index>(), any::<u8>()), 1..5),
        cut in prop::option::of(any::<prop::sample::Index>()),
    ) {
        let whole = tile(&heights, &blocks);
        for (mut bytes, compressed) in [(whole.encode(), false), (whole.encode_compressed(), true)] {
            for (at, value) in &changes {
                *at.get_mut(&mut bytes) = *value;
            }
            if let Some(cut) = cut {
                bytes.truncate(cut.index(bytes.len()));
            }
            let read = if compressed {
                SurfaceTile::decode_compressed(&bytes)
            } else {
                SurfaceTile::decode(&bytes)
            };
            if let Ok(read) = read {
                prop_assert_eq!(&SurfaceTile::decode(&read.encode()).unwrap(), &read);
                let _ = mesh_surface_tile(&read, key(1), &BlockAppearances::default());
            }
        }
    }

    /// The mesh is the tile's surface, watertight: its tops cover each drawn sample once, at
    /// its height; between two drawn neighbours the side faces cover exactly their height
    /// difference, on the higher one's side, or where full chunks may end both go down to the
    /// skirt; the border goes down at least 32 blocks under the lowest sample, to the bottom of a
    /// slice; every position lies inside its slice. Failed before: the border stopped a sample
    /// under the lowest one, so a cliff between two tiles showed a gap, and so did the edge of
    /// the full chunks wherever their ground is lower than the tile's samples (audit A66).
    #[test]
    fn the_mesh_is_watertight(heights in heights(), blocks in blocks(), level in 1_u8..=4) {
        let tile = tile(&heights, &blocks);
        let key = key(level);
        let slices = mesh_surface_tile(&tile, key, &BlockAppearances::default());
        let surface = Surface::of(&slices, key);
        let lowest = tile.tops().iter().filter(|top| top.block != BlockId::AIR);
        let lowest = lowest.map(|top| i32::from(top.height) + 1).min().unwrap_or(0);
        let skirt = lowest - key.cell();
        let foot = (lowest - 32).div_euclid(key.span()) * key.span();
        // Samples between two lines where full chunks may end.
        let chunk = if level <= 2 { 32 / key.cell() as usize } else { TILE_SAMPLES };
        for along in 0..TILE_SAMPLES {
            for (axis, edge, top) in [
                ('x', 0, tile.get(0, along)),
                ('x', TILE_SAMPLES, tile.get(TILE_SAMPLES - 1, along)),
                ('z', 0, tile.get(along, 0)),
                ('z', TILE_SAMPLES, tile.get(along, TILE_SAMPLES - 1)),
            ] {
                let expected =
                    (top.block != BlockId::AIR).then_some(i32::from(top.height) + 1 - foot);
                let covered = surface.borders.get(&(axis, edge, along)).copied();
                prop_assert_eq!(covered, expected, "border {} {} {}", axis, edge, along);
            }
        }
        for sz in 0..TILE_SAMPLES {
            for sx in 0..TILE_SAMPLES {
                let top = tile.get(sx, sz);
                let drawn = top.block != BlockId::AIR;
                let expected = drawn.then_some(i32::from(top.height) + 1);
                prop_assert_eq!(surface.tops.get(&(sx, sz)).copied(), expected, "top at {:?}", (sx, sz));
                for (dx, dz, face) in [(1_isize, 0_isize, 'x'), (0, 1, 'z')] {
                    let (nx, nz) = (sx as isize + dx, sz as isize + dz);
                    if nx >= TILE_SAMPLES as isize || nz >= TILE_SAMPLES as isize {
                        continue;
                    }
                    let other = tile.get(nx as usize, nz as usize);
                    if !drawn || other.block == BlockId::AIR {
                        continue;
                    }
                    let (a, b) = (i32::from(top.height), i32::from(other.height));
                    let covered = surface.sides.get(&(sx, sz, face)).copied().unwrap_or(0);
                    let edge = if face == 'x' { nx } else { nz } as usize;
                    let expected = if edge.is_multiple_of(chunk) {
                        a + b + 2 - 2 * skirt
                    } else {
                        (a - b).abs()
                    };
                    prop_assert_eq!(covered, expected, "edge {:?} {}", (sx, sz), face);
                }
            }
        }
        for slice in &slices {
            for p in &slice.mesh.positions {
                prop_assert!(p.iter().all(|c| (0.0..=32.0).contains(c)), "{:?}", p);
            }
        }
    }
}

/// A flat tile of one block is one top quad and its four skirts, one quad each, and under them
/// one wall a side; where full chunks may end inside it, a quad each way.
#[test]
fn a_flat_tile_is_one_top_and_four_skirts() {
    let quads = |height: i16, level: u8| -> Vec<(i32, usize)> {
        let flat = tile(&[height], &[A]);
        let slices = mesh_surface_tile(&flat, key(level), &BlockAppearances::default());
        for slice in &slices {
            assert!(slice.mesh.light.iter().all(|l| *l == [0, 0, 0, 255]));
            assert!(slice.mesh.ao.iter().all(|&ao| ao == 3));
        }
        let count = |slice: &SurfaceSlice| (slice.slice, slice.mesh.indices.len() / 6);
        slices.iter().map(count).collect()
    };
    // Level 3: the skirts from 41 to 33, the walls from there to 0: no slice more.
    assert_eq!(quads(40, 3), [(0, 5 + 4)]);
    // From 8 to 0, then a slice more: 32 blocks under the ground is below it.
    assert_eq!(quads(7, 3), [(-1, 4), (0, 5)]);
    // Level 1: one line inside along each axis; the walls from 6 to -64 cross two slices.
    assert_eq!(quads(7, 1), [(-1, 4), (0, 5 + 4 + 4)]);
}

/// A tile taller than its span is cut into slices, each within `0..=32`.
#[test]
fn a_tall_tile_is_cut_into_slices() {
    // Level 1: 64 blocks a slice; a cliff from 0 to 150 crosses three.
    let slices = mesh_surface_tile(
        &SurfaceTile::from_fn(|sx, _| Top {
            height: if sx < 16 { 0 } else { 150 },
            block: A,
        }),
        key(1),
        &BlockAppearances::default(),
    );
    let indices: Vec<i32> = slices.iter().map(|s| s.slice).collect();
    assert_eq!(indices, [-1, 0, 1, 2]);
}

/// What a mesh draws, back in blocks: each sample's top height, and per edge between a sample
/// and its +x or +z neighbour, the side faces' total height on that edge; the same on the tile's
/// border, by axis, edge (0 or 32) and sample along it.
struct Surface {
    tops: BTreeMap<(usize, usize), i32>,
    sides: BTreeMap<(usize, usize, char), i32>,
    borders: BTreeMap<(char, usize, usize), i32>,
}

impl Surface {
    fn of(slices: &[SurfaceSlice], key: TileKey) -> Self {
        let mut tops = BTreeMap::new();
        let mut sides: BTreeMap<(usize, usize, char), i32> = BTreeMap::new();
        let mut borders: BTreeMap<(char, usize, usize), i32> = BTreeMap::new();
        for slice in slices {
            let base = slice.slice * key.span();
            let mesh = &slice.mesh;
            for quad in 0..mesh.positions.len() / 4 {
                let corners = &mesh.positions[quad * 4..quad * 4 + 4];
                let normal = mesh.normals[quad * 4];
                let min = |i: usize| corners.iter().map(|c| c[i]).fold(f32::MAX, f32::min);
                let max = |i: usize| corners.iter().map(|c| c[i]).fold(f32::MIN, f32::max);
                let block_y = |y: f32| base + (y * key.cell() as f32).round() as i32;
                if normal[1] > 0.5 {
                    for z in min(2) as usize..max(2) as usize {
                        for x in min(0) as usize..max(0) as usize {
                            assert!(tops.insert((x, z), block_y(min(1))).is_none(), "two tops");
                        }
                    }
                } else if normal[1].abs() < 0.5 {
                    let height = block_y(max(1)) - block_y(min(1));
                    let (axis, run) = if normal[0].abs() > 0.5 {
                        (0, 2)
                    } else {
                        (2, 0)
                    };
                    let plane = min(axis) as isize;
                    // The edge between samples plane - 1 and plane, keyed by the lower one.
                    let lower = plane - 1;
                    if lower < 0 || plane >= TILE_SAMPLES as isize {
                        let axis = if axis == 0 { 'x' } else { 'z' };
                        for along in min(run) as usize..max(run) as usize {
                            *borders.entry((axis, plane as usize, along)).or_default() += height;
                        }
                        continue;
                    }
                    for along in min(run) as usize..max(run) as usize {
                        let k = if axis == 0 {
                            (lower as usize, along, 'x')
                        } else {
                            (along, lower as usize, 'z')
                        };
                        *sides.entry(k).or_default() += height;
                    }
                }
            }
        }
        Self {
            tops,
            sides,
            borders,
        }
    }
}
