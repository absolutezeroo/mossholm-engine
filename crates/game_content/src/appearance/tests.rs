//! The packs' appearances as a whole: the shipped files load, layers are numbered, faces turn with
//! their block, and a server's registry resolves tolerantly.

mod refused;

use super::entry::{ALL_FACES, SIDES};
use super::*;
use crate::test_support::{ENGINE_DIR, ENGINE_MANIFEST, GAME_TEXTURE_FILES, game_looks};
use game_voxel::appearance::MISSING_TEXTURE_LAYER;
use game_voxel::{AIR_NAME, BlockId, Face, appearance::FaceFlags};

fn shipped_registry() -> BlockRegistry {
    crate::test_support::shipped_registry()
}

/// A registry of air, `mossholm:a` and `mossholm:b`.
fn small_registry() -> BlockRegistry {
    let files = [
        ("a.ron", "(color: (1, 2, 3))"),
        ("air.ron", "(solid: false, color: (0, 0, 0))"),
        ("b.ron", "(color: (1, 2, 3))"),
    ];
    crate::blocks::load_engine_pack(ENGINE_DIR, ENGINE_MANIFEST, &files).unwrap()
}

const TEXTURES: &[&str] = &["dirt.png", "grass_top.png", "stone.png"];

fn load(files: &[(&str, &str)]) -> Result<ResolvedAppearances, LoadError> {
    load_engine_appearances(ENGINE_DIR, &small_registry(), files, TEXTURES)
}

fn errors(files: &[(&str, &str)]) -> Vec<ContentError> {
    match load(files) {
        Err(LoadError::Invalid(errors)) => errors,
        other => panic!("expected content errors, got {other:?}"),
    }
}

const B_STONE: (&str, &str) = ("b.ron", r#"(textures: all("stone"))"#);

#[test]
fn shipped_appearances_load() {
    let registry = shipped_registry();
    let resolved = load_appearances(&[game_looks()], &registry).unwrap();
    // The fluids (ADR 0047) are drawn with their still textures.
    for texture in ["water_still", "lava_still"] {
        assert!(
            resolved
                .textures
                .contains(&format!("mossholm_survival:{texture}"))
        );
    }
    let layer = |name: &str| {
        let name = format!("mossholm_survival:{name}");
        let i = resolved.textures.iter().position(|t| *t == name).unwrap();
        u16::try_from(i + 1).unwrap()
    };
    let grass = resolved
        .blocks
        .get(registry.id_of("mossholm_survival:grass_block").unwrap());
    assert_eq!(grass.face(Face::PosY).layer, layer("grass_block_top"));
    assert!(grass.face(Face::PosY).flags.contains(FaceFlags::TINTED));
    assert_eq!(grass.face(Face::NegY).layer, layer("dirt"));
    assert_eq!(grass.face(Face::NegY).flags, FaceFlags::default());
    // The sides: the grass fringe overlaid on the dirt, one layer after the textures.
    assert_eq!(
        resolved.overlaid,
        [OverlaidLayer {
            base: "mossholm_survival:dirt".to_owned(),
            overlay: "mossholm_survival:grass_block_side_overlay".to_owned(),
        }]
    );
    let overlaid = u16::try_from(resolved.textures.len() + 1).unwrap();
    for face in SIDES {
        assert_eq!(grass.face(face).layer, overlaid, "{face:?}");
        assert_eq!(grass.face(face).flags, FaceFlags::OVERLAY, "{face:?}");
    }
    // Only as an overlay: no layer of its own.
    assert!(
        !resolved
            .textures
            .iter()
            .any(|t| t == "mossholm_survival:grass_block_side_overlay")
    );
    assert_eq!(grass.tint, [0x8c, 0xb9, 0x50]);
    // No face turns: the top tiles with itself and stays aligned with the side's fringe.
    assert_eq!(grass.random_rotation, [false; 6]);
    let log_of = |axis: &str| {
        resolved.blocks.get(
            registry
                .id_of(&format!("mossholm_survival:oak_log[axis={axis}]"))
                .unwrap(),
        )
    };
    let log = log_of("y");
    assert_eq!(log.face(Face::PosY).layer, layer("oak_log_top"));
    assert_eq!(log.face(Face::NegY).layer, layer("oak_log_top"));
    assert_eq!(log.face(Face::PosZ).layer, layer("oak_log_side"));
    assert_eq!(log.random_rotation, [false; 6], "bark has a vertical grain");
    // A lying log shows its rings on the ends of its axis and its bark, its grain
    // along the axis, on the four other faces; the images turn as the
    // log's shape does (`oriented`), so opposite faces turn opposite ways.
    let (top, side) = (layer("oak_log_top"), layer("oak_log_side"));
    let faces = |log: BlockAppearance| -> Vec<(u16, u8)> {
        log.faces
            .iter()
            .map(|face| (face.layer, face.flags.quarter_turns()))
            .collect()
    };
    assert_eq!(
        faces(log),
        [
            (side, 0),
            (side, 0),
            (top, 0),
            (top, 0),
            (side, 0),
            (side, 0)
        ]
    );
    assert_eq!(
        faces(log_of("x")),
        [
            (top, 1),
            (top, 1),
            (side, 1),
            (side, 1),
            (side, 3),
            (side, 1)
        ]
    );
    assert_eq!(
        faces(log_of("z")),
        [
            (side, 1),
            (side, 3),
            (side, 0),
            (side, 2),
            (top, 2),
            (top, 0)
        ]
    );
    let rotation_of = |name: &str| {
        resolved
            .blocks
            .get(registry.id_of(name).unwrap())
            .random_rotation
    };
    // The owner's choice of 2026-12-21: dirt, stone and planks no longer turn.
    assert_eq!(
        rotation_of("mossholm_survival:oak_leaves[placed=false]"),
        [true; 6]
    );
    assert_eq!(
        rotation_of("mossholm_survival:cobblestone"),
        rotating(&[Face::PosY, Face::NegY]),
        "baked light from above: sides stay upright"
    );
    assert_eq!(rotation_of("mossholm_survival:stone"), [false; 6]);
    // Every block but air is textured from the pack.
    for (id, name, _, _) in registry.iter().skip(1) {
        let appearance = resolved.blocks.get(id);
        assert!(
            appearance
                .faces
                .iter()
                .all(|f| f.layer != MISSING_TEXTURE_LAYER),
            "{name}"
        );
    }
}

/// A world that still holds `mossholm:gone`, a block its pack no longer defines (ADR 0009):
/// the placeholder needs no appearance file, gets the missing texture, and a leftover
/// file for it is still an unknown block.
#[test]
fn a_world_placeholder_needs_no_appearance() {
    let table: Vec<_> = ["mossholm:air", "mossholm:gone", "mossholm:a", "mossholm:b"]
        .iter()
        .enumerate()
        .map(|(i, name)| game_voxel::registry::BlockNameRow {
            id: BlockId(u16::try_from(i).unwrap()),
            name: (*name).to_owned(),
        })
        .collect();
    let world = crate::blocks::assign_block_ids(&small_registry(), &table).unwrap();
    assert_eq!(world.placeholders, ["mossholm:gone"]);
    let a = ("a.ron", r#"(textures: all("dirt"))"#);
    let resolved =
        load_engine_appearances(ENGINE_DIR, &world.registry, &[a, B_STONE], TEXTURES).unwrap();
    assert_eq!(resolved.blocks.get(BlockId(1)), BlockAppearance::MISSING);
    assert_ne!(resolved.blocks.get(BlockId(2)), BlockAppearance::MISSING);
    let leftover = ("gone.ron", r#"(textures: all("dirt"))"#);
    match load_engine_appearances(
        ENGINE_DIR,
        &world.registry,
        &[a, B_STONE, leftover],
        TEXTURES,
    ) {
        Err(LoadError::Invalid(errors)) => assert!(
            matches!(&errors[..], [ContentError::UnknownBlock { name, .. }] if name == "mossholm:gone"),
            "{errors:?}"
        ),
        other => panic!("expected an unknown block, got {other:?}"),
    }
}

#[test]
fn layers_are_the_used_textures_sorted_after_the_missing_one() {
    let resolved = load(&[
        (
            "a.ron",
            r#"(textures: top_bottom_side(top: "stone", bottom: "dirt", side: "dirt"))"#,
        ),
        B_STONE,
    ])
    .unwrap();
    // `grass_top.png` exists but no block uses it.
    // Named by their pack (ADR 0039 amendment).
    assert_eq!(resolved.textures, ["mossholm:dirt", "mossholm:stone"]);
    let a = resolved.blocks.get(BlockId(1));
    assert_eq!(a.face(Face::PosY).layer, 2);
    assert_eq!(a.face(Face::NegY).layer, 1);
    assert_eq!(a.face(Face::PosX).layer, 1);
    assert_eq!(a.tint, [255; 3], "untinted blocks are white");
    assert_eq!(resolved.blocks.get(BlockId::AIR), BlockAppearance::MISSING);
}

/// The audit's witness T1 (ADR 0034 decision 4): an oriented block's front
/// texture, its front shape and its front support turn together, in the four facings; its
/// top turns with it. The file names its faces in the local frame (`front`, `left`...).
#[test]
fn an_oriented_blocks_texture_shape_and_support_turn_together() {
    let registry = crate::blocks::load_engine_pack(
        ENGINE_DIR,
        ENGINE_MANIFEST,
        &[
            ("air.ron", "(solid: false, color: (0, 0, 0))"),
            (
                "oven.ron",
                "(color: (1, 2, 3), components: [orientable(family: horizontal), \
                     shape(collision: boxes([(0, 0, 0, 16, 16, 8)])), \
                     support(faces: { front: full, back: none, left: none, right: none, up: none, down: none })])",
            ),
        ],
    )
    .unwrap();
    let resolved = load_engine_appearances(
        ENGINE_DIR,
        &registry,
        &[(
            "oven.ron",
            r##"(textures: faces(front: "grass_top", back: "stone", left: "stone", right: "stone", up: "dirt", down: "stone"), tint: (faces: [front], color: "#808080"))"##,
        )],
        TEXTURES,
    )
    .unwrap();
    let layer = |name: &str| {
        u16::try_from(
            TEXTURES
                .iter()
                .position(|t| *t == format!("{name}.png"))
                .unwrap()
                + 1,
        )
        .unwrap()
    };
    for (facing, front, top_turns) in [
        ("north", Face::NegZ, 0),
        ("east", Face::PosX, 1),
        ("south", Face::PosZ, 2),
        ("west", Face::NegX, 3),
    ] {
        let id = registry
            .id_of(&format!("mossholm:oven[facing={facing}]"))
            .unwrap();
        let look = resolved.blocks.get(id);
        let shows_front: Vec<Face> = Face::ALL
            .into_iter()
            .filter(|&face| look.face(face).layer == layer("grass_top"))
            .collect();
        let supports: Vec<Face> = Face::ALL
            .into_iter()
            .filter(|&face| {
                registry.support_offered(id, face) == game_voxel::shape::FaceSupport::Full
            })
            .collect();
        assert_eq!(shows_front, [front], "{facing}");
        assert_eq!(supports, [front], "{facing}");
        // The tint named for the front follows it too.
        assert!(
            look.face(front).flags.contains(FaceFlags::TINTED),
            "{facing}"
        );
        assert_eq!(
            Face::ALL
                .into_iter()
                .filter(|&face| look.face(face).flags.contains(FaceFlags::TINTED))
                .count(),
            1
        );
        assert_eq!(look.face(Face::PosY).layer, layer("dirt"), "{facing}");
        assert_eq!(
            look.face(Face::PosY).flags.quarter_turns(),
            top_turns,
            "{facing}"
        );
    }
}

#[test]
fn per_face_textures_follow_the_compass() {
    let resolved = load(&[
        (
            "a.ron",
            r#"(textures: faces(north: "dirt", south: "stone", east: "grass_top",
                    west: "dirt", up: "stone", down: "grass_top"))"#,
        ),
        B_STONE,
    ])
    .unwrap();
    // Layers: dirt 1, grass_top 2, stone 3.
    let a = resolved.blocks.get(BlockId(1));
    let layers = [
        (Face::NegZ, 1),
        (Face::PosZ, 3),
        (Face::PosX, 2),
        (Face::NegX, 1),
        (Face::PosY, 3),
        (Face::NegY, 2),
    ];
    for (face, layer) in layers {
        assert_eq!(a.face(face).layer, layer, "{face:?}");
    }
}

#[test]
fn tint_flags_only_the_listed_faces() {
    let resolved = load(&[
        (
            "a.ron",
            r##"(textures: all("grass_top"), tint: (faces: [up, north], color: "#78bc60"))"##,
        ),
        B_STONE,
    ])
    .unwrap();
    let a = resolved.blocks.get(BlockId(1));
    for face in ALL_FACES {
        let tinted = matches!(face, Face::PosY | Face::NegZ);
        assert_eq!(
            a.face(face).flags.contains(FaceFlags::TINTED),
            tinted,
            "{face:?}"
        );
    }
    assert_eq!(a.tint, [0x78, 0xbc, 0x60]);
}

#[test]
fn overlays_get_one_layer_per_base_after_the_textures() {
    // `a` overlays grass on its dirt sides and its stone bottom; `b` shares the dirt pair.
    let files = [
        (
            "a.ron",
            r##"(
    textures: faces(north: "dirt", south: "dirt", east: "dirt", west: "dirt", up: "grass_top",
                    down: "stone"),
    tint: (faces: [up], color: "#8cb950"),
    overlay: (texture: "grass_top", faces: [north, south, down]),
)"##,
        ),
        (
            "b.ron",
            r#"(textures: all("dirt"), overlay: (texture: "grass_top", faces: [up]))"#,
        ),
    ];
    let resolved = load(&files).unwrap();
    assert_eq!(
        resolved.textures,
        ["mossholm:dirt", "mossholm:grass_top", "mossholm:stone"]
    );
    let pair = |base: &str| OverlaidLayer {
        base: format!("mossholm:{base}"),
        overlay: "mossholm:grass_top".to_owned(),
    };
    // Sorted after the three textures: (dirt, grass_top) is layer 4, (stone, ..) layer 5.
    assert_eq!(resolved.overlaid, [pair("dirt"), pair("stone")]);
    let a = resolved.blocks.get(BlockId(1));
    let b = resolved.blocks.get(BlockId(2));
    for (face, layer) in [(Face::NegZ, 4), (Face::PosZ, 4), (Face::NegY, 5)] {
        assert_eq!(a.face(face).layer, layer, "{face:?}");
        assert_eq!(a.face(face).flags, FaceFlags::OVERLAY, "{face:?}");
    }
    // Faces without the overlay keep their own texture and flags.
    assert_eq!(a.face(Face::PosX).layer, 1);
    assert_eq!(a.face(Face::PosX).flags, FaceFlags::default());
    assert_eq!(a.face(Face::PosY).flags, FaceFlags::TINTED);
    // No tint: the overlay is multiplied by white.
    assert_eq!(b.face(Face::PosY).layer, 4);
    assert_eq!(b.face(Face::PosY).flags, FaceFlags::OVERLAY);
    assert_eq!(b.tint, [255; 3]);
}

/// `random_rotation` as resolved: `true` on the given faces.
fn rotating(faces: &[Face]) -> [bool; 6] {
    let mut rotation = [false; 6];
    for &face in faces {
        rotation[face as usize] = true;
    }
    rotation
}

#[test]
fn random_rotation_marks_only_the_listed_faces() {
    let resolved = load(&[
        (
            "a.ron",
            r#"(textures: all("stone"), random_rotation: [up, north, down])"#,
        ),
        B_STONE,
    ])
    .unwrap();
    let a = resolved.blocks.get(BlockId(1));
    assert_eq!(
        a.random_rotation,
        rotating(&[Face::PosY, Face::NegZ, Face::NegY])
    );
    // Default: nothing rotates, and rotation never touches layers or flags.
    let b = resolved.blocks.get(BlockId(2));
    assert_eq!(b.random_rotation, [false; 6]);
    assert_eq!(a.faces, b.faces);
}

/// The tolerant path gives the shipped registry exactly what the strict one does.
#[test]
fn the_shipped_packs_resolve_the_same_both_ways() {
    let registry = shipped_registry();
    let strict = load_appearances(&[game_looks()], &registry).unwrap();
    let pack = parse_appearances(&[game_looks()]).unwrap();
    assert_eq!(pack.textures, strict.textures);
    let tolerant = pack.resolve(&registry);
    assert_eq!(tolerant.blocks, strict.blocks);
    assert!(tolerant.missing.is_empty());
}

/// ADR 0022 amendment of 2026-12-21, bark along each box: a branching
/// state lying along x or z looks exactly as its wood's log lying on that axis (the same
/// files, turned by the same rule), and stands upright as the log's `axis=y`; a block that
/// is not branching has no lying look.
#[test]
fn a_branch_lies_along_each_axis_as_its_log_does() {
    let registry = shipped_registry();
    let resolved = load_appearances(&[game_looks()], &registry).unwrap();
    let id = |key: &str| registry.id_of(&format!("mossholm_survival:{key}")).unwrap();
    for radius in [1, 4, 7] {
        let branch = id(&format!("oak_branch[radius={radius}]"));
        for (axis, log) in [(0, "x"), (1, "y"), (2, "z")] {
            assert_eq!(
                resolved.blocks.get_along(branch, axis),
                resolved.blocks.get(id(&format!("oak_log[axis={log}]"))),
                "radius {radius}, axis {log}"
            );
        }
    }
    // The log itself has no lying look: it is drawn by its own state's.
    let log = id("oak_log[axis=y]");
    assert_eq!(resolved.blocks.get_along(log, 0), resolved.blocks.get(log));
}

/// Against the server's registry, a block the client has no
/// file for is drawn with the missing texture tinted by its map colour and listed; a file
/// for a block the registry lacks is ignored; a world's placeholder keeps the plain
/// missing texture and is not listed.
#[test]
fn a_server_registry_resolves_tolerantly() {
    let files = [
        ("a.ron", r#"(textures: all("stone"))"#),
        ("gone.ron", r#"(textures: all("dirt"))"#),
    ];
    let pack = parse_engine_appearances(ENGINE_DIR, &files, TEXTURES).unwrap();
    assert_eq!(
        pack.textures,
        ["mossholm:dirt", "mossholm:stone"],
        "every file's textures are layers"
    );
    // air, `mossholm:a` (a file), `mossholm:b` (no file, map colour (1, 2, 3)), and a placeholder.
    let registry = BlockRegistry::new(vec![
        game_voxel::registry::BlockDef {
            name: AIR_NAME.to_owned(),
            flags: BlockFlags::default(),
            color: [0; 3],
        },
        game_voxel::registry::BlockDef {
            name: "mossholm:a".to_owned(),
            flags: BlockFlags::SOLID,
            color: [9; 3],
        },
        game_voxel::registry::BlockDef {
            name: "mossholm:b".to_owned(),
            flags: BlockFlags::SOLID,
            color: [1, 2, 3],
        },
        game_voxel::registry::BlockDef {
            name: "mossholm:old".to_owned(),
            flags: BlockFlags::UNKNOWN_BLOCK,
            color: crate::blocks::UNKNOWN_BLOCK_COLOR,
        },
    ])
    .unwrap();
    let resolved = pack.resolve(&registry);
    assert_eq!(resolved.missing, ["mossholm:b"]);
    let a = resolved.blocks.get(BlockId(1));
    assert!(
        a.faces.iter().all(|face| face.layer == 2),
        "stone is layer 2"
    );
    let b = resolved.blocks.get(BlockId(2));
    assert!(
        b.faces
            .iter()
            .all(|face| face.layer == MISSING_TEXTURE_LAYER
                && face.flags.contains(FaceFlags::TINTED))
    );
    assert_eq!(b.tint, [1, 2, 3]);
    assert_eq!(resolved.blocks.get(BlockId(3)), BlockAppearance::MISSING);
    assert_eq!(resolved.blocks.get(BlockId::AIR), BlockAppearance::MISSING);
}

/// Audit 2, COMPOSANTS-04: a look that asks for what its block has not is a mistake whoever's the
/// registry is, named with its file and line, though the look resolves; what another server may
/// lack (decision D11) is one for the packs' own blocks only.
#[test]
fn a_look_that_does_not_fit_its_block_is_told() {
    let blocks = [
        ("air.ron", "(solid: false, color: (0, 0, 0))"),
        (
            "gate.ron",
            r#"(color: (1, 2, 3), properties: { "open": bool, "tone": enum(["low", "high"]) })"#,
        ),
        ("bare.ron", "(color: (1, 2, 3))"),
    ];
    let registry = crate::blocks::load_engine_pack(ENGINE_DIR, ENGINE_MANIFEST, &blocks).unwrap();
    let files = [
        (
            "gate.ron",
            r#"(
    textures: all("stone"),
    translucent: true,
    connect: (with: blocks(["mossholm:other"])),
    states: [
        (when: { "opened": true }, textures: all("dirt")),
        (when: { "tone": "loud" }, textures: all("dirt")),
        (when: { "open": true }, textures: all("dirt")),
    ],
)"#,
        ),
        ("stray.ron", r#"(textures: all("stone"))"#),
    ];
    let looks = [PackLooks {
        dir: ENGINE_DIR,
        id: ENGINE_PACK_ID,
        appearance_files: &files,
        texture_files: TEXTURES,
        texture_meta_files: &[],
        tags: &BTreeMap::new(),
    }];
    // What a client does with them: no error, no word.
    parse_appearances(&looks).unwrap().resolve(&registry);
    let told = |of| -> Vec<String> {
        let mistakes = appearance_mistakes(&looks, &registry, of);
        mistakes.iter().map(ToString::to_string).collect()
    };
    let gate = format!("{ENGINE_DIR}/assets/blocks/gate.ron");
    let fits = "expected a property of the block and values it has";
    let translucent = format!(
        "{gate}:3: translucent: expected `translucent` only on a block with `opaque: false` and \
         without `render: cutout`; a fluid says it in its `fluid`"
    );
    let opened = format!("{gate}:6: states[0].when: {fits}");
    let tone = format!("{gate}:7: states[1].when: {fits}");
    assert_eq!(
        told(RegistryOf::AServer),
        [translucent.clone(), opened.clone(), tone.clone()]
    );
    assert_eq!(
        told(RegistryOf::ThesePacks),
        [
            translucent,
            opened,
            tone,
            format!("{gate}:4: connect.with: no loaded pack defines block `mossholm:other`"),
            format!(
                "{ENGINE_DIR}/assets/blocks/stray.ron: no loaded pack defines block \
                 `mossholm:stray`"
            ),
            format!("{ENGINE_DIR}/assets/blocks: missing entry for `mossholm:bare`"),
        ]
    );
    // The strict load refuses the same ones.
    match load_appearances(&looks, &registry) {
        Err(LoadError::Invalid(errors)) => assert_eq!(
            errors,
            appearance_mistakes(&looks, &registry, RegistryOf::ThesePacks)
        ),
        other => panic!("expected content errors, got {other:?}"),
    }
    // The shipped looks fit the shipped blocks.
    let shipped = appearance_mistakes(&[game_looks()], &shipped_registry(), RegistryOf::ThesePacks);
    assert!(shipped.is_empty(), "{shipped:?}");
}

/// The pack's own rules still hold without a registry: an unknown texture is an error.
#[test]
fn appearance_files_are_checked_without_a_registry() {
    let files = [("a.ron", r#"(textures: all("nope"))"#)];
    assert!(parse_engine_appearances(ENGINE_DIR, &files, TEXTURES).is_err());
    let air = [("air.ron", r#"(textures: all("stone"))"#)];
    assert!(parse_engine_appearances(ENGINE_DIR, &air, TEXTURES).is_err());
}

/// Two packs may both ship `stone.png` (ADR 0039 amendment): each file draws its own pack's
/// block with its own pack's texture, every layer named by its pack, and a block without a
/// file is looked for in its own pack's folder.
#[test]
fn two_packs_textures_of_one_name_are_two_layers() {
    let engine = r#"(id: "mossholm", version: "0.1.0", api_version: 1)"#;
    let game = r#"(id: "stone_age", version: "1.0.0", api_version: 1,
                       depends: [(id: "mossholm", version: "^0.1")])"#;
    let engine_blocks = [
        ("air.ron", "(solid: false, color: (0, 0, 0))"),
        ("marker.ron", "(color: (1, 2, 3))"),
    ];
    let game_blocks = [
        ("stone.ron", "(color: (1, 2, 3))"),
        ("gap.ron", "(color: (1, 2, 3))"),
    ];
    let registry = crate::blocks::load_packs(&[
        crate::blocks::PackSource {
            dir: "content/mossholm",
            manifest: engine,
            block_files: &engine_blocks,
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
        },
        crate::blocks::PackSource {
            dir: "content/stone_age",
            manifest: game,
            block_files: &game_blocks,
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
        },
    ])
    .unwrap()
    .registry;
    let engine_looks = [("marker.ron", r#"(textures: all("stone"))"#)];
    let game_looks = [("stone.ron", r#"(textures: all("stone"))"#)];
    let stone = ["stone.png"];
    let packs = [
        PackLooks {
            dir: "content/mossholm",
            id: "mossholm",
            appearance_files: &engine_looks[..],
            texture_files: &stone[..],
            texture_meta_files: &[],
            tags: &BTreeMap::new(),
        },
        PackLooks {
            dir: "content/stone_age",
            id: "stone_age",
            appearance_files: &game_looks[..],
            texture_files: &stone[..],
            texture_meta_files: &[],
            tags: &BTreeMap::new(),
        },
    ];
    match load_appearances(&packs, &registry) {
        Err(LoadError::Invalid(errors)) => assert_eq!(
            errors,
            [ContentError::MissingEntry {
                at: "content/stone_age/assets/blocks".into(),
                name: "stone_age:gap".into(),
            }]
        ),
        other => panic!("expected the missing file, got {other:?}"),
    }
    let parsed = parse_appearances(&packs).unwrap();
    assert_eq!(parsed.textures, ["mossholm:stone", "stone_age:stone"]);
    let resolved = parsed.resolve(&registry);
    let layer = |name: &str| {
        resolved
            .blocks
            .get(registry.id_of(name).unwrap())
            .face(Face::PosY)
            .layer
    };
    assert_eq!(layer("mossholm:marker"), 1);
    assert_eq!(layer("stone_age:stone"), 2);
    assert_eq!(resolved.missing, ["stone_age:gap"]);
}
