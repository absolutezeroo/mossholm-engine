use proptest::prelude::*;

use super::*;

const OPAQUE: LightCell = LightCell::BLOCKING;

/// A bottom slab: hides only its bottom face.
const SLAB: LightCell = LightCell {
    occludes: 1 << Face::NegY as u8,
    emission: Emission::NONE,
    ..LightCell::CLEAR
};

fn lamp(red: u8, green: u8, blue: u8) -> LightCell {
    LightCell {
        occludes: 0,
        emission: Emission::new(red, green, blue).unwrap(),
        ..LightCell::CLEAR
    }
}

/// A region of `size` full of `fill`, with `cells` placed at (x, y, z), the sky closed.
fn region(size: [usize; 3], fill: LightCell, cells: &[([usize; 3], LightCell)]) -> LightRegion {
    with_sky(size, fill, cells, false)
}

fn with_sky(
    size: [usize; 3],
    fill: LightCell,
    cells: &[([usize; 3], LightCell)],
    sky: bool,
) -> LightRegion {
    let [sx, sy, sz] = size;
    let mut all = vec![fill; sx * sy * sz];
    for &([x, y, z], cell) in cells {
        all[x + z * sx + y * sx * sz] = cell;
    }
    LightRegion::new(size, all, vec![sky; sx * sz]).unwrap()
}

/// Both computations, required equal, then the flood's.
fn lit(region: &LightRegion) -> Vec<Light> {
    let flood = flood_light(region);
    assert_eq!(
        flood,
        reference_light(region),
        "the flood equals the oracle"
    );
    flood
}

fn at(region: &LightRegion, light: &[Light], [x, y, z]: [usize; 3]) -> Light {
    light[region.index(x, y, z)]
}

#[test]
fn a_lamp_lights_one_level_less_per_step_until_dark() {
    let region = region(
        [33, 1, 1],
        LightCell::CLEAR,
        &[([0, 0, 0], lamp(15, 15, 15))],
    );
    let light = lit(&region);
    for x in 0..33 {
        let expected = 15_u8.saturating_sub(u8::try_from(x).unwrap());
        assert_eq!(
            at(&region, &light, [x, 0, 0]),
            [expected, expected, expected, 0]
        );
    }
}

#[test]
fn channels_spread_apart_and_meet_by_their_largest() {
    // A red lamp at one end, a blue one at the other: magenta where both reach.
    let region = region(
        [9, 1, 1],
        LightCell::CLEAR,
        &[([0, 0, 0], lamp(12, 0, 0)), ([8, 0, 0], lamp(0, 0, 10))],
    );
    let light = lit(&region);
    assert_eq!(at(&region, &light, [0, 0, 0]), [12, 0, 2, 0]);
    assert_eq!(at(&region, &light, [4, 0, 0]), [8, 0, 6, 0]);
    assert_eq!(at(&region, &light, [8, 0, 0]), [4, 0, 10, 0]);
}

#[test]
fn an_opaque_wall_stops_light_and_it_goes_around() {
    // A wall at x = 2 from z = 0 to 3; the way around is through z = 4.
    let mut cells: Vec<([usize; 3], LightCell)> = (0..4).map(|z| ([2, 0, z], OPAQUE)).collect();
    cells.push(([0, 0, 0], lamp(15, 15, 15)));
    let region = region([5, 1, 5], LightCell::CLEAR, &cells);
    let light = lit(&region);
    assert_eq!(at(&region, &light, [2, 0, 0]), [0; 4], "inside the wall");
    // Around: 4 steps up z, 3 across x, 4 back down z: 11 steps to (3, 0, 0).
    assert_eq!(at(&region, &light, [3, 0, 0]), [4, 4, 4, 0]);
}

#[test]
fn an_opaque_lamp_lights_its_neighbours_but_lets_nothing_through() {
    let glowing = LightCell {
        occludes: ALL_FACES,
        emission: Emission::new(10, 10, 10).unwrap(),
        ..LightCell::CLEAR
    };
    // A bright lamp left of the opaque one: its light does not cross the opaque lamp.
    let region = region(
        [5, 1, 1],
        LightCell::CLEAR,
        &[([0, 0, 0], lamp(15, 15, 15)), ([2, 0, 0], glowing)],
    );
    let light = lit(&region);
    assert_eq!(at(&region, &light, [1, 0, 0]), [14, 14, 14, 0]);
    assert_eq!(
        at(&region, &light, [3, 0, 0]),
        [9, 9, 9, 0],
        "its own light only"
    );
}

#[test]
fn a_slab_passes_light_sideways_and_up_never_down() {
    // A lamp above a bottom slab: nothing crosses the slab's bottom.
    let region = region(
        [3, 3, 1],
        OPAQUE,
        &[
            ([1, 2, 0], lamp(15, 15, 15)),
            ([1, 1, 0], SLAB),
            ([1, 0, 0], LightCell::CLEAR),
            ([2, 1, 0], LightCell::CLEAR),
        ],
    );
    let light = lit(&region);
    assert_eq!(
        at(&region, &light, [1, 1, 0]),
        [14, 14, 14, 0],
        "into the slab's top"
    );
    assert_eq!(
        at(&region, &light, [2, 1, 0]),
        [13, 13, 13, 0],
        "out of its side"
    );
    assert_eq!(
        at(&region, &light, [1, 0, 0]),
        [0; 4],
        "never through its bottom"
    );
}

#[test]
fn a_blocking_cell_is_never_air() {
    let region = region(
        [3, 1, 1],
        LightCell::CLEAR,
        &[
            ([0, 0, 0], lamp(15, 15, 15)),
            ([1, 0, 0], LightCell::BLOCKING),
        ],
    );
    let light = lit(&region);
    assert_eq!(at(&region, &light, [1, 0, 0]), [0; 4]);
    assert_eq!(at(&region, &light, [2, 0, 0]), [0; 4]);
}

#[test]
fn sky_light_falls_without_loss_then_spreads_one_level_a_step() {
    // A shaft at x = 0 open to the sky, a roof over x = 1..6 at the top layer.
    let size = [6, 8, 1];
    let roof: Vec<([usize; 3], LightCell)> = (1..6).map(|x| ([x, 7, 0], OPAQUE)).collect();
    let region = with_sky(size, LightCell::CLEAR, &roof, true);
    let light = lit(&region);
    for y in 0..8 {
        assert_eq!(
            at(&region, &light, [0, y, 0])[SKY],
            15,
            "the shaft at y {y}"
        );
    }
    for x in 1..6 {
        let expected = 15 - u8::try_from(x).unwrap();
        assert_eq!(
            at(&region, &light, [x, 0, 0])[SKY],
            expected,
            "under the roof at x {x}"
        );
    }
    assert_eq!(at(&region, &light, [3, 7, 0])[SKY], 0, "inside the roof");
    // Light that came sideways loses a level going down too: below a 14, 13.
    let region = with_sky(
        [2, 3, 1],
        LightCell::CLEAR,
        &[([1, 2, 0], OPAQUE), ([0, 0, 0], OPAQUE)],
        true,
    );
    let light = lit(&region);
    assert_eq!(at(&region, &light, [1, 1, 0])[SKY], 14);
    assert_eq!(at(&region, &light, [1, 0, 0])[SKY], 13);
}

#[test]
fn a_closed_sky_or_a_top_that_hides_its_top_lets_no_sky_in() {
    let closed = with_sky([2, 3, 2], LightCell::CLEAR, &[], false);
    assert!(lit(&closed).iter().all(|cell| cell[SKY] == 0));
    let slab_on_top = with_sky(
        [1, 2, 1],
        LightCell::CLEAR,
        &[(
            [0, 1, 0],
            LightCell {
                occludes: 1 << Face::PosY as u8,
                emission: Emission::NONE,
                ..LightCell::CLEAR
            },
        )],
        true,
    );
    assert!(lit(&slab_on_top).iter().all(|cell| cell[SKY] == 0));
}

/// A cell takes its levels from the block light entering it, each channel its own, on top of
/// the one every cell takes: never from its own light, nor from the sky, nor again as it leaves.
#[test]
fn a_cell_dampens_the_block_light_entering_it() {
    let pane = |emission: Emission| LightCell {
        emission,
        dampens: Dampening::new(4, 0, 15).unwrap(),
        ..LightCell::CLEAR
    };
    // One way through: a row of cells.
    let row = region(
        [5, 1, 1],
        LightCell::CLEAR,
        &[
            ([0, 0, 0], lamp(14, 14, 14)),
            ([2, 0, 0], pane(Emission::NONE)),
        ],
    );
    let light = lit(&row);
    let along = [0, 1, 2, 3, 4].map(|x| at(&row, &light, [x, 0, 0]));
    assert_eq!(
        along,
        [
            [14, 14, 14, 0],
            [13, 13, 13, 0],
            [8, 12, 0, 0],
            [7, 11, 0, 0],
            [6, 10, 0, 0]
        ]
    );
    let glowing = region(
        [2, 1, 1],
        LightCell::CLEAR,
        &[([0, 0, 0], pane(Emission::new(9, 9, 9).unwrap()))],
    );
    let light = lit(&glowing);
    assert_eq!(at(&glowing, &light, [0, 0, 0]), [9, 9, 9, 0]);
    assert_eq!(at(&glowing, &light, [1, 0, 0]), [8, 8, 8, 0]);
    let under_the_sky = with_sky([1, 3, 1], pane(Emission::NONE), &[], true);
    assert!(lit(&under_the_sky).iter().all(|cell| cell[SKY] == 15));
}

#[test]
fn a_region_is_refused_when_its_lists_or_size_are_wrong() {
    assert!(LightRegion::new([0, 1, 1], Vec::new(), Vec::new()).is_none());
    assert!(LightRegion::new([2, 2, 2], vec![LightCell::CLEAR; 7], vec![false; 4]).is_none());
    assert!(LightRegion::new([2, 2, 2], vec![LightCell::CLEAR; 8], vec![false; 3]).is_none());
    assert!(LightRegion::new([1 << 9, 1 << 8, 1 << 8], Vec::new(), Vec::new()).is_none());
    assert!(LightRegion::new([usize::MAX, 2, 2], Vec::new(), Vec::new()).is_none());
}

fn arbitrary_cell() -> impl Strategy<Value = LightCell> {
    prop_oneof![
        6 => Just(LightCell::CLEAR),
        3 => Just(LightCell::BLOCKING),
        2 => (0_u8..64, 1_u8..15).prop_map(|(occludes, sky_cap)| LightCell {
            occludes,
            sky_cap,
            ..LightCell::CLEAR
        }),
        2 => (0_u8..64).prop_map(|occludes| LightCell {
            occludes,
            emission: Emission::NONE, ..LightCell::CLEAR }),
        // Taking block light, a lamp or not.
        2 => (0_u8..64, 0_u8..=5, 0_u8..=5, 0_u8..=15, 0_u8..=15).prop_map(
            |(occludes, r, g, b, red)| LightCell {
                occludes,
                emission: Emission::new(red, 0, 0).unwrap(),
                dampens: Dampening::new(r, g, b).unwrap(),
                ..LightCell::CLEAR
            }
        ),
        1 => (0_u8..64, 0_u8..=15, 0_u8..=15, 0_u8..=15).prop_map(|(occludes, r, g, b)| {
            LightCell {
                occludes,
                emission: Emission::new(r, g, b).unwrap(), ..LightCell::CLEAR }
        }),
    ]
}

fn arbitrary_region() -> impl Strategy<Value = LightRegion> {
    (1_usize..=9, 1_usize..=9, 1_usize..=9).prop_flat_map(|(x, y, z)| {
        (
            prop::collection::vec(arbitrary_cell(), x * y * z),
            prop::collection::vec(any::<bool>(), x * z),
        )
            .prop_map(move |(cells, sky)| LightRegion::new([x, y, z], cells, sky).unwrap())
    })
}

proptest! {
    /// The flood equals the oracle on any region: open, walled, slabs, lamps of any colour,
    /// any sky.
    #[test]
    fn the_flood_equals_the_definition(region in arbitrary_region()) {
        prop_assert_eq!(flood_light(&region), reference_light(&region));
    }

    /// Light never rises past 15 nor appears without a source: with no lamp and a closed sky,
    /// everything is dark.
    #[test]
    fn without_a_source_everything_is_dark(region in arbitrary_region()) {
        let dark: Vec<LightCell> = region
            .cells
            .iter()
            .map(|cell| LightCell { emission: Emission::NONE, ..*cell })
            .collect();
        let [x, _, z] = region.size();
        let dark = LightRegion::new(region.size(), dark, vec![false; x * z]).unwrap();
        prop_assert!(flood_light(&dark).iter().all(|cell| *cell == [0; 4]));
        prop_assert!(flood_light(&region).iter().flatten().all(|level| *level <= MAX_LIGHT_LEVEL));
    }
}
