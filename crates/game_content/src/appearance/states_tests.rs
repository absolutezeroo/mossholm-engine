//! `states` in the appearance files (step K20, ADR 0022 amendment of 2026-12-23): each state drawn
//! with the look of its entry, completed by the block's; the shipped door's four looks.

use game_voxel::ShapeVariant;

use super::*;
use crate::test_support::{ENGINE_DIR, ENGINE_MANIFEST, game_looks, shipped_registry};

const TEXTURES: &[&str] = &[
    "lamp.png",
    "lamp_glow.png",
    "moss.png",
    "plank.png",
    "rock.png",
    "tiles.png",
];
const META: &[(&str, &str)] = &[("tiles.mossmeta", "(tiles: random(weights: [1, 1]))")];

/// Air and `mossholm:a`, which faces a side, is open or not, and has two parts.
fn registry() -> BlockRegistry {
    let files = [
        (
            "a.ron",
            "(color: (1, 2, 3), properties: { \"open\": bool }, components: [\
             orientable(family: horizontal), multi_cell(cells: [(0, 1, 0)])])",
        ),
        ("air.ron", "(solid: false, color: (0, 0, 0))"),
        (
            "spike.ron",
            r#"(color: (1, 2, 3), opaque: false, components: [
                half,
                connects(group: "mossholm:spikes"),
                tapered(base: [(2, 0, 2, 14, 16, 14)], middle: [(4, 0, 4, 12, 16, 12)],
                    tip: [(6, 0, 6, 10, 16, 10)]),
            ])"#,
        ),
    ];
    crate::load_engine_pack(ENGINE_DIR, ENGINE_MANIFEST, &files).unwrap()
}

fn looks<'a>(files: &'a [(&'a str, &'a str)]) -> PackLooks<'a, &'a str> {
    PackLooks {
        dir: ENGINE_DIR,
        id: ENGINE_PACK_ID,
        appearance_files: files,
        texture_files: TEXTURES,
        texture_meta_files: META,
    }
}

const SPIKE: (&str, &str) = ("spike.ron", r#"(textures: all("rock"))"#);

fn load(look: &str) -> Result<ResolvedAppearances, Vec<String>> {
    let files = [("a.ron", look), SPIKE];
    load_appearances(&[looks(&files)], &registry()).map_err(|error| match error {
        LoadError::Invalid(errors) => errors.iter().map(ToString::to_string).collect(),
        other => panic!("expected content errors, got {other:?}"),
    })
}

/// The look of `mossholm:a` in the state `facing`, `open`, `part`.
fn look_of(resolved: &ResolvedAppearances, state: &str) -> BlockAppearance {
    let id = registry().id_of(&format!("mossholm:a[{state}]")).unwrap();
    resolved.blocks.get(id)
}

/// The texture on `face`, without its pack.
fn texture(resolved: &ResolvedAppearances, look: &BlockAppearance, face: Face) -> String {
    let layer = usize::from(look.face(face).layer);
    let name = resolved.textures[layer - 1].as_str();
    name.split_once(':').unwrap().1.to_owned()
}

/// The first entry whose condition a state meets gives its look, a list of values meaning any of
/// them; a state none names keeps the block's.
#[test]
fn a_state_takes_the_first_look_that_names_it() {
    let resolved = load(
        r#"(textures: all("rock"), states: [
            (when: {"part": 1, "open": true}, textures: all("moss")),
            (when: {"part": [1]}, textures: all("plank")),
            (when: {"open": true, "part": [0, 1]}, textures: top_bottom_side(top: "plank", bottom: "rock", side: "rock")),
        ])"#,
    )
    .unwrap();
    for (state, side, top) in [
        ("open=false,part=0", "rock", "rock"),
        ("open=false,part=1", "plank", "plank"),
        ("open=true,part=0", "rock", "plank"),
        ("open=true,part=1", "moss", "moss"),
    ] {
        for facing in ["north", "east", "south", "west"] {
            let look = look_of(&resolved, &format!("facing={facing},{state}"));
            assert_eq!(texture(&resolved, &look, Face::PosX), side, "{state}");
            assert_eq!(texture(&resolved, &look, Face::PosY), top, "{state}");
        }
    }
    // The client's tolerant way draws the same.
    let files = [
        (
            "a.ron",
            r#"(textures: all("rock"), states: [(when: {"part": 1}, textures: all("plank"))])"#,
        ),
        SPIKE,
    ];
    let strict = load_appearances(&[looks(&files)], &registry()).unwrap();
    let tolerant = parse_appearances(&[looks(&files)])
        .unwrap()
        .resolve(&registry());
    assert_eq!(strict.blocks, tolerant.blocks);
}

/// What an entry leaves out stays the block's, what it names in `without` goes.
#[test]
fn an_entry_writes_only_what_differs() {
    let resolved = load(
        r##"(
            textures: all("rock"),
            tint: (faces: [up], color: "#102030"),
            overlay: (texture: "moss", faces: [north]),
            random_rotation: [down],
            states: [
                (when: {"part": 1, "open": true}, without: [overlay, tint, random_rotation]),
                (when: {"part": 1}, textures: all("plank")),
                (when: {"open": true}, tint: (faces: [down], color: "#405060"), random_rotation: [up]),
            ],
        )"##,
    )
    .unwrap();
    let look = |state: &str| look_of(&resolved, &format!("facing=north,{state}"));
    let tinted = |look: &BlockAppearance, face| look.face(face).flags.contains(FaceFlags::TINTED);
    let own = look("open=false,part=0");
    assert!(tinted(&own, Face::PosY) && !tinted(&own, Face::NegY));
    assert_eq!(own.tint, [0x10, 0x20, 0x30]);
    assert_eq!(own.face(Face::NegZ).flags, FaceFlags::OVERLAY);

    let bare = look("open=true,part=1");
    assert_eq!(bare.tint, [255; 3]);
    assert_eq!(bare.random_rotation, [false; 6]);
    for face in ALL_FACES {
        assert_eq!(texture(&resolved, &bare, face), "rock");
        assert_eq!(bare.face(face).flags, FaceFlags::default());
    }

    // The block's overlay over the entry's texture: a layer of its own.
    let planks = look("open=false,part=1");
    assert_eq!(texture(&resolved, &planks, Face::PosY), "plank");
    assert_eq!(
        (planks.tint, planks.random_rotation),
        (own.tint, own.random_rotation)
    );
    let pair = |base: &str| OverlaidLayer {
        base: format!("mossholm:{base}"),
        overlay: "mossholm:moss".to_owned(),
    };
    assert_eq!(resolved.overlaid, [pair("plank"), pair("rock")]);
    let first = u16::try_from(resolved.textures.len() + 1).unwrap();
    assert_eq!(planks.face(Face::NegZ).layer, first);
    assert_eq!(own.face(Face::NegZ).layer, first + 1);

    let turned = look("open=true,part=0");
    assert!(tinted(&turned, Face::NegY) && !tinted(&turned, Face::PosY));
    assert_eq!(turned.tint, [0x40, 0x50, 0x60]);
    assert!(turned.random_rotation[Face::PosY as usize]);
    assert!(!turned.random_rotation[Face::NegY as usize]);
    assert_eq!(turned.face(Face::NegZ), own.face(Face::NegZ));
}

/// A state's textures turn with the block, as its own do.
#[test]
fn a_states_textures_turn_with_the_block() {
    let resolved = load(
        r#"(textures: all("rock"), states: [(when: {"part": 1}, textures: faces(
            front: "plank", back: "rock", left: "rock", right: "moss", up: "rock", down: "rock"))])"#,
    )
    .unwrap();
    for (facing, front, right) in [
        ("north", Face::NegZ, Face::PosX),
        ("east", Face::PosX, Face::PosZ),
        ("south", Face::PosZ, Face::NegX),
        ("west", Face::NegX, Face::NegZ),
    ] {
        let look = look_of(&resolved, &format!("facing={facing},open=false,part=1"));
        assert_eq!(texture(&resolved, &look, front), "plank", "{facing}");
        assert_eq!(texture(&resolved, &look, right), "moss", "{facing}");
    }
}

/// A texture only a state draws is a layer like another: with its glow, its tiles and who they
/// join, and its number when a state plays it its own way.
#[test]
fn a_texture_only_a_state_draws_keeps_all_it_has() {
    let resolved = load(
        r#"(textures: all("rock"),
            states: [(when: {"part": 1}, textures: all("lamp"))],
            glow: (states: [(when: {"open": false}, on: false)]))"#,
    )
    .unwrap();
    assert_eq!(resolved.textures, ["mossholm:lamp", "mossholm:rock"]);
    assert_eq!(resolved.replays.len(), 1);
    let top = |state: &str| {
        look_of(&resolved, &format!("facing=north,{state}"))
            .face(Face::PosY)
            .layer
    };
    assert_eq!(top("open=true,part=1"), 1);
    assert_eq!(top("open=false,part=1"), 3, "without its glow");
    assert_eq!(top("open=false,part=0"), 2, "no glow to turn off");

    let resolved =
        load(r#"(textures: all("rock"), states: [(when: {"part": 1}, textures: all("tiles"))])"#)
            .unwrap();
    assert_eq!(resolved.tiled.len(), 1);
}

/// The parts of a tapered stack may differ by state too.
#[test]
fn a_state_may_have_parts_of_its_own() {
    let spike = r#"(textures: all("rock"),
        parts: (base: all("rock"), middle: all("rock"), tip: all("rock")),
        states: [(when: {"half": "top"},
            parts: (base: all("moss"), middle: all("plank"), tip: all("rock")))])"#;
    let files = [
        ("a.ron", r#"(textures: all("rock"))"#),
        ("spike.ron", spike),
    ];
    let registry = registry();
    let resolved = load_appearances(&[looks(&files)], &registry).unwrap();
    let side = |half: &str, mask| {
        let id = registry
            .id_of(&format!("mossholm:spike[half={half}]"))
            .unwrap();
        let variant = Some(ShapeVariant::Connected(mask));
        texture(
            &resolved,
            &resolved.blocks.get_variant(id, variant),
            Face::PosX,
        )
    };
    // Hanging, with more of it below: its base.
    assert_eq!([side("top", 1), side("top", 3)], ["moss", "plank"]);
    assert_eq!([side("bottom", 2), side("bottom", 3)], ["rock", "rock"]);
}

/// Each mistake once, naming its entry, with the line when what is wrong stands once in the file.
#[test]
fn bad_looks_of_states_are_reported_once() {
    let block = r#"textures: all("rock")"#;
    let state = |entry: &str| format!("(\n{block},\nstates: [\n({entry})])");
    let file = "content/mossholm/assets/blocks/a.ron";
    for (look, at, expected) in [
        (
            state(r#"when: {}, textures: all("moss")"#),
            ":3: states[0].when",
            "a condition in each entry",
        ),
        (
            state(r#"when: {"part": 1}"#),
            ":3: states[0].when",
            "drawn otherwise",
        ),
        (
            state(r#"when: {"part": 2}, textures: all("moss")"#),
            ":4: states[0].when",
            "a property of the block and values it has",
        ),
        (
            state(r#"when: {"lit": true}, textures: all("moss")"#),
            ":4: states[0].when",
            "a property of the block and values it has",
        ),
        (
            state(
                r#"when: {"part": 1}, textures: top_bottom_side(top: "moss", bottom: "clay", side: "moss")"#,
            ),
            ":4: states[0].textures.bottom",
            "clay",
        ),
        (
            state(r#"when: {"part": 1}, without: [tint]"#),
            ":4: states[0].without",
            "what the block has",
        ),
        (
            state(r##"when: {"part": 1}, tint: (faces: [], color: "#102030")"##),
            ":4: states[0].tint.faces",
            "must not be empty",
        ),
        (
            state(r##"when: {"part": 1}, tint: (faces: [up], color: "#10203")"##),
            ":4: states[0].tint.color",
            "#10203",
        ),
        (
            state(r#"when: {"part": 1}, random_rotation: []"#),
            ":4: states[0].random_rotation",
            "must not be empty",
        ),
        (
            state(
                r#"when: {"part": 1}, parts: (base: all("moss"), middle: all("moss"), tip: all("moss"))"#,
            ),
            ":4: parts",
            "only on a `tapered` block",
        ),
        // Wrong only once completed by the block's own look.
        (
            format!(
                "(\n{block},\noverlay: (texture: \"moss\", faces: [north]),\nstates: [\n\
                 (when: {{\"part\": 1}}, textures: all(\"lamp\"))])"
            ),
            ":3: states[0].overlay",
            "no texture with a glow",
        ),
        (
            format!(
                "(\n{block},\noverlay: (texture: \"moss\", faces: [north]),\nstates: [\n\
                 (when: {{\"part\": 1}}, tint: (faces: [north], color: \"#102030\"))])"
            ),
            ":3: states[0].overlay.faces",
            "not also in tint.faces",
        ),
        (
            format!(
                "(\n{block},\nrandom_rotation: [up],\nstates: [\n\
                 (when: {{\"part\": 1}}, textures: all(\"tiles\"))])"
            ),
            ":3: states[0].random_rotation",
            "no face whose texture has tiles",
        ),
        // The block's own mistake, in every state: told for the block alone.
        (
            format!(
                "(\n{block},\noverlay: (texture: \"lamp\", faces: [north]),\nstates: [\n\
                 (when: {{\"part\": 1}}, textures: all(\"plank\"))])"
            ),
            ":3: overlay",
            "no texture with a glow",
        ),
    ] {
        let errors = load(&look).unwrap_err();
        assert_eq!(errors.len(), 1, "{look}\n{errors:#?}");
        assert!(
            errors[0].starts_with(&format!("{file}{at}: ")) && errors[0].contains(expected),
            "{look}\n{errors:#?}"
        );
    }
    // The same field in the block and in the entry: the entry named, no line of the other's.
    let twice = "(\ntextures: all(\"rock\"),\ntint: (faces: [up], color: \"#102030\"),\nstates: \
                 [(when: {\"part\": 1}, tint: (faces: [], color: \"#102030\"))])";
    let errors = load(twice).unwrap_err();
    assert_eq!(
        errors,
        [format!("{file}: states[0].tint.faces: must not be empty")]
    );
}

/// The shipped door (ADR 0056): the leaf's two faces show the door, its hinges on the same side
/// of the leaf seen from both, in each cell, open and closed.
#[test]
fn the_shipped_door_shows_its_leaf_whichever_way_it_stands() {
    let registry = shipped_registry();
    let resolved = load_appearances(&[game_looks()], &registry).unwrap();
    // Facing north, the block's frame is the world's: its front -Z, its left -X.
    for (open, faces) in [
        ("false", [Face::NegZ, Face::PosZ]),
        ("true", [Face::NegX, Face::PosX]),
    ] {
        for (part, half) in [(0, "bottom"), (1, "top")] {
            let name = format!(
                "mossholm_survival:oak_door[facing=north,open={open},part={part},powered=false]"
            );
            let id = registry.id_of(&name).unwrap();
            let look = resolved.blocks.get(id);
            let seen = faces.map(|face| texture(&resolved, &look, face));
            let expected = ["", "_back"].map(|side| format!("oak_door_{half}{side}"));
            assert_eq!(seen, expected, "{name}");
            // The leaf stands between these two faces, thin.
            let shape = registry.selection(id);
            let [leaf] = shape.boxes() else {
                panic!("one leaf: {shape:?}");
            };
            let (axis, _) = game_voxel::face_axis(faces[0]);
            assert_eq!(leaf.max[axis] - leaf.min[axis], 3, "{name}");
        }
    }
}

/// The shipped blocks that push (ADR 0057), and what they hold out: the wooden end of each side's
/// image is where the front is, and a body that is out shows its hole.
#[test]
fn the_shipped_pistons_sides_follow_their_front() {
    let registry = shipped_registry();
    let resolved = load_appearances(&[game_looks()], &registry).unwrap();
    // Facing north, the block's frame is the world's: its front -Z.
    let front = Face::NegZ;
    for (name, side, before) in [
        (
            "piston[extended=0,facing=north,on=true,powered=false]",
            "side",
            "top",
        ),
        (
            "piston[extended=1,facing=north,on=true,powered=false]",
            "side",
            "inner",
        ),
        ("piston_head[facing=north]", "arm", "top"),
        (
            "sticky_piston[extended=0,facing=north,on=false,powered=false]",
            "side",
            "top_sticky",
        ),
        ("sticky_piston_head[facing=north]", "arm", "top_sticky"),
    ] {
        let id = registry
            .id_of(&format!("mossholm_survival:{name}"))
            .unwrap();
        let look = resolved.blocks.get(id);
        assert_eq!(
            texture(&resolved, &look, front),
            format!("piston_{before}"),
            "{name}"
        );
        for face in [Face::PosY, Face::NegY, Face::NegX, Face::PosX] {
            let (right, down) = game_voxel::texture_axes(face);
            let turned = [
                (down.opposite(), ""),
                (down, "_down"),
                (right.opposite(), "_left"),
                (right, "_right"),
            ];
            let (_, suffix) = turned.into_iter().find(|&(to, _)| to == front).unwrap();
            assert_eq!(
                texture(&resolved, &look, face),
                format!("piston_{side}{suffix}"),
                "{name}, {face:?}"
            );
        }
    }
}
