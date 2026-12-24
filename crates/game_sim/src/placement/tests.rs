//! `placement_state` (step B1-6c): the rule table at every boundary, and an exhaustive sweep
//! that every output is a legal state of the requested block. The blocks come from real
//! block files with traits, loaded through `game_content` as the game does.

use game_content::test_support::{ENGINE_DIR, ENGINE_MANIFEST};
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

/// Air, and one block per trait: a furnace (4-way, plus a plain `lit`), a piston (6-way), a
/// statue (8-way), a sign (16-way, needs the block below), a banner (16-way, the one behind),
/// a log (axis), a slab (half), stairs (4-way and half), a plain stone; and attached blocks
/// (step B3-5b): a flower (needs the block below), a sconce (4-way, needs the block behind),
/// a lamp (6-way, needs the block behind), a switch (4-way and `mount`), a hanging block (half, needs the block above).
fn registry() -> BlockRegistry {
    let files = [
        ("air.ron", "(solid: false, opaque: false, color: (0, 0, 0))"),
        (
            "banner.ron",
            "(solid: false, color: (1, 1, 1), components: [orientable(family: sixteen_way), requires_support(side: behind), shape(collision: empty, selection: boxes([(1, 0, 13, 15, 16, 15)]))])",
        ),
        (
            "flower.ron",
            "(solid: false, color: (1, 1, 1), components: [requires_support(side: below)])",
        ),
        (
            "furnace.ron",
            r#"(color: (1, 1, 1), properties: { "lit": bool }, components: [orientable(family: horizontal)])"#,
        ),
        (
            "hanging.ron",
            "(solid: false, color: (1, 1, 1), components: [half, requires_support(side: above)])",
        ),
        (
            "leaf.ron",
            "(opaque: false, color: (1, 1, 1), components: [orientable(family: axis), placed])",
        ),
        (
            "lamp.ron",
            "(solid: false, color: (1, 1, 1), components: [orientable(family: facing), requires_support(side: behind)])",
        ),
        (
            "log.ron",
            "(color: (1, 1, 1), components: [orientable(family: axis)])",
        ),
        (
            "piston.ron",
            "(color: (1, 1, 1), components: [orientable(family: facing)])",
        ),
        (
            "panel.ron",
            "(color: (1, 1, 1), components: [half_cell, shape(collision: boxes([(0, 0, 0, 16, 8, 16)]))])",
        ),
        (
            "sconce.ron",
            "(solid: false, color: (1, 1, 1), components: [orientable(family: horizontal), requires_support(side: behind)])",
        ),
        (
            "sign.ron",
            "(solid: false, color: (1, 1, 1), components: [orientable(family: sixteen_way), requires_support(side: below), shape(collision: empty, selection: boxes([(1, 0, 7, 15, 16, 9)]))])",
        ),
        ("slab.ron", "(color: (1, 1, 1), components: [half])"),
        (
            "stairs.ron",
            "(color: (1, 1, 1), components: [orientable(family: horizontal), half])",
        ),
        (
            "statue.ron",
            "(color: (1, 1, 1), components: [orientable(family: eight_way), shape(collision: boxes([(4, 0, 4, 12, 16, 12)]))])",
        ),
        ("stone.ron", "(color: (1, 1, 1))"),
        (
            "switch.ron",
            r#"(solid: false, color: (1, 1, 1), properties: { "lit": bool }, components: [orientable(family: horizontal), mount, requires_support(side: behind)])"#,
        ),
    ];
    game_content::load_engine_pack(ENGINE_DIR, ENGINE_MANIFEST, &files).unwrap()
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
            sneak: false,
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

/// A block of sixteen ways, or of eight, faces the player as nearly as it can: looking north
/// (yaw 0) places it facing south, turning left brings its front to the right. Sneaking, it
/// faces a side, the one a four-way block would.
#[test]
fn a_block_of_many_ways_faces_the_player() {
    let registry = registry();
    for (yaw, sixteen, eight) in [
        (0, 8, 8),
        // Half of a sixteenth, then of an eighth: the next one from there on.
        (2047, 8, 8),
        (2048, 7, 8),
        (4095, 7, 8),
        (4096, 7, 6),
        (8192, 6, 6),
        (16_384, 4, 4),
        (32_768, 0, 0),
        (34_816, 15, 0),
        (49_152, 12, 12),
        (63_487, 9, 8),
        (63_488, 8, 8),
        (65_535, 8, 8),
    ] {
        let looking = aim(Face::PosY, 0, yaw, 0);
        assert_eq!(
            placed(&registry, "mossholm:sign", looking),
            format!("mossholm:sign[rotation={sixteen}]"),
            "yaw {yaw}"
        );
        assert_eq!(
            placed(&registry, "mossholm:statue", looking),
            format!("mossholm:statue[rotation={eight}]"),
            "yaw {yaw}"
        );
        let side = match facing(&looking.1, false) {
            "north" => 0,
            "east" => 4,
            "south" => 8,
            _ => 12,
        };
        let (face, still) = looking;
        let sneaking = PlaceAim {
            sneak: true,
            ..still
        };
        for name in ["sign", "statue"] {
            assert_eq!(
                placed(&registry, &format!("mossholm:{name}"), (face, sneaking)),
                format!("mossholm:{name}[rotation={side}]"),
                "yaw {yaw}, sneaking"
            );
        }
    }
}

/// One that leans on the block behind it stands straight against the one clicked, however the
/// player looks at it.
#[test]
fn a_block_of_many_ways_stands_straight_against_a_side() {
    let registry = registry();
    for yaw in (0..=u16::MAX).step_by(1999) {
        for (face, rotation) in [
            (Face::NegZ, 0),
            (Face::PosX, 4),
            (Face::PosZ, 8),
            (Face::NegX, 12),
        ] {
            assert_eq!(
                placed(&registry, "mossholm:banner", aim(face, 100, yaw, 0)),
                format!("mossholm:banner[rotation={rotation}]"),
                "yaw {yaw}, on {face:?}"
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
        "mossholm:banner",
        "mossholm:sign",
        "mossholm:statue",
        "mossholm:flower",
        "mossholm:hanging",
        "mossholm:lamp",
        "mossholm:sconce",
        "mossholm:panel",
        "mossholm:furnace",
        "mossholm:log",
        "mossholm:piston",
        "mossholm:slab",
        "mossholm:stairs",
        "mossholm:stone",
        "mossholm:switch",
    ];
    let mut seen = 0;
    for name in names {
        let block = registry.type_of(name).unwrap();
        let default = registry.default_state(block).unwrap();
        for face in FACES {
            for hit_y in [0, 127, 128, 224, 255] {
                for &yaw in &yaws {
                    for (pitch, sneak) in pitches.iter().flat_map(|&p| [(p, false), (p, true)]) {
                        let (face, plain) = aim(face, hit_y, yaw, pitch);
                        let state = placement_state_at(
                            &registry,
                            default,
                            (face, PlaceAim { sneak, ..plain }),
                        );
                        // Step M1: sneaking changes only a `slab`, never to `double`, and what
                        // turns finely, straight.
                        if let Some(slab) = registry.property_id(block, "half_cell") {
                            assert_ne!(registry.value_name(state, slab), Some("double"), "{name}");
                        } else if !["mossholm:sign", "mossholm:statue"].contains(&name) {
                            assert_eq!(
                                state,
                                placement_state_at(&registry, default, (face, plain)),
                                "{name}"
                            );
                        }
                        assert_eq!(registry.block_type(state), Some(block), "{name}");
                        // `lit` is no trait's: always its default.
                        if let Some(lit) = registry.property_id(block, "lit") {
                            assert_eq!(registry.value(state, lit), registry.value(default, lit));
                        }
                        // Step B3-5b: a state needing a support away from the clicked block
                        // has no orientation (one property changed) that faces it.
                        let toward = face.opposite();
                        if registry
                            .required_support(state)
                            .is_some_and(|need| need.face != toward)
                        {
                            assert!(
                                !one_turn_faces(&registry, block, state, toward),
                                "{name} {face:?} {yaw} {pitch}"
                            );
                        }
                        seen += 1;
                    }
                }
            }
        }
    }
    assert_eq!(seen, names.len() * 6 * 5 * 27 * 9 * 2);
}

/// Step B3-2b: a slab is placed as a half, like the `half` trait (the clicked face, else the
/// hit's height), never `double` (only completing a cell writes it, `resolve_place`).
#[test]
fn a_slab_is_placed_as_the_half_its_aim_says() {
    let registry = game_content::load_engine_pack(
        ENGINE_DIR,
        ENGINE_MANIFEST,
        &[
            ("air.ron", "(solid: false, opaque: false, color: (0, 0, 0))"),
            (
                "slab.ron",
                "(color: (1, 1, 1), components: [half_cell, shape(collision: boxes([(0, 0, 0, 16, 8, 16)]))])",
            ),
        ],
    )
    .unwrap();
    let state = |half: &str| {
        registry
            .id_of(&format!("mossholm:slab[half_cell={half}]"))
            .unwrap()
    };
    let aim = |y: u8| PlaceAim {
        hit: [128, y, 128],
        yaw: 0,
        pitch: 0,
        sneak: false,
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

/// Step B3-5b: a block needing a support stands against the block clicked whatever the look:
/// a sconce on a wall's side has its back to the wall; a six-way lamp also on a floor and a
/// ceiling; a block with no orientation facing the clicked block keeps the table's state
/// (a sconce on a floor faces the player, a flower stays as it is).
#[test]
fn an_attached_block_stands_against_the_block_clicked() {
    let registry = registry();
    // The clicked face's normal points to the new cell: the sconce's front points the same way.
    let sides = [
        (Face::PosX, "east"),
        (Face::NegX, "west"),
        (Face::PosZ, "south"),
        (Face::NegZ, "north"),
    ];
    for yaw in [0, 16_384, 32_768, 49_152, 8191] {
        for (face, front) in sides {
            let at = aim(face, 128, yaw, 0);
            assert_eq!(
                placed(&registry, "mossholm:sconce", at),
                format!("mossholm:sconce[facing={front}]"),
                "{face:?} {yaw}"
            );
            assert_eq!(
                placed(&registry, "mossholm:lamp", at),
                format!("mossholm:lamp[facing={front}]"),
                "{face:?} {yaw}"
            );
        }
        // Six-way: on a floor it faces up, under a ceiling down, whatever the pitch.
        for pitch in [-16_384, 0, 16_384] {
            assert_eq!(
                placed(&registry, "mossholm:lamp", aim(Face::PosY, 255, yaw, pitch)),
                "mossholm:lamp[facing=up]"
            );
            assert_eq!(
                placed(&registry, "mossholm:lamp", aim(Face::NegY, 0, yaw, pitch)),
                "mossholm:lamp[facing=down]"
            );
        }
    }
    // A sconce clicked on a floor: no horizontal facing has its back down, so it faces the
    // player as the table says (and needs a wall behind it to stand).
    assert_eq!(
        placed(&registry, "mossholm:sconce", aim(Face::PosY, 255, 0, 0)),
        "mossholm:sconce[facing=south]"
    );
    assert_eq!(
        placed(&registry, "mossholm:flower", aim(Face::PosX, 128, 0, 0)),
        "mossholm:flower"
    );
}

/// A block with a `mount` hangs on the face clicked, the six of them: against a side as a sconce
/// does, on a floor or under a ceiling pointing the way the player looks.
#[test]
fn a_mount_holds_to_the_face_clicked() {
    let registry = registry();
    let key = |facing: &str, mount: &str| {
        format!("mossholm:switch[facing={facing},lit=false,mount={mount}]")
    };
    for (yaw, ahead) in [
        (0, "north"),
        (8191, "north"),
        (8192, "west"),
        (16_384, "west"),
        (32_768, "south"),
        (49_152, "east"),
    ] {
        for pitch in [i16::MIN, 0, i16::MAX] {
            for (face, facing, mount) in [
                (Face::PosY, ahead, "below"),
                (Face::NegY, ahead, "above"),
                (Face::PosX, "east", "behind"),
                (Face::NegX, "west", "behind"),
                (Face::PosZ, "south", "behind"),
                (Face::NegZ, "north", "behind"),
            ] {
                let state = placed(&registry, "mossholm:switch", aim(face, 128, yaw, pitch));
                assert_eq!(state, key(facing, mount), "{face:?} {yaw} {pitch}");
                let need = registry.required_support(registry.id_of(&state).unwrap());
                assert_eq!(need.unwrap().face, face.opposite(), "{state}");
            }
        }
    }
}

/// Whether a state of `block` differing from `state` in one orientation property needs its
/// support toward `toward`.
fn one_turn_faces(
    registry: &BlockRegistry,
    block: BlockType,
    state: BlockId,
    toward: Face,
) -> bool {
    ["facing", "rotation", "axis", "half"]
        .into_iter()
        .any(|name| {
            let Some(property) = registry.property_id(block, name) else {
                return false;
            };
            (0..64u16).any(|value| {
                registry
                    .with_property(state, property, value)
                    .and_then(|next| registry.required_support(next))
                    .is_some_and(|need| need.face == toward)
            })
        })
}

/// Review of B3-5b: `side: above` needs the face above (below once `half=top` flips it), and
/// placing picks the half whose need faces the clicked block: under a ceiling the bottom half
/// (hanging from it), on a floor the top half (its need then down).
#[test]
fn a_hanging_block_takes_the_half_that_faces_the_clicked_block() {
    let registry = registry();
    let id = |key: &str| registry.id_of(key).unwrap();
    let need = |key: &str| registry.required_support(id(key)).map(|need| need.face);
    assert_eq!(need("mossholm:hanging[half=bottom]"), Some(Face::PosY));
    assert_eq!(need("mossholm:hanging[half=top]"), Some(Face::NegY));
    for hit_y in [0, 128, 255] {
        assert_eq!(
            placed(&registry, "mossholm:hanging", aim(Face::NegY, hit_y, 0, 0)),
            "mossholm:hanging[half=bottom]"
        );
        assert_eq!(
            placed(&registry, "mossholm:hanging", aim(Face::PosY, hit_y, 0, 0)),
            "mossholm:hanging[half=top]"
        );
    }
}

/// Review of B3-5b: when several orientations face the clicked block, the look decides: a
/// six-way block needing the floor, placed looking steeply down (the table says `up`, whose
/// need is not down), faces the player as a four-way block would.
#[test]
fn among_fitting_orientations_the_look_decides() {
    let files = [
        ("air.ron", "(solid: false, opaque: false, color: (0, 0, 0))"),
        (
            "post.ron",
            "(solid: false, color: (1, 1, 1), components: [orientable(family: facing), requires_support(side: below)])",
        ),
    ];
    let registry = game_content::load_engine_pack(ENGINE_DIR, ENGINE_MANIFEST, &files).unwrap();
    for (yaw, front) in [
        (0, "south"),
        (16_384, "east"),
        (32_768, "north"),
        (49_152, "west"),
    ] {
        assert_eq!(
            placed(
                &registry,
                "mossholm:post",
                aim(Face::PosY, 255, yaw, 16_384)
            ),
            format!("mossholm:post[facing={front}]"),
            "{yaw}"
        );
    }
}

/// Step M1 (ADR 0036 amendment of 2026-12-18): sneaking, a slab clicked on a side goes
/// vertical against the clicked block; on a top or bottom face, or without sneaking, it is a
/// half as before.
#[test]
fn a_slab_placed_while_sneaking_on_a_side_is_vertical() {
    let registry = game_content::load_engine_pack(
        ENGINE_DIR,
        ENGINE_MANIFEST,
        &[
            ("air.ron", "(solid: false, opaque: false, color: (0, 0, 0))"),
            (
                "slab.ron",
                "(color: (1, 1, 1), components: [half_cell, shape(collision: boxes([(0, 0, 0, 16, 8, 16)]))])",
            ),
        ],
    )
    .unwrap();
    let bottom = registry.id_of("mossholm:slab[half_cell=bottom]").unwrap();
    let placed = |face: Face, y: u8, sneak: bool| {
        let state = placement_state(
            &registry,
            bottom,
            face,
            &PlaceAim {
                hit: [128, y, 128],
                yaw: 0,
                pitch: 0,
                sneak,
            },
        );
        registry.name(state).unwrap().to_owned()
    };
    // The clicked face's normal points into the new cell: the slab lies against the other side.
    for (face, side) in [
        (Face::PosX, "west"),
        (Face::NegX, "east"),
        (Face::PosZ, "north"),
        (Face::NegZ, "south"),
    ] {
        assert_eq!(
            placed(face, 64, true),
            format!("mossholm:slab[half_cell={side}]")
        );
        assert_eq!(placed(face, 64, false), "mossholm:slab[half_cell=bottom]");
    }
    assert_eq!(
        placed(Face::PosY, 255, true),
        "mossholm:slab[half_cell=bottom]"
    );
    assert_eq!(placed(Face::NegY, 0, true), "mossholm:slab[half_cell=top]");
}

/// The `placed` trait (ADR 0045's open point, the owner's choice of 2026-12-21): a block a
/// player places is marked, its other traits chosen as usual; its default state, what world
/// generation writes, is not.
#[test]
fn a_placed_block_is_marked_as_placed() {
    let registry = registry();
    let leaf = default_of(&registry, "mossholm:leaf");
    assert_eq!(
        registry.name(leaf),
        Some("mossholm:leaf[axis=y,placed=false]")
    );
    assert_eq!(
        placed(&registry, "mossholm:leaf", aim(Face::PosX, 128, 0, 0)),
        "mossholm:leaf[axis=x,placed=true]"
    );
    assert_eq!(
        placed(&registry, "mossholm:leaf", aim(Face::PosY, 255, 0, 0)),
        "mossholm:leaf[axis=y,placed=true]"
    );
}
