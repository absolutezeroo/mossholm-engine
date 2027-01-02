//! What the world report says of the rocks (`docs/specs/geography.md`, "Geology"): how much of the land each
//! province has, how wide it is, and which biomes lie over it. A province under one biome alone would say nothing
//! the surface does not.

use std::collections::BTreeMap;

use super::world_report::percent;

/// Of what lies over a province, or under a biome, the first ones are named.
const NAMED: usize = 5;

/// The provinces of the world's cells, row by row, and what the land over each is.
pub struct Cells<'a> {
    /// `None` in a world without.
    pub provinces: &'a [Option<&'a str>],
    /// The biome of a cell of the land, by its name.
    pub biomes: &'a [Option<&'a str>],
    pub side: usize,
    /// Blocks along the side of one.
    pub scale: u32,
}

/// Name and value, in the order of the report's lines; none in a world of one rock.
pub fn lines(cells: &Cells<'_>) -> Vec<(String, String)> {
    let mut over: BTreeMap<&str, BTreeMap<&str, usize>> = BTreeMap::new();
    let mut under: BTreeMap<&str, BTreeMap<&str, usize>> = BTreeMap::new();
    for (province, biome) in cells.provinces.iter().zip(cells.biomes) {
        if let (Some(province), Some(biome)) = (province, biome) {
            *over.entry(province).or_default().entry(biome).or_default() += 1;
            *under.entry(biome).or_default().entry(province).or_default() += 1;
        }
    }
    let land: usize = over.values().flat_map(BTreeMap::values).sum();
    let mut lines = Vec::new();
    for (name, biomes) in &over {
        let own = biomes.values().sum();
        lines.push((format!("land over `{name}`"), percent(own, land)));
        lines.push((
            format!("blocks across `{name}`"),
            format!("{:.0}", across(cells, name)),
        ));
        lines.push((format!("biomes over `{name}`"), shares(biomes)));
    }
    for (name, provinces) in &under {
        lines.push((format!("rocks under `{name}`"), shares(provinces)));
    }
    lines
}

/// The mean length of a straight way across the province `name`, along the rows.
fn across(cells: &Cells<'_>, name: &str) -> f64 {
    let (mut inside, mut ways) = (0_u32, 0_u32);
    for row in cells.provinces.chunks(cells.side) {
        let mut before = None;
        for &province in row {
            if province == Some(name) {
                inside += 1;
                ways += u32::from(before != province);
            }
            before = province;
        }
    }
    f64::from(inside) * f64::from(cells.scale) / f64::from(ways.max(1))
}

/// The largest of `parts`, then by name.
fn shares(parts: &BTreeMap<&str, usize>) -> String {
    let all = parts.values().sum();
    let mut parts: Vec<(&&str, &usize)> = parts.iter().collect();
    parts.sort_by_key(|&(name, &cells)| (std::cmp::Reverse(cells), name));
    let named = parts.iter().take(NAMED);
    let named = named.map(|&(name, &cells)| format!("`{name}` {}", percent(cells, all)));
    named.collect::<Vec<_>>().join(", ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_rocks_of_a_world_are_told() {
        let (a, b) = (Some("t:a"), Some("t:b"));
        let (hill, sand) = (Some("t:hill"), Some("t:sand"));
        let cells = Cells {
            // A way of two cells, then of one, and one of three.
            provinces: &[a, a, b, a, a, a, a, b],
            // One of its cells is under the sea.
            biomes: &[hill, hill, hill, sand, None, hill, sand, sand],
            side: 4,
            scale: 64,
        };
        let lines = lines(&cells);
        let value = |name: &str| {
            let line = lines.iter().find(|(line, _)| line == name);
            line.map(|(_, value)| value.as_str())
        };
        assert_eq!(value("land over `t:a`"), Some("71.4 %"));
        assert_eq!(value("blocks across `t:a`"), Some("128"));
        assert_eq!(value("blocks across `t:b`"), Some("64"));
        assert_eq!(
            value("biomes over `t:a`"),
            Some("`t:hill` 60.0 %, `t:sand` 40.0 %")
        );
        assert_eq!(
            value("rocks under `t:sand`"),
            Some("`t:a` 66.7 %, `t:b` 33.3 %")
        );
        let none = Cells {
            provinces: &[None; 8],
            ..cells
        };
        assert!(super::lines(&none).is_empty());
    }
}
