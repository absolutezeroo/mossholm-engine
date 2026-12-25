//! The golden bytes of a far view tile, pinned like the chunks' (`src/chunk/snapshots/`) by `cargo
//! xtask protocol-check --pins`: any change of these bytes needs `TILE_FORMAT_VERSION` + 1 and
//! `PROTOCOL_VERSION` + 1, and the owner reviews it in the diff. Nothing else goes in this file (a
//! new test elsewhere is not a format change).

use game_voxel::{BlockId, SurfaceTile, TILE_SAMPLES, Top};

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

/// The version, 1,024 heights, the palette (its length, its ids sorted), then a byte a sample.
#[test]
fn golden_few_blocks() {
    let bytes = tile(|i| if i == 1 { (-2, 0x0307) } else { (300, 5) });
    let mut golden: Vec<u8> = vec![1, 0x2c, 0x01, 0xfe, 0xff];
    golden.extend([0x2c_u8, 0x01].repeat(1022));
    golden.extend([2_u8, 0, 0x05, 0x00, 0x07, 0x03]);
    golden.extend([0_u8, 1]);
    golden.extend([0_u8; 1022]);
    assert_eq!(bytes, golden);
}

/// Past 256 blocks, a sample's place in the palette takes two bytes.
#[test]
fn golden_many_blocks() {
    let bytes = tile(|i| (0, i.min(256) as u16));
    let mut golden: Vec<u8> = vec![1];
    golden.extend([0_u8; 2048]);
    golden.extend([0x01_u8, 0x01]);
    let ids: Vec<u8> = (0..=256_u16).flat_map(u16::to_le_bytes).collect();
    golden.extend(&ids);
    golden.extend(&ids);
    golden.extend([0x00_u8, 0x01].repeat(767));
    assert_eq!(bytes, golden);
}
