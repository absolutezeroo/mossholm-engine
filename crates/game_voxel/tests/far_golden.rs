//! The golden bytes of a far view tile, pinned like the chunks' (`src/chunk/snapshots/`) by `cargo
//! xtask protocol-check --pins`: any change of these bytes needs `TILE_FORMAT_VERSION` + 1 and
//! `PROTOCOL_VERSION` + 1, and the owner reviews it in the diff. Nothing else goes in this file (a
//! new test elsewhere is not a format change).

use game_voxel::{BlockId, SurfaceTile, TILE_SAMPLES, Top, far::Under};

fn tile(top: impl Fn(usize) -> (i16, u16)) -> Vec<u8> {
    SurfaceTile::from_fn(|sx, sz| {
        let (height, block) = top(sx + TILE_SAMPLES * sz);
        Top {
            height,
            block: BlockId(block),
        }
    })
    .encode()
}

/// The version, 1,024 heights, the palette (its length, its ids sorted), then a byte a sample for
/// the tops and one for what is under them, all air (0) here, then their thicknesses and gaps.
#[test]
fn golden_few_blocks() {
    let bytes = tile(|i| if i == 1 { (-2, 0x0307) } else { (300, 5) });
    let mut golden: Vec<u8> = vec![2, 0x2c, 0x01, 0xfe, 0xff];
    golden.extend([0x2c_u8, 0x01].repeat(1022));
    golden.extend([3_u8, 0, 0x00, 0x00, 0x05, 0x00, 0x07, 0x03]);
    golden.extend([1_u8, 2]);
    golden.extend([1_u8; 1022]);
    golden.extend([0_u8; 3 * 1024]);
    assert_eq!(bytes, golden);
}

/// Under the first sample a block seen through it, under the second the ground 3 cells under a
/// top 2 cells high.
#[test]
fn golden_what_lies_under() {
    let bytes = SurfaceTile::from_samples(|sx, sz| {
        let top = Top {
            height: 40,
            block: BlockId(5),
        };
        let under = match (sx, sz) {
            (0, 0) => Under::seen_through(BlockId(7)),
            (1, 0) => Under::hanging(2, 3, BlockId(9)),
            _ => Under::NOTHING,
        };
        (top, under)
    })
    .encode();
    let mut golden: Vec<u8> = vec![2];
    golden.extend([0x28_u8, 0x00].repeat(1024));
    golden.extend([4_u8, 0, 0, 0, 5, 0, 7, 0, 9, 0]);
    golden.extend([1_u8; 1024]);
    for samples in [[2_u8, 3], [0, 2], [0, 3]] {
        golden.extend(samples);
        golden.extend([0_u8; 1022]);
    }
    assert_eq!(bytes, golden);
}

/// Past 256 blocks, a sample's place in the palette takes two bytes.
#[test]
fn golden_many_blocks() {
    let bytes = tile(|i| (0, i.min(256) as u16));
    let mut golden: Vec<u8> = vec![2];
    golden.extend([0_u8; 2048]);
    golden.extend([0x01_u8, 0x01]);
    let ids: Vec<u8> = (0..=256_u16).flat_map(u16::to_le_bytes).collect();
    golden.extend(&ids);
    golden.extend(&ids);
    golden.extend([0x00_u8, 0x01].repeat(767));
    golden.extend([0_u8; 2 * 1024 + 2 * 1024]);
    assert_eq!(bytes, golden);
}
