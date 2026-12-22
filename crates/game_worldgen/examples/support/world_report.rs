//! The world report (`docs/specs/worldgen.md` step G0): the whole world drawn from above and
//! measured, one column per settings and seed, so that a change of the land is judged on numbers
//! beside the pictures. Everything comes from the 2D noises (`WorldGenerator::estimate`): no
//! chunk is generated.
//!
//! Its floats are free of the generator's determinism rules: the report is not the world.

use std::collections::BTreeMap;
use std::fmt::Write as _;

use game_worldgen::{Overview, WorldGenerator, shade};

/// Samples along the world's side.
const SIDE: u32 = 1024;
/// The least area of a sea, or of a land mass, in km² (blocks are metres): smaller ones are
/// ponds and islets.
const LARGE: f64 = 1.0;

/// One world, drawn and measured.
pub struct World {
    pub label: String,
    /// RGB, row by row, `side` per row.
    pub pixels: Vec<[u8; 3]>,
    pub side: u32,
    /// Name and value, in the order of the report's lines.
    lines: Vec<(String, String)>,
}

/// Connected cells of one kind (by their sides), as cells per component, and the component of
/// each cell.
fn components(kind: &[bool], side: usize) -> (Vec<usize>, Vec<Option<usize>>) {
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
fn neighbours(cell: usize, side: usize, len: usize) -> impl Iterator<Item = usize> {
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

/// Steps (by the sides of the cells) from each cell to the nearest of `from`; `None` when there
/// is none.
fn steps_to(from: &[bool], side: usize) -> Vec<Option<u32>> {
    let mut steps: Vec<Option<u32>> = from.iter().map(|&at| at.then_some(0)).collect();
    let mut ring: Vec<usize> = (0..from.len()).filter(|&i| from[i]).collect();
    let mut distance = 0;
    while !ring.is_empty() {
        distance += 1;
        let mut next_ring = Vec::new();
        for cell in ring {
            for next in neighbours(cell, side, from.len()) {
                if steps[next].is_none() {
                    steps[next] = Some(distance);
                    next_ring.push(next);
                }
            }
        }
        ring = next_ring;
    }
    steps
}

/// The value at quantile `q` of `sorted`.
fn quantile<T: Copy + Default>(sorted: &[T], q: f64) -> T {
    let last = sorted.len().saturating_sub(1);
    sorted
        .get((last as f64 * q).round() as usize)
        .copied()
        .unwrap_or_default()
}

fn percent(part: usize, whole: usize) -> String {
    format!("{:.1} %", 100.0 * part as f64 / whole.max(1) as f64)
}

/// Draws and measures the whole world of `generator`; `octaves` is what its land costs a column.
pub fn measure(label: String, generator: &WorldGenerator, sea_level: i32, octaves: u32) -> World {
    let view = Overview::whole_world(SIDE);
    let side = SIDE as usize;
    let started = std::time::Instant::now();
    let samples: Vec<_> = (0..SIDE)
        .flat_map(|pz| (0..SIDE).map(move |px| (px, pz)))
        .map(|(px, pz)| generator.estimate(view.world(0, px), view.world(0, pz)))
        .collect();
    let nanos = started.elapsed().as_nanos() / samples.len().max(1) as u128;

    let heights: Vec<i32> = samples.iter().map(|s| s.surface - sea_level).collect();
    let wet: Vec<bool> = heights.iter().map(|&h| h <= 0).collect();
    let dry: Vec<bool> = wet.iter().map(|&w| !w).collect();
    let cell_km2 = (f64::from(view.scale) / 1000.0).powi(2);
    let is_large = |cells: usize| cells as f64 * cell_km2 >= LARGE;
    let (seas, sea_of) = components(&wet, side);
    let (lands, _) = components(&dry, side);
    let in_sea: Vec<bool> = sea_of
        .iter()
        .map(|sea| sea.is_some_and(|sea| is_large(seas[sea])))
        .collect();
    let land = dry.iter().filter(|&&d| d).count();
    let ponds = wet.iter().zip(&in_sea).filter(|&(&w, &s)| w && !s).count();
    let mut coast: Vec<u32> = steps_to(&in_sea, side)
        .into_iter()
        .zip(&dry)
        .filter_map(|(steps, &dry)| steps.filter(|_| dry))
        .collect();
    coast.sort_unstable();
    let kilometres = |q| {
        format!(
            "{:.2} km",
            f64::from(quantile(&coast, q) * view.scale) / 1000.0
        )
    };
    let mut over: Vec<i32> = heights.iter().copied().filter(|&h| h > 0).collect();
    over.sort_unstable();
    let largest = |areas: &[usize]| {
        let cells = areas.iter().copied().max().unwrap_or(0);
        format!("{:.0} km²", cells as f64 * cell_km2)
    };
    let count = |areas: &[usize]| areas.iter().filter(|&&a| is_large(a)).count();

    let mut lines = vec![
        (
            "sea level or lower".to_owned(),
            percent(samples.len() - land, samples.len()),
        ),
        ("seas of 1 km² or more".to_owned(), count(&seas).to_string()),
        ("largest sea".to_owned(), largest(&seas)),
        (
            "ponds, in number".to_owned(),
            (seas.len() - count(&seas)).to_string(),
        ),
        (
            "ponds, share of the land's area".to_owned(),
            percent(ponds, land + ponds),
        ),
        (
            "lands of 1 km² or more".to_owned(),
            count(&lands).to_string(),
        ),
        ("largest land".to_owned(), largest(&lands)),
        (
            "islets, in number".to_owned(),
            (lands.len() - count(&lands)).to_string(),
        ),
        (
            "land to the nearest sea, median".to_owned(),
            kilometres(0.5),
        ),
        ("land to the nearest sea, 90 %".to_owned(), kilometres(0.9)),
    ];
    for (name, q) in [
        ("10 %", 0.1),
        ("median", 0.5),
        ("90 %", 0.9),
        ("99 %", 0.99),
    ] {
        lines.push((
            format!("land's height, {name}"),
            quantile(&over, q).to_string(),
        ));
    }
    let mut biomes: BTreeMap<&str, usize> = BTreeMap::new();
    for sample in samples.iter().filter(|s| s.surface > sea_level) {
        *biomes
            .entry(generator.biome_name(sample.biome).unwrap_or("?"))
            .or_default() += 1;
    }
    for (name, cells) in biomes {
        lines.push((format!("land in `{name}`"), percent(cells, land)));
    }
    lines.push(("noise octaves a column".to_owned(), octaves.to_string()));
    lines.push((
        "time a column (this machine)".to_owned(),
        format!("{nanos} ns"),
    ));
    World {
        label,
        pixels: shade(&heights, side, view.scale),
        side: SIDE,
        lines,
    }
}

/// The worlds' measures as one Markdown table, a column each; a line a world lacks is `-`.
pub fn table(worlds: &[World]) -> String {
    let mut out = format!(
        "# World report\n\nThe whole world from {SIDE} × {SIDE} block columns, 2D noises only: \
         land narrower than {} blocks may be missed.\n\n|",
        Overview::whole_world(SIDE).scale
    );
    for world in worlds {
        let _ = write!(out, " | {}", world.label);
    }
    out.push_str(" |\n|---");
    out.push_str(&"|---".repeat(worlds.len()));
    out.push_str("|\n");
    let mut names: Vec<&str> = Vec::new();
    for (name, _) in worlds.iter().flat_map(|w| &w.lines) {
        if !names.contains(&name.as_str()) {
            names.push(name);
        }
    }
    for name in names {
        let _ = write!(out, "| {name}");
        for world in worlds {
            let value = world.lines.iter().find(|(n, _)| n == name);
            let _ = write!(out, " | {}", value.map_or("-", |(_, value)| value));
        }
        out.push_str(" |\n");
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `#` is true.
    fn grid(rows: &[&str]) -> (Vec<bool>, usize) {
        (
            rows.concat().chars().map(|c| c == '#').collect(),
            rows[0].len(),
        )
    }

    #[test]
    fn components_join_by_their_sides_only() {
        let (kind, side) = grid(&["##.#", "...#", "#..."]);
        let (sizes, of) = components(&kind, side);
        assert_eq!(sizes, [2, 2, 1]);
        assert_eq!(
            (of[0], of[1], of[2], of[8]),
            (Some(0), Some(0), None, Some(2))
        );
        // The end of a row does not touch the start of the next.
        let (kind, side) = grid(&["..#", "#.."]);
        assert_eq!(components(&kind, side).0, [1, 1]);
    }

    #[test]
    fn steps_count_from_the_nearest() {
        let (from, side) = grid(&["#...", "....", "...#"]);
        let steps = steps_to(&from, side);
        assert_eq!(steps[..4], [Some(0), Some(1), Some(2), Some(2)]);
        assert_eq!(steps_to(&[false; 4], 2), [None; 4]);
    }

    #[test]
    fn worlds_stand_side_by_side() {
        let world = |label: &str, lines: &[(&str, &str)]| World {
            label: label.to_owned(),
            pixels: Vec::new(),
            side: 0,
            lines: lines
                .iter()
                .map(|&(n, v)| (n.to_owned(), v.to_owned()))
                .collect(),
        };
        let text = table(&[
            world("a", &[("seas", "3"), ("only a", "1")]),
            world("b", &[("seas", "4")]),
        ]);
        assert!(
            text.contains("| seas | 3 | 4 |\n| only a | 1 | - |\n"),
            "{text}"
        );
        assert_eq!(quantile::<i32>(&[], 0.5), 0);
        assert_eq!(quantile(&[1, 2, 3], 0.5), 2);
    }
}
