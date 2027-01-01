//! Structures: what a drawing becomes, however it is turned, and every way a file is refused.

use game_voxel::Face;
use game_voxel::shape::CellTurn;

use super::*;
use crate::blocks::{PackSource, load_packs};
use crate::pack::parse_manifest;
use crate::test_support::{GAME_DIR, GAME_MANIFEST, GAME_STRUCTURE_FILES, shipped};

const MANIFEST: &str = r#"(id: "m", version: "0.1.0", api_version: 1,
    depends: [(id: "mossholm", version: "^0.1")])"#;

const BLOCKS: [(&str, &str); 6] = [
    ("brick.ron", r#"(color: (1, 1, 1), tags: ["m:bricks"])"#),
    (
        "core.ron",
        r#"(color: (1, 1, 1), properties: { "formed": bool }, components: [
            orientable(family: horizontal), matches(structure: "m:one", property: "formed")])"#,
    ),
    ("old_brick.ron", r#"(color: (1, 1, 1), tags: ["m:bricks"])"#),
    (
        "step.ron",
        "(color: (1, 1, 1), components: [orientable(family: horizontal)])",
    ),
    (
        "trunk.ron",
        "(color: (1, 1, 1), components: [orientable(family: axis)])",
    ),
    (
        "wet.ron",
        "(color: (1, 1, 9), solid: false, opaque: false, breakable: false, placeable: false, components: [fluid(
            spread: (delay_ms: 250, drain_delay_ms: 100, drop_off: 1, slope_search: 4),
            motion: (half_life_ms: 155, sprint_half_life_ms: 329, swim: 2.0, sprint: 4.0, rise: 3.5, sink: 0.5, current: 1.4),
            contact: (breathable: false, damage: 0, resets_fall: true))])",
    ),
];

/// The structures `files` of a pack of [`BLOCKS`], or every error, one a line.
fn load(files: &[(&str, &str)]) -> Result<PackStructures, String> {
    let engine = PackSource {
        dir: crate::test_support::ENGINE_DIR,
        manifest: crate::test_support::ENGINE_MANIFEST,
        block_files: &crate::test_support::ENGINE_BLOCK_FILES,
        tag_files: &[],
        item_files: &[],
        item_change_files: &[],
        projectile_files: &[],
        body_files: &[],
        body_change_files: &[],
        screen_files: &[],
        sky_files: &[],
        gauge_files: &[],
        gauge_change_files: &[],
        mode_files: &[],
        mode_change_files: &[],
        hand_files: &[],
    };
    let pack = PackSource {
        dir: "content/m",
        manifest: MANIFEST,
        block_files: &BLOCKS,
        tag_files: &[("bricks.ron", "()"), ("nothing.ron", "()")],
        ..engine
    };
    let loaded = load_packs(&[engine, pack]).expect("the packs load");
    let manifest = parse_manifest(MANIFEST).unwrap();
    let source = StructureSource {
        dir: "content/m",
        manifest: &manifest,
        files,
    };
    load_structures(&[source], &loaded).map_err(|error| match error {
        LoadError::Invalid(errors) => {
            let errors: Vec<String> = errors.iter().map(ToString::to_string).collect();
            errors.join("\n")
        }
        other => panic!("{other:?}"),
    })
}

/// The structure of one file, with these other fields.
fn one(keys: &str, layers: &str, others: &str) -> Result<Structure, String> {
    let text = format!(
        r#"(keys: {{ "C": block(of: ["m:core"]), {keys} }}, layers: {layers}, core: "C", {others})"#
    );
    let all = load(&[("one.ron", &text)])?;
    Ok(all
        .get("m:one")
        .expect("it is named after its file")
        .clone())
}

const BRICK: &str = r##""B": block(of: ["#m:bricks"])"##;

/// The cells of `form` and the letter each is of.
fn letters(structure: &Structure, form: usize) -> Vec<([i16; 3], char)> {
    let cells = structure.forms[form].cells.iter();
    cells
        .map(|&(cell, want)| (cell, structure.wants[usize::from(want)].letter))
        .collect()
}

#[test]
fn a_drawing_becomes_cells_around_its_core() {
    let found = one(
        &format!(r#"{BRICK}, ".": empty, " ": any"#),
        r#"[["BC", " B"], [" .", "  "]]"#,
        "",
    )
    .unwrap();
    // North is the first row, east the last letter, up the last layer; the core comes first.
    assert_eq!(
        letters(&found, 0),
        [
            ([0, 0, 0], 'C'),
            ([-1, 0, 0], 'B'),
            ([0, 0, 1], 'B'),
            ([0, 1, 0], '.'),
        ]
    );
    // A quarter turn, seen from above, sends the west to the south and the south to the east.
    assert_eq!(found.forms[1].quarters, 1);
    assert_eq!(
        letters(&found, 1),
        [
            ([0, 0, 0], 'C'),
            ([1, 0, 0], 'B'),
            ([0, 0, 1], 'B'),
            ([0, 1, 0], '.'),
        ]
    );
    assert_eq!(found.forms.len(), 4);
    let bricks = found.wants.iter().find(|want| want.letter == 'B').unwrap();
    let Wanted::Block { names, when } = &bricks.wanted else {
        panic!("{bricks:?}");
    };
    assert_eq!(
        names.iter().map(String::as_str).collect::<Vec<_>>(),
        ["m:brick", "m:old_brick"]
    );
    assert!(when.is_empty());
    assert_eq!(bricks.named, ["#m:bricks"], "as the file says it");
}

#[test]
fn forms_that_are_the_same_are_kept_once() {
    let ring = r#"[["BBB", "BCB", "BBB"]]"#;
    let forms = |keys: &str, layers: &str, others: &str| {
        let found = one(keys, layers, others).unwrap();
        found.forms.len()
    };
    assert_eq!(forms(BRICK, ring, "mirrored: true"), 1);
    assert_eq!(forms(BRICK, r#"[["BCB"]]"#, ""), 2, "a line");
    assert_eq!(forms(BRICK, r#"[["CB"]]"#, "turns: false"), 1);
    assert_eq!(forms(BRICK, r#"[["CB"]]"#, "mirrored: true"), 4);
    let hook = r#"[["CBB", "  B"]]"#;
    let keys = format!(r#"{BRICK}, " ": any"#);
    assert_eq!(forms(&keys, hook, "mirrored: true"), 8);
    assert_eq!(forms(&keys, hook, "turns: false, mirrored: true"), 2);
}

#[test]
fn a_core_that_faces_a_side_gives_the_turn() {
    let text = r#"(
        keys: { "C": block(of: ["m:core"], when: { "facing": "south" }), "B": block(of: ["m:brick"]) },
        layers: [["BBB", "BCB", "BBB"]],
        core: "C",
    )"#;
    let all = load(&[("one.ron", text)]).unwrap();
    let ring = all.get("m:one").unwrap();
    let faces: Vec<&str> = ring
        .forms
        .iter()
        .map(|form| {
            let (_, want) = form.cells[0];
            let Wanted::Block { when, .. } = &ring.wants[usize::from(want)].wanted else {
                panic!("a core is a block");
            };
            when["facing"].iter().next().unwrap().as_str()
        })
        .collect();
    assert_eq!(faces, ["south", "east", "north", "west"]);
}

/// What a state shows of its sides turns as its shape does, and a cell as both.
#[test]
fn sides_turn_as_shapes_do() {
    let turn = |property: &str, value: &str| {
        let values = BTreeMap::from([(property, value)]);
        crate::blocks::turn_of(&values)
    };
    for quarters in 0..4 {
        let about = CellTurn::about_y(quarters);
        for value in ["north", "west", "south", "east", "up", "down"] {
            let turned = turn_value("facing", value, quarters, false);
            let front = turn("facing", value).face(Face::NegZ);
            let after = turn("facing", &turned).face(Face::NegZ);
            assert_eq!(after, about.face(front), "facing {value}, {quarters}");
        }
        for value in ["bottom", "top", "north", "west", "south", "east"] {
            let turned = turn_value("half_cell", value, quarters, false);
            let against = turn("half_cell", value).face(Face::NegY);
            let after = turn("half_cell", &turned).face(Face::NegY);
            assert_eq!(after, about.face(against), "half_cell {value}, {quarters}");
        }
        for value in (0..16).step_by(4) {
            let value = value.to_string();
            let turned = turn_value("rotation", &value, quarters, false);
            let front = turn("rotation", &value).face(Face::NegZ);
            let after = turn("rotation", &turned).face(Face::NegZ);
            assert_eq!(after, about.face(front), "rotation {value}, {quarters}");
        }
        // One step to the north, wherever the front of a turned block looks.
        let step = turn_cell([0, 0, -1], quarters, false);
        let away = match about.face(Face::NegZ) {
            Face::NegZ => [0, 0, -1],
            Face::NegX => [-1, 0, 0],
            Face::PosZ => [0, 0, 1],
            Face::PosX => [1, 0, 0],
            other => panic!("{other:?}"),
        };
        assert_eq!(step, away, "{quarters}");
    }
    assert_eq!(turn_value("axis", "x", 1, false), "z");
    assert_eq!(turn_value("axis", "z", 3, false), "x");
    assert_eq!(turn_value("axis", "y", 1, false), "y");
    assert_eq!(turn_value("axis", "x", 2, true), "x");
    assert_eq!(turn_value("rotation", "3", 1, false), "15");
    // The other way round, the east is the west, and what is clockwise is not.
    assert_eq!(turn_value("facing", "east", 0, true), "west");
    assert_eq!(turn_value("facing", "north", 0, true), "north");
    assert_eq!(turn_value("rotation", "3", 0, true), "13");
    assert_eq!(turn_value("rotation", "0", 0, true), "0");
    assert_eq!(turn_cell([2, 1, 3], 0, true), [-2, 1, 3]);
    assert_eq!(turn_value("open", "true", 1, true), "true");
}

#[test]
fn what_a_letter_asks_is_turned_with_the_drawing() {
    let keys = r#""T": block(of: ["m:trunk"], when: { "axis": ["x", "y"] })"#;
    let found = one(keys, r#"[["CT"]]"#, "").unwrap();
    let axes: Vec<Vec<&str>> = found
        .forms
        .iter()
        .map(|form| {
            let (_, want) = form.cells[1];
            let Wanted::Block { when, .. } = &found.wants[usize::from(want)].wanted else {
                panic!("a trunk is a block");
            };
            when["axis"].iter().map(String::as_str).collect()
        })
        .collect();
    assert_eq!(axes, [["x", "y"], ["y", "z"], ["x", "y"], ["y", "z"]]);
    assert_eq!(found.wants.len(), 3, "the core, and the trunk both ways");
}

#[test]
fn a_file_that_cannot_be_is_refused() {
    let long = "B".repeat(17);
    let unused = format!(r#"{BRICK}, "D": any"#);
    let wide = format!(r#"[["C{long}"]]"#);
    let high = format!(r#"[["C"], {}]"#, r#"["B"], "#.repeat(16));
    for (keys, layers, others, expected) in [
        (BRICK, "[]", "", "0 layers, from 1 to 16"),
        (BRICK, "[[]]", "", "0 rows in a layer"),
        (BRICK, r#"[[""]]"#, "", "0 letters in a row"),
        (BRICK, wide.as_str(), "", "18 letters in a row"),
        (BRICK, high.as_str(), "", "17 layers"),
        (
            BRICK,
            r#"[["CB"], ["B"]]"#,
            "",
            "layer 2, row 1, `B`: 1 letters",
        ),
        (BRICK, r#"[["CB"], ["BB", "BB"]]"#, "", "layer 2 has 2 rows"),
        (
            BRICK,
            r#"[["CX", "BB"]]"#,
            "",
            "has a `X`, which `keys` does not explain",
        ),
        (BRICK, r#"[["BB"]]"#, "", "is 0 times in the drawing"),
        (BRICK, r#"[["CBC"]]"#, "", "is 2 times in the drawing"),
        (
            r#""BB": any, "B": any"#,
            r#"[["CB"]]"#,
            "",
            "`BB` is not one character",
        ),
        (
            unused.as_str(),
            r#"[["CB"]]"#,
            "",
            "nothing in the drawing is `D`",
        ),
        (
            r#""B": any"#,
            r#"[["CB"]]"#,
            "",
            "asks for nothing but its core",
        ),
        (r#""B": block(of: [])"#, r#"[["CB"]]"#, "", "names no block"),
        (
            r#""B": block(of: ["m:gone"])"#,
            r#"[["CB"]]"#,
            "",
            "no loaded pack has the block `m:gone`",
        ),
        (
            r##""B": block(of: ["#m:gone"])"##,
            r#"[["CB"]]"#,
            "",
            "has the tag `m:gone` of blocks",
        ),
        (
            r##""B": block(of: ["#m:nothing"])"##,
            r#"[["CB"]]"#,
            "",
            "the tag `#m:nothing` has no block",
        ),
        (
            r#""B": block(of: ["other:brick"])"#,
            r#"[["CB"]]"#,
            "",
            "does not depend on `other`",
        ),
        (
            r#""B": block(of: ["m:wet"])"#,
            r#"[["CB"]]"#,
            "",
            "`m:wet` is a fluid",
        ),
        (
            r#""B": filled(by: ["m:brick"])"#,
            r#"[["CB"]]"#,
            "",
            "`m:brick` is no fluid",
        ),
        (
            r#""B": block(of: ["m:step"], when: { "facing": "up" })"#,
            r#"[["CB"]]"#,
            "",
            "none of its blocks has a `facing` of `up`",
        ),
        (
            r#""B": block(of: ["m:brick"], when: { "lit": true })"#,
            r#"[["CB"]]"#,
            "",
            "none of its blocks has a `lit` of `true`",
        ),
        (BRICK, r#"[["CB"]]"#, "colour: 1", "colour"),
    ] {
        let error = one(keys, layers, others).unwrap_err();
        assert!(error.contains(expected), "{expected:?} not in {error}");
        assert!(
            error.contains("content/m/world/structures/one.ron"),
            "{error}"
        );
        // The block whose structure this is is not at fault.
        assert!(!error.contains("block `m:core`"), "{error}");
    }
}

#[test]
fn a_core_is_the_block_that_names_the_structure() {
    let of = |core: &str| {
        let keys = format!(r#""C": {core}, "B": block(of: ["m:brick"])"#);
        format!(r#"(keys: {{ {keys} }}, layers: [["CB"]], core: "C")"#)
    };
    let core = of(r#"block(of: ["m:core"])"#);
    load(&[("one.ron", &core)]).unwrap();
    // One no block is the core of is another pack's to use.
    load(&[("one.ron", &core), ("two.ron", &core)]).unwrap();
    for (files, expected) in [
        (vec![], "no loaded pack has the structure `m:one`"),
        (
            vec![("one.ron", of(r#"block(of: ["m:step"])"#))],
            "its core, `C`, is not one of these",
        ),
        (
            vec![(
                "one.ron",
                of(r#"block(of: ["m:core"], when: { "formed": true })"#),
            )],
            "which says whether the structure is there",
        ),
        (
            vec![("one.ron", of("any"))],
            "it has to be a `block(of: ..)`",
        ),
        (vec![("One.ron", core.clone())], "One.ron"),
    ] {
        let files: Vec<(&str, &str)> = files.iter().map(|(name, text)| (*name, &**text)).collect();
        let error = load(&files).unwrap_err();
        assert!(error.contains(expected), "{expected:?} not in {error}");
    }
    let long = format!("{core}{}", " ".repeat(MAX_STRUCTURE_FILE_BYTES));
    let error = load(&[("one.ron", &long)]).unwrap_err();
    assert!(error.contains("bytes, at most"), "{error}");
}

#[test]
fn the_largest_structure_is_read() {
    let row = "B".repeat(MAX_STRUCTURE_SIDE);
    let first = format!("C{}", "B".repeat(MAX_STRUCTURE_SIDE - 1));
    let layer = vec![row.as_str(); MAX_STRUCTURE_SIDE];
    let mut layers = vec![layer; MAX_STRUCTURE_SIDE];
    layers[0][0] = &first;
    let found = one(BRICK, &format!("{layers:?}"), "mirrored: true").unwrap();
    assert_eq!(found.forms.len(), 4, "a cube with its core in a corner");
    for form in &found.forms {
        assert_eq!(form.cells.len(), 4_096);
        assert_eq!(form.cells[0].0, [0; 3]);
    }
}

#[test]
fn the_shipped_structures_load() {
    let manifest = parse_manifest(GAME_MANIFEST).unwrap();
    let source = StructureSource {
        dir: GAME_DIR,
        manifest: &manifest,
        files: &GAME_STRUCTURE_FILES,
    };
    let structures = load_structures(&[source], &shipped()).unwrap();
    assert!(structures.iter().len() > 0);
}
