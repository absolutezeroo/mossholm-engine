//! A map of cells, row by row, cut in patches: what touches what by a side.

/// Connected cells of one kind (by their sides), as cells per component, and the component of
/// each cell.
pub fn components(kind: &[bool], side: usize) -> (Vec<usize>, Vec<Option<usize>>) {
    let mut sizes = Vec::new();
    let mut component = vec![None; kind.len()];
    let mut waiting = Vec::new();
    for start in 0..kind.len() {
        if !kind[start] || component[start].is_some() {
            continue;
        }
        let id = sizes.len();
        component[start] = Some(id);
        waiting.push(start);
        let mut size = 0;
        while let Some(cell) = waiting.pop() {
            size += 1;
            for next in neighbours(cell, side, kind.len()) {
                if kind[next] && component[next].is_none() {
                    component[next] = Some(id);
                    waiting.push(next);
                }
            }
        }
        sizes.push(size);
    }
    (sizes, component)
}

/// The cells sharing a side with `cell`.
pub fn neighbours(cell: usize, side: usize, len: usize) -> impl Iterator<Item = usize> {
    let x = cell % side;
    [
        (x > 0).then(|| cell - 1),
        (x + 1 < side).then_some(cell + 1),
        (cell >= side).then(|| cell - side),
        (cell + side < len).then_some(cell + side),
    ]
    .into_iter()
    .flatten()
}
