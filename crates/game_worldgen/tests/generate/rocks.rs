//! What lies under the land, pinned with the sixth frozen file: countries of rock and their borders, a ground
//! made of the rock, veins that wear it, hollow ones, and the caves and the pools that are told where they are. The
//! ways of `water.rs` are used here: each place is kept only if its chunk holds what it stands for.

use game_voxel::{BlockPos, CHUNK_SIZE, LocalPos};

use super::{
    fingerprint, rivers,
    water::{self, LAVA, Pinned, Place, Water, hashes_of, moved, pinned, same_in_any_order},
};

/// GOLDEN: as [`water::GOLDEN`], and under the same rules.
///
/// `cargo nextest run -p game_worldgen --test generate rocks` fails with the lines to write here and
/// the fingerprint to write in [`super::moved_goldens_ask_for_a_new_generator_version`].
pub(super) const GOLDEN: &[Pinned] = &[
    (
        "every course of the world",
        (0, 0, 0),
        0x18AB_883E_61C7_2C48,
    ),
    (
        "a border of two countries",
        (2, -2, -10),
        0xB2A2_2303_B526_5A82,
    ),
    (
        "a border of two countries",
        (-2, -2, -9),
        0x137B_8B2C_F2E9_0806,
    ),
    (
        "layers of rock, lifted by the fold",
        (3, -1, -10),
        0x6D05_1A7E_2D6C_5ED0,
    ),
    (
        "layers of rock, lifted by the fold",
        (4, -1, -10),
        0x6E2A_8403_54EA_6030,
    ),
    (
        "a ground made of the rock",
        (2, 1, -10),
        0x65E2_3540_A6D1_DCA5,
    ),
    (
        "a ground made of the rock",
        (3, 1, -10),
        0xB6FA_334F_3761_3071,
    ),
    (
        "a vein that wears two rocks",
        (3, -3, -10),
        0xC27B_FB02_117F_A4CD,
    ),
    (
        "a vein that wears two rocks",
        (3, -3, -9),
        0x0E51_76C6_D7A3_1EB7,
    ),
    ("a hollow vein", (-8, -10, -10), 0x2FDD_EBE9_E13D_2407),
    ("a hollow vein", (-3, -10, -10), 0x01F1_4746_01E8_8768),
    ("caves of one country", (-8, -2, -10), 0x353C_D5B4_FD2E_9023),
    ("caves of one country", (-7, -2, -10), 0x8FF0_3AFD_24C5_8805),
    ("a pool of one country", (0, -5, -10), 0xEB30_6879_2144_164D),
    ("a pool of one country", (1, -5, -10), 0xD7BC_CE90_1FDB_7304),
];

/// The frozen file's own blocks, after the ids of the wet world's.
const BLOCKS: [&str; 8] = [
    "t:red",
    "t:white",
    "t:ore",
    "t:red_ore",
    "t:wall",
    "t:crust",
    "t:sprout",
    "t:cover",
];

#[expect(clippy::unwrap_used, reason = "test fixture: a panic fails the test")]
fn land() -> Water {
    let settings = include_str!("../data/worldgen_rocks.ron");
    Water::with(
        &game_content::worldgen::parse_worldgen(settings).unwrap(),
        &BLOCKS,
    )
}

/// The chunks around the origin at the height `y`, by their first block.
fn around(y: i32) -> impl Iterator<Item = BlockPos> {
    let side = || (-10..10).map(|i| i * CHUNK_SIZE);
    side().flat_map(move |z| side().map(move |x| BlockPos::new(x, y, z)))
}

/// Every kind of place, in a fixed order.
fn places(land: &Water) -> Vec<(&'static str, Place)> {
    let holds =
        |place: &Place, blocks: &[&str]| blocks.iter().all(|block| land.holds(place, block));
    let mut all = land.first("a border of two countries", around(-64), |place, _| {
        holds(place, &["t:red", "t:white"])
    });
    all.extend(land.first(
        "layers of rock, lifted by the fold",
        around(-32),
        |place, _| {
            holds(place, &["t:red", "mossholm_survival:stone"]) && !holds(place, &["t:white"])
        },
    ));
    all.extend(
        land.first("a ground made of the rock", around(32), |place, _| {
            let bare = |at: LocalPos| {
                let top = land.column(place, at).height == place.block(at).y;
                top && land.is(place, at, "t:red")
            };
            LocalPos::all().any(bare)
        }),
    );
    all.extend(
        land.first("a vein that wears two rocks", around(-96), |place, _| {
            holds(place, &["t:ore", "t:red_ore"])
        }),
    );
    all.extend(land.first("a hollow vein", around(-320), |place, _| {
        let is_air = |at| land.is(place, at, "mossholm:air");
        holds(place, &["t:wall", "t:crust", "t:sprout"]) && LocalPos::all().any(is_air)
    }));
    all.extend(land.first("caves of one country", around(-64), |place, _| {
        holds(place, &["t:cover", "t:white", "mossholm:air"])
    }));
    all.extend(
        land.first("a pool of one country", around(-160), |place, _| {
            land.any_source(place, LAVA) && holds(place, &["t:white"])
        }),
    );
    all
}

#[test]
fn rocks_golden_chunk_hashes() {
    let land = land();
    let actual = pinned(land.pass(), &places(&land));
    let hashes = actual.iter().map(|&(.., hash)| hash);
    let fingerprint = fingerprint(hashes_of(water::GOLDEN), hashes_of(rivers::GOLDEN), hashes);
    assert!(
        actual == GOLDEN,
        "{}",
        moved(&actual, GOLDEN, "rocks.rs", fingerprint)
    );
}

#[test]
fn rocks_do_not_depend_on_the_order_of_the_chunks() {
    same_in_any_order(&places(&land()), &land().generator);
}
