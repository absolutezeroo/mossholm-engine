//! Programs (forests stage G1): decoding, every refusal at its byte, turning, and the
//! canonical encoding.

use proptest::prelude::*;

use super::*;

fn positions(cells: &[ProgramCell]) -> Vec<[i16; 3]> {
    cells.iter().map(|cell| cell.pos).collect()
}

/// Each cell with its parent's position: the structure, whatever order the cells come in.
fn structure(cells: &[ProgramCell]) -> std::collections::BTreeSet<([i16; 3], Option<[i16; 3]>)> {
    cells
        .iter()
        .map(|cell| {
            (
                cell.pos,
                cell.parent
                    .and_then(|parent| cells.get(usize::from(parent)))
                    .map(|parent| parent.pos),
            )
        })
        .collect()
}

#[test]
fn a_program_walks_from_its_origin_and_forks_return() {
    let cells = decode_program("uu[e]u").unwrap();
    assert_eq!(
        positions(&cells),
        [[0, 0, 0], [0, 1, 0], [0, 2, 0], [1, 2, 0], [0, 3, 0]]
    );
    // The cell beside the stem and the stem's next cell both grow from its third.
    assert_eq!(cells[3].parent, Some(2));
    assert_eq!(cells[4].parent, Some(2));
    // Every direction.
    let cells = decode_program("u[w][n][s]e").unwrap();
    assert_eq!(
        positions(&cells),
        [
            [0, 0, 0],
            [0, 1, 0],
            [-1, 1, 0],
            [0, 1, -1],
            [0, 1, 1],
            [1, 1, 0]
        ]
    );
    assert_eq!(decode_program("").unwrap().len(), 1, "the origin alone");
    assert_eq!(decode_program("d").unwrap()[1].pos, [0, -1, 0]);
}

#[test]
fn every_rule_is_refused_at_its_byte() {
    assert_eq!(
        decode_program("uux"),
        Err(ProgramError::UnknownStep { at: 2, found: 'x' })
    );
    // Back down onto the origin's cell.
    assert_eq!(decode_program("ud"), Err(ProgramError::Revisits { at: 1 }));
    // Up, east, then down lands beside the origin: it touches a cell but its parent.
    assert_eq!(decode_program("ued"), Err(ProgramError::Touches { at: 2 }));
    // Two branches meeting side by side.
    assert_eq!(
        decode_program("u[e]u[e]"),
        Err(ProgramError::Touches { at: 6 })
    );
    assert_eq!(
        decode_program("u]"),
        Err(ProgramError::ReturnWithoutFork { at: 1 })
    );
    assert_eq!(decode_program("u[e"), Err(ProgramError::UnreturnedFork));
    let deep = "[".repeat(MAX_FORK_DEPTH + 1);
    assert_eq!(
        decode_program(&deep),
        Err(ProgramError::TooDeep { at: MAX_FORK_DEPTH })
    );
    let long = "u".repeat(MAX_PROGRAM_LEN + 1);
    assert_eq!(
        decode_program(&long),
        Err(ProgramError::TooLong {
            len: MAX_PROGRAM_LEN + 1
        })
    );
    // A straight line of the most cells, then one more.
    let most = "u".repeat(MAX_PROGRAM_CELLS - 1);
    assert_eq!(decode_program(&most).unwrap().len(), MAX_PROGRAM_CELLS);
    assert_eq!(
        decode_program(&format!("{most}u")),
        Err(ProgramError::TooManyCells {
            at: MAX_PROGRAM_CELLS - 1
        })
    );
}

/// A quarter turn counter-clockwise seen from above takes north to west, west to south,
/// south to east and east to north; up and down never turn; four quarters are none.
#[test]
fn a_program_turns_about_the_vertical() {
    let turned = |quarters| positions(&decode_program_turned("u[n][w][s]e", quarters).unwrap());
    assert_eq!(
        turned(0),
        positions(&decode_program("u[n][w][s]e").unwrap())
    );
    assert_eq!(
        turned(1),
        positions(&decode_program("u[w][s][e]n").unwrap())
    );
    assert_eq!(
        turned(2),
        positions(&decode_program("u[s][e][n]w").unwrap())
    );
    assert_eq!(turned(4), turned(0));
}

#[test]
fn the_canonical_text_reads_back_to_itself() {
    for text in ["", "u", "uu[e]u", "u[w][n][s]e", "uu[ee[n]u]u[ss]w"] {
        let cells = decode_program(text).unwrap();
        assert_eq!(encode_program(&cells).as_deref(), Some(text), "{text}");
    }
    let bounds_of = |text| program_bounds(&decode_program(text).unwrap());
    assert_eq!(bounds_of("uu[ee[n]u]u[ss]w"), ([-1, 0, -1], [2, 3, 2]));
    // A cell before its parent, or not one step from it, has no text.
    let odd = [
        ProgramCell {
            pos: [0; 3],
            parent: None,
        },
        ProgramCell {
            pos: [0, 2, 0],
            parent: Some(0),
        },
    ];
    assert_eq!(encode_program(&odd), None);
}

/// Any text of steps and balanced forks either decodes or is refused, never panics; what
/// decodes encodes to a text that decodes to the same structure, and that text is a fixed
/// point.
fn any_text() -> impl Strategy<Value = String> {
    prop::collection::vec(
        prop::sample::select(vec!['u', 'd', 'n', 's', 'e', 'w', '[', ']']),
        0..64,
    )
    .prop_map(|chars| chars.into_iter().collect())
}

proptest! {
    #[test]
    fn decoding_never_panics_and_encoding_is_canonical(text in any_text()) {
        if let Ok(cells) = decode_program(&text) {
            let canonical = encode_program(&cells).unwrap();
            let again = decode_program(&canonical).unwrap();
            prop_assert_eq!(structure(&again), structure(&cells));
            prop_assert_eq!(encode_program(&again).unwrap(), canonical);
        }
    }
}
