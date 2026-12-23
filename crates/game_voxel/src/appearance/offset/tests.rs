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
            quarter_turns,
            ..Moved::default()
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
            quarter_turns: 1,
            ..Moved::default()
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
        ..Moved::default()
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

/// A look turned by less than a quarter turn: its sides leave the cell's, its top and bottom
/// stay against what is over and under it while they stay within the cell.
#[test]
fn a_fine_turn_leaves_the_sides() {
    for sixteenths in FINE_TURNS.filter(|&turn| turn != 0) {
        let turned = Moved {
            sixteenths,
            ..Moved::default()
        };
        let foot = |half: u8| Box16 {
            min: [8 - half, 0, 8 - half],
            max: [8 + half, 16, 8 + half],
        };
        // Its corners are 5 x 1.41 from the middle, then 6 x 1.41, past 8.
        for (half, within) in [(2, true), (5, true), (6, false), (8, false)] {
            assert_eq!(
                turned.stays_against(&foot(half), 1, false),
                within,
                "{half}"
            );
            assert_eq!(turned.stays_against(&foot(half), 1, true), within, "{half}");
            assert!(!turned.stays_against(&foot(half), 0, true), "{half}");
            assert!(!turned.stays_against(&foot(half), 2, false), "{half}");
        }
    }
}

/// Fine turns go the way of the quarter turns: four sixteenths one way make one, as the boxes'.
#[test]
fn fine_turns_add_up_to_a_quarter() {
    let corner = [3.25, 7.0, 9.5];
    let near = |a: [f32; 3], b: [f32; 3]| (0..3).all(|axis| (a[axis] - b[axis]).abs() < 1e-5);
    let turned = |times: u8, sixteenths: i8| {
        let away = Away::Turned {
            column: [3, 9],
            sixteenths,
        };
        (0..times).fold(corner, |at, _| away.place(at))
    };
    // As `CellTurn::about_y`: x from z, and z from x mirrored, about the middle.
    let quarter = [3.0 + 0.5, 7.0, 9.0 + 1.0 - 0.25];
    let back = [3.0 + 1.0 - 0.5, 7.0, 9.0 + 0.25];
    assert!(near(turned(4, 1), quarter), "{:?}", turned(4, 1));
    assert!(near(turned(4, -1), back), "{:?}", turned(4, -1));
    assert!(near(turned(2, -2), back), "{:?}", turned(2, -2));
    assert!(near(Away::By([8, -16, 4]).place(corner), [3.75, 6.0, 9.75]));
}
