use std::collections::BTreeMap;

use proptest::prelude::*;

use super::*;
use crate::appearance::{BlockAppearance, BlockAppearances, FaceFlags, FaceTexture, FluidLook};
use crate::mesher::{SeenBottom, SurfaceSlice, mesh_surface_tile};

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
    // The last index: only the thicknesses and the gaps come after.
    let at = bytes.len() - 2 * TILE_SAMPLE_COUNT - 1;
    index[at] = 7;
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

/// What a sample may hold under its top is one of three forms, its ground in the world: any other
/// is refused in bytes, and not kept from a caller.
#[test]
fn what_cannot_lie_under_a_top_is_refused() {
    let top = |height: i16, block| Top { height, block };
    let ground = WORLD_MIN_Y as i16;
    let hanging = Under::hanging(2, 3, B);
    assert_eq!(hanging.ground(top(9, A)), Some((8, top(4, B))));
    assert_eq!(Under::seen_through(B).ground(top(9, A)), None);
    for (thickness, gap, block) in [
        (0, 3, B),
        (2, 0, B),
        (256, 1, B),
        (1, 256, B),
        (2, 3, BlockId::AIR),
    ] {
        assert_eq!(Under::hanging(thickness, gap, block), Under::NOTHING);
    }
    let kept = |top, under| SurfaceTile::from_samples(|_, _| (top, under)).under(0, 0);
    assert_eq!(kept(top(ground + 5, A), hanging), hanging);
    assert_eq!(kept(top(ground + 4, A), hanging), Under::NOTHING);
    assert_eq!(
        kept(top(9, BlockId::AIR), Under::seen_through(B)),
        Under::NOTHING
    );

    let tile = SurfaceTile::from_samples(|_, _| (top(ground + 5, A), hanging));
    let whole = tile.encode();
    let (thickness, gap) = (
        whole.len() - 2 * TILE_SAMPLE_COUNT,
        whole.len() - TILE_SAMPLE_COUNT,
    );
    for (at, value) in [(thickness, 0), (gap, 0), (gap, 4)] {
        let mut bytes = whole.clone();
        bytes[at] = value;
        assert_eq!(
            SurfaceTile::decode(&bytes),
            Err(TileDecodeError::Under),
            "{at}: {value}"
        );
    }
}

fn unders() -> impl Strategy<Value = Vec<Under>> {
    let under = prop_oneof![
        3 => Just(Under::NOTHING),
        1 => (0_u16..400).prop_map(|block| Under::seen_through(BlockId(block))),
        3 => (1..30, 1..30, 1_u16..400)
            .prop_map(|(thickness, gap, block)| Under::hanging(thickness, gap, BlockId(block))),
    ];
    prop::collection::vec(under, TILE_SAMPLE_COUNT)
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
    fn tiles_round_trip(heights in heights(), blocks in blocks(), unders in unders()) {
        let tops = tile(&heights, &blocks);
        let tile = SurfaceTile::from_samples(|x, z| (tops.get(x, z), unders[x + TILE_SAMPLES * z]));
        prop_assert_eq!(&SurfaceTile::decode(&tile.encode()).unwrap(), &tile);
        prop_assert_eq!(&SurfaceTile::decode_compressed(&tile.encode_compressed().unwrap()).unwrap(), &tile);
        prop_assert!(tile.encode().len() <= MAX_ENCODED_TILE_LEN);
    }

    /// Arbitrary bytes never panic, raw or compressed.
    #[test]
    fn arbitrary_bytes_never_panic(bytes in prop::collection::vec(any::<u8>(), 0..MAX_ENCODED_TILE_LEN + 9)) {
        let _ = SurfaceTile::decode(&bytes);
        let _ = SurfaceTile::decode_compressed(&bytes);
    }

    /// A tile of ours with some bytes changed or its end cut: refused, or a tile
    /// that round-trips and that the client can mesh.
    #[test]
    fn damaged_tiles_are_refused_or_drawn(
        heights in heights(),
        blocks in blocks(),
        unders in unders(),
        changes in prop::collection::vec((any::<prop::sample::Index>(), any::<u8>()), 1..5),
        cut in prop::option::of(any::<prop::sample::Index>()),
    ) {
        let tops = tile(&heights, &blocks);
        let whole = SurfaceTile::from_samples(|x, z| (tops.get(x, z), unders[x + TILE_SAMPLES * z]));
        for (mut bytes, compressed) in [(whole.encode(), false), (whole.encode_compressed().unwrap(), true)] {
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
    /// its height; each side of a drawn sample goes from its top down to its neighbour's, or,
    /// beside a hole and where full chunks may end, to the skirt under the tile's lowest sample;
    /// on the tile's border it goes on at least 32 blocks under that sample, to the bottom of a
    /// slice; each in one piece, and nothing else is drawn; every position lies inside its
    /// slice. Failed before: the border stopped a sample under the lowest one, so a cliff
    /// between two tiles showed a gap, and so did the edge of the full chunks wherever their
    /// ground is lower than the tile's samples.
    #[test]
    fn the_mesh_is_watertight(heights in heights(), blocks in blocks(), level in 1_u8..=4) {
        let tile = tile(&heights, &blocks);
        let key = key(level);
        let slices = mesh_surface_tile(&tile, key, &BlockAppearances::default());
        let surface = Surface::of(&slices, key);
        // The height each sample is drawn up to.
        let up = |sx: usize, sz: usize| {
            let top = tile.get(sx, sz);
            (top.block != BlockId::AIR).then(|| i32::from(top.height) + 1)
        };
        let samples = || (0..TILE_SAMPLES).flat_map(|z| (0..TILE_SAMPLES).map(move |x| (x, z)));
        let tops: BTreeMap<_, _> = samples()
            .filter_map(|(x, z)| Some(((x, z), up(x, z)?)))
            .collect();
        prop_assert_eq!(&surface.tops, &tops);
        let lowest = tops.values().min().copied().unwrap_or(0);
        let skirt = lowest - key.cell();
        let foot = (lowest - 32).div_euclid(key.span()) * key.span();
        // Samples between two lines where full chunks may end.
        let chunk = if level <= 2 { 32 / key.cell() as usize } else { TILE_SAMPLES };
        let mut sides = BTreeMap::new();
        for (&(x, z), &top) in &tops {
            for (dx, dz) in SIDES {
                let beside = x
                    .checked_add_signed(dx)
                    .zip(z.checked_add_signed(dz))
                    .filter(|&(x, z)| x < TILE_SAMPLES && z < TILE_SAMPLES);
                // The line between the two samples, counted in samples from the tile's edge.
                let line = if dx == 0 { z + usize::from(dz > 0) } else { x + usize::from(dx > 0) };
                let bottom = match beside {
                    None => foot,
                    Some(_) if line.is_multiple_of(chunk) => skirt,
                    Some((x, z)) => up(x, z).unwrap_or(skirt),
                };
                if bottom < top {
                    sides.insert((x, z, (dx, dz)), (bottom, top));
                }
            }
        }
        prop_assert_eq!(&surface.sides, &sides);
        for slice in &slices {
            for p in &slice.mesh.positions {
                prop_assert!(p.iter().all(|c| (0.0..=32.0).contains(c)), "{:?}", p);
            }
        }
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(48))]

    /// Where tops hang, the ground is drawn as if nothing hung over it; and each cell of a slab
    /// shows on a side when neither the column nor the slab beside covers it, or where a full
    /// chunk may be, once; nothing else is drawn.
    #[test]
    fn what_hangs_is_a_slab_over_whole_ground(
        ground in prop::collection::vec(0_i32..12, TILE_SAMPLE_COUNT),
        slabs in prop::collection::vec(prop::option::of((1_i32..5, 1_i32..9)), TILE_SAMPLE_COUNT),
        level in 1_u8..=4,
    ) {
        let at = |x: usize, z: usize| x + TILE_SAMPLES * z;
        let hung = SurfaceTile::from_samples(|x, z| {
            let ground = ground[at(x, z)];
            match slabs[at(x, z)] {
                Some((thickness, gap)) => (
                    Top { height: (ground + gap + thickness) as i16, block: B },
                    Under::hanging(thickness, gap, A),
                ),
                None => (Top { height: ground as i16, block: A }, Under::NOTHING),
            }
        });
        let bare = SurfaceTile::from_fn(|x, z| Top { height: ground[at(x, z)] as i16, block: A });
        let looks = BlockAppearances::default();
        let key = key(level);
        let of = |tile: &SurfaceTile, block: BlockId| Surface::cells(&mesh_surface_tile(tile, key, &looks), key, block);
        prop_assert_eq!(of(&hung, A), of(&bare, A));

        // The cells a sample's slab fills, `None` without one.
        let slab = |x: usize, z: usize| {
            let low = ground[at(x, z)] + slabs[at(x, z)]?.1 + 1;
            Some(low..low + slabs[at(x, z)]?.0)
        };
        let chunk = if level <= 2 { 32 / key.cell() as usize } else { TILE_SAMPLES };
        let mut expected = BTreeMap::new();
        for (x, z) in (0..TILE_SAMPLES).flat_map(|z| (0..TILE_SAMPLES).map(move |x| (x, z))) {
            let Some(cells) = slab(x, z) else { continue };
            expected.insert((x, z, (0, 0), cells.end - 1), 1);
            for (dx, dz) in SIDES {
                let line = if dx == 0 { z + usize::from(dz > 0) } else { x + usize::from(dx > 0) };
                for y in cells.clone() {
                    let hidden = !line.is_multiple_of(chunk) && {
                        let (x, z) = (x.wrapping_add_signed(dx), z.wrapping_add_signed(dz));
                        y <= ground[at(x, z)] || slab(x, z).is_some_and(|cells| cells.contains(&y))
                    };
                    if !hidden {
                        expected.insert((x, z, (dx, dz), y), 1);
                    }
                }
            }
        }
        prop_assert_eq!(of(&hung, B), expected);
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

/// Towards the four neighbours of a sample.
const SIDES: [(isize, isize); 4] = [(-1, 0), (1, 0), (0, -1), (0, 1)];

/// What a mesh draws, back in blocks: each sample's top height, and per side of a sample (the way
/// its face looks) the heights it goes between.
struct Surface {
    tops: BTreeMap<(usize, usize), i32>,
    sides: BTreeMap<(usize, usize, (isize, isize)), (i32, i32)>,
}

/// A cell of a sample's face: the sample, the way it looks (nowhere sideways: up), its height.
type FaceCell = (usize, usize, (isize, isize), i32);

impl Surface {
    /// How many times the mesh draws each cell of the faces of `block`.
    fn cells(slices: &[SurfaceSlice], key: TileKey, block: BlockId) -> BTreeMap<FaceCell, u32> {
        let mut cells = BTreeMap::new();
        for slice in slices {
            let base = slice.slice * key.span();
            let mesh = &slice.mesh;
            for quad in (0..mesh.positions.len() / 4).filter(|quad| mesh.blocks[quad * 4] == block)
            {
                let corners = &mesh.positions[quad * 4..quad * 4 + 4];
                let normal = mesh.normals[quad * 4];
                let min = |i: usize| corners.iter().map(|c| c[i]).fold(f32::MAX, f32::min);
                let max = |i: usize| corners.iter().map(|c| c[i]).fold(f32::MIN, f32::max);
                let block_y = |y: f32| base + (y * key.cell() as f32).round() as i32;
                let looks = (normal[0].round() as isize, normal[2].round() as isize);
                let samples = |axis: usize, looks: isize| match looks {
                    0 => min(axis) as usize..max(axis) as usize,
                    1 => max(axis) as usize - 1..max(axis) as usize,
                    _ => min(axis) as usize..min(axis) as usize + 1,
                };
                let heights = if looks == (0, 0) {
                    block_y(min(1)) - 1..block_y(min(1))
                } else {
                    block_y(min(1))..block_y(max(1))
                };
                for z in samples(2, looks.1) {
                    for x in samples(0, looks.0) {
                        for y in heights.clone() {
                            *cells.entry((x, z, looks, y)).or_insert(0) += 1;
                        }
                    }
                }
            }
        }
        cells
    }

    fn of(slices: &[SurfaceSlice], key: TileKey) -> Self {
        let mut tops = BTreeMap::new();
        let mut pieces: BTreeMap<_, Vec<(i32, i32)>> = BTreeMap::new();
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
                    continue;
                }
                assert!(normal[1].abs() < 0.5, "nothing is seen from below");
                let looks = (normal[0].round() as isize, normal[2].round() as isize);
                // The samples whose side it is: behind the face's plane.
                let samples = |axis: usize, looks: isize| match looks {
                    0 => min(axis) as usize..max(axis) as usize,
                    1 => max(axis) as usize - 1..max(axis) as usize,
                    _ => min(axis) as usize..min(axis) as usize + 1,
                };
                let (low, high) = (block_y(min(1)), block_y(max(1)));
                for z in samples(2, looks.1) {
                    for x in samples(0, looks.0) {
                        pieces.entry((x, z, looks)).or_default().push((low, high));
                    }
                }
            }
        }
        // A side is cut between slices, and where the wall under a border begins.
        let whole = |mut pieces: Vec<(i32, i32)>| {
            pieces.sort_unstable();
            for pair in pieces.windows(2) {
                assert_eq!(pair[0].1, pair[1].0, "a gap or an overlap in a side");
            }
            (pieces[0].0, pieces[pieces.len() - 1].1)
        };
        let sides = pieces
            .into_iter()
            .map(|(side, pieces)| (side, whole(pieces)))
            .collect();
        Self { tops, sides }
    }
}

/// A fluid stands as low in its cell as near, beside full chunks (level 1); the land beside it goes
/// down under its surface, so no gap shows along the shore; and what is seen through near is marked,
/// the rest not.
#[test]
fn a_fluid_lies_low_and_the_shore_has_no_gap() {
    let look = FluidLook {
        translucent: true,
        ..FluidLook::default()
    };
    let looks = BlockAppearances::default().with_fluids(vec![None, None, Some(look)]);
    let shore = SurfaceTile::from_fn(|sx, _| Top {
        height: 7,
        block: if sx < 8 { A } else { B },
    });
    // The lines inside the tile where full chunks may end are elsewhere (16 samples, then 8).
    for (level, surface, bank) in [(1_u8, 7.875, Some(7.0)), (4, 8.0, None)] {
        let slices = mesh_surface_tile(&shore, key(level), &looks);
        let cell = key(level).cell() as f32;
        let (mut wet, mut dry, mut banks, mut border) = (0, 0, Vec::new(), Vec::new());
        for slice in &slices {
            let mesh = &slice.mesh;
            for quad in 0..mesh.positions.len() / 4 {
                let corners = &mesh.positions[quad * 4..quad * 4 + 4];
                let height = |y: f32| (slice.slice * key(level).span()) as f32 + y * cell;
                let fluid = mesh.blocks[quad * 4] == B;
                assert_eq!(
                    mesh.textures[quad * 4]
                        .flags
                        .contains(FaceFlags::SEEN_THROUGH),
                    fluid
                );
                let normal = mesh.normals[quad * 4];
                if normal[1] > 0.5 {
                    let expected = if fluid { surface } else { 8.0 };
                    assert_eq!(height(corners[0][1]), expected, "level {level}");
                    *(if fluid { &mut wet } else { &mut dry }) += 1;
                } else if normal[0] > 0.5 && corners.iter().all(|c| c[0] == 8.0) {
                    let low = corners.iter().map(|c| c[1]).fold(f32::MAX, f32::min);
                    banks.push(height(low));
                } else if normal[0] > 0.5 && corners.iter().all(|c| c[0] == 32.0) {
                    let ends =
                        |f: fn(f32, f32) -> f32, from| corners.iter().map(|c| c[1]).fold(from, f);
                    border.push((
                        height(ends(f32::min, f32::MAX)),
                        height(ends(f32::max, f32::MIN)),
                    ));
                }
            }
        }
        assert_eq!((wet, dry), (1, 1));
        // The fluid's border is one wall from its surface down, whatever pieces it is in.
        border.sort_by(|a, b| a.0.total_cmp(&b.0));
        assert_eq!(border.last().map(|piece| piece.1), Some(surface));
        assert!(
            border.windows(2).all(|pair| pair[0].1 == pair[1].0),
            "level {level}: {border:?}"
        );
        assert_eq!(banks.into_iter().next(), bank, "level {level}");
    }
}

/// A fluid's top tells what is seen through it, merged only over one bottom, and so do its sides
/// where a full chunk may end; a bottom that is not known is all zero, and what is under an opaque
/// top is not told.
#[test]
fn a_fluid_tells_its_bottom_in_place_of_its_light() {
    let look = |layer: u16, flags: FaceFlags| BlockAppearance {
        faces: [FaceTexture { layer, flags }; 6],
        tint: [80, 160, 240],
        ..BlockAppearance::MISSING
    };
    let looks = BlockAppearances::new(vec![
        BlockAppearance::MISSING,
        look(3, FaceFlags::TINTED),
        look(4, FaceFlags::default()),
    ])
    .with_fluids(vec![
        None,
        None,
        Some(FluidLook {
            translucent: true,
            sky_light: 9,
            ..FluidLook::default()
        }),
    ]);
    let sea = SurfaceTile::from_samples(|sx, _| {
        let block = if sx < 24 { B } else { A };
        let under = if sx < 8 {
            Under::NOTHING
        } else {
            Under::seen_through(A)
        };
        (Top { height: 7, block }, under)
    });
    let told = SeenBottom {
        layer: 3,
        tint: [80, 160, 240],
        sky_light: 9,
    }
    .pack();
    let (mut tops, mut sides) = (Vec::new(), 0);
    for slice in mesh_surface_tile(&sea, key(3), &looks) {
        let mesh = slice.mesh;
        for quad in 0..mesh.positions.len() / 4 {
            let at = quad * 4;
            let light = mesh.light[at];
            assert!(mesh.light[at..at + 4].iter().all(|&corner| corner == light));
            if mesh.normals[at][1] > 0.5 {
                tops.push((mesh.positions[at][0], mesh.blocks[at], light));
            } else if mesh.blocks[at] == B && slice.slice == 0 {
                let known = mesh.positions[at..at + 4].iter().all(|c| c[0] >= 8.0);
                assert_eq!(light, if known { told } else { [0; 4] }, "a side");
                sides += 1;
            }
        }
    }
    assert_eq!(
        sides,
        1 + 2 + 2,
        "west, then north and south over each bottom"
    );
    tops.sort_by(|a, b| a.0.total_cmp(&b.0));
    assert_eq!(
        tops,
        [(0.0, B, [0; 4]), (8.0, B, told), (24.0, A, [0, 0, 0, 255])]
    );
}

/// Seen through the last full chunk's fluid, the side of the tile's stands where its bottom would
/// be: along every line where chunks may end it goes at least 32 blocks down, without a gap.
#[test]
fn a_fluid_goes_deep_where_full_chunks_may_end() {
    let look = FluidLook {
        translucent: true,
        ..FluidLook::default()
    };
    let looks = BlockAppearances::default().with_fluids(vec![None, None, Some(look)]);
    let sea = SurfaceTile::from_samples(|_, _| {
        let top = Top {
            height: 0,
            block: B,
        };
        (top, Under::seen_through(A))
    });
    for (level, chunk) in [(1_u8, 16), (2, 8)] {
        let key = key(level);
        let cells = Surface::cells(&mesh_surface_tile(&sea, key, &looks), key, B);
        for line in (0..=TILE_SAMPLES).step_by(chunk) {
            for (x, looks) in [(line.checked_sub(1), (1, 0)), (Some(line), (-1, 0))] {
                let Some(x) = x.filter(|&x| x < TILE_SAMPLES) else {
                    continue;
                };
                for y in -31..0 {
                    let drawn = cells.get(&(x, 5, looks, y)).copied();
                    assert_eq!(drawn, Some(1), "level {level}, line {line}, height {y}");
                }
            }
        }
    }
}

/// Where a fluid steps down to a lower one, its side goes on under the lower surface, which lies
/// below the top of its cell.
#[test]
fn a_step_between_two_fluid_surfaces_has_no_gap() {
    let look = FluidLook {
        translucent: true,
        ..FluidLook::default()
    };
    let looks = BlockAppearances::default().with_fluids(vec![None, None, Some(look)]);
    let step = SurfaceTile::from_fn(|sx, _| Top {
        height: if sx < 8 { 7 } else { 6 },
        block: B,
    });
    let slices = mesh_surface_tile(&step, key(1), &looks);
    let mut sides = Vec::new();
    for slice in &slices {
        let mesh = &slice.mesh;
        for (corners, normals) in mesh.positions.chunks(4).zip(mesh.normals.chunks(4)) {
            if normals[0][0].abs() > 0.5 && corners.iter().all(|c| c[0] == 8.0) {
                let ends =
                    |f: fn(f32, f32) -> f32, from| corners.iter().map(|c| c[1]).fold(from, f);
                let height = |y: f32| (slice.slice * key(1).span()) as f32 + y * 2.0;
                sides.push((
                    height(ends(f32::min, f32::MAX)),
                    height(ends(f32::max, f32::MIN)),
                ));
            }
        }
    }
    // The lower surface lies at 6.875.
    assert_eq!(sides, [(6.0, 7.875)]);
}
