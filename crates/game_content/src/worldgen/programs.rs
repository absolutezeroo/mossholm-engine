//! Feature programs (forests stage G1, ADR 0015 amendment of 2026-12-21: pre-grown programs):
//! a feature's branching cells as a short text, decoded at load into cells and their parents.
//!
//! A program walks from its origin cell (the cell above the ground the feature stands on): `u`
//! and `d` step up and down, `n`, `s`, `e` and `w` step north (−Z), south (+Z), east (+X) and
//! west (−X), each step a new cell whose parent is the cell it leaves; `[` remembers the
//! current cell (a fork) and `]` returns to the last one remembered. So `uu[e]u` is a stem of
//! four cells with one cell beside its third. Dynamic Trees' JoCode idea, in our own format.
//!
//! Every program is checked when decoded: a step never reaches a cell already taken, and a new
//! cell touches no cell of the program but its parent (the topology invariant of ADR 0034's
//! amendment: derived connections are then exactly the program's parent links, and ADR 0045's flood
//! detaches exactly what lies beyond a cut); forks are balanced; the text and the cells stay
//! within [`MAX_PROGRAM_LEN`] and [`MAX_PROGRAM_CELLS`]. [`encode_program`] writes cells back in one
//! canonical text (children in the order they were added, the last one without brackets), so
//! a grower's output is byte-identical for one seed. A program turns by quarter turns about
//! the vertical ([`decode_program_turned`]), as generation draws one of four per feature.

pub mod grow;

use std::collections::BTreeMap;

/// Most bytes one program's text may take.
pub const MAX_PROGRAM_LEN: usize = 4096;
/// Most cells one program may make (its origin included).
pub const MAX_PROGRAM_CELLS: usize = 2048;
/// Deepest nesting of forks.
pub const MAX_FORK_DEPTH: usize = 64;

/// One cell of a decoded program: its position from the origin, and its parent's index
/// (`None` for the origin only).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct ProgramCell {
    pub pos: [i16; 3],
    pub parent: Option<u16>,
}

/// Why a program is refused, with the byte where it was found.
#[derive(Clone, PartialEq, Eq, Debug, thiserror::Error)]
pub enum ProgramError {
    #[error("the program is {len} bytes long, past {MAX_PROGRAM_LEN}")]
    TooLong { len: usize },
    #[error("byte {at}: `{found}` is no step (u, d, n, s, e, w), fork `[` or return `]`")]
    UnknownStep { at: usize, found: char },
    #[error("byte {at}: the step reaches a cell the program already has")]
    Revisits { at: usize },
    #[error("byte {at}: the new cell touches a cell of the program other than its parent")]
    Touches { at: usize },
    #[error("byte {at}: a return `]` without a fork `[` before it")]
    ReturnWithoutFork { at: usize },
    #[error("a fork `[` is never returned from")]
    UnreturnedFork,
    #[error("byte {at}: forks nest deeper than {MAX_FORK_DEPTH}")]
    TooDeep { at: usize },
    #[error("byte {at}: the program makes more than {MAX_PROGRAM_CELLS} cells")]
    TooManyCells { at: usize },
    #[error("byte {at}: the step leaves the coordinates a program may use")]
    TooFar { at: usize },
}

/// The six steps, by their letter: the offset each moves by.
const STEPS: [(char, [i16; 3]); 6] = [
    ('w', [-1, 0, 0]),
    ('e', [1, 0, 0]),
    ('d', [0, -1, 0]),
    ('u', [0, 1, 0]),
    ('n', [0, 0, -1]),
    ('s', [0, 0, 1]),
];

/// The step `letter` turned `quarters` quarter turns counter-clockwise seen from above (north
/// to west to south to east), as `game_voxel::CellTurn::about_y` turns a cell.
fn turned(letter: char, quarters: u8) -> char {
    const RING: [char; 4] = ['n', 'w', 's', 'e'];
    RING.iter()
        .position(|&one| one == letter)
        .and_then(|at| RING.get((at + usize::from(quarters % 4)) % 4))
        .copied()
        .unwrap_or(letter)
}

/// The cells of `text`, the origin first, each after its parent.
pub fn decode_program(text: &str) -> Result<Vec<ProgramCell>, ProgramError> {
    decode_program_turned(text, 0)
}

/// [`decode_program`] with every horizontal step turned `quarters` quarter turns counter-clockwise
/// seen from above.
pub fn decode_program_turned(text: &str, quarters: u8) -> Result<Vec<ProgramCell>, ProgramError> {
    if text.len() > MAX_PROGRAM_LEN {
        return Err(ProgramError::TooLong { len: text.len() });
    }
    let mut cells = vec![ProgramCell {
        pos: [0; 3],
        parent: None,
    }];
    let mut taken: BTreeMap<[i16; 3], u16> = BTreeMap::from([([0; 3], 0)]);
    let mut forks: Vec<u16> = Vec::new();
    let mut current: u16 = 0;
    for (at, found) in text.char_indices() {
        match found {
            '[' => {
                if forks.len() >= MAX_FORK_DEPTH {
                    return Err(ProgramError::TooDeep { at });
                }
                forks.push(current);
            }
            ']' => current = forks.pop().ok_or(ProgramError::ReturnWithoutFork { at })?,
            letter => {
                let offset = STEPS
                    .iter()
                    .find(|(one, _)| *one == turned(letter, quarters))
                    .map(|(_, offset)| *offset)
                    .ok_or(ProgramError::UnknownStep { at, found })?;
                let from = cells
                    .get(usize::from(current))
                    .map_or([0; 3], |cell| cell.pos);
                let pos = add(from, offset).ok_or(ProgramError::TooFar { at })?;
                if taken.contains_key(&pos) {
                    return Err(ProgramError::Revisits { at });
                }
                let touches_another = STEPS.iter().any(|(_, offset)| {
                    add(pos, *offset).is_some_and(|next| next != from && taken.contains_key(&next))
                });
                if touches_another {
                    return Err(ProgramError::Touches { at });
                }
                let index = u16::try_from(cells.len())
                    .ok()
                    .filter(|&index| usize::from(index) < MAX_PROGRAM_CELLS)
                    .ok_or(ProgramError::TooManyCells { at })?;
                cells.push(ProgramCell {
                    pos,
                    parent: Some(current),
                });
                taken.insert(pos, index);
                current = index;
            }
        }
    }
    if !forks.is_empty() {
        return Err(ProgramError::UnreturnedFork);
    }
    Ok(cells)
}

fn add(a: [i16; 3], b: [i16; 3]) -> Option<[i16; 3]> {
    Some([
        a[0].checked_add(b[0])?,
        a[1].checked_add(b[1])?,
        a[2].checked_add(b[2])?,
    ])
}

/// The canonical text of `cells` (each after its parent, the origin first, as [`decode_program`]
/// gives them): depth first, each cell's children in their order in `cells`, every child but
/// the last inside a fork. `None` when a cell's parent is not before it, or a child is not
/// one step from its parent.
#[must_use]
pub fn encode_program(cells: &[ProgramCell]) -> Option<String> {
    let mut children: Vec<Vec<usize>> = vec![Vec::new(); cells.len()];
    for (index, cell) in cells.iter().enumerate().skip(1) {
        let parent = usize::from(cell.parent?);
        if parent >= index {
            return None;
        }
        children.get_mut(parent)?.push(index);
    }
    let letter = |from: [i16; 3], to: [i16; 3]| {
        let offset = [to[0] - from[0], to[1] - from[1], to[2] - from[2]];
        STEPS
            .iter()
            .find(|(_, one)| *one == offset)
            .map(|(letter, _)| *letter)
    };
    // Depth first with an explicit stack; every child but the last is a fork, closed once its
    // whole subtree is written. Pushed in reverse, so they come out in order.
    enum Item {
        Cell { index: usize, fork: bool },
        Close,
    }
    let mut text = String::new();
    let mut stack = vec![Item::Cell {
        index: 0,
        fork: false,
    }];
    while let Some(item) = stack.pop() {
        let Item::Cell { index, fork } = item else {
            text.push(']');
            continue;
        };
        let cell = cells.get(index)?;
        if let Some(parent) = cell.parent {
            if fork {
                text.push('[');
            }
            text.push(letter(cells.get(usize::from(parent))?.pos, cell.pos)?);
        }
        if let Some((&last, firsts)) = children.get(index)?.split_last() {
            stack.push(Item::Cell {
                index: last,
                fork: false,
            });
            for &kid in firsts.iter().rev() {
                stack.push(Item::Close);
                stack.push(Item::Cell {
                    index: kid,
                    fork: true,
                });
            }
        }
    }
    Some(text)
}

/// The smallest box holding every cell: (min, max), both inclusive.
#[must_use]
pub fn program_bounds(cells: &[ProgramCell]) -> ([i16; 3], [i16; 3]) {
    cells.iter().fold(([0; 3], [0; 3]), |(min, max), cell| {
        (
            std::array::from_fn(|axis| min[axis].min(cell.pos[axis])),
            std::array::from_fn(|axis| max[axis].max(cell.pos[axis])),
        )
    })
}

#[cfg(test)]
mod tests;
