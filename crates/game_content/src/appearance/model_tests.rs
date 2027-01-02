//! The free models of a look (`model`, ADR 0076): what a file may say, and what each state gets.

use std::collections::BTreeMap;

use game_voxel::{
    BlockId, Face,
    appearance::{FaceFlags, MODEL_NORMAL_UNITS, MODEL_UNITS, ModelQuad, Moved, NumberedFace},
    registry::Links,
};

use super::*;
use crate::test_support::{ENGINE_DIR, ENGINE_MANIFEST, game_looks, shipped_registry};

/// Where a corner lies, or shows of its image.
type ModelCornerAt = Vec<i16>;

const TEXTURES: &[&str] = &["plain.png", "blade.png", "tiled.png"];

/// Air, then blocks that turn six ways and open or not: `mossholm:gate`, see-through, and
/// `mossholm:whole`, opaque; `mossholm:wire`, which goes where its signal does; and `mossholm:mover`, which
/// carries to its back.
fn registry() -> BlockRegistry {
    let turned = "properties: { \"open\": bool }, components: [orientable(family: facing)]";
    let gate = format!("(color: (1, 2, 3), opaque: false, {turned})");
    let whole = format!("(color: (1, 2, 3), {turned})");
    let files = [
        ("air.ron", "(solid: false, color: (0, 0, 0))"),
        ("gate.ron", gate.as_str()),
        ("whole.ron", whole.as_str()),
        (
            "wire.ron",
            r#"(color: (1, 2, 3), opaque: false, properties: { "power": int(0, 15) }, components: [
                signal(carries: (shows: "power", climbs: true, points: true))])"#,
        ),
        (
            "mover.ron",
            "(color: (1, 2, 3), opaque: false, components: [orientable(family: horizontal), \
             carries(direction: back)])",
        ),
    ];
    crate::blocks::load_engine_pack(ENGINE_DIR, ENGINE_MANIFEST, &files).unwrap()
}

/// `more`, lines of the file of `block`, the other plain.
fn load(block: &str, more: &str) -> Result<BlockAppearances, Vec<String>> {
    let of = |name: &str| {
        let more = if name == block { more } else { "" };
        format!("(\n    textures: all(\"plain\"),\n    {more}\n)")
    };
    let [gate, whole, wire, mover] = ["gate", "whole", "wire", "mover"].map(of);
    let files = [
        ("gate.ron", gate.as_str()),
        ("whole.ron", whole.as_str()),
        ("wire.ron", wire.as_str()),
        ("mover.ron", mover.as_str()),
    ];
    let looks = PackLooks {
        dir: ENGINE_DIR,
        id: ENGINE_PACK_ID,
        appearance_files: &files,
        texture_files: TEXTURES,
        texture_meta_files: &[("tiled.mossmeta", "(tiles: random(weights: [1, 1]))")],
        tags: &BTreeMap::new(),
    };
    match load_appearances(&[looks], &registry()) {
        Ok(looks) => Ok(looks.blocks),
        Err(LoadError::Invalid(errors)) => Err(errors.iter().map(ToString::to_string).collect()),
        Err(other) => panic!("expected content errors, got {other:?}"),
    }
}

/// The looks where `mossholm:gate` has one element of these fields.
fn element(fields: &str) -> Result<BlockAppearances, Vec<String>> {
    load("gate", &format!("model: elements([({fields})]),"))
}

fn state(facing: &str, open: bool) -> BlockId {
    registry()
        .id_of(&format!("mossholm:gate[facing={facing},open={open}]"))
        .unwrap()
}

fn faces(looks: &BlockAppearances, id: BlockId) -> Vec<NumberedFace> {
    let faces = looks.models().faces(id, Moved::default(), 0, Links::CROSS);
    faces.copied().collect()
}

/// The quads of `id`, whole.
fn quads(looks: &BlockAppearances, id: BlockId) -> Vec<ModelQuad> {
    faces(looks, id)
        .iter()
        .map(|face| looks.models().quads()[usize::from(face.quad)])
        .collect()
}

fn places(quad: &ModelQuad) -> [[i16; 3]; 4] {
    quad.corners.map(|corner| corner.at)
}

fn uvs(quad: &ModelQuad) -> [[i16; 2]; 4] {
    quad.corners.map(|corner| corner.uv)
}

const UP: [i16; 3] = [0, MODEL_NORMAL_UNITS, 0];

/// Two sheets that cross in the middle of the cell, 20 sixteenths long, each its image whole.
#[test]
fn a_cross_is_upright_sheets_through_the_middle() {
    let looks = load("gate", "body: false, until: 8, model: cross(),").unwrap();
    let id = state("north", false);
    let drawn = quads(&looks, id);
    assert_eq!(drawn.len(), 2);
    assert!(looks.models().is_alone(id));
    assert_eq!(looks.models().until(id), Some(8));
    for (quad, face) in drawn.iter().zip(faces(&looks, id)) {
        assert!(face.both_sides);
        assert_eq!(quad.normal, UP, "lit as the ground");
        assert_eq!(uvs(quad), [[0, 256], [256, 256], [256, 0], [0, 0]]);
        let [a, b, c, d] = places(quad);
        assert_eq!([a[1], b[1], c[1], d[1]], [0, 0, 256, 256]);
        // The middle of its foot is the middle of the cell's bottom.
        assert_eq!([a[0] + b[0], a[2] + b[2]], [256, 256]);
        let long = f64::from(b[0] - a[0]).hypot(f64::from(b[2] - a[2]));
        assert!((long - 320.0).abs() < 1.0, "{long}");
        assert_eq!((b[0] - a[0]).abs(), (b[2] - a[2]).abs(), "to the corners");
    }
    let along = |quad: &ModelQuad| quad.across().map(i64::signum);
    let [[x, 0, z], [u, 0, w]] = [along(&drawn[0]), along(&drawn[1])] else {
        panic!("upright: {drawn:?}");
    };
    assert_eq!(x * u + z * w, 0, "across each other");
    // Its values written.
    let looks = load(
        "gate",
        "model: cross(planes: 3, width: 8, height: 4.5), body: false,",
    )
    .unwrap();
    let drawn = quads(&looks, id);
    assert_eq!(drawn.len(), 3);
    assert!(drawn.iter().all(|quad| places(quad)[3][1] == 72));
    assert_eq!(looks.models().until(id), None);
}

/// A box of six faces, each with what lies over it of an image that fills the cell, looking out;
/// those against a side of the cell are hidden with it.
#[test]
fn a_box_is_painted_as_a_block_is() {
    let looks = element("from: (2, 0, 4), to: (16, 6, 12)").unwrap();
    let id = state("north", false);
    let drawn = quads(&looks, id);
    assert_eq!(drawn.len(), 6);
    assert!(!looks.models().is_alone(id), "beside its shape");
    let of = |face: Face| {
        let out = face.offset().map(|along| along as i16 * MODEL_NORMAL_UNITS);
        *drawn.iter().find(|quad| quad.normal == out).unwrap()
    };
    for face in Face::ALL {
        let out = of(face).across().map(|along| along.signum() as i32);
        assert_eq!(out, face.offset(), "wound to be seen from outside");
    }
    let front = of(Face::NegZ);
    // Seen from the north, x goes to the left.
    assert_eq!(
        places(&front),
        [[256, 0, 64], [32, 0, 64], [32, 96, 64], [256, 96, 64]]
    );
    assert_eq!(uvs(&front), [[0, 256], [224, 256], [224, 160], [0, 160]]);
    let sides = [Face::NegY, Face::PosX].map(|face| of(face).against());
    assert_eq!(sides, [Some(Face::NegY), Some(Face::PosX)]);
    assert_eq!(of(Face::NegX).against(), None);
}

/// Turned about z, then x, then y, as a moving part is, about the point it says.
#[test]
fn an_element_turns_about_its_point() {
    let at = |fields: &str| {
        let looks = element(&format!(
            "from: (0, 0, 8), to: (16, 16, 8), {fields}, faces: {{ front: () }}"
        ))
        .unwrap();
        places(&quads(&looks, state("north", false))[0])
    };
    // Lying down to the south, about its foot.
    assert_eq!(
        at("turn: (90, 0, 0), about: (8, 0, 8)"),
        [[256, 0, 128], [0, 0, 128], [0, 0, 384], [256, 0, 384]]
    );
    // A quarter turn, counter-clockwise seen from above.
    assert_eq!(
        at("turn: (0, 90, 0)"),
        [[128, 0, 0], [128, 0, 256], [128, 256, 256], [128, 256, 0]]
    );
    // First to the south, then a quarter turn: to the east.
    assert_eq!(
        at("turn: (90, 90, 0), about: (8, 0, 8)"),
        [[128, 0, 0], [128, 0, 256], [384, 0, 256], [384, 0, 0]]
    );
}

#[test]
fn a_face_shows_the_part_of_the_image_it_writes() {
    let looks = element(
        "from: (0, 0, 8), to: (16, 16, 8), texture: \"plain\", both_sides: true, shaded: false,
         faces: { front: (texture: \"blade\", uv: (12, 0, 4, 8)) }",
    )
    .unwrap();
    let id = state("north", false);
    let [quad] = quads(&looks, id)[..] else {
        panic!("one face");
    };
    // Mirrored: its right is before its left.
    assert_eq!(uvs(&quad), [[192, 128], [64, 128], [64, 0], [192, 0]]);
    let [face] = faces(&looks, id)[..] else {
        panic!("one face");
    };
    assert!(face.both_sides);
    assert_ne!(face.texture.layer, looks.get(id).faces[0].layer);
}

/// The block's `tint` colours the faces with the block's own texture, the others when they ask.
#[test]
fn a_face_is_tinted_with_its_block_or_as_it_says() {
    let tinted = |faces: &str| {
        let looks = load(
            "gate",
            &format!(
                "tint: (faces: [up, down, north, south, east, west], color: \"#80a755\"),
                 model: elements([(from: (0, 0, 0), to: (16, 16, 16), faces: {{ {faces} }})]),"
            ),
        )
        .unwrap();
        let faces = self::faces(&looks, state("north", false));
        faces[0].texture.flags.contains(FaceFlags::TINTED)
    };
    assert!(tinted("up: ()"));
    assert!(!tinted("up: (tinted: false)"));
    assert!(!tinted("up: (texture: \"blade\")"));
    assert!(tinted("up: (texture: \"blade\", tinted: true)"));
}

/// A model turns with its block, mirrored where the block is hung upside down, and a face still
/// looks out; an element is there in the states it says.
#[test]
fn a_model_turns_with_its_state() {
    let looks = element(
        "from: (2, 0, 4), to: (16, 6, 12), when: { \"open\": true },
         faces: { front: (texture: \"blade\"), up: () }",
    )
    .unwrap();
    assert!(faces(&looks, state("north", false)).is_empty());
    for (facing, front) in [
        ("north", Face::NegZ),
        ("south", Face::PosZ),
        ("east", Face::PosX),
        ("west", Face::NegX),
        ("up", Face::PosY),
        ("down", Face::NegY),
    ] {
        let id = state(facing, true);
        let drawn = quads(&looks, id);
        let blade = faces(&looks, id)
            .iter()
            .position(|face| face.texture.layer != looks.get(id).faces[0].layer)
            .unwrap();
        let out = front.offset().map(|along| along as i16);
        assert_eq!(
            drawn[blade].normal.map(i16::signum),
            out,
            "{facing}: its front"
        );
        for quad in &drawn {
            let across = quad.across().map(|along| along.signum() as i16);
            assert_eq!(across, quad.normal.map(i16::signum), "{facing}");
        }
    }
}

/// A block that hides its neighbours' faces keeps its shape, whatever its file says.
#[test]
fn an_opaque_block_keeps_its_shape() {
    let errors = load("whole", "body: false, model: cross(),").unwrap_err();
    assert_eq!(errors.len(), 1, "{errors:?}");
    assert!(errors[0].contains("opaque: false"), "{errors:?}");
    let looks = load("whole", "model: cross(),").unwrap();
    let id = registry()
        .id_of("mossholm:whole[facing=north,open=false]")
        .unwrap();
    assert!(looks.models().has(id) && !looks.models().is_alone(id));
}

#[test]
fn a_model_that_cannot_be_drawn_is_refused() {
    let whole = "from: (0, 0, 0), to: (16, 16, 16)";
    let sheet = "from: (0, 0, 8), to: (16, 16, 8)";
    let many = format!("model: elements([{}]),", format!("({whole}),").repeat(33));
    let of = |fields: String| format!("model: elements([({fields})]),");
    let cases: Vec<(String, &str, &str)> = vec![
        ("until: 8,".to_owned(), "until", "beside a `model`"),
        ("until: 0, model: cross(),".to_owned(), "until", "1 to 64"),
        ("until: 65, model: cross(),".to_owned(), "until", "1 to 64"),
        ("model: cross(planes: 0),".to_owned(), "model", "1 to 4"),
        ("model: cross(planes: 5),".to_owned(), "model", "1 to 4"),
        ("model: cross(width: NaN),".to_owned(), "model", "1 to 4"),
        ("model: cross(height: 25),".to_owned(), "model", "1 to 4"),
        ("model: elements([]),".to_owned(), "model", "1 to 32"),
        (many, "model", "1 to 32"),
        (
            of("from: (0, 0, 9), to: (16, 16, 8)".to_owned()),
            "model[0]",
            "`from` before `to`",
        ),
        (
            of("from: (0, 8, 8), to: (16, 8, 8)".to_owned()),
            "model[0]",
            "a line",
        ),
        (
            of("from: (0, 0, 8), to: (16, 25, 8)".to_owned()),
            "model[0]",
            "half a block",
        ),
        (
            of("from: (0, 0, inf), to: (16, 16, inf)".to_owned()),
            "model[0]",
            "from -48 to 64",
        ),
        // In its cell, and out of it once turned.
        (
            of("from: (-4, 0, 8), to: (20, 24, 8), turn: (0, 0, 45)".to_owned()),
            "model[0]",
            "once turned",
        ),
        (
            of(format!("{sheet}, turn: (0, 361, 0)")),
            "model[0]",
            "360 degrees",
        ),
        (
            of(format!("{sheet}, faces: {{}}")),
            "model[0].faces",
            "at least one",
        ),
        (
            of(format!("{sheet}, faces: {{ up: () }}")),
            "model[0].faces",
            "across it",
        ),
        (
            of(format!(
                "{sheet}, both_sides: true, faces: {{ front: (), back: () }}"
            )),
            "model[0].both_sides",
            "hide each other",
        ),
        (
            of(format!("{sheet}, faces: {{ front: (uv: (0, 0, 17, 16)) }}")),
            "model[0].uv",
            "0 to 16",
        ),
        (
            of(format!("{sheet}, faces: {{ front: (uv: (4, 0, 4, 16)) }}")),
            "model[0].uv",
            "no side",
        ),
        (
            of(format!("{sheet}, faces: {{ front: (tinted: true) }}")),
            "model[0].tinted",
            "`tint`",
        ),
        (
            of(format!("{sheet}, when: {{ \"open\": [] }}")),
            "model[0].when",
            "a value",
        ),
        (
            of(format!("{sheet}, texture: \"tiled\"")),
            "model",
            "no texture with tiles",
        ),
    ];
    for (more, field, expected) in cases {
        let errors = load("gate", &more).unwrap_err();
        assert_eq!(errors.len(), 1, "{more}: {errors:?}");
        assert!(
            errors[0].contains(field) && errors[0].contains(expected),
            "{more}: {errors:?}"
        );
    }
    // A name that is no texture, no property, no value.
    for more in [
        format!("{sheet}, texture: \"none\""),
        format!("{sheet}, faces: {{ front: (texture: \"none\") }}"),
        format!("{sheet}, when: {{ \"closed\": true }}"),
        format!("{sheet}, when: {{ \"open\": \"wide\" }}"),
    ] {
        assert!(element(&more).is_err(), "{more}");
    }
}

/// The corners are where the check found them, with the few units the rounding takes.
/// A part is drawn where the wire goes as one of what it says.
#[test]
fn an_element_is_drawn_where_its_wire_goes() {
    use game_voxel::registry::Link::{Level, None, Up};
    let part = "from: (0, 1, 0), to: (16, 1, 16), faces: { up: () }";
    let wire = |linked: &str| {
        load(
            "wire",
            &format!("body: false, model: elements([(linked: [{linked}], {part})]),"),
        )
    };
    let id = registry().id_of("mossholm:wire[power=3]").unwrap();
    // North, east, south, west: front, right, back, left.
    let cases = [
        (
            "{ front: any }",
            vec![[Level, None, None, None], [Up, Up, None, None]],
            [None, Up, Up, Up],
        ),
        (
            "{ right: up }",
            vec![[None, Up, None, None]],
            [Up, Level, Up, Up],
        ),
        (
            "{ back: level, left: none }",
            vec![[Up, Up, Level, None]],
            [Up, Up, Level, Up],
        ),
        (
            "{ back: up }, { left: any }",
            vec![[None, None, Up, None], [None, None, None, Level]],
            [Up, Up, Level, None],
        ),
    ];
    for (linked, drawn, not) in cases {
        let looks = wire(linked).unwrap();
        let count = |links| {
            looks
                .models()
                .faces(id, Moved::default(), 0, Links(links))
                .count()
        };
        assert!(drawn.into_iter().all(|links| count(links) == 1), "{linked}");
        assert_eq!(count(not), 0, "{linked}");
    }
    let errors = wire("{}").unwrap_err();
    assert!(errors[0].contains("each names a side"), "{errors:?}");
    // On the ground it goes neither up nor down.
    let errors = wire("{ up: any }").unwrap_err();
    assert!(
        errors[0].contains("the four sides around the one it `lies` on"),
        "{errors:?}"
    );
    let errors = element(&format!("linked: [{{ front: any }}], {part}")).unwrap_err();
    assert!(errors[0].contains("whose `signal` `points`"), "{errors:?}");
}

/// A part of a block that carries is drawn by the sides others carry into it from, whichever way it faces.
#[test]
fn an_element_is_drawn_by_what_is_carried_into_its_block() {
    use game_voxel::registry::Link::{Level, None};
    let part = "from: (0, 1, 0), to: (16, 1, 16), faces: { up: () }";
    let mover = |linked: &str| {
        let model = format!("model: elements([(linked: [{linked}], {part})]),");
        load("mover", &model)
    };
    let looks = mover("{ left: level, front: none }").unwrap();
    // North, east, south, west: the left of one that faces north is its west.
    for (facing, left, front) in [
        ("north", 3, 0),
        ("east", 0, 1),
        ("south", 1, 2),
        ("west", 2, 3),
    ] {
        let id = registry()
            .id_of(&format!("mossholm:mover[facing={facing}]"))
            .unwrap();
        let count = |sides: &[usize]| {
            let mut links = [None; 4];
            for &side in sides {
                links[side] = Level;
            }
            let models = looks.models();
            models.faces(id, Moved::default(), 0, Links(links)).count()
        };
        assert_eq!(count(&[left]), 1, "{facing}");
        assert_eq!(count(&[]), 0, "{facing}");
        assert_eq!(count(&[left, front]), 0, "{facing}");
        assert_eq!(count(&[(left + 2) % 4]), 0, "{facing}: its right");
    }
    let errors = mover("{ up: level }").unwrap_err();
    assert!(errors[0].contains("or that `carries`"), "{errors:?}");
}

#[test]
fn a_model_stays_near_its_cell() {
    let looks = element("from: (-8, -8, -8), to: (24, 24, 24)").unwrap();
    let half = MODEL_UNITS / 2;
    let near = -half..=MODEL_UNITS + half;
    let drawn = quads(&looks, state("east", false));
    let mut along = drawn.iter().flat_map(places).flatten();
    assert!(along.all(|along| near.contains(&along)));
}

/// The shipped plants are flat sheets alone, as bright from every side and drawn up to a distance.
#[test]
fn the_shipped_plants_are_sheets() {
    let registry = shipped_registry();
    let resolved = load_appearances(&[game_looks()], &registry).unwrap();
    let looks = &resolved.blocks;
    assert!(!looks.models().is_crowded());
    for (name, sheets) in [
        ("kelp", 2),
        ("kelp_plant", 2),
        ("tube_coral", 2),
        ("horn_coral_fan", 4),
        ("seagrass", 4),
        ("tall_seagrass_lower", 4),
        ("cobweb", 2),
    ] {
        let id = registry
            .id_of(&format!("mossholm_survival:{name}"))
            .unwrap();
        assert!(looks.models().is_alone(id), "{name}");
        assert!(!looks.moving().is_alone(id), "{name}");
        assert_eq!(looks.models().until(id), Some(8), "{name}");
        let drawn = faces(looks, id);
        assert_eq!(drawn.len(), sheets, "{name}");
        assert!(drawn.iter().all(|face| face.both_sides), "{name}");
        assert!(quads(looks, id).iter().all(|quad| quad.normal == UP));
    }
}

/// The plants of the land, written from their models: each in one block, seen from both sides, as bright as the
/// ground, and drawn as far as one another, since the models of a chunk go together.
#[test]
fn the_plants_of_the_land_are_models_of_sheets() {
    let registry = shipped_registry();
    let resolved = load_appearances(&[game_looks()], &registry).unwrap();
    let looks = &resolved.blocks;
    for (name, sheets) in [
        ("reeds", 2),
        ("reeds_stem", 2),
        ("short_grass", 3),
        ("fern", 10),
        ("poppy", 16),
        ("orchid", 11),
    ] {
        let id = registry
            .id_of(&format!("mossholm_survival:{name}"))
            .unwrap();
        assert!(looks.models().is_alone(id), "{name}");
        assert_eq!(looks.models().until(id), Some(6), "{name}");
        let drawn = faces(looks, id);
        assert_eq!(drawn.len(), sheets, "{name}");
        assert!(drawn.iter().all(|face| face.both_sides), "{name}");
        assert!(quads(looks, id).iter().all(|quad| quad.normal == UP));
    }
}

/// The moving belt of the game turns where another comes in by its side alone, opens there where it also goes
/// straight on, and is its plain box otherwise.
#[test]
fn the_shipped_belt_turns_where_another_comes_in() {
    use game_voxel::{Cell, registry::ways_along};
    let registry = shipped_registry();
    let resolved = load_appearances(&[game_looks()], &registry).unwrap();
    let models = resolved.blocks.models();
    // One that carries towards this side.
    let belt = |towards: Face| {
        let facing = match towards.opposite() {
            Face::NegZ => "north",
            Face::PosX => "east",
            Face::PosZ => "south",
            _ => "west",
        };
        let id = registry
            .id_of(&format!("mossholm_survival:conveyor_belt[facing={facing}]"))
            .unwrap();
        assert_eq!(registry.motion(id).carry.unwrap().toward, towards);
        id
    };
    for towards in ways_along(Face::NegY) {
        let id = belt(towards);
        assert!(!models.is_alone(id), "straight, it is its box");
        let drawn = |from: &[Face]| -> Vec<(u16, ModelQuad)> {
            let at = |by: [i32; 3]| {
                let side = from.iter().find(|side| side.offset() == by);
                let cell = side.map(|side| Cell::single(belt(side.opposite())));
                Ok::<_, std::convert::Infallible>(cell)
            };
            let Ok(links) = registry.drawn_links(id, at);
            let faces = models.faces(id, Moved::default(), 0, links);
            let seen =
                faces.map(|face| (face.texture.layer, models.quads()[usize::from(face.quad)]));
            seen.collect()
        };
        let behind = towards.opposite();
        let sides = ways_along(Face::NegY).into_iter();
        let sides: Vec<Face> = sides
            .filter(|&way| way != towards && way != behind)
            .collect();
        assert!(drawn(&[]).is_empty());
        assert!(drawn(&[behind]).is_empty());
        // Where a sheet lies on the ground, from a corner of the cell to the other.
        let span = |quad: &ModelQuad| {
            [0, 2].map(|axis| {
                let along = quad.corners.map(|corner| corner.at[axis]);
                (*along.iter().min().unwrap(), *along.iter().max().unwrap())
            })
        };
        // The end of the belt of `side`: as wide as it, over the edge there, a sixteenth of a block, its image
        // running in from that side.
        let assert_end_of = |side: Face, quad: &ModelQuad| {
            let (axis, across) = if side.offset()[0] == 0 {
                (1, 0)
            } else {
                (0, 1)
            };
            let (edge, far) = (MODEL_UNITS / 16, MODEL_UNITS * 15 / 16);
            let out = side.offset()[2 * axis] > 0;
            let over = if out { (far, MODEL_UNITS) } else { (0, edge) };
            let span = span(quad);
            assert_eq!((span[axis], span[across]), (over, (edge, far)), "{side:?}");
            let outside = if out { MODEL_UNITS } else { 0 };
            for corner in quad.corners {
                let starts = corner.at[2 * axis] == outside;
                assert_eq!(corner.uv[1], if starts { 0 } else { edge });
            }
        };
        let mut images = Vec::new();
        for &side in &sides {
            // The corner it turns about, between where it comes from and where it goes, is the image's
            // bottom left one.
            let [(bend, quad)] = drawn(&[side])[..] else {
                panic!("one sheet over its box")
            };
            let about = [0, 2].map(|axis| {
                let out = side.offset()[axis] + towards.offset()[axis];
                if out > 0 { MODEL_UNITS } else { 0 }
            });
            let mut corners = quad.corners.iter();
            let corner = corners.find(|corner| [corner.at[0], corner.at[2]] == about);
            assert_eq!(corner.unwrap().uv, [0, MODEL_UNITS], "{towards:?} {side:?}");
            assert_eq!(span(&quad), [(0, MODEL_UNITS); 2]);
            let [(joined, quad)] = drawn(&[side, behind])[..] else {
                panic!("one sheet over its box")
            };
            assert_end_of(side, &quad);
            images.push((bend, joined));
        }
        assert_eq!(images[0], images[1], "the same images from either side");
        assert_ne!(images[0].0, images[0].1);
        // From both sides, the end of each, whether or not one comes from behind.
        for from in [sides.clone(), vec![sides[0], sides[1], behind]] {
            let ends = drawn(&from);
            assert_eq!(ends.len(), 2);
            for side in &sides {
                let out = |quad: &ModelQuad| {
                    let middle = |(low, high): (i16, i16)| low + high - MODEL_UNITS;
                    let [x, z] = span(quad).map(middle);
                    i32::from(x) * side.offset()[0] + i32::from(z) * side.offset()[2] > 0
                };
                let end = ends.iter().find(|(_, quad)| out(quad));
                assert_end_of(*side, &end.unwrap().1);
            }
        }
    }
}

/// The rollers of `content/examples` lose the rail of a side as a block of any kind carries into them there.
#[test]
fn the_rollers_of_the_examples_open_to_what_comes_in() {
    use game_voxel::Cell;
    let files = [
        ("air.ron", "(solid: false, color: (0, 0, 0))"),
        (
            "mover.ron",
            "(color: (1, 2, 3), components: [orientable(family: horizontal), carries(direction: back)])",
        ),
        (
            "rollers.ron",
            include_str!("../../../../content/examples/blocks/rollers.ron"),
        ),
    ];
    let registry = crate::blocks::load_engine_pack(ENGINE_DIR, ENGINE_MANIFEST, &files).unwrap();
    let looks = PackLooks {
        dir: ENGINE_DIR,
        id: ENGINE_PACK_ID,
        appearance_files: &[
            ("mover.ron", "(textures: all(\"rollers_side\"))"),
            (
                "rollers.ron",
                include_str!("../../../../content/examples/assets/blocks/rollers.ron"),
            ),
        ],
        texture_files: &["rollers_side.png", "rollers_top.png"],
        texture_meta_files: &[],
        tags: &BTreeMap::new(),
    };
    let looks = load_appearances(&[looks], &registry).unwrap().blocks;
    // It faces north: its left is west.
    let id = |name: &str| registry.id_of(&format!("mossholm:{name}")).unwrap();
    let rollers = id("rollers[facing=north]");
    let count = |from: &[(Face, BlockId)]| {
        let at = |by: [i32; 3]| {
            let beside = from.iter().find(|(side, _)| side.offset() == by);
            Ok::<_, std::convert::Infallible>(beside.map(|&(_, block)| Cell::single(block)))
        };
        let Ok(links) = registry.drawn_links(rollers, at);
        let models = looks.models();
        models.faces(rollers, Moved::default(), 0, links).count()
    };
    // Each rail is a box of six faces. What faces west carries to the east.
    let to_east = id("mover[facing=west]");
    assert_eq!(count(&[]), 12);
    assert_eq!(count(&[(Face::NegX, to_east)]), 6);
    assert_eq!(count(&[(Face::PosX, to_east)]), 12, "it goes away");
    let to_west = id("rollers[facing=east]");
    assert_eq!(count(&[(Face::NegX, to_east), (Face::PosX, to_west)]), 0);
}

/// The signal blocks of the game are drawn the way their signal goes: a wire's lines to the sides it goes
/// to, a torch off what holds it, a repeater's arrow and torches to the side it gives by.
#[test]
fn the_shipped_signal_blocks_are_drawn_as_they_work() {
    use game_voxel::registry::Link::{self, Level, None, Up};
    let registry = shipped_registry();
    let resolved = load_appearances(&[game_looks()], &registry).unwrap();
    let models = resolved.blocks.models();
    let corners = |state: &str, links: [Link; 4]| -> Vec<Vec<[ModelCornerAt; 2]>> {
        let id = registry
            .id_of(&format!("mossholm_survival:{state}"))
            .unwrap();
        let faces = models.faces(id, Moved::default(), 0, Links(links));
        let quads = faces.map(|face| models.quads()[usize::from(face.quad)]);
        let corners = quads.map(|quad| quad.corners.map(|corner| (corner.at, corner.uv)));
        corners
            .map(|quad| quad.map(|(at, uv)| [at.to_vec(), uv.to_vec()]).to_vec())
            .collect()
    };
    let half = MODEL_UNITS / 2;
    // On the ground, a wall and a ceiling, away from which it faces.
    for (facing, lies) in [
        ("up", Face::NegY),
        ("down", Face::PosY),
        ("north", Face::PosZ),
        ("south", Face::NegZ),
        ("east", Face::NegX),
        ("west", Face::PosX),
    ] {
        let place = |face: Face| {
            let offset = face.offset();
            let axis = offset.iter().position(|&along| along != 0).unwrap();
            let end = if offset[axis] > 0 { MODEL_UNITS } else { 0 };
            (axis, end)
        };
        let (deep, ground) = place(lies);
        let state = format!("copper_wire[facing={facing},power=7]");
        for (side, way) in game_voxel::registry::ways_along(lies)
            .into_iter()
            .enumerate()
        {
            let (axis, end) = place(way);
            let mut links = [None; 4];
            links[side] = Level;
            let line = corners(&state, links);
            assert_eq!(line.len(), 1, "{facing}: one line to {way:?}");
            for [at, _] in &line[0] {
                let along = at[axis];
                assert!(along == half || along == end, "{facing} {way:?}: {at:?}");
                assert!((at[deep] - ground).abs() < 16, "{facing} {way:?}: {at:?}");
            }
            links[side] = Up;
            let wall = corners(&state, links).pop().unwrap();
            for [at, _] in &wall {
                assert!((at[axis] - end).abs() < 8, "{facing} {way:?}: {at:?}");
            }
            // Up to the wire over it.
            let top = MODEL_UNITS - ground;
            assert!(wall.iter().any(|[at, _]| at[deep] == top));
        }
    }
    // Two lines of a corner, and its dot.
    assert_eq!(
        corners("copper_wire[facing=up,power=0]", [Level, Level, None, None]).len(),
        3
    );
    assert_eq!(
        corners("copper_wire[facing=up,power=0]", [Level, None, Level, None]).len(),
        2
    );

    // The two ends of the stick, by its narrow faces: the top one shows its glow.
    let ends = |mount: &str| {
        let state = format!("signal_torch[facing=north,mount={mount},powered=false]");
        let middle = |quad: &Vec<[ModelCornerAt; 2]>| {
            [0, 1, 2].map(|axis| quad.iter().map(|[at, _]| at[axis]).sum::<i16>() / 4)
        };
        let quads = corners(&state, Links::CROSS.0);
        let small = |quad: &&Vec<[ModelCornerAt; 2]>| {
            let along = |axis: usize| quad.iter().map(move |[_, uv]| uv[axis]);
            along(0).max().unwrap() - along(0).min().unwrap() < MODEL_UNITS / 4
        };
        let mut ends = quads.iter().filter(small);
        let by = |quad: &Vec<[ModelCornerAt; 2]>| quad.iter().map(|[_, uv]| uv[1]).max().unwrap();
        let (a, b) = (ends.next().unwrap(), ends.next().unwrap());
        let (glow, foot) = if by(a) < by(b) { (a, b) } else { (b, a) };
        (middle(foot), middle(glow))
    };
    let (foot, glow) = ends("below");
    assert_eq!((foot, glow), ([half, 0, half], [half, 160, half]));
    let (foot, glow) = ends("above");
    assert_eq!((foot, glow), ([half, MODEL_UNITS, half], [half, 96, half]));
    // On the wall to its south, out and up.
    let (foot, glow) = ends("behind");
    assert!(
        foot[2] > 250 && glow[2] < 215 && glow[1] > foot[1] + 100,
        "{foot:?} {glow:?}"
    );

    // The images' arrows point to their top: to the south, the back of one that faces north.
    for name in ["signal_repeater", "signal_comparator"] {
        let state = match name {
            "signal_repeater" => "[delay=1,facing=north,locked=false,on=false]",
            _ => "[facing=north,power=0,subtracts=false]",
        };
        let quads = corners(&format!("{name}{state}"), Links::CROSS.0);
        let top = quads.iter().find(|quad| {
            let level = quad.iter().all(|[at, _]| at[1] == 32);
            level && quad.iter().any(|[at, _]| at[0] == 0)
        });
        for [at, uv] in top.unwrap() {
            assert_eq!(uv[1] == 0, at[2] == MODEL_UNITS, "{name} {at:?} {uv:?}");
        }
    }
}

/// A block shaped as a ramp and drawn by no model of its own gets its slope: closed, in its cell,
/// turned with its state, its top looking up and back.
#[test]
fn a_ramp_is_drawn_as_a_slope() {
    let files = [
        ("air.ron", "(solid: false, color: (0, 0, 0))"),
        (
            "low.ron",
            "(color: (1, 2, 3), components: [orientable(family: horizontal), shape(collision: \
             ramp(from: 0, to: 16))])",
        ),
        (
            "high.ron",
            "(color: (1, 2, 3), components: [orientable(family: horizontal), shape(collision: \
             ramp(from: 8, to: 16))])",
        ),
    ];
    let mut files = files.to_vec();
    files.sort_unstable();
    let registry = crate::blocks::load_engine_pack(ENGINE_DIR, ENGINE_MANIFEST, &files).unwrap();
    let plain = "(textures: all(\"plain\"))";
    let looks = PackLooks {
        dir: ENGINE_DIR,
        id: ENGINE_PACK_ID,
        appearance_files: &[("high.ron", plain), ("low.ron", plain)],
        texture_files: TEXTURES,
        texture_meta_files: &[],
        tags: &BTreeMap::new(),
    };
    let looks = load_appearances(&[looks], &registry).unwrap().blocks;
    // Without a front where it starts from the ground.
    for (name, count) in [("low", 5), ("high", 6)] {
        for (facing, back) in [
            ("north", [0, 1]),
            ("east", [-1, 0]),
            ("south", [0, -1]),
            ("west", [1, 0]),
        ] {
            let id = registry
                .id_of(&format!("mossholm:{name}[facing={facing}]"))
                .unwrap();
            let quads = quads(&looks, id);
            assert_eq!(quads.len(), count, "{name} {facing}");
            let inside = |at: i16| (0..=MODEL_UNITS).contains(&at);
            assert!(quads.iter().flat_map(places).flatten().all(inside));
            // One looks up without being level: away from the back.
            let tops: Vec<_> = quads
                .iter()
                .filter(|quad| quad.normal[1] > 0 && quad.normal[1] < MODEL_NORMAL_UNITS)
                .collect();
            let [top] = tops[..] else {
                panic!("{} tops of {name} {facing}", tops.len());
            };
            let [x, _, z] = top.normal;
            assert_eq!([x.signum(), z.signum()], [-back[0], -back[1]], "{facing}");
        }
    }
}
