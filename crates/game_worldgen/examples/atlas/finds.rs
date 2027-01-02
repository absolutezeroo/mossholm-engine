//! What a world has few of, looked for over the whole of it: its heights, the meetings of its regions, its lone
//! lands, its watercourses. From the 2D noises, a place every 64 blocks: what is smaller may be missed.

use game_content::worldgen::{WorldgenSettings, course_pools};
use game_worldgen::{ColumnEstimate, Courses, Overview, Reach, WorldGenerator};

use super::patches::{components, neighbours};
use super::ways::{descent, down_to_the_sea, length};

/// Samples along the world's side.
const SIDE: u32 = 1024;
/// How many are told of each thing.
const TOLD: usize = 3;
/// How far from each other those are at least, in samples: two kilometres.
const APART: usize = 32;
/// How many biomes, the rarest first.
const RARE: usize = 6;
/// How far from a place its neighbours are looked at, in samples: 320 blocks in all.
const AROUND: usize = 2;

/// Lines of four, parted by tabs: what was looked for, what it is there, and the block column, both empty for what is
/// nowhere. Names of the packs stay whole.
pub(super) fn finds(world: &WorldGenerator, settings: &WorldgenSettings) -> String {
    let land = Land::new(world, settings.sea_level);
    let mut told = Told(String::new());
    land.heights(world, &mut told);
    land.meetings(world, settings, &mut told);
    land.biomes(settings, &mut told);
    land.lone_lands(&mut told);
    if let Some(courses) = world.courses() {
        watercourses(&courses, &mut told);
        lakes(&courses, &mut told);
        pools(&courses, settings, &mut told);
    }
    told.0
}

struct Told(String);

impl Told {
    fn at(&mut self, sought: &str, what: &str, (x, z): (i32, i32)) {
        self.0 += &format!("{sought}\t{what}\t{x}\t{z}\n");
    }

    fn nowhere(&mut self, sought: &str, what: &str) {
        self.0 += &format!("{sought}\t{what}\t\t\n");
    }
}

/// The world, sampled.
struct Land {
    view: Overview,
    sea_level: i32,
    /// Row by row from the north-west.
    samples: Vec<ColumnEstimate>,
}

impl Land {
    fn new(world: &WorldGenerator, sea_level: i32) -> Self {
        let view = Overview::whole_world(SIDE);
        let places = (0..SIDE).flat_map(|row| (0..SIDE).map(move |column| (column, row)));
        let samples = places
            .map(|(x, z)| world.estimate(view.world(0, x), view.world(0, z)))
            .collect();
        Self {
            view,
            sea_level,
            samples,
        }
    }

    fn place(&self, cell: usize) -> (i32, i32) {
        let (x, z) = (cell as u32 % SIDE, cell as u32 / SIDE);
        (self.view.world(0, x), self.view.world(0, z))
    }

    fn is_dry(&self, cell: usize) -> bool {
        self.samples[cell].surface > self.sea_level
    }

    /// Square kilometres of so many samples.
    fn area(&self, cells: usize) -> f64 {
        cells as f64 * (f64::from(self.view.scale) / 1000.0).powi(2)
    }

    /// The best cells by `worth`, the largest first, none near another; `None` is not asked for.
    fn best(&self, worth: impl Fn(usize) -> Option<i64>) -> Vec<(i64, usize)> {
        let cells = 0..self.samples.len();
        let mut all: Vec<(i64, usize)> = cells
            .filter_map(|cell| Some((worth(cell)?, cell)))
            .collect();
        // The first of equal ones is the one of the north-west.
        all.sort_unstable_by_key(|&(worth, cell)| (std::cmp::Reverse(worth), cell));
        let side = SIDE as usize;
        let mut best: Vec<(i64, usize)> = Vec::new();
        for (worth, cell) in all {
            let is_far = |&(_, other): &(i64, usize)| {
                let aside = (cell % side).abs_diff(other % side);
                aside.max((cell / side).abs_diff(other / side)) >= APART
            };
            if best.iter().all(is_far) {
                best.push((worth, cell));
                if best.len() == TOLD {
                    break;
                }
            }
        }
        best
    }

    fn heights(&self, world: &WorldGenerator, told: &mut Told) {
        let surface = |cell: usize| i64::from(self.samples[cell].surface);
        // The top between the samples.
        let near = |(x, z): (i32, i32), way: i32| {
            let step = (self.view.scale as i32 / 8).max(1);
            let around = (-8..=8).flat_map(|dz| (-8..=8).map(move |dx| (dx, dz)));
            around
                .map(|(dx, dz)| (x + dx * step, z + dz * step))
                .map(|(x, z)| (world.estimate(x, z).surface, (x, z)))
                .max_by_key(|&(y, _)| y * way)
        };
        for (_, cell) in self.best(|cell| Some(surface(cell))) {
            if let Some((y, at)) = near(self.place(cell), 1) {
                told.at("Highest land", &format!("Y {y}"), at);
            }
        }
        for (_, cell) in self.best(|cell| Some(-surface(cell))) {
            if let Some((y, at)) = near(self.place(cell), -1) {
                told.at("Deepest sea", &format!("Y {y}"), at);
            }
        }
        let rise = |cell: usize| {
            let beside = neighbours(cell, SIDE as usize, self.samples.len());
            beside.map(|next| surface(next) - surface(cell)).max()
        };
        for (up, cell) in self.best(|cell| rise(cell).filter(|_| self.is_dry(cell))) {
            let what = format!("{up} blocks up in {}", self.view.scale);
            told.at("Steepest side", &what, self.place(cell));
        }
    }

    /// How many different numbers under 256 the cells around each have.
    fn around(&self, of: impl Fn(usize) -> Option<u8>) -> Vec<i64> {
        let side = SIDE as usize;
        let own: Vec<Option<u8>> = (0..self.samples.len()).map(of).collect();
        let near = |at: usize| at.saturating_sub(AROUND)..(at + AROUND + 1).min(side);
        (0..own.len())
            .map(|cell| {
                let mut seen = [0_u64; 4];
                for row in near(cell / side) {
                    for number in near(cell % side).filter_map(|column| own[row * side + column]) {
                        seen[usize::from(number / 64)] |= 1 << (number % 64);
                    }
                }
                seen.iter().map(|bits| i64::from(bits.count_ones())).sum()
            })
            .collect()
    }

    fn meetings(&self, world: &WorldGenerator, settings: &WorldgenSettings, told: &mut Told) {
        let across = self.view.scale as usize * (2 * AROUND + 1);
        let biomes = self.around(|cell| {
            let biome = self.samples[cell].biome.0;
            self.is_dry(cell).then_some(biome)
        });
        for (many, cell) in self.best(|cell| Some(biomes[cell]).filter(|&many| many > 2)) {
            let what = format!("{many} within {across} blocks");
            told.at("Most biomes of the land together", &what, self.place(cell));
        }
        let Some(geology) = &settings.geology else {
            return;
        };
        let provinces = self.around(|cell| {
            let (x, z) = self.place(cell);
            let own = world.province(x, z)?;
            let mut all = geology.provinces.iter();
            let at = all.position(|province| province.name == own)?;
            u8::try_from(at).ok()
        });
        for (many, cell) in self.best(|cell| Some(provinces[cell]).filter(|&many| many > 2)) {
            let what = format!("{many} within {across} blocks");
            told.at("Most provinces of rock together", &what, self.place(cell));
        }
    }

    fn biomes(&self, settings: &WorldgenSettings, told: &mut Told) {
        const SOUGHT: &str = "Rarest biomes";
        // A biome of the land goes on under the shallows, where it is not seen.
        let of = |cell: usize| {
            let own = usize::from(self.samples[cell].biome.0);
            let biome = settings.biomes.get(own)?;
            (biome.depth.is_some() || self.is_dry(cell)).then_some(own)
        };
        let mut counts = vec![0_usize; settings.biomes.len()];
        for biome in (0..self.samples.len()).filter_map(of) {
            counts[biome] += 1;
        }
        let name = |biome: usize| settings.biomes[biome].name.as_str();
        let mut found: Vec<(usize, usize)> = counts.into_iter().enumerate().collect();
        found.sort_unstable_by_key(|&(biome, count)| (count, biome));
        for &(biome, _) in found.iter().filter(|&&(_, count)| count == 0) {
            told.nowhere(SOUGHT, &format!("{}, seen nowhere", name(biome)));
        }
        let there = found.iter().filter(|&&(_, count)| count > 0);
        for &(biome, count) in there.take(RARE) {
            let cells = 0..self.samples.len();
            let kind: Vec<bool> = cells.map(|cell| of(cell) == Some(biome)).collect();
            if let Some((_, cell)) = largest(&kind, SIDE as usize).first() {
                let what = format!("{}, {:.2} km² in all", name(biome), self.area(count));
                told.at(SOUGHT, &what, self.place(*cell));
            }
        }
    }

    fn lone_lands(&self, told: &mut Told) {
        let side = SIDE as usize;
        let dry: Vec<bool> = (0..self.samples.len())
            .map(|cell| self.is_dry(cell))
            .collect();
        let (sizes, of) = components(&dry, side);
        let gaps = gaps(&of, sizes.len(), side);
        let mut lone: Vec<(u32, usize)> = (gaps.into_iter().zip(0..))
            .filter_map(|(gap, land)| Some((gap?, land)))
            .collect();
        lone.sort_unstable_by_key(|&(gap, land)| (std::cmp::Reverse(gap), land));
        for (gap, land) in lone.into_iter().take(TOLD) {
            let cells: Vec<usize> = (0..of.len())
                .filter(|&cell| of[cell] == Some(land))
                .collect();
            if let Some(cell) = middle(&cells, side) {
                let far = f64::from(gap * self.view.scale) / 1000.0;
                let what = format!(
                    "{far:.1} km of sea around, {:.2} km²",
                    self.area(sizes[land])
                );
                told.at("Loneliest lands", &what, self.place(cell));
            }
        }
    }
}

/// How many steps of sea part each of the `lands` from the nearest other one, `None` for one alone in the world.
/// `of`: the land of each cell.
fn gaps(of: &[Option<usize>], lands: usize, side: usize) -> Vec<Option<u32>> {
    // Each cell of the sea goes to the land that reaches it first; two lands meet where theirs touch.
    let mut owner = of.to_vec();
    let mut steps = vec![0_u32; of.len()];
    let mut ring: Vec<usize> = (0..of.len()).filter(|&cell| of[cell].is_some()).collect();
    let mut gaps: Vec<Option<u32>> = vec![None; lands];
    let mut closer = |land: usize, gap: u32| {
        let known = &mut gaps[land];
        *known = Some(known.map_or(gap, |known| known.min(gap)));
    };
    while !ring.is_empty() {
        let mut next_ring = Vec::new();
        for cell in ring {
            let Some(own) = owner[cell] else { continue };
            for next in neighbours(cell, side, of.len()) {
                match owner[next] {
                    None => {
                        owner[next] = Some(own);
                        steps[next] = steps[cell] + 1;
                        next_ring.push(next);
                    }
                    Some(other) if other != own => {
                        let gap = steps[cell] + steps[next];
                        closer(own, gap);
                        closer(other, gap);
                    }
                    Some(_) => {}
                }
            }
        }
        ring = next_ring;
    }
    gaps
}

/// The patches of `kind`, the largest first: their cells and the one in the middle of each.
fn largest(kind: &[bool], side: usize) -> Vec<(usize, usize)> {
    let (sizes, of) = components(kind, side);
    let mut patches: Vec<(usize, usize)> = sizes.into_iter().zip(0..).collect();
    patches.sort_unstable_by_key(|&(size, patch)| (std::cmp::Reverse(size), patch));
    patches
        .into_iter()
        .take(TOLD)
        .filter_map(|(size, patch)| {
            let cells: Vec<usize> = (0..of.len())
                .filter(|&cell| of[cell] == Some(patch))
                .collect();
            Some((size, middle(&cells, side)?))
        })
        .collect()
}

/// The one of `cells` nearest to the middle of them all.
fn middle(cells: &[usize], side: usize) -> Option<usize> {
    let count = cells.len().max(1);
    let x = cells.iter().map(|cell| cell % side).sum::<usize>() / count;
    let z = cells.iter().map(|cell| cell / side).sum::<usize>() / count;
    let away = |cell: usize| (cell % side).abs_diff(x).pow(2) + (cell / side).abs_diff(z).pow(2);
    cells.iter().copied().min_by_key(|&cell| (away(cell), cell))
}

fn watercourses(courses: &Courses, told: &mut Told) {
    let mut ways = down_to_the_sea(courses.reaches());
    ways.sort_by(|a, b| length(b).total_cmp(&length(a)));
    for way in ways.iter().take(TOLD) {
        if let Some(spring) = way.first() {
            let what = format!("{:.1} km, by its largest branch", length(way) / 1000.0);
            told.at("Longest watercourses", &what, (spring.x, spring.z));
        }
    }
    let mut mouths: Vec<&Reach> = courses.reaches().iter().filter(|r| r.to.outlet).collect();
    mouths.sort_by(|a, b| b.from.width.total_cmp(&a.from.width));
    for mouth in mouths.into_iter().take(TOLD) {
        let what = format!("{:.0} blocks at its mouth", mouth.from.width);
        told.at("Widest watercourses", &what, (mouth.from.x, mouth.from.z));
    }
    let mut steep: Vec<&Reach> = courses.reaches().iter().collect();
    steep.sort_by_key(|reach| std::cmp::Reverse(descent(reach)));
    for reach in steep.into_iter().take(TOLD) {
        let what = format!("{} blocks down in {}", descent(reach), courses.grid());
        told.at("Steepest watercourses", &what, (reach.from.x, reach.from.z));
    }
    let mut fans: Vec<_> = courses.fans().iter().collect();
    fans.sort_by_key(|fan| std::cmp::Reverse(fan.arms.len()));
    for fan in fans.into_iter().take(TOLD) {
        let what = format!("{} arms", fan.arms.len());
        told.at("Mouths in several arms", &what, (fan.x, fan.z));
    }
}

fn lakes(courses: &Courses, told: &mut Told) {
    let side = courses.side() as usize;
    let mut flooded = vec![false; side * side];
    for hollow in courses.hollows() {
        if let Some(cell) = flooded.get_mut(hollow.node as usize) {
            *cell = true;
        }
    }
    let node = (f64::from(courses.grid()) / 1000.0).powi(2);
    for (size, cell) in largest(&flooded, side) {
        let mut own = courses.hollows().iter();
        if let Some(hollow) = own.find(|hollow| hollow.node as usize == cell) {
            let what = format!("about {:.2} km²", size as f64 * node);
            told.at("Largest lakes", &what, (hollow.x, hollow.z));
        }
    }
}

/// Of each kind of pool that stands alone, how many there are, and the nearest to the middle of the world.
fn pools(courses: &Courses, settings: &WorldgenSettings, told: &mut Told) {
    const SOUGHT: &str = "Pools alone";
    let kinds = settings
        .courses
        .iter()
        .flat_map(|all| course_pools(&all.pools));
    for (kind, pool) in kinds.enumerate() {
        let own = || {
            courses
                .lone_pools()
                .iter()
                .filter(move |pool| pool.kind == kind)
        };
        let away = |x: i32, z: i32| i64::from(x).pow(2) + i64::from(z).pow(2);
        match own().min_by_key(|pool| away(pool.x, pool.z)) {
            Some(first) => {
                let what = format!(
                    "{}, {} of them, the first from the middle",
                    pool.name,
                    own().count()
                );
                told.at(SOUGHT, &what, (first.x, first.z));
            }
            None => told.nowhere(SOUGHT, &format!("{}, none", pool.name)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The cells written with each letter: a land each.
    fn lands(rows: &[&str]) -> (Vec<Option<usize>>, usize) {
        let cells = rows.iter().flat_map(|row| row.bytes());
        let of = cells.map(|c| (c != b'.').then(|| usize::from(c - b'a')));
        (of.collect(), rows[0].len())
    }

    #[test]
    fn the_sea_between_two_lands_is_measured_to_the_nearest() {
        let (of, side) = lands(&["a..b....c", "a..b....c", "aaab....c"]);
        // Two that touch have none between them.
        assert_eq!(gaps(&of, 3, side), [Some(0), Some(0), Some(4)]);
        let (of, side) = lands(&["a..b", "...."]);
        assert_eq!(gaps(&of, 2, side), [Some(2), Some(2)]);
        let (of, side) = lands(&["a...", "...."]);
        assert_eq!(gaps(&of, 1, side), [None]);
    }

    #[test]
    fn the_middle_of_a_patch_is_one_of_its_cells() {
        // A ring: its middle is a hole.
        let ring = [0, 1, 2, 4, 6, 8, 9, 10];
        let cell = middle(&ring, 4).unwrap();
        assert!(ring.contains(&cell));
        assert_eq!(middle(&[5], 4), Some(5));
        assert_eq!(middle(&[], 4), None);
    }

    #[test]
    fn the_largest_patch_comes_first() {
        let kind = [
            true, false, false, true, //
            false, false, true, true, //
        ];
        assert_eq!(largest(&kind, 4), [(3, 3), (1, 0)]);
    }
}
