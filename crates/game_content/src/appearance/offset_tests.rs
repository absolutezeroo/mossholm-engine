//! A look that stands by its block's position (`offset`, ADR 0022 amendment of 2026-12-23): what
//! a file may say, and which states it holds for.

use super::*;
use crate::test_support::{ENGINE_DIR, ENGINE_MANIFEST};
use game_voxel::{BlockPos, Moved};

/// Air, then `mossholm:half`, a half cell, `mossholm:post`, narrower than its cell, and
/// `mossholm:whole`.
fn registry() -> BlockRegistry {
    let files = [
        ("air.ron", "(solid: false, color: (0, 0, 0))"),
        ("half.ron", "(color: (1, 2, 3), components: [half_cell])"),
        (
            "post.ron",
            "(color: (1, 2, 3), opaque: false, components: [shape(collision: empty, \
             selection: boxes([(4, 0, 4, 12, 16, 12)]))])",
        ),
        ("whole.ron", "(color: (1, 2, 3))"),
    ];
    crate::load_engine_pack(ENGINE_DIR, ENGINE_MANIFEST, &files).unwrap()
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
