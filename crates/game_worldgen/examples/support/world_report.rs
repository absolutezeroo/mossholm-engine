//! The world report (`docs/specs/worldgen.md` step G0): the whole world drawn from above and
//! measured, one column per settings and seed, so that a change of the land is judged on numbers
//! beside the pictures. Everything comes from the 2D noises (`WorldGenerator::estimate`): no
//! chunk is generated.
//!
//! Its floats are free of the generator's determinism rules: the report is not the world.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use game_content::worldgen::WorldgenSettings;
use game_worldgen::{Courses, LEVEL_PARTS, Overview, Reach, WorldGenerator, shade};

/// Samples along the world's side.
const SIDE: u32 = 1024;
/// The least area of a sea, or of a land mass, in km² (blocks are metres): smaller ones are
/// ponds and islets.
const LARGE: f64 = 1.0;
/// Two biomes whose boxes are this far apart in temperature have no reason to touch.
const FAR_CLIMATES: f32 = 0.9;
/// How many pairs of biomes that touch are named.
const PAIRS: usize = 10;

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

/// How many sides of cells separate each two of `kinds`, the smaller first; `None` has no border.
fn borders(kinds: &[Option<u8>], side: usize) -> BTreeMap<(u8, u8), usize> {
    let mut borders = BTreeMap::new();
    for (cell, kind) in kinds.iter().enumerate() {
        // Each side once: from the cell before it.
        for next in neighbours(cell, side, kinds.len()).filter(|&next| next > cell) {
            if let (Some(a), Some(b)) = (*kind, kinds[next])
                && a != b
            {
                *borders.entry((a.min(b), a.max(b))).or_default() += 1;
            }
        }
    }
    borders
}

/// How far apart two boxes are along an axis, by their middles and half widths; 0 when they meet.
fn gap(a: f32, spread_a: f32, b: f32, spread_b: f32) -> f32 {
    ((a - b).abs() - spread_a - spread_b).max(0.0)
}

/// Which biomes of the land touch, whether far climates do, and which are nowhere. `kinds`: the biome of each
/// cell of the land.
fn region_lines(
    settings: &WorldgenSettings,
    kinds: &[Option<u8>],
    side: usize,
) -> Vec<(String, String)> {
    let biome = |number: u8| settings.biomes.get(usize::from(number));
    let name = |number| biome(number).map_or("?", |biome| biome.name.as_str());
    let borders = borders(kinds, side);
    let all: usize = borders.values().sum();
    let far = |a, b| {
        let box_of = |number| {
            biome(number).map(|biome| {
                let spread = biome.climate.spread.unwrap_or_default();
                (biome.climate.temperature, spread.temperature)
            })
        };
        let (Some((a, spread_a)), Some((b, spread_b))) = (box_of(a), box_of(b)) else {
            return false;
        };
        // A place has no climate: it is at home in those of what it takes over.
        a.is_finite() && b.is_finite() && gap(a, spread_a, b, spread_b) >= FAR_CLIMATES
    };
    let apart = borders.iter().filter(|&(&(a, b), _)| far(a, b));
    let apart = apart.map(|(_, &sides)| sides).sum();
    let mut pairs: Vec<_> = borders.iter().collect();
    // The longest first, then by number.
    pairs.sort_by_key(|&(pair, &sides)| (std::cmp::Reverse(sides), pair));
    let touch: Vec<String> = pairs
        .iter()
        .take(PAIRS)
        .map(|&(&(a, b), &sides)| {
            format!("`{}` and `{}` {}", name(a), name(b), percent(sides, all))
        })
        .collect();
    let covers: BTreeSet<u8> = kinds.iter().copied().flatten().collect();
    let nowhere: Vec<String> = (0..=u8::MAX)
        .zip(&settings.biomes)
        .filter(|(number, biome)| biome.depth.is_none() && !covers.contains(number))
        .map(|(_, biome)| format!("`{}`", biome.name))
        .collect();
    let listed = |names: Vec<String>| {
        if names.is_empty() {
            "none".to_owned()
        } else {
            names.join(", ")
        }
    };
    vec![
        ("regions that touch most".to_owned(), listed(touch)),
        (
            "borders between far climates".to_owned(),
            percent(apart, all),
        ),
        ("regions that cover nothing".to_owned(), listed(nowhere)),
    ]
}

/// The value at quantile `q` of `sorted`.
fn quantile<T: Copy + Default>(sorted: &[T], q: f64) -> T {
    let last = sorted.len().saturating_sub(1);
    sorted
        .get((last as f64 * q).round() as usize)
        .copied()
        .unwrap_or_default()
}

pub fn percent(part: usize, whole: usize) -> String {
    format!("{:.1} %", 100.0 * part as f64 / whole.max(1) as f64)
}

/// Draws and measures the whole world of `generator`, made with `settings`; `octaves` is what its land costs a
/// column.
pub fn measure(
    label: String,
    generator: &WorldGenerator,
    settings: &WorldgenSettings,
    octaves: u32,
) -> World {
    let sea_level = settings.sea_level;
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
    let kinds: Vec<Option<u8>> = samples
        .iter()
        .map(|s| (s.surface > sea_level).then_some(s.biome.0))
        .collect();
    lines.extend(region_lines(settings, &kinds, side));
    let provinces: Vec<Option<&str>> = (0..SIDE)
        .flat_map(|pz| (0..SIDE).map(move |px| (px, pz)))
        .map(|(px, pz)| generator.province(view.world(0, px), view.world(0, pz)))
        .collect();
    let names: Vec<Option<&str>> = samples
        .iter()
        .map(|s| (s.surface > sea_level).then_some(s.biome))
        .map(|biome| generator.biome_name(biome?))
        .collect();
    lines.extend(super::provinces::lines(&super::provinces::Cells {
        provinces: &provinces,
        biomes: &names,
        side,
        scale: view.scale,
    }));
    lines.push(("noise octaves a column".to_owned(), octaves.to_string()));
    lines.push((
        "time a column (this machine)".to_owned(),
        format!("{nanos} ns"),
    ));
    let mut pixels = shade(&heights, side, view.scale);
    let started = std::time::Instant::now();
    if let Some(courses) = generator.courses() {
        let took = started.elapsed().as_millis();
        lines.extend(course_lines(generator, &courses, sea_level));
        lines.extend(super::journeys::lines(generator, &courses));
        lines.push((
            "courses, time (this machine)".to_owned(),
            format!("{took} ms"),
        ));
        draw_courses(&mut pixels, &view, &courses);
    }
    World {
        label,
        pixels,
        side: SIDE,
        lines,
    }
}

/// What the courses are like, and how far the land under them is from the height they run at.
fn course_lines(
    generator: &WorldGenerator,
    courses: &Courses,
    sea_level: i32,
) -> Vec<(String, String)> {
    let node_km2 = (f64::from(courses.grid()) / 1000.0).powi(2);
    let blocks = |parts: i32| f64::from(parts) / f64::from(LEVEL_PARTS);
    let mut longest_above: BTreeMap<u32, f64> = BTreeMap::new();
    let (mut total, mut longest) = (0.0, 0.0_f64);
    let mut mouths: Vec<f64> = Vec::new();
    let mut drops: Vec<i32> = Vec::new();
    let mut over: Vec<i32> = Vec::new();
    // From the sources down.
    for reach in courses.reaches().iter().rev() {
        let (dx, dz) = (reach.to.x - reach.from.x, reach.to.z - reach.from.z);
        let length = f64::from(dx).hypot(f64::from(dz)) / 1000.0;
        total += length;
        let whole = length + longest_above.get(&reach.from.node).copied().unwrap_or(0.0);
        if reach.to.outlet {
            mouths.push(f64::from(reach.to.catchment));
            longest = longest.max(whole);
        } else {
            let known = longest_above.entry(reach.to.node).or_default();
            *known = known.max(whole);
        }
        drops.push(
            reach.from.level.div_euclid(LEVEL_PARTS) - reach.to.level.div_euclid(LEVEL_PARTS),
        );
        let ground = generator.estimate(reach.from.x, reach.from.z).surface;
        over.push(ground * LEVEL_PARTS - reach.from.level);
    }
    // One that no other reaches begins there.
    let joined: BTreeSet<u32> = courses.reaches().iter().map(|r| r.to.node).collect();
    let begins = |r: &&Reach| !joined.contains(&r.from.node);
    let beginnings = courses.reaches().iter().filter(begins).count();
    let springs = |r: &&Reach| begins(r) && courses.floods(r.from.x, r.from.z);
    let in_hollows = courses.reaches().iter().filter(springs).count();
    let alone = beginnings.saturating_sub(in_hollows + courses.pools().len());
    drops.sort_unstable();
    over.sort_unstable();
    let side = courses.side() as usize;
    let mut flooded = vec![false; side * side];
    let mut depths: Vec<i32> = Vec::new();
    for hollow in courses.hollows() {
        flooded[hollow.node as usize] = true;
        depths.push(hollow.level - hollow.ground);
    }
    depths.sort_unstable();
    let (lakes, _) = components(&flooded, side);
    let share = |count: usize| percent(count, over.len());
    let line = |name: &str, value: String| (format!("courses, {name}"), value);
    vec![
        line("mouths", mouths.len().to_string()),
        line(
            "mouths of 10 km² or more",
            mouths
                .iter()
                .filter(|&&area| area >= 10.0)
                .count()
                .to_string(),
        ),
        line(
            "largest basin",
            format!("{:.0} km²", mouths.iter().copied().fold(0.0, f64::max)),
        ),
        line("length in all", format!("{total:.0} km")),
        line("longest", format!("{longest:.1} km")),
        line("beginnings", beginnings.to_string()),
        line("beginnings in a hollow", in_hollows.to_string()),
        line("beginnings from nothing", alone.to_string()),
        line("mouths in several arms", {
            let arms: usize = courses.fans().iter().map(|fan| fan.arms.len()).sum();
            format!("{} of {arms} arms in all", courses.fans().len())
        }),
        line("pools that stand alone, of each kind", {
            let pools = courses.lone_pools();
            let kinds = pools.iter().map(|p| p.kind + 1).max().unwrap_or(0);
            let of = |kind| pools.iter().filter(|p| p.kind == kind).count().to_string();
            (0..kinds).map(of).collect::<Vec<_>>().join(", ")
        }),
        line("pools of each kind, and their median radius", {
            let kinds = courses.pools().iter().map(|p| p.kind + 1).max();
            let of = |kind| {
                let radii = courses.pools().iter().filter(|p| p.kind == kind);
                let mut radii: Vec<i32> = radii.map(|p| p.radius.round() as i32).collect();
                radii.sort_unstable();
                format!("{} ({})", radii.len(), quantile(&radii, 0.5))
            };
            let kinds: Vec<String> = (0..kinds.unwrap_or(0)).map(of).collect();
            kinds.join(", ")
        }),
        line(
            "hollows, share of the land",
            percent(courses.hollows().len(), courses.land()),
        ),
        line("hollows, in number", lakes.len().to_string()),
        line(
            "largest hollow",
            format!(
                "{:.2} km²",
                lakes.iter().copied().max().unwrap_or(0) as f64 * node_km2
            ),
        ),
        line("hollows' depth, median and 90 %", {
            let at = |q| blocks(quantile(&depths, q));
            format!("{:.1} and {:.1}", at(0.5), at(0.9))
        }),
        line(
            "highest level over the sea",
            format!(
                "{:.0}",
                courses
                    .reaches()
                    .iter()
                    .map(|r| r.from.level)
                    .max()
                    .map_or(0.0, blocks)
                    - f64::from(sea_level)
            ),
        ),
        line(
            "reaches that step down",
            share(drops.iter().filter(|&&drop| drop > 0).count()),
        ),
        line(
            "reaches that drop 4 blocks or more",
            share(drops.iter().filter(|&&drop| drop >= 4).count()),
        ),
        line(
            "highest drop in a reach",
            drops.last().map_or(0, |&drop| drop).to_string(),
        ),
        line("land over the level, 1 %, median and 99 %", {
            let at = |q| blocks(quantile(&over, q));
            format!("{:.0}, {:.0} and {:.0}", at(0.01), at(0.5), at(0.99))
        }),
    ]
}

/// Draws `courses` over the picture of `view`: each reach at its width, at least a pixel, and
/// each hollow as a square of the grid.
pub fn draw_courses(pixels: &mut [[u8; 3]], view: &Overview, courses: &Courses) {
    const COURSE: [u8; 3] = [30, 90, 220];
    const HOLLOW: [u8; 3] = [80, 170, 250];
    let side = f64::from(view.side);
    let scale = f64::from(view.scale);
    let place = |v: i32, center: i32| (f64::from(v) - f64::from(center)) / scale + side / 2.0;
    let mut square = |(x, z): (f64, f64), half: f64, color: [u8; 3]| {
        let span = |c: f64| {
            let from = (c - half).round().clamp(0.0, side) as usize;
            let to = (c + half).round().clamp(0.0, side) as usize;
            from..to
        };
        for pz in span(z) {
            for px in span(x) {
                if let Some(pixel) = pixels.get_mut(pz * view.side as usize + px) {
                    *pixel = color;
                }
            }
        }
    };
    for hollow in courses.hollows() {
        let at = (
            place(hollow.x, view.center.0),
            place(hollow.z, view.center.1),
        );
        square(
            at,
            (f64::from(courses.grid()) / scale / 2.0).max(0.5),
            HOLLOW,
        );
    }
    for pool in courses.pools().iter().chain(courses.lone_pools()) {
        let at = (place(pool.x, view.center.0), place(pool.z, view.center.1));
        square(at, (f64::from(pool.radius) / scale * 0.8).max(0.5), COURSE);
    }
    for reach in courses.reaches() {
        let (x0, z0) = (
            place(reach.from.x, view.center.0),
            place(reach.from.z, view.center.1),
        );
        let (x1, z1) = (
            place(reach.to.x, view.center.0),
            place(reach.to.z, view.center.1),
        );
        let steps = ((x1 - x0).abs().max((z1 - z0).abs()) * 2.0).ceil().max(1.0);
        for step in 0..=steps as u32 {
            let t = f64::from(step) / steps;
            let width = f64::from(reach.from.width) * (1.0 - t) + f64::from(reach.to.width) * t;
            let at = (x0 + (x1 - x0) * t, z0 + (z1 - z0) * t);
            square(at, (width / scale / 2.0).max(0.5), COURSE);
        }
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
    fn borders_are_counted_by_pair() {
        let of = |rows: [&str; 2]| {
            let kinds: Vec<Option<u8>> = (rows.concat().bytes())
                .map(|c| (c != b'.').then_some(c))
                .collect();
            borders(&kinds, 3)
        };
        let pair = (b'a', b'b');
        // One side in each row, one between the rows.
        assert_eq!(of(["aab", "abb"]), BTreeMap::from([(pair, 3)]));
        assert_eq!(of(["bba", "baa"]), BTreeMap::from([(pair, 3)]));
        // The sea between two is no border, nor is the end of a row beside the start of the next.
        assert_eq!(of(["a.b", "..b"]), BTreeMap::new());
        assert_eq!(of(["..a", "b.a"]), BTreeMap::new());
    }

    #[test]
    fn the_gap_of_two_boxes() {
        assert!((gap(-1.0, 0.5, 0.65, 0.0) - 1.15).abs() < 1e-6);
        assert!((gap(0.65, 0.0, -1.0, 0.5) - 1.15).abs() < 1e-6);
        assert_eq!(gap(0.0, 0.5, 0.6, 0.2), 0.0);
        assert_eq!(gap(0.0, 2.0, 0.1, 0.0), 0.0);
    }

    /// The land of the game's own file: what touches, the far climates, and a biome that is nowhere.
    #[test]
    fn the_regions_of_a_world_are_told() {
        let mut settings = game_content::worldgen::load_worldgen(
            include_str!("../../../../content/mossholm_survival/world/worldgen.ron"),
            &game_content::test_support::shipped_registry(),
        )
        .unwrap();
        settings.biomes.truncate(3);
        for (i, (name, temperature)) in [("t:cold", -1.0), ("t:mild", -0.2), ("t:hot", 0.5)]
            .into_iter()
            .enumerate()
        {
            let biome = &mut settings.biomes[i];
            (biome.name, biome.depth) = (name.to_owned(), None);
            biome.climate.temperature = temperature;
            biome.climate.spread = None;
        }
        let value = |kinds: &[Option<u8>], name: &str| {
            let lines = region_lines(&settings, kinds, 2);
            let line = lines.into_iter().find(|(line, _)| line == name);
            line.unwrap().1
        };
        // Three sides: cold and mild once, cold and hot once, mild and hot... the sea.
        let kinds = [Some(0), Some(1), Some(2), None];
        assert_eq!(
            value(&kinds, "regions that touch most"),
            "`t:cold` and `t:mild` 50.0 %, `t:cold` and `t:hot` 50.0 %"
        );
        assert_eq!(value(&kinds, "borders between far climates"), "50.0 %");
        assert_eq!(value(&kinds, "regions that cover nothing"), "none");
        let kinds = [Some(1); 4];
        assert_eq!(value(&kinds, "regions that touch most"), "none");
        assert_eq!(value(&kinds, "borders between far climates"), "0.0 %");
        assert_eq!(
            value(&kinds, "regions that cover nothing"),
            "`t:cold`, `t:hot`"
        );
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
