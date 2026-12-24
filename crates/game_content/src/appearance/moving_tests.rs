//! The moving parts of a look (`moving`, ADR 0059): what a file may say, and what each state gets.

use game_voxel::{EaseCurve, MAX_MOVING_BOXES, MovingRender, Pose, Stance};

use super::*;
use crate::test_support::{ENGINE_DIR, ENGINE_MANIFEST, game_looks, shipped_registry};
use game_voxel::{BlockId, Face, FaceFlags};

const TEXTURES: &[&str] = &["plain.png", "blade.png", "tiled.png"];

/// Air, then blocks that turn six ways and open or not: `mossholm:gate`, see-through, and
/// `mossholm:whole`, opaque.
fn registry() -> BlockRegistry {
    let turned = "properties: { \"open\": bool }, components: [orientable(family: facing)]";
    let gate = format!("(color: (1, 2, 3), opaque: false, {turned})");
    let whole = format!("(color: (1, 2, 3), {turned})");
    let files = [
        ("air.ron", "(solid: false, color: (0, 0, 0))"),
        ("gate.ron", gate.as_str()),
        ("whole.ron", whole.as_str()),
    ];
    crate::load_engine_pack(ENGINE_DIR, ENGINE_MANIFEST, &files).unwrap()
}

/// `more`, lines of the file of `block`, the other plain.
fn load(block: &str, more: &str) -> Result<BlockAppearances, Vec<String>> {
    let of = |name: &str| {
        let more = if name == block { more } else { "" };
        format!("(\n    textures: all(\"plain\"),\n    {more}\n)")
    };
    let (gate, whole) = (of("gate"), of("whole"));
    let files = [("gate.ron", gate.as_str()), ("whole.ron", whole.as_str())];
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

/// `part`, the fields of one part of `mossholm:gate` beside its name and a box.
fn part(fields: &str) -> Result<BlockAppearances, Vec<String>> {
    load("gate", &format!("moving: [(name: \"leaf\", {fields})],"))
}

const BOX: &str = "boxes: [(from: (0, 0, 0), to: (16, 16, 3))],";

fn state(facing: &str, open: bool) -> BlockId {
    registry()
        .id_of(&format!("mossholm:gate[facing={facing},open={open}]"))
        .unwrap()
}

fn pose(looks: &BlockAppearances, id: BlockId, of: usize) -> Pose {
    let number = looks.moving().of(id)[of];
    let pose = looks.moving().boxes()[usize::from(number)].pose;
    looks.moving().poses()[usize::from(pose)].clone()
}

/// The boxes of `id`, whole.
fn boxes(looks: &BlockAppearances, id: BlockId) -> Vec<game_voxel::MovingBox> {
    let numbers = looks.moving().of(id).iter();
    numbers
        .map(|&number| looks.moving().boxes()[usize::from(number)])
        .collect()
}

#[test]
fn a_part_is_held_as_its_state_says() {
    let looks = part(&format!(
        "{BOX} pivot: (14.5, 0, 1.5), slide: (0, 1, 0),
         poses: [(when: {{ \"open\": true }}, turn: (0, 90, 0))],
         ease: (ms: 250, curve: ease_out)"
    ))
    .unwrap();
    let closed = pose(&looks, state("north", false), 0);
    assert_eq!(closed.pivot, [232, 0, 24]);
    assert_eq!(
        closed.stance,
        Stance {
            slide: [0, 16, 0],
            ..Stance::STILL
        }
    );
    let open = pose(&looks, state("north", true), 0);
    assert_eq!(open.stance.turn, [0, 90_000, 0]);
    assert_eq!(open.stance.slide, [0, 16, 0], "what it leaves out");
    assert_eq!((open.ease.ms, open.ease.curve), (250, EaseCurve::EaseOut));
    // Only that block moves, and its shape is drawn beside.
    assert_eq!(looks.moving().of(BlockId::AIR), &[] as &[u16]);
    let whole = registry()
        .id_of("mossholm:whole[facing=north,open=false]")
        .unwrap();
    assert!(looks.moving().of(whole).is_empty());
    assert!(!looks.moving().is_alone(state("north", true)));
}

/// The boxes and their faces turn with the state; how they are held is told in the block's frame.
#[test]
fn a_part_turns_with_its_block() {
    let fields = "boxes: [(
            from: (1, 2, -1), to: (15, 4, 0.5),
            painted_from: (0, 0, 0),
            textures: faces(north: \"blade\", south: \"plain\", east: \"plain\", west: \"plain\",
                up: \"plain\", down: \"plain\"),
            faces: [north, up],
        )]";
    let looks = part(fields).unwrap();
    let north = boxes(&looks, state("north", false))[0];
    assert_eq!((north.min, north.max), ([16, 32, -16], [240, 64, 8]));
    assert_eq!(north.painted, [-16, -32, 16]);
    let blade = north.faces[Face::NegZ as usize].layer;
    assert_ne!(blade, north.faces[Face::PosZ as usize].layer);
    assert_eq!(north.shown, 1 << Face::NegZ as u8 | 1 << Face::PosY as u8);
    // A quarter turn to the west: what was at the front is at -X.
    let west = boxes(&looks, state("west", false))[0];
    assert_eq!((west.min, west.max), ([-16, 32, 16], [8, 64, 240]));
    assert_eq!(west.painted, [16, -32, 16]);
    assert_eq!(west.faces[Face::NegX as usize].layer, blade);
    assert_eq!(west.shown, 1 << Face::NegX as u8 | 1 << Face::PosY as u8);
    let (turned, still) = (
        pose(&looks, state("west", false), 0),
        pose(&looks, state("north", false), 0),
    );
    assert_ne!(turned.turn, still.turn);
    assert_eq!((turned.pivot, turned.stance), (still.pivot, still.stance));
    // Drawn as written whichever way its block faces.
    let looks = part(&format!("{fields}, oriented: false")).unwrap();
    assert_eq!(
        looks.moving().of(state("west", false)),
        looks.moving().of(state("north", false))
    );
}

#[test]
fn motions_become_keys() {
    let looks = part(&format!(
        "{BOX} motions: [
            (does: turn(axis: z, ms: 400, degrees: -360), when: {{ \"open\": true }}),
            (does: swing(axis: x, degrees: 15, ms: 1200), ahead_ms: 1500, scattered: true),
            (does: grow(by: (1, 2, 1), ms: 100, curve: linear)),
            (does: keys(ms: 1000, keys: [
                (at: 0, slide: (0, 0, 2)),
                (at: 400, turn: (0, 0, 30), curve: step),
                (at: 500, slide: (0, 1, 0)),
            ])),
        ]"
    ))
    .unwrap();
    let clips = pose(&looks, state("north", true), 0).clips;
    let turned = |turn| Stance {
        turn,
        ..Stance::STILL
    };
    let of = |clip: &game_voxel::PoseClip| -> Vec<(u32, Stance)> {
        clip.keys.iter().map(|key| (key.at, key.stance)).collect()
    };
    assert_eq!(clips.len(), 4);
    assert_eq!(
        of(&clips[0]),
        [(0, Stance::STILL), (400, turned([0, 0, -360_000]))]
    );
    assert_eq!(
        of(&clips[1]),
        [
            (0, turned([-15_000, 0, 0])),
            (600, turned([15_000, 0, 0])),
            (1200, turned([-15_000, 0, 0])),
        ]
    );
    assert!(clips[1].scattered && !clips[0].scattered);
    assert_eq!(clips[1].ahead_ms, 300, "within the motion");
    assert_eq!(clips[1].keys[0].curve, EaseCurve::EaseInOut);
    assert_eq!(clips[2].keys[1].stance.scale, [1000, 2000, 1000]);
    // What a key leaves out is the key's before it.
    let slid = |slide, turn| Stance {
        slide,
        turn,
        ..Stance::STILL
    };
    assert_eq!(
        of(&clips[3]),
        [
            (0, slid([0, 0, 32], [0; 3])),
            (400, slid([0, 0, 32], [0, 0, 30_000])),
            (500, slid([0, 16, 0], [0, 0, 30_000])),
        ]
    );
    assert_eq!(clips[3].keys[1].curve, EaseCurve::Step);
    // The first is only there when open.
    assert_eq!(pose(&looks, state("north", false), 0).clips.len(), 3);
}

/// A carried part names its carrier's pose and is only there with it.
#[test]
fn a_part_goes_with_its_carrier() {
    let looks = load(
        "gate",
        &format!(
            "moving: [
                (name: \"arm\", {BOX} when: {{ \"open\": true }}, oriented: false),
                (name: \"hand\", {BOX} on: \"arm\"),
                (name: \"apart\", {BOX}),
            ],"
        ),
    )
    .unwrap();
    let parts = |id| -> Vec<u8> { boxes(&looks, id).iter().map(|one| one.part).collect() };
    let open = state("west", true);
    assert_eq!(parts(open), [0, 1, 2]);
    assert_eq!(parts(state("west", false)), [2]);
    let [arm, hand, apart] = [0, 1, 2].map(|of| pose(&looks, open, of));
    assert_eq!((arm.carried_by, apart.carried_by), (None, None));
    let carrying = usize::from(hand.carried_by.unwrap());
    assert_eq!(looks.moving().poses()[carrying], arm);
    assert_eq!(hand.turn, arm.turn, "it goes as its carrier");
    assert_ne!(apart.turn, arm.turn);
}

/// What a part is drawn with: its box's textures, its own, or the block's in that state.
#[test]
fn a_part_shows_the_blocks_textures_unless_it_writes_some() {
    let looks = load(
        "gate",
        "states: [(when: { \"open\": true }, textures: all(\"blade\"), translucent: true)],
         moving: [
            (name: \"own\", boxes: [(from: (0, 0, 0), to: (1, 1, 1))]),
            (
                name: \"painted\",
                textures: all(\"plain\"),
                render: cutout,
                boxes: [
                    (from: (0, 0, 0), to: (1, 1, 1)),
                    (
                        from: (0, 0, 0), to: (1, 1, 1),
                        textures: all(\"blade\"),
                        tint: (faces: [up], color: \"#102030\"),
                    ),
                ],
            ),
         ],",
    )
    .unwrap();
    let (closed, open) = (state("north", false), state("north", true));
    let [plain, blade] = [closed, open].map(|id| looks.get(id).faces[0].layer);
    assert_ne!(plain, blade);
    let layers = |id| -> Vec<u16> {
        let boxes = boxes(&looks, id);
        boxes.iter().map(|one| one.faces[0].layer).collect()
    };
    assert_eq!(layers(closed), [plain, plain, blade]);
    assert_eq!(layers(open), [blade, plain, blade]);
    let renders = |id| -> Vec<MovingRender> {
        let boxes = boxes(&looks, id);
        boxes.iter().map(|one| one.render).collect()
    };
    use MovingRender::{Cutout, Opaque, Translucent};
    assert_eq!(renders(closed), [Opaque, Cutout, Cutout]);
    assert_eq!(renders(open), [Translucent, Cutout, Cutout]);
    let tinted = looks.moving().of(closed)[2];
    let number = looks.moving_tint_number(tinted);
    assert_eq!(looks.tints()[usize::from(number)], [0x10, 0x20, 0x30]);
    let top = boxes(&looks, closed)[2].faces[Face::PosY as usize];
    assert!(top.flags.contains(FaceFlags::TINTED));
    assert_eq!(looks.moving_tint_number(looks.moving().of(closed)[0]), 0);
}

/// A texture only a moving part shows is a layer, blended when it is drawn so.
#[test]
fn a_moving_parts_textures_are_layers() {
    let files = [(
        "gate.ron",
        "(
            textures: all(\"plain\"),
            moving: [(name: \"ghost\", boxes: [(from: (0, 0, 0), to: (1, 1, 1))],
                textures: all(\"blade\"), render: translucent)],
        )",
    )];
    let pack = parse_engine_appearances(ENGINE_DIR, &files, TEXTURES).unwrap();
    assert_eq!(pack.textures, ["mossholm:blade", "mossholm:plain"]);
    assert_eq!(pack.blended, BTreeSet::from([1]));
}

#[test]
fn a_body_gives_way_to_its_parts() {
    let looks = load(
        "gate",
        &format!("body: false, moving: [(name: \"leaf\", {BOX})],"),
    )
    .unwrap();
    assert!(looks.moving().is_alone(state("up", true)));
    for (block, more, expected) in [
        (
            "gate",
            "body: false,".to_owned(),
            "body: expected `body: false`",
        ),
        (
            "whole",
            format!("body: false, moving: [(name: \"leaf\", {BOX})],"),
            "opaque: false",
        ),
    ] {
        let errors = load(block, &more).unwrap_err();
        assert_eq!(errors.len(), 1, "{errors:?}");
        assert!(errors[0].contains(expected), "{errors:?}");
        assert!(errors[0].contains(":3: body"), "{errors:?}");
    }
}

/// How far a part ever goes: what the client widens a chunk's bounds by, and a cap.
#[test]
fn a_part_knows_how_far_it_goes() {
    let reach = |fields: &str| boxes(&part(fields).unwrap(), state("north", false))[0].reach;
    let cube = "boxes: [(from: (4, 4, 4), to: (12, 12, 12))],";
    // From the middle to a corner of an eight sixteenths wide cube: 4√3.
    assert_eq!(reach(cube), 7);
    assert_eq!(reach(&format!("{cube} slide: (0, 3, 4)")), 12);
    // In any state, whichever this one is.
    let opened = "poses: [(when: { \"open\": true }, scale: (2, 1, 1), slide: (5, 0, 0))]";
    assert_eq!(reach(&format!("{cube} {opened}")), 19);
    let moved = "motions: [(does: slide(by: (0, 10, 0), ms: 500))]";
    assert_eq!(reach(&format!("{cube} {moved}")), 17);
    // Each curve that overshoots goes past what the others already brought.
    let grown = "motions: [(does: grow(by: (2, 2, 2), ms: 100, curve: overshoot))]";
    assert_eq!(reach(&format!("{cube} {grown}")), 16);
    let eased = "ease: (ms: 100, curve: overshoot)";
    assert_eq!(reach(&format!("{cube} {grown}, {eased}")), 20);
    let far = "slide: (48, 48, 48), motions: [(does: slide(by: (48, 48, 48), ms: 500))]";
    let errors = part(&format!("{cube} {far}")).unwrap_err();
    assert_eq!(errors.len(), 1, "{errors:?}");
    assert!(errors[0].contains("8 blocks"), "{errors:?}");
}

#[test]
fn what_a_part_cannot_be_is_refused_with_its_line() {
    let cases: &[(&str, &str)] = &[
        ("boxes: []", "moving[0].boxes: "),
        (
            "boxes: [(from: (0, 0, 0), to: (16, -1, 3))]",
            "moving[0].boxes[0]: ",
        ),
        (
            "boxes: [(from: (0, 0, 0), to: (16, 0, 0))]",
            "moving[0].boxes[0]: ",
        ),
        (
            "boxes: [(from: (0, 0, 0), to: (65, 1, 1))]",
            "moving[0].boxes[0]: ",
        ),
        (
            "boxes: [(from: (0, 0, 0), to: (1, 1, 1), painted_from: (-49, 0, 0))]",
            "moving[0].boxes[0]: ",
        ),
        (
            "boxes: [(from: (0, 0, 0), to: (1, 1, 1), faces: [])]",
            "moving[0].boxes[0].faces: ",
        ),
        (
            "boxes: [(from: (0, 0, 0), to: (1, 1, 1), tint: (faces: [up], color: \"#010203\"))]",
            "moving[0].boxes[0].tint: ",
        ),
        ("BOX pivot: (NaN, 0, 0)", "moving[0].pivot: "),
        ("BOX turn: (0, 4000, 0)", "moving[0].turn: "),
        ("BOX scale: (-1, 1, 1)", "moving[0].turn: "),
        (
            "BOX poses: [(when: {}, turn: (0, 1, 0))]",
            "moving[0].poses[0].when: ",
        ),
        (
            "BOX poses: [(when: { \"open\": true })]",
            "moving[0].poses[0]: ",
        ),
        (
            "BOX poses: [(when: { \"shut\": true }, turn: (0, 1, 0))]",
            "moving[0].poses[0].when: ",
        ),
        ("BOX when: { \"open\": 3 }", "moving[0].when: "),
        ("BOX ease: (ms: 10001)", "moving[0].ease: "),
        (
            "BOX motions: [(does: turn(axis: x, ms: 49))]",
            "moving[0].motions[0]: ",
        ),
        (
            "BOX motions: [(does: keys(ms: 100, keys: [(at: 0)]))]",
            "moving[0].motions[0]: ",
        ),
        (
            "BOX motions: [(does: keys(ms: 100, keys: [(at: 10), (at: 10)]))]",
            "moving[0].motions[0]: ",
        ),
        (
            "BOX motions: [(does: keys(ms: 100, keys: [(at: 10), (at: 101)]))]",
            "moving[0].motions[0]: ",
        ),
        (
            "BOX motions: [(when: { \"shut\": true }, does: turn(axis: x, ms: 100))]",
            "moving[0].motions[0].when: ",
        ),
        ("BOX on: \"leaf\"", "moving[0].on: "),
        ("BOX textures: all(\"tiled\")", "moving[0].textures: "),
        ("BOX textures: all(\"nothing\")", "moving: "),
    ];
    for (fields, expected) in cases {
        let fields = fields.replace("BOX", BOX);
        let errors = part(&fields).unwrap_err();
        assert_eq!(errors.len(), 1, "{fields}: {errors:?}");
        let at = format!("{ENGINE_DIR}/assets/blocks/gate.ron:3: {expected}");
        assert!(errors[0].starts_with(&at), "{fields}: {errors:?}");
    }
}

#[test]
fn what_parts_cannot_be_together_is_refused() {
    let named = |name: &str, more: &str| format!("(name: \"{name}\", {BOX} {more})");
    let many: Vec<String> = (0..9).map(|i| named(&format!("p{i}"), "")).collect();
    for (parts, expected) in [
        (many.join(", "), "at most 8 moving parts"),
        (
            [named("a", ""), named("a", "")].join(", "),
            "moving[1].name",
        ),
        (named("A", ""), "moving[0].name"),
        (
            [named("a", "on: \"b\""), named("b", "")].join(", "),
            "moving[0].on",
        ),
        (
            [named("a", ""), named("b", "on: \"a\", oriented: false")].join(", "),
            "moving[1].oriented",
        ),
    ] {
        let errors = load("gate", &format!("moving: [{parts}],")).unwrap_err();
        assert_eq!(errors.len(), 1, "{errors:?}");
        assert!(errors[0].contains(expected), "{errors:?}");
    }
}

/// Past the boxes a terrain vertex can number, a pack is refused; a client that plays with
/// another's registry draws the shapes instead.
#[test]
fn too_many_boxes_are_told() {
    // Nine parts would be too many; eight of eight boxes, in twelve states, are 768 a block.
    let boxes = |part: usize| -> String {
        let one = |i: usize| {
            let at = part * 8 + i;
            format!(
                "(from: (0, 0, 0), to: (1, 1, {})),",
                at as f64 / 16.0 + 0.0625
            )
        };
        (0..8).map(one).collect()
    };
    let parts: String = (0..8)
        .map(|part| format!("(name: \"p{part}\", boxes: [{}]),", boxes(part)))
        .collect();
    let names: Vec<String> = (0..8).map(|i| format!("block{i}.ron")).collect();
    let block = "(color: (1, 2, 3), opaque: false, properties: { \"open\": bool },
        components: [orientable(family: facing)])";
    let mut files = vec![("air.ron", "(solid: false, color: (0, 0, 0))")];
    files.extend(names.iter().map(|name| (name.as_str(), block)));
    let registry = crate::load_engine_pack(ENGINE_DIR, ENGINE_MANIFEST, &files).unwrap();
    // Each block its own tint, so that no two share a box.
    let looks: Vec<String> = (0..8)
        .map(|i| {
            format!(
                "(textures: all(\"plain\"), tint: (faces: [up], color: \"#00000{i}\"),
                  states: [(when: {{ \"open\": true }}, textures: all(\"blade\"))],
                  moving: [{parts}])"
            )
        })
        .collect();
    let looks: Vec<(&str, &str)> = names
        .iter()
        .zip(&looks)
        .map(|(name, look)| (name.as_str(), look.as_str()))
        .collect();
    let error = load_engine_appearances(ENGINE_DIR, &registry, &looks, TEXTURES).unwrap_err();
    assert!(error.to_string().contains("4096"), "{error}");
    let pack = parse_engine_appearances(ENGINE_DIR, &looks, TEXTURES).unwrap();
    let moving = pack.resolve(&registry).blocks;
    assert!(moving.moving().is_crowded());
    assert!(moving.moving().boxes().len() <= MAX_MOVING_BOXES);
}

/// The shipped door (ADR 0056, ADR 0059): its lower cell draws the whole leaf, its hinges on the
/// same side seen from both faces, and swings it from where the closed door stops a player to where
/// the open one does; its upper cell draws nothing.
#[test]
fn the_shipped_doors_leaf_swings_to_where_it_stands() {
    let registry = shipped_registry();
    let resolved = load_appearances(&[game_looks()], &registry).unwrap();
    let looks = &resolved.blocks;
    let door = |open: bool, part: u8| {
        let name = format!(
            "mossholm_survival:oak_door[facing=north,open={open},part={part},powered=false]"
        );
        registry.id_of(&name).unwrap()
    };
    let name_of = |layer: u16| resolved.textures[usize::from(layer) - 1].clone();
    for open in [false, true] {
        assert!(looks.moving().is_alone(door(open, 0)));
        assert!(looks.moving().is_alone(door(open, 1)));
        assert!(looks.moving().of(door(open, 1)).is_empty());
        let leaf = boxes(looks, door(open, 0));
        for (one, half) in leaf.iter().zip(["bottom", "top"]) {
            let seen = [Face::NegZ, Face::PosZ].map(|face| name_of(one.faces[face as usize].layer));
            let expected =
                ["", "_back"].map(|side| format!("mossholm_survival:oak_door_{half}{side}"));
            assert_eq!(seen, expected);
        }
        // Where the two boxes go, by a quarter turn or none about the hinge.
        let held = pose(looks, door(open, 0), 0);
        assert_eq!(held.stance.turn, [0, i32::from(open) * 90_000, 0]);
        let [hinge_x, _, hinge_z] = held.pivot;
        for (part, one) in (0..).zip(&leaf) {
            let corner = |[x, y, z]: [i16; 3]| {
                if open {
                    [hinge_x + (z - hinge_z), y, hinge_z - (x - hinge_x)]
                } else {
                    [x, y, z]
                }
            };
            let (a, b) = (corner(one.min), corner(one.max));
            let shape = registry.selection(door(open, part));
            let [stands] = shape.boxes() else {
                panic!("one leaf: {shape:?}");
            };
            for axis in 0..3 {
                // The upper box is in the cell above.
                let up = if axis == 1 { i16::from(part) * 256 } else { 0 };
                let ends = [stands.min[axis], stands.max[axis]].map(|c| i16::from(c) * 16 + up);
                assert_eq!(
                    [a[axis].min(b[axis]), a[axis].max(b[axis])],
                    ends,
                    "open {open}"
                );
            }
        }
    }
}

/// The other shipped blocks that move: a lever's handle leans out of its plate, up or down,
/// and a slime's core is seen through its sides, as blended as they are.
#[test]
fn the_shipped_lever_and_slime_move() {
    let registry = shipped_registry();
    let resolved = load_appearances(&[game_looks()], &registry).unwrap();
    let looks = &resolved.blocks;
    let [up, down] = [false, true].map(|pressed| {
        let name = format!("mossholm_survival:lever[facing=north,mount=behind,pressed={pressed}]");
        let id = registry.id_of(&name).unwrap();
        assert!(looks.moving().is_alone(id));
        assert_eq!(boxes(looks, id).len(), 2, "its plate and its handle");
        assert_eq!(pose(looks, id, 0).stance, Stance::STILL);
        pose(looks, id, 1).stance.turn
    });
    // Clockwise about what is at its right, what stands leans to the front, then goes down.
    assert_eq!(up, [-45_000, 0, 0]);
    assert_eq!(down, [-135_000, 0, 0]);

    let slime = registry.id_of("mossholm_survival:slime_block").unwrap();
    assert!(!looks.moving().is_alone(slime));
    let [core] = boxes(looks, slime)[..] else {
        panic!("one core");
    };
    assert_eq!(core.render, MovingRender::Translucent);
    assert_eq!(core.faces, looks.get(slime).faces);
    assert!(pose(looks, slime, 0).clips[0].scattered);
}

/// The shipped plants are flat sheets alone, as bright from every side, whose ends stay near their
/// cell; a pressed plate is half as thick as another.
#[test]
fn the_shipped_plants_are_sheets() {
    let registry = shipped_registry();
    let resolved = load_appearances(&[game_looks()], &registry).unwrap();
    let looks = &resolved.blocks;
    let state = |name: &str| {
        registry
            .id_of(&format!("mossholm_survival:{name}"))
            .unwrap()
    };
    for (name, sheets) in [
        ("kelp", 2),
        ("kelp_plant", 2),
        ("tube_coral", 2),
        ("horn_coral_fan", 4),
        ("seagrass", 4),
        ("tall_seagrass_lower", 4),
        ("cobweb", 2),
    ] {
        let id = state(name);
        assert!(looks.moving().is_alone(id), "{name}");
        let drawn = boxes(looks, id);
        assert_eq!(drawn.len(), sheets, "{name}");
        for sheet in drawn {
            assert!((0..3).any(|axis| sheet.min[axis] == sheet.max[axis]));
            assert!(!sheet.shaded && sheet.render == MovingRender::Cutout);
            assert!(sheet.reach <= 26, "{name}: {}", sheet.reach);
        }
    }
    let thick = |pressed: bool| {
        let id = state(&format!("stone_pressure_plate[pressed={pressed}]"));
        assert!(boxes(looks, id)[0].shaded);
        pose(looks, id, 0).stance.scale[1]
    };
    assert_eq!((thick(false), thick(true)), (1000, 500));
}
