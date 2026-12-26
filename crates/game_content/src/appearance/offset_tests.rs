//! A look that stands by its block's position (`offset`, ADR 0022 amendment of 2026-12-23): what
//! a file may say, and which states it holds for.

use super::*;
use crate::test_support::{ENGINE_DIR, ENGINE_MANIFEST};
use game_voxel::{BlockId, Face, appearance::Offset};
use game_voxel::{BlockPos, appearance::Moved};

/// Air, then `mossholm:half`, a half cell, `mossholm:post`, narrower than its cell, and
/// `mossholm:whole`.
fn registry() -> BlockRegistry {
    let files = [
        ("air.ron", "(solid: false, color: (0, 0, 0))"),
        (
            "half.ron",
            "(color: (1, 2, 3), components: [half_cell, \
             shape(collision: boxes([(0, 0, 0, 16, 8, 16)]))])",
        ),
        (
            "post.ron",
            "(color: (1, 2, 3), opaque: false, components: [shape(collision: empty, \
             selection: boxes([(4, 0, 4, 12, 16, 12)]))])",
        ),
        ("whole.ron", "(color: (1, 2, 3))"),
    ];
    crate::blocks::load_engine_pack(ENGINE_DIR, ENGINE_MANIFEST, &files).unwrap()
}

/// `offset`, a line of the file of `block`, the others plain.
fn load(block: &str, offset: &str) -> Result<ResolvedAppearances, Vec<String>> {
    let of = |name: &str| {
        let offset = if name == block { offset } else { "" };
        format!("(\n    textures: all(\"plain\"),\n    {offset}\n)")
    };
    let [half, post, whole] = ["half", "post", "whole"].map(of);
    let files = [
        ("half.ron", half.as_str()),
        ("post.ron", post.as_str()),
        ("whole.ron", whole.as_str()),
    ];
    load_engine_appearances(ENGINE_DIR, &registry(), &files, &["plain.png"]).map_err(|error| {
        match error {
            LoadError::Invalid(errors) => errors.iter().map(ToString::to_string).collect(),
            other => panic!("expected content errors, got {other:?}"),
        }
    })
}

#[test]
fn a_look_stands_by_its_position() {
    let registry = registry();
    let post = registry.id_of("mossholm:post").unwrap();
    let whole = registry.id_of("mossholm:whole").unwrap();
    let offset = "offset: (sideways: 3, down: 1, rotate: true),";
    let looks = load("post", offset).unwrap().blocks;
    let expected = Offset {
        sideways: 3,
        down: 1,
        up: 0,
        step: 1,
        rotate: true,
        column: true,
    };
    let along: Vec<BlockPos> = (0..40).map(|x| BlockPos::new(x, 9, -x)).collect();
    for &pos in &along {
        assert_eq!(looks.moved(post, pos), expected.at(pos));
        assert_eq!(looks.moved(whole, pos), Moved::default());
    }
    assert!(
        along
            .iter()
            .any(|&pos| looks.moved(post, pos) != Moved::default())
    );
    // Without it, and for a block nobody knows, everything is in its place.
    let looks = load("post", "").unwrap().blocks;
    for pos in along {
        assert_eq!(looks.moved(post, pos), Moved::default());
        assert_eq!(looks.moved(BlockId(999), pos), Moved::default());
    }
}

/// A client reads the files before it knows the blocks: one that is a whole cell on the server
/// it joins stays in its place there.
#[test]
fn a_block_that_fills_its_cell_stays_whatever_its_file_says() {
    let offset = "(textures: all(\"plain\"), offset: (sideways: 3))";
    let files = [("post.ron", offset), ("whole.ron", offset)];
    let packs = parse_engine_appearances(ENGINE_DIR, &files, &["plain.png"]).unwrap();
    let registry = registry();
    let looks = packs.resolve(&registry).blocks;
    let moves = |name: &str| {
        let id = registry.id_of(name).unwrap();
        (0..40).any(|x| looks.moved(id, BlockPos::new(x, 0, 0)) != Moved::default())
    };
    assert!(moves("mossholm:post"));
    assert!(!moves("mossholm:whole"));
}

#[test]
fn a_wrong_offset_names_its_line() {
    let ranges = "content/mossholm/assets/blocks/post.ron:3: offset: expected `sideways`, `down` \
                  and `up` from 0 to 8 and `step` from 1 to 8, in sixteenths of a block";
    let nothing = "content/mossholm/assets/blocks/post.ron:3: offset: expected at least one \
                   `step` sideways, down or up, or `rotate: true`";
    for (offset, expected) in [
        ("offset: (sideways: 9),", ranges),
        ("offset: (down: 200),", ranges),
        ("offset: (up: 2, step: 0),", ranges),
        ("offset: (up: 2, step: 9),", ranges),
        ("offset: (),", nothing),
        ("offset: (column: false),", nothing),
        // Less than a step is nowhere.
        ("offset: (sideways: 2, step: 3),", nothing),
    ] {
        assert_eq!(load("post", offset).unwrap_err(), [expected], "{offset}");
    }
    assert!(load("post", "offset: (rotate: true),").is_ok());
    // A block that fills its cell, or hides a neighbour's face, would leave a hole.
    for block in ["half", "whole"] {
        let errors = load(block, "offset: (sideways: 1),").unwrap_err();
        assert_eq!(errors.len(), 1, "{errors:?}");
        assert!(
            errors[0].starts_with(&format!(
                "content/mossholm/assets/blocks/{block}.ron:3: offset: "
            )),
            "{errors:?}"
        );
    }
}

/// A block of eight or sixteen ways: its look makes what its shapes leave of the turn, whatever
/// its file says and without one, and its images follow the quarter turn. It has no offset: a
/// look is drawn away from its place one way or the other.
#[test]
fn a_look_turns_past_its_shapes() {
    let files = [
        ("air.ron", "(solid: false, color: (0, 0, 0))"),
        (
            "sign.ron",
            "(color: (1, 2, 3), components: [orientable(family: sixteen_way), \
             shape(collision: boxes([(2, 0, 7, 14, 16, 9)]))])",
        ),
    ];
    let registry = crate::blocks::load_engine_pack(ENGINE_DIR, ENGINE_MANIFEST, &files).unwrap();
    let load = |offset: &str| {
        let sign = format!(
            "(\n    textures: faces(front: \"front\", back: \"plain\", left: \"plain\", \
             right: \"plain\", up: \"plain\", down: \"plain\"),\n{offset})"
        );
        load_engine_appearances(
            ENGINE_DIR,
            &registry,
            &[("sign.ron", sign.as_str())],
            &["front.png", "plain.png"],
        )
    };
    let looks = load("").unwrap().blocks;
    let missing = parse_engine_appearances::<&str>(ENGINE_DIR, &[], &[])
        .unwrap()
        .resolve(&registry)
        .blocks;
    let pos = BlockPos::new(3, 4, 5);
    for (rotation, front, sixteenths) in [
        (0, Face::NegZ, 0),
        (2, Face::NegZ, -2),
        (3, Face::PosX, 1),
        (4, Face::PosX, 0),
        (9, Face::PosZ, -1),
        (12, Face::NegX, 0),
    ] {
        let id = registry
            .id_of(&format!("mossholm:sign[rotation={rotation}]"))
            .unwrap();
        let turned = Moved {
            sixteenths,
            ..Moved::default()
        };
        assert_eq!(looks.moved(id, pos), turned, "{rotation}");
        assert_eq!(missing.moved(id, pos), turned, "{rotation}, without a file");
        let face = |face: Face| looks.get(id).faces[face as usize].layer;
        assert_ne!(face(front), face(Face::PosY), "{rotation}");
        assert_eq!(face(front.opposite()), face(Face::PosY), "{rotation}");
    }
    let Err(LoadError::Invalid(errors)) = load("    offset: (sideways: 2),\n") else {
        panic!("an offset on a block that turns finely");
    };
    let [error] = errors.as_slice() else {
        panic!("{errors:?}");
    };
    let error = error.to_string();
    assert!(
        error.starts_with("content/mossholm/assets/blocks/sign.ron:3: offset: "),
        "{error}"
    );
}

/// ADR 0056: the parts of a block of several cells stand together: an offset for the column when
/// all of them are in one, none otherwise.
#[test]
fn a_block_of_several_cells_stands_in_one_piece() {
    let shape = "opaque: false, components: [shape(collision: empty, selection: boxes([(4, 0, 4, 12, 16, 12)]))";
    let tall = format!("(color: (1, 2, 3), {shape}, multi_cell(cells: [(0, 1, 0), (0, 2, 0)])])");
    let long = format!("(color: (1, 2, 3), {shape}, multi_cell(cells: [(0, 1, 0), (0, 1, 1)])])");
    let blocks = [
        ("air.ron", "(solid: false, color: (0, 0, 0))"),
        ("long.ron", long.as_str()),
        ("tall.ron", tall.as_str()),
    ];
    let registry = crate::blocks::load_engine_pack(ENGINE_DIR, ENGINE_MANIFEST, &blocks).unwrap();
    let load = |block: &str, offset: &str| {
        let of = |name: &str| {
            let offset = if name == block { offset } else { "" };
            format!("(\n    textures: all(\"plain\"),\n    {offset}\n)")
        };
        let [long, tall] = ["long", "tall"].map(of);
        let files = [("long.ron", long.as_str()), ("tall.ron", tall.as_str())];
        load_engine_appearances(ENGINE_DIR, &registry, &files, &["plain.png"])
    };
    let looks = load("tall", "offset: (sideways: 3, rotate: true),")
        .unwrap()
        .blocks;
    let part = |part: u8| {
        let key = format!("mossholm:tall[part={part}]");
        registry.id_of(&key).unwrap()
    };
    for x in 0..40 {
        let at = |part: u8| BlockPos::new(x, 4 + i32::from(part), 7);
        let first = looks.moved(part(0), at(0));
        for other in [1, 2] {
            assert_eq!(looks.moved(part(other), at(other)), first);
        }
    }
    assert!((0..40).any(|x| looks.moved(part(0), BlockPos::new(x, 4, 7)) != Moved::default()));
    for (block, offset) in [
        ("tall", "offset: (sideways: 3, column: false),"),
        ("long", "offset: (sideways: 3),"),
    ] {
        assert!(load(block, offset).is_err(), "{block}: {offset}");
    }
}
