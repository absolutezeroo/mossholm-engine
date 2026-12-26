//! What is written never flows: the server's rule of flow, port of `FlowRules::implied` and
//! `spread` (`game_server::mechanisms::flow`) for full cubes and one fluid, finds nothing to do on
//! drawn and on random levels. `game_server` holds the same on the shipped land with the rule
//! itself.

use proptest::prelude::*;

use super::*;

const WATER: Spread = Spread {
    drop_off: 1,
    renewable: Some((2, true)),
    ramp: 7,
};
const THICK: Spread = Spread {
    drop_off: 2,
    renewable: None,
    ramp: 7,
};

#[derive(Clone, Copy, PartialEq, Debug)]
enum Cell {
    Air,
    Rock,
    /// A level; `true` when falling.
    Fluid(u8, bool),
}

const SOURCE: Cell = Cell::Fluid(0, false);

/// The settled columns as cells: each course three deep, the land nowhere higher than it must.
struct World {
    columns: Vec<Settled>,
    side: usize,
}

impl World {
    fn new(levels: &[i32], side: usize, spread: &Spread) -> Self {
        Self {
            columns: settle(levels, side, spread),
            side,
        }
    }

    fn cell(&self, x: i32, y: i32, z: i32) -> Cell {
        let side = self.side as i32;
        // A wall: the banks of a course that meets the edge lie outside.
        if !(0..side).contains(&x) || !(0..side).contains(&z) {
            return Cell::Rock;
        }
        match self.columns[(x + side * z) as usize] {
            Settled::Land => Cell::Air,
            Settled::Bank(top) | Settled::Rock(top) if y <= top => Cell::Rock,
            Settled::Bank(_) | Settled::Rock(_) => Cell::Air,
            Settled::Wet(wet) => {
                let bed = if wet.lip {
                    wet.still - 1
                } else {
                    wet.still - 3
                };
                match y {
                    _ if y <= bed => Cell::Rock,
                    _ if y <= wet.still => SOURCE,
                    _ if y < wet.top => Cell::Fluid(1, true),
                    _ if y == wet.top => Cell::Fluid(wet.flow, false),
                    _ => Cell::Air,
                }
            }
        }
    }

    /// Why the fluid in a cell would move, `None` when it stays.
    fn moves(&self, (x, y, z): (i32, i32, i32), spread: &Spread) -> Option<String> {
        let Cell::Fluid(level, falling) = self.cell(x, y, z) else {
            return None;
        };
        let source = (level, falling) == (0, false);
        let around =
            [(-1, 0), (1, 0), (0, -1), (0, 1)].map(|(dx, dz)| self.cell(x + dx, y, z + dz));
        let below = self.cell(x, y - 1, z);
        if !source {
            let sources = around.iter().filter(|&&c| c == SOURCE).count();
            let fullest = around
                .iter()
                .filter_map(|c| match c {
                    Cell::Fluid(_, true) => Some(0),
                    Cell::Fluid(level, false) => Some(*level),
                    _ => None,
                })
                .min();
            let renews = spread.renewable.is_some_and(|(least, support)| {
                sources >= usize::from(least) && (!support || matches!(below, SOURCE | Cell::Rock))
            });
            let implied = if renews {
                SOURCE
            } else if matches!(self.cell(x, y + 1, z), Cell::Fluid(..)) {
                Cell::Fluid(1, true)
            } else {
                match fullest.map(|fullest| fullest + spread.drop_off) {
                    Some(level @ 1..=MAX_FLUID_LEVEL) => Cell::Fluid(level, false),
                    _ => Cell::Air,
                }
            };
            if implied != self.cell(x, y, z) {
                return Some(format!("{level} {falling} should be {implied:?}"));
            }
        }
        if below == Cell::Air {
            return Some("it falls".to_owned());
        }
        if !source && matches!(below, Cell::Fluid(..)) {
            return None;
        }
        let from = if falling { 0 } else { level };
        (from + spread.drop_off <= MAX_FLUID_LEVEL && around.contains(&Cell::Air))
            .then(|| "it runs sideways".to_owned())
    }

    /// The first cell that would move, with why.
    fn unrest(&self, heights: std::ops::RangeInclusive<i32>, spread: &Spread) -> Option<String> {
        let side = self.side as i32;
        (0..side * side)
            .flat_map(|i| heights.clone().map(move |y| (i % side, y, i / side)))
            .find_map(|at| Some(format!("{at:?}: {}", self.moves(at, spread)?)))
    }
}

/// Levels drawn from above, one digit a column, `.` outside the course.
fn drawn(rows: &[&str]) -> (Vec<i32>, usize) {
    let side = rows.len();
    assert!(rows.iter().all(|row| row.len() == side), "a square");
    let level = |c: char| c.to_digit(10).map_or(DRY, |d| d as i32);
    (rows.concat().chars().map(level).collect(), side)
}

fn wet(settled: &[Settled], i: usize) -> Wet {
    match settled[i] {
        Settled::Wet(wet) => wet,
        other => panic!("column {i} is {other:?}"),
    }
}

#[test]
fn a_flat_course_is_sources_between_banks() {
    let (levels, side) = drawn(&["....", "4444", "4444", "...."]);
    let settled = settle(&levels, side, &WATER);
    assert_eq!(settled[0], Settled::Bank(4));
    let flat = Wet {
        still: 4,
        lip: false,
        top: 4,
        flow: 1,
    };
    assert_eq!(settled[5], Settled::Wet(flat));
    assert_eq!(
        World::new(&levels, side, &WATER).unrest(0..=9, &WATER),
        None
    );
}

#[test]
fn a_step_of_one_block_becomes_a_ramp() {
    let mut rows = vec!["..............".to_owned(); 14];
    rows[6] = "55544444444444".to_owned();
    rows[7] = rows[6].clone();
    let rows: Vec<&str> = rows.iter().map(String::as_str).collect();
    let (levels, side) = drawn(&rows);
    let row = |spread: &Spread| -> Vec<Option<u8>> {
        let settled = settle(&levels, side, spread);
        (0..side)
            .map(|x| {
                let wet = wet(&settled, x + 6 * side);
                (wet.top > wet.still).then_some(wet.flow)
            })
            .collect()
    };
    let flows = |levels: &[u8]| -> Vec<Option<u8>> {
        let mut row = vec![None; side];
        for (cell, &level) in row[3..].iter_mut().zip(levels) {
            *cell = Some(level);
        }
        row
    };
    assert_eq!(row(&WATER), flows(&[1, 2, 3, 4, 5, 6, 7]));
    assert_eq!(row(&Spread { ramp: 3, ..WATER }), flows(&[1, 2, 3]));
    assert_eq!(row(&THICK), flows(&[2, 4, 6]));
    for spread in [WATER, THICK, Spread { ramp: 1, ..WATER }] {
        assert_eq!(
            World::new(&levels, side, &spread).unrest(0..=9, &spread),
            None
        );
    }
}

#[test]
fn a_higher_step_falls_from_a_lip() {
    let (levels, side) = drawn(&["......", "......", "888222", "888222", "......", "......"]);
    let settled = settle(&levels, side, &WATER);
    let (edge, foot) = (wet(&settled, 14), wet(&settled, 15));
    assert!(edge.lip && !wet(&settled, 13).lip, "only over the fall");
    assert_eq!((foot.still, foot.top, foot.flow), (2, 8, 1));
    assert_eq!(
        World::new(&levels, side, &WATER).unrest(0..=9, &WATER),
        None
    );
}

/// Case 8 of the notes: along a ragged edge two sources meet and would make a third.
#[test]
fn sources_never_meet_over_a_lower_course() {
    let (levels, side) = drawn(&["......", "555544", "555444", "554444", "544444", "......"]);
    let settled = settle(&levels, side, &WATER);
    // Column (3, 2) stands on a source with one at 5 in the west and one in the north.
    assert_eq!(settled[3 + 2 * side], Settled::Rock(5));
    assert_eq!(
        World::new(&levels, side, &WATER).unrest(0..=9, &WATER),
        None
    );
    // A fluid that never renews needs no rock.
    let thick = settle(&levels, side, &THICK);
    assert!(!thick.iter().any(|s| matches!(s, Settled::Rock(_))));
    assert_eq!(
        World::new(&levels, side, &THICK).unrest(0..=9, &THICK),
        None
    );
}

/// The check itself sees what it must: a course with no bank, a step with nothing written.
#[test]
fn the_check_is_not_blind() {
    let (levels, side) = drawn(&["....", "5544", "5544", "...."]);
    let mut world = World::new(&levels, side, &WATER);
    assert_eq!(world.unrest(0..=9, &WATER), None);
    let bank = std::mem::replace(&mut world.columns[1], Settled::Land);
    assert!(world.unrest(0..=9, &WATER).is_some(), "no bank");
    world.columns[1] = bank;
    let Settled::Wet(step) = &mut world.columns[6] else {
        panic!("a step");
    };
    step.top = step.still;
    assert!(world.unrest(0..=9, &WATER).is_some(), "no outflow");
}

fn spreads() -> impl Strategy<Value = Spread> {
    let renewable = prop_oneof![Just(None), (2_u8..=4, any::<bool>()).prop_map(Some),];
    (1_u8..=7, renewable, 1_u8..=7).prop_map(|(drop_off, renewable, ramp)| Spread {
        drop_off,
        renewable,
        ramp,
    })
}

/// Any levels at all, far more ragged than a course's.
fn any_levels(side: usize) -> impl Strategy<Value = Vec<i32>> {
    let column = prop_oneof![1 => Just(DRY), 3 => 4_i32..=5, 1 => 1_i32..=9];
    prop::collection::vec(column, side * side)
}

/// Bands of one level each, cut along slanted lines: long ramps, steps and falls.
fn banded_levels(side: usize) -> impl Strategy<Value = Vec<i32>> {
    let bands = prop::collection::vec((0_i32..=3, 1_i32..=12), 1..8);
    (bands, -2_i32..=2, 0_usize..8, 4_usize..20).prop_map(move |(bands, slant, from, width)| {
        (0..side * side)
            .map(|i| {
                let (x, z) = ((i % side) as i32, i / side);
                if !(from..from + width).contains(&z) {
                    return DRY;
                }
                let mut along = x + slant * z as i32 / 2;
                let mut level = 20;
                for &(drop, length) in &bands {
                    along -= length;
                    if along < 0 {
                        break;
                    }
                    level -= drop;
                }
                level
            })
            .collect()
    })
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(512))]

    #[test]
    fn nothing_settled_can_flow(
        levels in prop_oneof![any_levels(12), banded_levels(24)],
        spread in spreads(),
    ) {
        let side = if levels.len() == 144 { 12 } else { 24 };
        let world = World::new(&levels, side, &spread);
        prop_assert_eq!(world.unrest(-3..=22, &spread), None);
    }

    /// A column's answer hangs on no level past the margin.
    #[test]
    fn two_windows_agree_past_their_margin(
        levels in prop_oneof![any_levels(30), banded_levels(30)],
        spread in spreads(),
    ) {
        const INNER: usize = 24;
        let whole = settle(&levels, 30, &spread);
        for (x0, z0) in [(0, 0), (6, 0), (3, 6)] {
            let part: Vec<i32> = (0..INNER * INNER)
                .map(|i| levels[x0 + i % INNER + 30 * (z0 + i / INNER)])
                .collect();
            let part = settle(&part, INNER, &spread);
            for x in MARGIN..INNER - MARGIN {
                for z in MARGIN..INNER - MARGIN {
                    prop_assert_eq!(
                        part[x + INNER * z],
                        whole[x0 + x + 30 * (z0 + z)],
                        "({}, {})", x, z
                    );
                }
            }
        }
    }
}
