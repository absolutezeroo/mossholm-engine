//! The blocks of a box of cells, as `blocks.get_box` answers them: each different one named once, and a number for each
//! cell. What the host gives is not bounded by the runtime as what the guest gives is: it is here.

use std::collections::BTreeMap;

use crate::bindings::{BlockBox, Pos};

/// The cells a box has at most. The guest counts the same.
const MOST_CELLS: u64 = 4096;
/// The cells one question pays for. The guest counts the same.
const CELLS_A_QUESTION: u64 = 32;

/// A cell, in blocks.
type At = (i32, i32, i32);

/// The questions that the box from `first` to `second` counts as, whichever corners they are. `None` for one of too many
/// cells.
pub(crate) fn questions(first: &Pos, second: &Pos) -> Option<u32> {
    let sides = [
        first.x.abs_diff(second.x),
        first.y.abs_diff(second.y),
        first.z.abs_diff(second.z),
    ];
    let cells =
        (sides.iter()).try_fold(1_u64, |cells, &side| cells.checked_mul(u64::from(side) + 1))?;
    let questions = (cells <= MOST_CELLS).then(|| cells.div_ceil(CELLS_A_QUESTION))?;
    u32::try_from(questions).ok()
}

/// The lowest and the highest corner of the box from `first` to `second`.
pub(crate) fn corners(first: &Pos, second: &Pos) -> (At, At) {
    let sorted = |a: i32, b: i32| (a.min(b), a.max(b));
    let (x, y, z) = (
        sorted(first.x, second.x),
        sorted(first.y, second.y),
        sorted(first.z, second.z),
    );
    ((x.0, y.0, z.0), (x.1, y.1, z.1))
}

/// The blocks of the cells from `lowest` to `highest`, along x, then z, then y: `block` says what a cell holds, `None`
/// where nothing is loaded, and `name` what that is called, asked once for each different one.
pub fn box_of<B: Ord + Clone>(
    lowest: At,
    highest: At,
    mut block: impl FnMut(At) -> Option<B>,
    name: impl Fn(&B) -> Option<String>,
) -> BlockBox {
    let mut found = BlockBox {
        names: Vec::new(),
        cells: Vec::new(),
    };
    let mut numbers: BTreeMap<B, u16> = BTreeMap::new();
    // Most cells hold what the one before them does.
    let mut last: Option<(B, u16)> = None;
    for y in lowest.1..=highest.1 {
        for z in lowest.2..=highest.2 {
            for x in lowest.0..=highest.0 {
                let number = match (block((x, y, z)), &last) {
                    (None, _) => 0,
                    (Some(block), Some((was, number))) if *was == block => *number,
                    (Some(block), _) => {
                        let number = match numbers.get(&block) {
                            Some(&number) => number,
                            None => {
                                let number = name(&block).map_or(0, |name| {
                                    found.names.push(name);
                                    u16::try_from(found.names.len()).unwrap_or(0)
                                });
                                numbers.insert(block.clone(), number);
                                number
                            }
                        };
                        last = Some((block, number));
                        number
                    }
                };
                found.cells.push(number);
            }
        }
    }
    found
}

/// `found`, or one of no cell when its names are past `bytes`.
pub(crate) fn bounded(found: BlockBox, bytes: usize) -> BlockBox {
    let named = found.names.iter().map(String::len);
    if named.fold(0, usize::saturating_add) <= bytes {
        return found;
    }
    BlockBox {
        names: Vec::new(),
        cells: Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(x: i32, y: i32, z: i32) -> Pos {
        Pos {
            x,
            y,
            z,
            realm: None,
        }
    }

    #[test]
    fn a_box_counts_a_question_for_each_32_cells_begun() {
        let from = at(-3, 5, 100);
        assert_eq!(questions(&from, &from), Some(1));
        assert_eq!(questions(&from, &at(0, 6, 103)), Some(1));
        assert_eq!(questions(&from, &at(1, 6, 103)), Some(2));
        assert_eq!(questions(&at(0, 0, 0), &at(6, 6, 6)), Some(11));
        // Either way round.
        assert_eq!(questions(&at(6, 0, 6), &at(0, 6, 0)), Some(11));
        assert_eq!(questions(&at(0, 0, 0), &at(15, 15, 15)), Some(128));
        assert_eq!(questions(&at(0, 0, 0), &at(4095, 0, 0)), Some(128));
    }

    #[test]
    fn a_box_of_too_many_cells_is_none_whatever_its_sides_come_to() {
        assert_eq!(questions(&at(0, 0, 0), &at(4096, 0, 0)), None);
        assert_eq!(questions(&at(0, 0, 0), &at(15, 15, 16)), None);
        let (least, most) = (i32::MIN, i32::MAX);
        assert_eq!(
            questions(&at(least, least, least), &at(most, most, most)),
            None
        );
        // Two sides whose product alone is past 32 bits.
        assert_eq!(questions(&at(0, 0, 0), &at(65_535, 0, 65_535)), None);
    }

    #[test]
    fn cells_go_along_x_then_z_then_y() {
        let (lowest, highest) = corners(&at(1, -1, 5), &at(0, 0, 4));
        assert_eq!((lowest, highest), ((0, -1, 4), (1, 0, 5)));
        let mut asked = Vec::new();
        let found = box_of(
            lowest,
            highest,
            |cell| {
                asked.push(cell);
                (cell != (1, -1, 4)).then_some(cell.1)
            },
            |y| Some(format!("ns:at_{y}")),
        );
        assert_eq!(asked[..3], [(0, -1, 4), (1, -1, 4), (0, -1, 5)]);
        assert_eq!(asked.last(), Some(&(1, 0, 5)));
        assert_eq!(found.names, ["ns:at_-1", "ns:at_0"]);
        assert_eq!(found.cells, [1, 0, 1, 1, 2, 2, 2, 2]);
        // Each is named once, though others come between.
        let turns = box_of(
            (0, 0, 0),
            (9, 0, 0),
            |(x, ..)| Some(x % 2),
            |block| Some(block.to_string()),
        );
        assert_eq!(turns.names, ["0", "1"]);
        assert_eq!(turns.cells, [1, 2, 1, 2, 1, 2, 1, 2, 1, 2]);
    }

    #[test]
    fn names_past_their_bytes_leave_a_box_of_no_cell() {
        let found = || {
            box_of(
                (0, 0, 0),
                (1, 0, 0),
                |(x, ..)| Some(x),
                |x| Some(format!("ns:{x}")),
            )
        };
        assert_eq!(bounded(found(), 8).cells, [1, 2]);
        let past = bounded(found(), 7);
        assert_eq!((past.names.len(), past.cells.len()), (0, 0));
    }
}
