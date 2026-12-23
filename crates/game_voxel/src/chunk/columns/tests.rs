use super::*;

#[test]
fn a_mask_holds_the_columns_of_its_chunk_only() {
    let mut mask = ColumnMask::EMPTY;
    mask.insert(8, 15);
    mask.insert(31, 0);
    assert!(mask.contains(8, 15) && mask.contains(31, 0));
    assert!(!mask.contains(15, 8) && !mask.contains(0, 1));
    // Out of the chunk: never inserted, never contained, nothing removed.
    let before = mask;
    for (x, z) in [(32, 0), (0, 32), (40, 15)] {
        mask.insert(x, z);
        assert!(!mask.contains(x, z));
        mask.remove(x, z);
    }
    assert_eq!(mask, before);
    mask.remove(8, 15);
    assert!(!mask.contains(8, 15) && !mask.is_empty());
    mask.remove(31, 0);
    assert_eq!(mask, ColumnMask::EMPTY);
    assert!(mask.is_empty());
}

#[test]
fn a_union_and_a_complement_are_column_by_column() {
    let (mut a, mut b) = (ColumnMask::EMPTY, ColumnMask::EMPTY);
    a.insert(5, 9);
    b.insert(6, 9);
    let both = a.union(b);
    for z in 0..SIDE {
        for x in 0..SIDE {
            let inside = z == 9 && (x == 5 || x == 6);
            assert_eq!(both.contains(x, z), inside, "({x}, {z})");
            assert_eq!(both.complement().contains(x, z), !inside, "({x}, {z})");
        }
    }
    assert_eq!(ColumnMask::EMPTY.complement(), ColumnMask::FULL);
    assert_eq!(ColumnMask::from_rows(both.rows()), both);
}
