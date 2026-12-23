use std::collections::BTreeSet;

use super::*;

const STILL: Offset = Offset {
    sideways: 0,
    down: 0,
    up: 0,
    step: 1,
    rotate: false,
    column: false,
};

fn area() -> impl Iterator<Item = BlockPos> {
    (-20..20).flat_map(|x| (-20..20).map(move |z| BlockPos::new(x, 64, z)))
}

/// Every place within reach is taken somewhere, none past it, each a whole number of steps away.
#[test]
fn a_look_stands_within_its_reach_in_steps() {
    let offset = Offset {
        sideways: 3,
        down: 4,
        up: 1,
        ..STILL
    };
    let seen: [BTreeSet<i8>; 3] =
        std::array::from_fn(|axis| area().map(|pos| offset.at(pos).by[axis]).collect());
    assert_eq!(seen[0], (-3..=3).collect());
    assert_eq!(seen[1], (-4..=1).collect());
    assert_eq!(seen[2], (-3..=3).collect());
    let coarse = Offset { step: 3, ..offset };
    let seen: BTreeSet<i8> = area().map(|pos| coarse.at(pos).by[1]).collect();
    // One step down, none up: 1 is less than a step.
    assert_eq!(seen, BTreeSet::from([-3, 0]));
    assert!(area().all(|pos| STILL.at(pos) == Moved::default()));
}

/// Past the greatest reach (a table built by hand) nothing leaves what the client can pack.
#[test]
fn no_reach_goes_past_the_greatest() {
    let wild = Offset {
        sideways: u8::MAX,
        down: u8::MAX,
        up: u8::MAX,
        step: 0,
        ..STILL
    };
    let far = MAX_OFFSET as i8;
    for pos in area() {
        assert!(wild.at(pos).by.iter().all(|by| (-far..=far).contains(by)));
    }
}

/// A column stands alike from end to end, blocks beside each other do not.
#[test]
fn a_column_stands_alike() {
    let offset = Offset {
        sideways: 8,
        rotate: true,
        column: true,
        ..STILL
    };
    let base = offset.at(BlockPos::new(-7, 0, 12));
    for y in [-300, -1, 5, 255] {
        assert_eq!(offset.at(BlockPos::new(-7, y, 12)), base);
    }
    let each = Offset {
        column: false,
        ..offset
    };
    let along: Vec<Moved> = (0..32).map(|y| each.at(BlockPos::new(-7, y, 12))).collect();
    assert!(along.iter().any(|moved| *moved != along[0]));
    let beside = area().map(|pos| offset.at(pos).quarter_turns);
    assert_eq!(beside.collect::<BTreeSet<_>>(), (0..4).collect());
}

/// A box turns about the middle of its cell, as a block that faces another way does.
#[test]
fn a_box_turns_about_the_middle() {
    let one = Box16 {
        min: [2, 0, 1],
        max: [5, 9, 16],
    };
    let turned = |quarter_turns| {
        Moved {
            by: [0; 3],
            quarter_turns,
        }
        .turned(one)
    };
    assert_eq!(turned(0), one);
    assert_eq!(
        turned(2),
        Box16 {
            min: [11, 0, 0],
            max: [14, 9, 15],
        }
    );
    let four = (0..4).fold(one, |one, _| {
        Moved {
            by: [0; 3],
            quarter_turns: 1,
        }
        .turned(one)
    });
    assert_eq!(four, one);
}

/// A face against a neighbour stays hidden only while it lies against it.
#[test]
fn a_face_leaves_its_neighbour() {
    let foot = Box16 {
        min: [2, 0, 2],
        max: [14, 8, 14],
    };
    let moved = |by| Moved {
        by,
        quarter_turns: 0,
    };
    // Its bottom: moved within the cell, down, up, and past the edge.
    assert!(moved([2, 0, -2]).stays_against(&foot, 1, false));
    assert!(moved([0, -3, 0]).stays_against(&foot, 1, false));
    assert!(!moved([0, 1, 0]).stays_against(&foot, 1, false));
    assert!(!moved([3, 0, 0]).stays_against(&foot, 1, false));
    // A side as wide as the cell, against the neighbour in +X.
    let wall = Box16 {
        min: [8, 0, 0],
        max: [16, 16, 16],
    };
    assert!(moved([1, 0, 0]).stays_against(&wall, 0, true));
    assert!(!moved([-1, 0, 0]).stays_against(&wall, 0, true));
    assert!(!moved([0, 0, 1]).stays_against(&wall, 0, true));
}
