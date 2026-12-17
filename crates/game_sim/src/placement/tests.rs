//! `placement_state` (step B1-6c): the rule table at every boundary, and an exhaustive sweep
//! that every output is a legal state of the requested block. The blocks come from real
//! block files with traits, loaded through `game_content` as the game does.

use game_content::test_support::{CORE_DIR, CORE_MANIFEST};
use game_voxel::{BlockFlags, BlockRegistry, Face};

use super::*;

/// `placement_state` with an aim as `aim` builds it.
fn placement_state_at(
    registry: &BlockRegistry,
    block: BlockId,
    (face, aim): (Face, PlaceAim),
) -> BlockId {
    placement_state(registry, block, face, &aim)
}

const FACES: [Face; 6] = [
    Face::NegX,
    Face::PosX,
    Face::NegY,
    Face::PosY,
    Face::NegZ,
    Face::PosZ,
];

/// Air, and one block per trait: a furnace (4-way, plus a plain `lit`), a piston (6-way),
/// a log (axis), a slab (half), stairs (4-way and half), a plain stone.
fn registry() -> BlockRegistry {
    let files = [
        ("air.ron", "(solid: false, opaque: false, color: (0, 0, 0))"),
        (
            "furnace.ron",
            r#"(color: (1, 1, 1), properties: { "lit": bool }, components: [orientable(family: horizontal)])"#,
        ),
        (
            "log.ron",
            "(color: (1, 1, 1), components: [orientable(family: axis)])",
        ),
        (
            "piston.ron",
            "(color: (1, 1, 1), components: [orientable(family: facing)])",
        ),
        ("slab.ron", "(color: (1, 1, 1), components: [half])"),
        (
            "stairs.ron",
            "(color: (1, 1, 1), components: [orientable(family: horizontal), half])",
        ),
        ("stone.ron", "(color: (1, 1, 1))"),
    ];
    game_content::load_core_pack(CORE_DIR, CORE_MANIFEST, &files).unwrap()
}

fn default_of(registry: &BlockRegistry, name: &str) -> BlockId {
    let block = registry.type_of(name).unwrap();
    registry.default_state(block).unwrap()
}

/// A placement against `face`, hit at height `hit_y`, looking along `yaw` and `pitch`.
fn aim(face: Face, hit_y: u8, yaw: u16, pitch: i16) -> (Face, PlaceAim) {
    (
        face,
        PlaceAim {
            hit: [128, hit_y, 128],
            yaw,
            pitch,
        },
    )
}

fn placed(registry: &BlockRegistry, name: &str, (face, aim): (Face, PlaceAim)) -> String {
    let state = placement_state(registry, default_of(registry, name), face, &aim);
    registry.name(state).unwrap().to_owned()
}

#[test]
fn the_look_quarter_is_centred_on_each_direction() {
    // Each boundary, 45° off a direction, belongs to the next quarter counter-clockwise.
    for (yaw, quarter) in [
        (0, 0),
        (8191, 0),
        (8192, 1),
        (16_384, 1),
        (24_575, 1),
        (24_576, 2),
        (32_768, 2),
        (40_959, 2),
        (40_960, 3),
        (49_152, 3),
        (57_343, 3),
        (57_344, 0),
        (65_535, 0),
    ] {
        assert_eq!(look_quarter(yaw), quarter, "yaw {yaw}");
    }
}

/// A four-way block faces the player: looking north (yaw 0) places it facing south.
#[test]
fn a_horizontal_block_faces_the_player() {
    let registry = registry();
    for (yaw, facing) in [
        (0, "south"),
        (8191, "south"),
        (8192, "east"),
        (16_384, "east"),
        (32_768, "north"),
        (49_152, "west"),
        (65_535, "south"),
    ] {
        // Whatever the face, hit point and pitch: a four-way block never faces up.
        for pitch in [-16_384, 0, 16_384] {
            assert_eq!(
                placed(
                    &registry,
                    "mossholm:furnace",
                    aim(Face::PosY, 0, yaw, pitch)
                ),
                format!("mossholm:furnace[facing={facing},lit=false]"),
                "yaw {yaw}, pitch {pitch}"
            );
        }
    }
}

/// A six-way block faces up or down when the look is steeper than 45°, strictly.
#[test]
fn a_six_way_block_faces_up_or_down_past_45_degrees() {
    let registry = registry();
    for (pitch, facing) in [
        (i16::MIN, "up"),
        (-16_384, "up"),
        (-STEEP_PITCH - 1, "up"),
        (-STEEP_PITCH, "south"),
        (0, "south"),
        (STEEP_PITCH, "south"),
        (STEEP_PITCH + 1, "down"),
        (i16::MAX, "down"),
    ] {
        assert_eq!(
            placed(&registry, "mossholm:piston", aim(Face::NegZ, 0, 0, pitch)),
            format!("mossholm:piston[facing={facing}]"),
            "pitch {pitch}"
        );
    }
}

/// A log lies along the axis of the face it is placed against.
#[test]
fn an_axis_block_follows_the_clicked_face() {
    let registry = registry();
    for (face, axis) in [
        (Face::NegX, "x"),
        (Face::PosX, "x"),
        (Face::NegY, "y"),
        (Face::PosY, "y"),
        (Face::NegZ, "z"),
        (Face::PosZ, "z"),
    ] {
        assert_eq!(
            placed(&registry, "mossholm:log", aim(face, 0, 12_345, 3000)),
            format!("mossholm:log[axis={axis}]")
        );
    }
}

/// A slab takes the bottom on a top face, the top on a bottom face, and the hit point's
/// half on a side (128 and above is the top, 7/8 of the way up is too).
#[test]
fn a_half_block_follows_the_face_then_the_hit_point() {
    let registry = registry();
    for (face, hit_y, half) in [
        (Face::PosY, 255, "bottom"),
        (Face::NegY, 0, "top"),
        (Face::NegX, 0, "bottom"),
        (Face::PosZ, 127, "bottom"),
        (Face::PosZ, 128, "top"),
        (Face::NegZ, 224, "top"),
        (Face::PosX, 255, "top"),
    ] {
        assert_eq!(
            placed(&registry, "mossholm:slab", aim(face, hit_y, 0, 0)),
            format!("mossholm:slab[half={half}]"),
            "{face:?} at {hit_y}"
        );
    }
    // Stairs combine both traits.
    assert_eq!(
        placed(
            &registry,
            "mossholm:stairs",
            aim(Face::PosX, 200, 16_384, 0)
        ),
        "mossholm:stairs[facing=east,half=top]"
    );
}

/// A block without a trait property, a plain property, or an id without a type, is placed
/// as named.
#[test]
fn other_properties_keep_their_default_and_untyped_blocks_are_placed_as_named() {
    let registry = registry();
    let stone = default_of(&registry, "mossholm:stone");
    assert_eq!(
        placement_state_at(&registry, stone, aim(Face::PosY, 0, 0, 0)),
        stone
    );
    let untyped = BlockRegistry::new(vec![game_voxel::BlockDef {
        name: game_voxel::AIR_NAME.to_owned(),
        flags: BlockFlags::default(),
        color: [0; 3],
    }])
    .unwrap();
    assert_eq!(
        placement_state_at(&untyped, BlockId::AIR, aim(Face::PosY, 0, 0, 0)),
        BlockId::AIR
    );
}

/// Every face, every yaw boundary and its neighbours, the hit point's halves and every
/// pitch class: the output is always a state of the requested block, with its non-trait
/// properties at their defaults.
#[test]
fn every_aim_places_a_legal_state_of_the_block() {
    let registry = registry();
    let mut yaws: Vec<u16> = (0..8u16)
        .flat_map(|eighth| {
            let boundary = eighth.wrapping_mul(8192);
            [boundary.wrapping_sub(1), boundary, boundary.wrapping_add(1)]
        })
        .collect();
    yaws.extend([4096, 12_288, 65_535]);
    let pitches = [
        i16::MIN,
        -16_384,
        -STEEP_PITCH - 1,
        -STEEP_PITCH,
        0,
        STEEP_PITCH,
        STEEP_PITCH + 1,
        16_384,
        i16::MAX,
    ];
    let names = [
        "mossholm:furnace",
        "mossholm:log",
        "mossholm:piston",
        "mossholm:slab",
        "mossholm:stairs",
        "mossholm:stone",
    ];
    let mut seen = 0;
    for name in names {
        let block = registry.type_of(name).unwrap();
        let default = registry.default_state(block).unwrap();
        for face in FACES {
            for hit_y in [0, 127, 128, 224, 255] {
                for &yaw in &yaws {
                    for pitch in pitches {
                        let state =
                            placement_state_at(&registry, default, aim(face, hit_y, yaw, pitch));
                        assert_eq!(registry.block_type(state), Some(block), "{name}");
                        // `lit` is no trait's: always its default.
                        if let Some(lit) = registry.property_id(block, "lit") {
                            assert_eq!(registry.value(state, lit), registry.value(default, lit));
                        }
                        seen += 1;
                    }
                }
            }
        }
    }
    assert_eq!(seen, names.len() * 6 * 5 * 27 * 9);
}

/// Step B3-2b: a slab is placed as a half, like the `half` trait (the clicked face, else the
/// hit's height), never `double` (only completing a cell writes it, `resolve_place`).
#[test]
fn a_slab_is_placed_as_the_half_its_aim_says() {
    let registry = game_content::load_core_pack(
        CORE_DIR,
        CORE_MANIFEST,
        &[
            ("air.ron", "(solid: false, opaque: false, color: (0, 0, 0))"),
            (
                "slab.ron",
                "(color: (1, 1, 1), components: [slab, shape(collision: boxes([(0, 0, 0, 16, 8, 16)]))])",
            ),
        ],
    )
    .unwrap();
    let state = |half: &str| {
        registry
            .id_of(&format!("mossholm:slab[slab={half}]"))
            .unwrap()
    };
    let aim = |y: u8| PlaceAim {
        hit: [128, y, 128],
        yaw: 0,
        pitch: 0,
    };
    let bottom = state("bottom");
    for (face, y, expected) in [
        (Face::PosY, 255, "bottom"),
        (Face::NegY, 0, "top"),
        (Face::PosX, 127, "bottom"),
        (Face::PosX, 128, "top"),
    ] {
        assert_eq!(
            placement_state(&registry, bottom, face, &aim(y)),
            state(expected),
            "{face:?} at {y}"
        );
    }
}
