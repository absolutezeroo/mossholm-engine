//! The way of a light, what stops it, and a light that is wrong.

use proptest::prelude::*;

use super::*;
use crate::chunk::ColumnMask;
use crate::emission::{Dampening, Emission};
use crate::light::LightWorld;
use crate::shape::ALL_FACES;
use crate::spatial::coords::{CHUNK_VOLUME, ChunkPos, LocalPos};

const CHUNK: ChunkPos = ChunkPos::new(0, 0, 0);
const RED: usize = 0;

/// The cells of the one chunk loaded.
#[derive(Clone)]
struct Cells(Vec<LightCell>);

impl CellSource for Cells {
    fn cell(&mut self, pos: BlockPos) -> Option<LightCell> {
        let (chunk, local) = pos.split();
        let held = self.0.get(local.index()).copied();
        held.filter(|_| chunk == CHUNK)
    }
}

impl Cells {
    fn all(cell: LightCell) -> Self {
        Self(vec![cell; CHUNK_VOLUME])
    }

    fn set(&mut self, at: BlockPos, cell: LightCell) {
        self.0[at.split().1.index()] = cell;
    }

    /// Their light, under the columns of `sky`.
    fn lit(&mut self, sky: ColumnMask) -> LightWorld {
        let mut world = LightWorld::default();
        world.arrive_cells(CHUNK, sky, self);
        world
    }
}

/// What `ask` is told of `cells`, `light` being what is kept of them.
fn asked<T>(
    cells: &Cells,
    light: &dyn Fn(BlockPos) -> Option<Light>,
    ask: impl FnOnce(&mut LitCells<'_>) -> T,
) -> T {
    ask(&mut LitCells {
        cells: Box::new(cells.clone()),
        light,
    })
}

fn lamp(red: u8) -> LightCell {
    LightCell {
        emission: Emission::new(red, 0, 0).unwrap(),
        ..LightCell::CLEAR
    }
}

/// The cells from 4 on, in a row along x, in what lets nothing through: a lamp at 4, and at 6 what takes two levels.
fn corridor() -> Cells {
    let mut cells = Cells::all(LightCell::BLOCKING);
    for x in 4..32 {
        cells.set(BlockPos::new(x, 4, 4), LightCell::CLEAR);
    }
    cells.set(BlockPos::new(4, 4, 4), lamp(14));
    let takes = LightCell {
        dampens: Dampening::new(2, 2, 2).unwrap(),
        ..LightCell::CLEAR
    };
    cells.set(BlockPos::new(6, 4, 4), takes);
    cells
}

/// Where along x each step is, its level and what was taken there.
fn told(way: &LightWay) -> Vec<(i32, u8, u8)> {
    let steps = way.steps.iter();
    steps
        .map(|step| (step.at.x, step.level, step.taken))
        .collect()
}

#[test]
fn a_light_is_followed_to_the_lamp_and_what_takes_some_is_told() {
    let mut cells = corridor();
    let world = cells.lit(ColumnMask::EMPTY);
    let light = |at| world.light(at);
    let at = BlockPos::new(8, 4, 4);
    let way = asked(&cells, &light, |lit| lit.way(at, RED)).unwrap();
    assert_eq!(way.begins, Begins::Given);
    let steps = [(8, 8, 0), (7, 9, 0), (6, 10, 2), (5, 13, 0), (4, 14, 0)];
    assert_eq!(told(&way), steps);
    assert_eq!(asked(&cells, &light, |lit| lit.way(at, SKY)), None, "dark");
    let far = BlockPos::new(40, 4, 4);
    assert_eq!(asked(&cells, &light, |lit| lit.way(far, RED)), None);
}

#[test]
fn each_side_says_what_enters_and_which_cell_hides_it() {
    let mut cells = corridor();
    let world = cells.lit(ColumnMask::EMPTY);
    let light = |at| world.light(at);
    let sides = |x| asked(&cells, &light, |lit| lit.sides(BlockPos::new(x, 4, 4))).unwrap();
    let of = |x, side: Face| {
        let mut all = sides(x).into_iter();
        all.find(|one| one.side == side).unwrap()
    };
    let west = of(8, Face::NegX);
    assert_eq!((west.enters[RED], west.hidden), (8, None));
    assert_eq!(west.beyond, Some([9, 0, 0, 0]));
    let over = of(8, Face::PosY);
    assert_eq!((over.enters, over.hidden), ([0; 4], Some(Hidden::Beyond)));
    // Past the edge of what is loaded.
    assert_eq!(of(31, Face::PosX).beyond, None);
    // From within what hides everything.
    let wall = asked(&cells, &light, |lit| lit.sides(BlockPos::new(8, 5, 4))).unwrap();
    assert!(wall.iter().all(|one| one.hidden == Some(Hidden::Here)));
}

/// A lamp that hides its sides lights what is beside it all the same, with what it gives and not what it gets.
#[test]
fn a_lamp_gives_through_the_side_it_hides() {
    let mut cells = corridor();
    let whole = LightCell {
        occludes: ALL_FACES,
        ..lamp(14)
    };
    cells.set(BlockPos::new(4, 4, 4), whole);
    let world = cells.lit(ColumnMask::EMPTY);
    let light = |at| world.light(at);
    let at = BlockPos::new(5, 4, 4);
    let sides = asked(&cells, &light, |lit| lit.sides(at)).unwrap();
    let west = sides.iter().find(|one| one.side == Face::NegX).unwrap();
    assert_eq!((west.enters[RED], west.hidden), (13, Some(Hidden::Beyond)));
    let way = asked(&cells, &light, |lit| lit.way(at, RED)).unwrap();
    assert_eq!(told(&way), [(5, 13, 0), (4, 14, 0)]);

    // One that hides its east alone, in the light of a stronger one to its west.
    let half = LightCell {
        occludes: 1 << Face::PosX as u8,
        ..lamp(6)
    };
    cells.set(BlockPos::new(8, 4, 4), half);
    let world = cells.lit(ColumnMask::EMPTY);
    let light = |at| world.light(at);
    assert_eq!(world.light(BlockPos::new(8, 4, 4)), Some([8, 0, 0, 0]));
    let past_it = BlockPos::new(9, 4, 4);
    let way = asked(&cells, &light, |lit| lit.way(past_it, RED)).unwrap();
    assert_eq!(
        (way.begins, told(&way)),
        (Begins::Given, vec![(9, 5, 0), (8, 6, 0)])
    );
}

#[test]
fn what_falls_is_followed_up_to_the_sky() {
    let mut cells = Cells::all(LightCell::BLOCKING);
    for y in 8..32 {
        cells.set(BlockPos::new(5, y, 5), LightCell::CLEAR);
    }
    let shade = LightCell {
        sky_cap: 12,
        ..LightCell::CLEAR
    };
    cells.set(BlockPos::new(5, 10, 5), shade);
    let world = cells.lit(ColumnMask::FULL);
    let light = |at| world.light(at);
    let at = BlockPos::new(5, 9, 5);
    let way = asked(&cells, &light, |lit| lit.way(at, SKY)).unwrap();
    assert_eq!(way.begins, Begins::Sky);
    let told: Vec<_> = way
        .steps
        .iter()
        .map(|step| (step.level, step.taken))
        .collect();
    assert_eq!(told[..3], [(11, 0), (12, 3), (15, 0)]);
    assert_eq!(way.steps.len(), 32 - 9, "a cell a step, up to the top");
}

/// The light of a cell is lost: it is told, and so is the one past it, which nothing explains any more.
#[test]
fn a_light_that_is_wrong_is_found() {
    let mut cells = corridor();
    let world = cells.lit(ColumnMask::EMPTY);
    let (center, lost) = (BlockPos::new(8, 4, 4), BlockPos::new(6, 4, 4));
    let right = |at| world.light(at);
    let found = asked(&cells, &right, |lit| lit.check(center, 3, 8));
    assert_eq!((found.cells, found.wrong), (343, 0));
    let wrong = |at| {
        world
            .light(at)
            .map(|light| if at == lost { [0; 4] } else { light })
    };
    let found = asked(&cells, &wrong, |lit| lit.check(center, 3, 1));
    assert_eq!(found.wrong, 2);
    let first = WrongLight {
        at: lost,
        channel: RED,
        has: 0,
        should: 10,
    };
    assert_eq!(found.first, [first]);
    let way = asked(&cells, &wrong, |lit| lit.way(center, RED)).unwrap();
    assert_eq!(way.begins, Begins::Unknown);
    assert_eq!(told(&way), [(8, 8, 0), (7, 9, 0)]);
}

fn arbitrary_cell() -> impl Strategy<Value = LightCell> {
    (0..=ALL_FACES, 0..=15_u8, 0..4_u8, 8..=15_u8).prop_map(|(occludes, red, takes, sky_cap)| {
        LightCell {
            occludes,
            sky_cap,
            dampens: Dampening::new(takes, 0, takes).unwrap(),
            ..lamp(if red > 12 { red } else { 0 })
        }
    })
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(16))]

    /// Whatever the blocks, the engine's light is the rule's, and each light is explained.
    #[test]
    fn the_engines_light_is_always_explained(
        put in prop::collection::vec((0..CHUNK_VOLUME, arbitrary_cell()), 1..300),
    ) {
        let mut cells = Cells::all(LightCell::CLEAR);
        for (index, cell) in &put {
            cells.0[*index] = *cell;
        }
        let world = cells.lit(ColumnMask::FULL);
        let light = |at| world.light(at);
        let found = asked(&cells, &light, |lit| lit.check(BlockPos::new(16, 16, 16), 16, 4));
        prop_assert_eq!(found.cells, CHUNK_VOLUME);
        prop_assert_eq!(found.wrong, 0, "{:?}", found.first);
        for local in LocalPos::all().step_by(997) {
            for channel in 0..4 {
                let way = asked(&cells, &light, |lit| lit.way(CHUNK.block(local), channel));
                prop_assert!(way.is_none_or(|way| way.begins != Begins::Unknown));
            }
        }
    }
}
