use std::collections::BTreeSet;

use proptest::prelude::*;

use super::*;

fn cell(x: i32, z: i32) -> Cell {
    let realm = RealmId::MAIN;
    Cell { realm, x, z }
}

fn shown(a: u32, b: u32) -> PairChange<u32> {
    PairChange {
        a,
        b,
        visible: true,
    }
}

fn hidden(a: u32, b: u32) -> PairChange<u32> {
    PairChange {
        a,
        b,
        visible: false,
    }
}

/// Places `key` and returns the changes of that call alone.
fn place(grid: &mut InterestGrid<u32>, key: u32, at: Cell) -> Vec<PairChange<u32>> {
    let mut out = Vec::new();
    grid.place(key, at, &mut out);
    out
}

#[test]
fn a_cell_is_a_chunk_column() {
    let chunk = ChunkPos { x: 3, y: -7, z: -2 };
    assert_eq!(Cell::of(RealmId::MAIN, chunk), cell(3, -2));
    assert_eq!(cell(0, 0).distance(cell(-3, 2)), 3);
    assert_eq!(cell(i32::MIN, 0).distance(cell(i32::MAX, 0)), u32::MAX);
}

#[test]
fn the_window_near_i32s_ends_holds_only_cells_that_exist() {
    let corner = cell(i32::MAX, i32::MIN);
    let cells: Vec<Cell> = corner.window(2).collect();
    assert_eq!(cells.len(), 9);
    assert!(cells.iter().all(|c| c.distance(corner) <= 2));
}

#[test]
fn players_within_the_radius_see_each_other_and_never_themselves() {
    let mut grid = InterestGrid::new(2, 1);
    assert!(place(&mut grid, 1, cell(0, 0)).is_empty());
    assert_eq!(place(&mut grid, 2, cell(2, -2)), vec![shown(2, 1)]);
    // 3 cells from 1, 2 from 2.
    assert_eq!(place(&mut grid, 3, cell(3, 0)), vec![shown(3, 2)]);
    assert!(!grid.is_visible(1, 3));
    assert!(grid.is_visible(1, 2) && grid.is_visible(2, 1));
    assert!(!grid.is_visible(1, 1));
    assert_eq!(grid.visible_to(2), vec![1, 3]);
}

#[test]
fn a_pair_in_the_hysteresis_band_keeps_its_state() {
    let mut grid = InterestGrid::new(2, 1);
    place(&mut grid, 1, cell(0, 0));
    place(&mut grid, 2, cell(2, 0));
    // Into the band (3): still visible; back and forth on the border toggles nothing.
    assert!(place(&mut grid, 2, cell(3, 0)).is_empty());
    assert!(place(&mut grid, 2, cell(2, 0)).is_empty());
    assert!(place(&mut grid, 2, cell(3, 0)).is_empty());
    // Past the band: hidden.
    assert_eq!(place(&mut grid, 2, cell(4, 0)), vec![hidden(2, 1)]);
    // Back into the band: stays hidden until within the radius again.
    assert!(place(&mut grid, 2, cell(3, 0)).is_empty());
    assert_eq!(place(&mut grid, 2, cell(2, 0)), vec![shown(2, 1)]);
}

#[test]
fn a_teleport_far_and_back_hides_then_shows() {
    let mut grid = InterestGrid::new(4, 1);
    place(&mut grid, 1, cell(0, 0));
    place(&mut grid, 2, cell(1, 1));
    place(&mut grid, 3, cell(1000, 1000));
    assert_eq!(
        place(&mut grid, 2, cell(1000, 999)),
        vec![hidden(2, 1), shown(2, 3)]
    );
    assert_eq!(
        place(&mut grid, 2, cell(0, 1)),
        vec![shown(2, 1), hidden(2, 3)]
    );
}

#[test]
fn removing_a_player_hides_its_pairs_and_forgets_it() {
    let mut grid = InterestGrid::new(2, 1);
    place(&mut grid, 1, cell(0, 0));
    place(&mut grid, 2, cell(1, 0));
    place(&mut grid, 3, cell(0, 1));
    let mut out = Vec::new();
    grid.remove(1, &mut out);
    assert_eq!(out, vec![hidden(1, 2), hidden(1, 3)]);
    assert_eq!(grid.cell_of(1), None);
    assert_eq!(grid.visible_to(2), vec![3]);
    out.clear();
    grid.remove(1, &mut out);
    assert!(out.is_empty(), "a second removal does nothing");
    assert_eq!(grid.len(), 2);
}

/// The same column of two realms is two cells, as far apart as can be: going from one to the other
/// hides everybody left behind and shows who is there, whatever the radius.
#[test]
fn players_at_the_same_place_of_two_realms_do_not_see_each_other() {
    let there = |x, z| Cell {
        realm: RealmId::new(1).unwrap(),
        ..cell(x, z)
    };
    let mut grid = InterestGrid::new(2, 1);
    place(&mut grid, 1, cell(0, 0));
    assert!(place(&mut grid, 2, there(0, 0)).is_empty());
    assert!(!grid.is_visible(1, 2));
    place(&mut grid, 3, cell(1, 0));
    // Without a step: the cell has the same numbers.
    assert_eq!(
        place(&mut grid, 3, there(1, 0)),
        vec![hidden(3, 1), shown(3, 2)]
    );
    assert_eq!(grid.visible_count(1), 0);
}

#[test]
fn placing_a_player_in_its_own_cell_changes_nothing() {
    let mut grid = InterestGrid::new(2, 1);
    place(&mut grid, 1, cell(0, 0));
    place(&mut grid, 2, cell(0, 0));
    assert!(place(&mut grid, 2, cell(0, 0)).is_empty());
    assert_eq!(grid.visible_to(1), vec![2]);
}

#[derive(Clone, Debug)]
enum Op {
    Place(u32, Cell),
    Remove(u32),
}

fn op() -> impl Strategy<Value = Op> {
    // Small cells and a few keys, so pairs meet, part and sit in the band often; some
    // moves are teleports.
    let key = 0u32..8;
    let near = (-6i32..=6, -6i32..=6).prop_map(|(x, z)| cell(x, z));
    let elsewhere = (-6i32..=6, -6i32..=6).prop_map(|(x, z)| Cell {
        realm: RealmId::new(1).unwrap(),
        ..cell(x, z)
    });
    let far = (-200i32..=200, -200i32..=200).prop_map(|(x, z)| cell(x, z));
    prop_oneof![
        6 => (key.clone(), near).prop_map(|(k, c)| Op::Place(k, c)),
        1 => (key.clone(), far).prop_map(|(k, c)| Op::Place(k, c)),
        2 => (key.clone(), elsewhere).prop_map(|(k, c)| Op::Place(k, c)),
        1 => key.prop_map(Op::Remove),
    ]
}

/// The brute-force reference: after every operation, each pair follows the rule from its
/// state before the operation.
#[derive(Default)]
struct Model {
    at: std::collections::BTreeMap<u32, Cell>,
    pairs: BTreeSet<(u32, u32)>,
}

impl Model {
    fn apply(&mut self, op: &Op, radius: u32, hysteresis: u32) {
        match *op {
            Op::Place(k, c) => {
                self.at.insert(k, c);
            }
            Op::Remove(k) => {
                self.at.remove(&k);
            }
        }
        let mut next = BTreeSet::new();
        for (&a, &ca) in &self.at {
            for (&b, &cb) in &self.at {
                if a >= b {
                    continue;
                }
                let d = ca.distance(cb);
                let was = self.pairs.contains(&(a, b));
                if d <= radius || (was && d <= radius + hysteresis) {
                    next.insert((a, b));
                }
            }
        }
        self.pairs = next;
    }
}

fn grid_pairs(grid: &InterestGrid<u32>) -> BTreeSet<(u32, u32)> {
    let mut pairs = BTreeSet::new();
    for a in 0..8 {
        for b in grid.visible_to(a) {
            assert!(grid.is_visible(b, a), "symmetric");
            assert_ne!(a, b, "never itself");
            pairs.insert((a.min(b), a.max(b)));
        }
    }
    pairs
}

proptest! {
    #[test]
    fn the_grid_matches_the_brute_force_rule_and_reports_every_change(
        radius in 0u32..4,
        hysteresis in 0u32..3,
        ops in prop::collection::vec(op(), 1..80),
    ) {
        let mut grid = InterestGrid::new(radius, hysteresis);
        let mut model = Model::default();
        for op in &ops {
            let before = model.pairs.clone();
            model.apply(op, radius, hysteresis);
            let mut out = Vec::new();
            match *op {
                Op::Place(k, c) => grid.place(k, c, &mut out),
                Op::Remove(k) => grid.remove(k, &mut out),
            }
            prop_assert_eq!(&grid_pairs(&grid), &model.pairs);
            prop_assert_eq!(grid.pair_count(), model.pairs.len());
            // The reported changes are exactly the difference, each pair once.
            let mut reported = BTreeSet::new();
            for change in &out {
                let pair = (change.a.min(change.b), change.a.max(change.b));
                prop_assert!(reported.insert(pair), "pair reported twice");
                prop_assert_eq!(change.visible, model.pairs.contains(&pair));
                prop_assert_ne!(change.visible, before.contains(&pair));
            }
            let changed: BTreeSet<_> = before.symmetric_difference(&model.pairs).copied().collect();
            prop_assert_eq!(reported, changed);
        }
    }
}
