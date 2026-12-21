//! Reads divan's result table (divan 0.1 prints no machine-readable output): each leaf row's
//! path through the tree (`greedy/Rough`) and its median.
//!
//! The table, as `divan::tree_painter` writes it: a first line with the bench binary's name and
//! the column headers; then one line per node, its name after a branch (`├─ ` or `╰─ `) whose
//! position gives the depth (three characters a level); a leaf's line goes on with its columns
//! (`fastest │ slowest │ median │ mean │ samples │ iters`), each time a number and a unit;
//! counter rows (throughput) follow a leaf without a branch, and are skipped.

/// One measured row: `path` joins the names from the bench function down (`greedy/Rough`).
#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    pub path: String,
    /// The median, in microseconds.
    pub median_us: f64,
}

/// The column index of the median (fastest, slowest, median, mean, samples, iters).
const MEDIAN_COLUMN: usize = 2;

/// Every leaf row of `output` (anything else, compiler noise included, is ignored).
pub fn parse(output: &str) -> Vec<Row> {
    let mut names: Vec<String> = Vec::new();
    let mut rows = Vec::new();
    for line in output.lines() {
        let Some((depth, rest)) = branch(line) else {
            continue;
        };
        let (name, columns) = match rest.split_once('│') {
            Some((head, tail)) => (head.trim(), Some(tail)),
            None => (rest.trim(), None),
        };
        // The name's first column (fastest) shares the text before the first `│`: the name
        // is what comes before two spaces.
        let (name, fastest) = match name.split_once("  ") {
            Some((name, fastest)) => (name.trim(), Some(fastest.trim())),
            None => (name, None),
        };
        names.truncate(depth);
        names.push(name.to_owned());
        let Some(columns) = columns else {
            continue;
        };
        let cells: Vec<&str> = std::iter::once(fastest.unwrap_or(""))
            .chain(columns.split('│').map(str::trim))
            .collect();
        if let Some(median_us) = cells.get(MEDIAN_COLUMN).and_then(|cell| duration_us(cell)) {
            rows.push(Row {
                path: names.join("/"),
                median_us,
            });
        }
    }
    rows
}

/// The depth and the text after the branch of a node line, `None` for any other line.
fn branch(line: &str) -> Option<(usize, &str)> {
    let (index, marker) = ["├─ ", "╰─ "]
        .iter()
        .filter_map(|marker| line.find(marker).map(|index| (index, *marker)))
        .min_by_key(|(index, _)| *index)?;
    let depth = line.get(..index)?.chars().count() / 3;
    Some((depth, line.get(index + marker.len()..)?))
}

/// A divan duration (`23.79 µs`, `1.2 ms`, `500 ns`, `2 s`, `310 ps`) in microseconds.
pub fn duration_us(text: &str) -> Option<f64> {
    let (number, unit) = text.trim().split_once(' ')?;
    let value: f64 = number.trim().parse().ok()?;
    let scale = match unit.trim() {
        "ps" => 1e-6,
        "ns" => 1e-3,
        "µs" | "us" => 1.0,
        "ms" => 1e3,
        "s" => 1e6,
        _ => return None,
    };
    (value.is_finite() && value >= 0.0).then_some(value * scale)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The shape of a real run (`cargo bench -p game_voxel --bench greedy`): two functions,
    /// arguments as leaves, counter rows under the leaves.
    const TABLE: &str = "\
greedy             fastest       │ slowest       │ median        │ mean          │ samples │ iters
├─ greedy                        │               │               │               │         │
│  ├─ Cube         1.1 µs        │ 3.4 µs        │ 1.25 µs       │ 1.3 µs        │ 100     │ 400
│  │               12 Mitem/s    │ 4 Mitem/s     │ 10 Mitem/s    │ 9 Mitem/s     │         │
│  ╰─ Rough        2.512 ms      │ 3.1 ms        │ 2.67 ms       │ 2.7 ms        │ 100     │ 100
╰─ naive                         │               │               │               │         │
   ├─ Cube         900 ns        │ 2 µs          │ 950 ns        │ 1 µs          │ 100     │ 800
   ╰─ Rough        1.5 ms        │ 2 ms          │ 1.62 ms       │ 1.7 ms        │ 100     │ 100
";

    #[test]
    fn leaves_are_read_with_their_paths_and_medians() {
        let rows = parse(TABLE);
        let expected = [
            ("greedy/Cube", 1.25),
            ("greedy/Rough", 2670.0),
            ("naive/Cube", 0.95),
            ("naive/Rough", 1620.0),
        ];
        assert_eq!(rows.len(), expected.len(), "{rows:?}");
        for (row, (path, us)) in rows.iter().zip(expected) {
            assert_eq!(row.path, path);
            assert!((row.median_us - us).abs() < 1e-9, "{row:?}");
        }
    }

    #[test]
    fn a_bench_without_arguments_is_its_own_leaf() {
        let table = "\
light                fastest       │ slowest       │ median        │ mean          │ samples │ iters
├─ canopy_arrive     650 µs        │ 900 µs        │ 700 µs        │ 710 µs        │ 100     │ 100
╰─ surface_arrive    200 µs        │ 300 µs        │ 230 µs        │ 240 µs        │ 100     │ 100
";
        let rows = parse(table);
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[1].path, "surface_arrive");
        assert_eq!(rows[1].median_us, 230.0);
    }

    #[test]
    fn units_scale_to_microseconds() {
        for (text, us) in [
            ("310 ps", 0.00031),
            ("500 ns", 0.5),
            ("23.79 µs", 23.79),
            ("1.2 ms", 1200.0),
            ("2 s", 2_000_000.0),
        ] {
            let got = duration_us(text).expect(text);
            assert!((got - us).abs() < 1e-9, "{text}: {got}");
        }
        for bad in ["", "12", "12 min", "x ms", "-1 ms", "NaN ms"] {
            assert_eq!(duration_us(bad), None, "{bad}");
        }
    }
}
