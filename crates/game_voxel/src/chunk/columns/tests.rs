use proptest::prelude::*;

use super::*;
use crate::chunk::storage::BlockId;

fn at(x: u16, y: u16, z: u16) -> LocalPos {
    LocalPos::new(x, y, z).unwrap()
}

/// The reference: every block of the layers compared.
fn model(a: &ChunkStorage, b: &ChunkStorage, layers: ColumnLayers) -> ColumnMask {
    let top = match layers {
        ColumnLayers::All => SIDE,
        ColumnLayers::Bottom => 1,
    };
    let mut mask = ColumnMask::default();
    for z in 0..SIDE {
        for x in 0..SIDE {
            if (0..top).any(|y| a.get(at(x, y, z)) != b.get(at(x, y, z))) {
                mask.insert(x, z);
            }
        }
    }
    mask
}

#[test]
fn equal_chunks_differ_nowhere_and_an_edit_marks_its_column_only() {
    let uniform = ChunkStorage::Uniform(BlockId(3));
    assert!(
        uniform
            .differing_columns(&uniform.clone(), ColumnLayers::All)
            .is_empty()
    );
    assert_eq!(
        uniform.differing_columns(&ChunkStorage::Uniform(BlockId(4)), ColumnLayers::Bottom),
        ColumnMask::FULL
    );
    let mut edited = uniform.clone();
    edited.set(at(5, 20, 9), BlockId(1));
    let mask = uniform.differing_columns(&edited, ColumnLayers::All);
    let mut expected = ColumnMask::default();
    expected.insert(5, 9);
    assert_eq!(mask, expected);
    // Not in the bottom layer.
    assert!(
        uniform
            .differing_columns(&edited, ColumnLayers::Bottom)
            .is_empty()
    );
    edited.set(at(31, 0, 31), BlockId(1));
    let mut bottom = ColumnMask::default();
    bottom.insert(31, 31);
    assert_eq!(
        uniform.differing_columns(&edited, ColumnLayers::Bottom),
        bottom
    );
}

#[test]
fn dilation_adds_the_eight_columns_around_within_the_chunk() {
    let mut mask = ColumnMask::default();
    mask.insert(5, 9);
    mask.insert(0, 31);
    let dilated = mask.dilated();
    for z in 0..SIDE {
        for x in 0..SIDE {
            let near = |(cx, cz): (u16, u16)| x.abs_diff(cx) <= 1 && z.abs_diff(cz) <= 1;
            assert_eq!(
                dilated.contains(x, z),
                near((5, 9)) || near((0, 31)),
                "({x}, {z})"
            );
        }
    }
    // Bit 31 never wraps to bit 0.
    let mut edge = ColumnMask::default();
    edge.insert(31, 0);
    assert!(!edge.dilated().contains(0, 0));
    assert!(edge.dilated().contains(30, 1));
}

#[test]
fn boxes_and_bounds() {
    let mut mask = ColumnMask::default();
    mask.insert(8, 15);
    assert!(mask.any_in((8, 16), (8, 16)));
    assert!(!mask.any_in((0, 8), (8, 16)));
    assert!(!mask.any_in((8, 16), (0, 8)));
    assert!(mask.any_in((0, 32), (0, 32)));
    assert!(mask.any_in((0, 99), (15, 99)), "bounds clipped");
    assert!(!mask.any_in((9, 9), (0, 32)), "empty box");
    // Out of the chunk: never inserted, never contained.
    mask.insert(32, 0);
    mask.insert(0, 32);
    assert!(!mask.contains(32, 0) && !mask.contains(0, 32));
    assert_eq!(mask.union(ColumnMask::default()), mask);
    assert!(ColumnMask::default().is_empty() && !mask.is_empty());
}

proptest! {
    #[test]
    fn differing_columns_match_the_block_by_block_comparison(
        base in 0u16..4,
        edits_a in proptest::collection::vec((0u16..32, 0u16..32, 0u16..32, 0u16..300), 0..40),
        edits_b in proptest::collection::vec((0u16..32, 0u16..32, 0u16..32, 0u16..300), 0..40),
        shared in proptest::collection::vec((0u16..32, 0u16..32, 0u16..32, 0u16..300), 0..300),
    ) {
        // Two chunks with shared history and their own edits; up to 300 ids reach `Direct`.
        let mut a = ChunkStorage::Uniform(BlockId(base));
        for &(x, y, z, block) in &shared {
            a.set(at(x, y, z), BlockId(block));
        }
        let mut b = a.clone();
        for &(x, y, z, block) in &edits_a {
            a.set(at(x, y, z), BlockId(block));
        }
        for &(x, y, z, block) in &edits_b {
            b.set(at(x, y, z), BlockId(block));
        }
        for layers in [ColumnLayers::All, ColumnLayers::Bottom] {
            prop_assert_eq!(a.differing_columns(&b, layers), model(&a, &b, layers));
            prop_assert_eq!(b.differing_columns(&a, layers), model(&a, &b, layers));
        }
        // The same blocks in another representation differ nowhere.
        let mut compacted = a.clone();
        compacted.compact();
        prop_assert!(a.differing_columns(&compacted, ColumnLayers::All).is_empty());
    }
}
