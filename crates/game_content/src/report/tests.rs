//! The content report on small hand-written packs and on the shipped one: the preimage bytes
//! add up to the encoder's, states are the product of the properties, the text is pinned (with
//! its provenance and per-state lines), the RON form reads back, and a comparison lists each
//! edit of a pack.

use game_voxel::{BlockId, BlockRegistry, registry::BlockNameRow};

use super::*;
use crate::appearance::MAX_TEXTURE_LAYERS;
use crate::test_support::{
    ENGINE_DIR, ENGINE_MANIFEST, GAME_BLOCK_FILES, game_looks, shipped_with,
};
use crate::{
    appearance::load_appearances,
    blocks::{LoadedPack, assign_block_ids, load_engine_pack, load_engine_pack_with_sources},
    encode_preimage,
};

const AIR: (&str, &str) = ("air.ron", "(solid: false, color: (0, 0, 0))");
const STONE: (&str, &str) = ("stone.ron", "(color: (1, 1, 1))");
const LAMP: (&str, &str) = (
    "lamp.ron",
    // Lit, it glows (ADR 0042): 15 tinted by (255, 170, 90) is 15, 10, 5.
    r#"(color: (1, 1, 1), properties: { "lit": bool }, default: { "lit": "true" },
        permutations: [(when: { "lit": true }, components: [light(level: 15, color: (255, 170, 90))])])"#,
);

fn load(files: &[(&str, &str)]) -> BlockRegistry {
    load_engine_pack(ENGINE_DIR, ENGINE_MANIFEST, files).unwrap()
}

/// [`load`] with the manifest and each type's file.
fn load_pack(files: &[(&str, &str)]) -> LoadedPack {
    load_engine_pack_with_sources(ENGINE_DIR, ENGINE_MANIFEST, files).unwrap()
}

/// `text` with every type's shape digest replaced by `<digest>`.
fn without_digests(report: &ContentReport) -> String {
    let mut text = report.to_text();
    for block in &report.blocks {
        assert_eq!(block.shapes_digest.len(), 12);
        text = text.replace(&block.shapes_digest, "<digest>");
    }
    text
}

/// The report's own total, checked against the real encoder and against its parts.
fn assert_attributed(registry: &BlockRegistry) -> ContentReport {
    let report = ContentReport::new(registry, None);
    assert_eq!(
        report.preimage_bytes,
        encode_preimage(
            registry,
            &ItemRegistry::default(),
            &PackBodies::default(),
            &Default::default(),
            &Default::default(),
            &crate::gauges::GaugeTable::default(),
            &Default::default(),
            &crate::modes::ModeTable::default(),
        )
        .len()
    );
    let blocks: usize = report.blocks.iter().map(|b| b.preimage_bytes).sum();
    assert_eq!(
        report.shared_bytes
            + report.untyped_bytes
            + report.shape_table_bytes
            + report.tag_table_bytes
            + report.item_table_bytes
            + report.body_table_bytes
            + report.screen_table_bytes
            + report.sky_table_bytes
            + report.gauge_table_bytes
            + report.recipe_table_bytes
            + report.mode_table_bytes
            + blocks,
        report.preimage_bytes
    );
    report
}

#[test]
fn every_preimage_byte_is_attributed() {
    assert_attributed(&load(&[AIR, LAMP, STONE]));
    // Declared shapes (footprints in the tables), a support, a connection group, a trait.
    let shaped = load(&[
        AIR,
        (
            "fence.ron",
            r#"(color: (1, 1, 1), components: [connects(group: "mossholm:fences"),
               requires_support(side: below),
               shape(collision: boxes([(6, 0, 6, 10, 24, 10)]))])"#,
        ),
        (
            "slab.ron",
            "(color: (1, 1, 1), components: [half_cell, shape(collision: boxes([(0, 0, 0, 16, 8, 16)]))])",
        ),
        // Review of K2: surfaces per state (ADR 0051).
        (
            "slide.ron",
            r#"(color: (1, 1, 1), properties: { "wet": bool }, components: [surface(slip: 980)], permutations: [(when: { "wet": true }, components: [surface(speed: 300, bounce: 40, sneak_bounce: 10, bounce_max: 3, sprint: false), climbable(down: 0, jump: false), drag(speed: 200, fall: 1, sprint: false), carries(direction: left), lift(reach: 3, fades: true)])])"#,
        ),
        STONE,
    ]);
    let report = assert_attributed(&shaped);
    assert!(report.footprints > 0, "{report:?}");
    assert!(
        report
            .to_text()
            .contains("; surface slip 600 speed 300 jump 1000 bounce 40 sneaking 10 up to 3000 no-sprint; climbs up 2350 down 0 sideways 3000 sneaking 0 by push; drags to speed 200 fall 1000 rise 60000 jump 1000 no-sprint; carries west at 2000; lifts up at 5000 in 500 ms reach 3 fading\n"),
        "{}",
        report.to_text()
    );
    // A world's registry: a placeholder (a row of no type) and rows appended after it.
    let table: Vec<BlockNameRow> = ["mossholm:air", "mossholm:gone", "mossholm:stone"]
        .iter()
        .zip(0..)
        .map(|(name, id)| BlockNameRow {
            id: BlockId(id),
            name: (*name).to_owned(),
        })
        .collect();
    let world = assign_block_ids(&load(&[AIR, LAMP, STONE]), &table).unwrap();
    let report = assert_attributed(&world.registry);
    assert_eq!((report.untyped_rows, report.ids), (1, 5));
    // The shipped packs.
    assert_attributed(&crate::test_support::shipped_registry());
}

#[test]
fn states_are_the_product_of_the_properties_and_the_longest_key_is_kept() {
    let registry = load(&[
        AIR,
        (
            "crop.ron",
            r#"(color: (1, 1, 1), properties: { "age": int(0, 3), "lit": bool })"#,
        ),
        (
            "slab.ron",
            "(color: (1, 1, 1), components: [half_cell, shape(collision: boxes([(0, 0, 0, 16, 8, 16)]))])",
        ),
    ]);
    let report = ContentReport::new(&registry, None);
    let crop = report
        .blocks
        .iter()
        .find(|b| b.name == "mossholm:crop")
        .unwrap();
    assert_eq!((crop.states, crop.ids), (8, 8));
    // Four keys of 30 bytes tie (`lit=false`, every age): the first in byte order is kept.
    assert_eq!(crop.longest_key, "mossholm:crop[age=0,lit=false]");
    // The `half_cell` property's keys are longer: `bottom` and `double` tie, `bottom` kept.
    assert_eq!(report.longest_key, "mossholm:slab[half_cell=bottom]");
    assert!(report.to_text().contains("  states: 8 = age 4 x lit 2\n"));
    let slab = report
        .blocks
        .iter()
        .find(|b| b.name == "mossholm:slab")
        .unwrap();
    assert_eq!(slab.states, 7);
    assert!(slab.declared_shapes);
    // Bottom, top, the double slab's full cube and the four vertical halves.
    assert_eq!(slab.shape_sets, 7);
    // A half is one box, never merged with the next cell's; full cubes say nothing.
    assert_eq!(slab.box_faces, Some(6));
    let mesh = "6 faces a cell at most, 15 MB for a chunk full of it\n";
    let text = report.to_text();
    assert!(
        text.contains(&format!("heaviest mesh: mossholm:slab, {mesh}")),
        "{text}"
    );
    assert!(text.contains(&format!("  mesh: {mesh}")), "{text}");
    assert!(
        report
            .blocks
            .iter()
            .filter(|b| b.name != slab.name)
            .all(|b| b.box_faces.is_none())
    );
    assert_eq!(
        slab.properties,
        [PropertyReport {
            name: "half_cell".to_owned(),
            values: ["bottom", "top", "double", "north", "south", "east", "west"]
                .map(str::to_owned)
                .to_vec(),
            default: "bottom".to_owned(),
        }]
    );
    assert!(!report.blocks[0].declared_shapes, "air keeps its flags'");
}

#[test]
fn the_text_is_pinned() {
    let report = ContentReport::of_pack(&load_pack(&[AIR, LAMP, STONE]), None);
    let text = without_digests(&report);
    // The test's air keeps the default flags but `solid` (opaque, breakable, placeable).
    let expected = "\
content report, format 28
packs: mossholm 0.1.0
ids: 4 / 65536
block types: 3
item types: 0
bodies: 0
skies: 0
gauges: 0
recipes: 0
modes: 0
preimage: 298 / 4194304 bytes (shared 4, shape tables 35, tag table 1, item table 4, body table 2, screen table 1, sky table 2, gauge table 1, recipe table 4, mode table 2)
longest key: 24 / 96 bytes, mossholm:lamp[lit=false]
shape tables: 2 shapes, 0 footprints, 2 sets
texture layers: not checked

block mossholm:air
  defined in mossholm/blocks/air.ron
  states: 1
  ids: 1
  longest key: 12 bytes, mossholm:air
  preimage: 57 bytes
  shape sets: 1, from flags, digest <digest>
  support: none
  alias: core:air
  state 0 mossholm:air: OPAQUE BREAKABLE PLACEABLE; offers none on every face

block mossholm:lamp
  defined in mossholm/blocks/lamp.ron
  states: 2 = lit 2
  property lit: false true (default true)
  ids: 2
  longest key: 24 bytes, mossholm:lamp[lit=false]
  preimage: 124 bytes
  shape sets: 1, from flags, digest <digest>
  support: none
  alias: core:lamp
  state 1 mossholm:lamp[lit=false]: SOLID OPAQUE BREAKABLE; offers full on every face
  state 2 mossholm:lamp[lit=true]: SOLID OPAQUE BREAKABLE PLACEABLE; offers full on every face; emits light 15 10 5

block mossholm:stone
  defined in mossholm/blocks/stone.ron
  states: 1
  ids: 1
  longest key: 14 bytes, mossholm:stone
  preimage: 61 bytes
  shape sets: 1, from flags, digest <digest>
  support: none
  alias: core:stone
  state 3 mossholm:stone: SOLID OPAQUE BREAKABLE PLACEABLE; offers full on every face
";
    assert_eq!(text, expected);
    // Deterministic: the same files give the same text.
    assert_eq!(
        ContentReport::of_pack(&load_pack(&[STONE, LAMP, AIR]), None).to_text(),
        report.to_text()
    );
    // From a registry alone: no provenance, the rest unchanged.
    let bare: String = expected
        .replace("packs: mossholm 0.1.0", "packs: not recorded")
        .lines()
        .filter(|line| !line.starts_with("  defined in "))
        .map(|line| format!("{line}\n"))
        .collect();
    assert_eq!(
        without_digests(&ContentReport::new(&load(&[AIR, LAMP, STONE]), None)),
        bare
    );
}

#[test]
fn the_ron_form_reads_back_and_another_format_is_refused() {
    let report = ContentReport::of_packs(&crate::test_support::shipped(), None);
    let ron = report.to_ron().unwrap();
    assert!(!ron.contains('\r'));
    assert_eq!(ContentReport::from_ron(&ron).unwrap(), report);
    let other = ron.replacen(&format!("format: {REPORT_FORMAT},"), "format: 1,", 1);
    assert_ne!(other, ron);
    assert_eq!(
        ContentReport::from_ron(&other),
        Err(ReportError::Format { found: 1 })
    );
    // A format 1 file lacks the fields later formats added: its format is what is reported, not
    // a missing field.
    let old = ContentReport::from_ron("(format: 1, ids: 4, blocks: [(name: \"mossholm:air\")])");
    assert_eq!(old, Err(ReportError::Format { found: 1 }));
    assert!(
        old.unwrap_err()
            .to_string()
            .starts_with("report format 1, this build reads format 28: write a new one with --out")
    );
    assert!(matches!(
        ContentReport::from_ron("(format: 28)"),
        Err(ReportError::Parse(_))
    ));
    assert!(matches!(
        ContentReport::from_ron("(ids: 4)"),
        Err(ReportError::Parse(_))
    ));
}

#[test]
fn a_comparison_lists_each_edit_of_a_pack() {
    let plate = |height: u8| {
        format!(
            "(color: (1, 1, 1), components: [shape(collision: boxes([(0, 0, 0, 16, {height}, 16)]))])"
        )
    };
    let old_plate = plate(8);
    let old = ContentReport::new(
        &load(&[
            AIR,
            ("brick.ron", "(color: (1, 1, 1))"),
            ("granite.ron", "(color: (1, 1, 1))"),
            (
                "lamp.ron",
                r#"(color: (1, 1, 1), properties: { "power": int(0, 2) })"#,
            ),
            ("plate.ron", old_plate.as_str()),
            STONE,
        ]),
        None,
    );
    let new_plate = plate(4);
    let new = ContentReport::new(
        &load(&[
            AIR,
            ("brick.ron", "(breakable: false, color: (1, 1, 1))"),
            (
                "lamp.ron",
                r#"(color: (1, 1, 1), properties: { "power": int(0, 1) })"#,
            ),
            (
                "marble.ron",
                r#"(color: (1, 1, 1), aliases: ["mossholm:granite"])"#,
            ),
            ("plate.ron", new_plate.as_str()),
            STONE,
        ]),
        None,
    );
    let changes = compare_reports(&old, &new);
    let expected = [
        Change::Total {
            what: "ids",
            old: 8,
            new: 7,
        },
        Change::FlagsChanged {
            block: "mossholm:brick".to_owned(),
            states: 1,
        },
        Change::TypeRemoved {
            name: "mossholm:granite".to_owned(),
            claimed_by: Some("mossholm:marble".to_owned()),
        },
        Change::ValueRemoved {
            block: "mossholm:lamp".to_owned(),
            property: "power".to_owned(),
            value: "2".to_owned(),
            resolves_to: "0".to_owned(),
            through_alias: false,
        },
        Change::StatesChanged {
            block: "mossholm:lamp".to_owned(),
            old: 3,
            new: 2,
        },
        Change::TypeAdded {
            name: "mossholm:marble".to_owned(),
        },
        Change::ShapesChanged {
            block: "mossholm:plate".to_owned(),
        },
    ];
    for change in &expected {
        assert!(changes.contains(change), "{change:?} not in {changes:#?}");
    }
    // The lamp's states changed, not its shapes (each is compared with the one its key
    // names now).
    assert!(!changes.contains(&Change::ShapesChanged {
        block: "mossholm:lamp".to_owned()
    }));
    // Nothing about the blocks left alone, nor the new type's own aliases.
    assert!(
        changes
            .iter()
            .all(|c| !format!("{c}").contains("mossholm:stone")
                && !matches!(c, Change::AliasAdded { .. })),
        "{changes:#?}"
    );
    let text = render_changes(&changes);
    assert!(text.contains(
        "risk  mossholm:lamp: value removed: power=2; stored keys resolve to power=0, \
         the default, without an alias\n"
    ));
    assert!(text.contains(
        "note  block type removed: mossholm:granite; its rows resolve to mossholm:marble \
         through an alias\n"
    ));
    assert!(text.contains("risk  mossholm:plate: shapes changed"));
    assert!(text.contains("note  mossholm:brick: flags changed on 1 state(s)\n"));
    // Its flags changed, not its geometry.
    assert!(!changes.contains(&Change::ShapesChanged {
        block: "mossholm:brick".to_owned()
    }));
    // The removed type is claimed by an alias: no risk; without it, a risk.
    let unclaimed = Change::TypeRemoved {
        name: "mossholm:granite".to_owned(),
        claimed_by: None,
    };
    assert!(unclaimed.is_risk());
    assert_eq!(
        render_changes(&compare_reports(&new, &new)),
        "no change since the old report\n"
    );
}

#[test]
fn the_shipped_pack_reports_with_its_texture_layers() {
    let packs = crate::test_support::shipped();
    let registry = packs.registry.clone();
    let appearances = load_appearances(&[game_looks()], &registry).unwrap();
    let report = ContentReport::of_packs(&packs, Some(&appearances));
    assert_eq!(report.ids, registry.len());
    assert_eq!(
        report.preimage_bytes,
        encode_preimage(
            &registry,
            &packs.items,
            &packs.bodies,
            &packs.screens,
            &packs.skies,
            &packs.gauges.table(),
            &Default::default(),
            &packs.modes,
        )
        .len()
    );
    assert_eq!(report.items, packs.items.len());
    assert_eq!(report.bodies.len(), packs.bodies.iter().len());
    assert_eq!(report.skies.len(), packs.skies.iter().len());
    assert_eq!(report.gauges, packs.gauges.iter().len());
    let layers = report.texture_layers.unwrap();
    assert_eq!(
        layers,
        1 + appearances.textures.len() + appearances.overlaid.len() + appearances.replays.len()
    );
    assert!(layers <= MAX_TEXTURE_LAYERS);
    let log = report
        .blocks
        .iter()
        .find(|b| b.name == "mossholm_survival:oak_log")
        .unwrap();
    assert_eq!(log.states, 3);
    assert_eq!(log.properties[0].default, "y");
    let text = report.to_text();
    assert!(text.contains(&format!(
        "texture layers: {layers} / {MAX_TEXTURE_LAYERS}\n"
    )));
    // Provenance and per-state lines (O01-b).
    assert!(text.starts_with(
        "content report, format 28\npacks: mossholm 0.1.0, mossholm_survival 0.1.0\n"
    ));
    assert!(text.contains(
        "\nblock mossholm_survival:cobblestone_slab\n  defined in mossholm_survival/blocks/cobblestone_slab.ron\n"
    ));
    let bottom = registry
        .id_of("mossholm_survival:cobblestone_slab[half_cell=bottom]")
        .unwrap();
    assert!(
        text.contains(&format!(
            "  state {} mossholm_survival:cobblestone_slab[half_cell=bottom]: SOLID OPAQUE BREAKABLE \
             PLACEABLE; offers west footprint, east footprint, down full, up none, north \
             footprint, south footprint\n",
            bottom.0
        )),
        "{text}"
    );
    // Every type has its file and one line per state.
    for block in &report.blocks {
        let file = block.name.replacen(':', "/blocks/", 1) + ".ron";
        assert_eq!(block.defined_in.as_deref(), Some(file.as_str()));
        assert_eq!(block.state_details.len(), block.states, "{}", block.name);
    }
    // D12.2: built twice (another file order), the reports are equal and compare as no change.
    let mut reversed = GAME_BLOCK_FILES.to_vec();
    reversed.reverse();
    let again = ContentReport::of_packs(&shipped_with(&reversed).unwrap(), Some(&appearances));
    assert_eq!(again, report);
    assert!(compare_reports(&report, &again).is_empty());
}

/// ADR 0040: the report lists every tag with its members, and a comparison marks a block
/// leaving a tag, a tag removed and a support list narrowing as risks (what stood there may
/// fall at the next load); a block joining a tag is a note.
#[test]
fn tags_are_reported_and_a_member_leaving_is_a_risk() {
    let report = |game_tags: &str, peat: bool, on: &str| {
        let engine = [AIR];
        let mut blocks = vec![(
            "dirt.ron".to_owned(),
            format!(r#"(color: (1, 2, 3), tags: [{game_tags}])"#),
        )];
        if peat {
            blocks.push((
                "peat.ron".to_owned(),
                r#"(color: (1, 2, 3), tags: ["game:soil"])"#.to_owned(),
            ));
        }
        blocks.push((
            "flower.ron".to_owned(),
            format!(
                r#"(solid: false, opaque: false, color: (1, 2, 3),
                    components: [requires_support(side: below, on: [{on}])])"#
            ),
        ));
        let tags = [("soil.ron".to_owned(), "(description: \"Soil.\")".to_owned())];
        let game = r#"(id: "game", version: "1.0.0", api_version: 1,
                       depends: [(id: "mossholm", version: "^0.1")])"#;
        let packs = crate::blocks::load_packs(&[
            crate::blocks::PackSource {
                dir: ENGINE_DIR,
                manifest: ENGINE_MANIFEST,
                block_files: &engine.map(|(n, s)| (n.to_owned(), s.to_owned())),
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
                dir: "content/game",
                manifest: game,
                block_files: &blocks,
                tag_files: &tags,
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
        .unwrap();
        ContentReport::of_packs(&packs, None)
    };
    let old = report(r#""game:soil""#, true, r#""game:dirt", "game:peat""#);
    let text = old.to_text();
    assert!(
        text.contains(
            "\ntag game:soil\n  declared in game/tags/blocks/soil.ron\n  Soil.\n  members: game:dirt, game:peat\n"
        ),
        "{text}"
    );
    assert_eq!(
        ContentReport::from_ron(&old.to_ron().unwrap()).unwrap(),
        old
    );

    let new = report("", false, r#""game:dirt""#);
    let changes = compare_reports(&old, &new);
    let tag = changes
        .iter()
        .find(|c| matches!(c, Change::TagMembersChanged { .. }))
        .unwrap();
    assert_eq!(
        tag,
        &Change::TagMembersChanged {
            tag: "game:soil".into(),
            added: vec![],
            removed: vec!["game:dirt".into(), "game:peat".into()],
        }
    );
    assert!(tag.is_risk());
    assert!(new.to_text().contains("members: none (no block joins it"));
    let on = changes
        .iter()
        .find(|c| matches!(c, Change::SupportOnChanged { .. }))
        .unwrap();
    assert!(on.is_risk(), "{on}");
    assert_eq!(
        on.to_string(),
        "game:flower: stands on: game:dirt, game:peat -> game:dirt"
    );
    // Joining is a note; widening a list too.
    let back = compare_reports(&new, &old);
    assert!(
        back.iter()
            .all(|c| !c.is_risk() || matches!(c, Change::Total { .. })),
        "{back:?}"
    );
}

/// ADR 0042: a light changed on a state is a note, never a risk: light is derived.
#[test]
fn a_light_changed_is_a_note() {
    let old = ContentReport::of_pack(&load_pack(&[AIR, LAMP, STONE]), None);
    let brighter = LAMP.1.replace("light(level: 15,", "light(level: 12,");
    assert_ne!(brighter, LAMP.1);
    let new = ContentReport::of_pack(
        &load_pack(&[AIR, ("lamp.ron", brighter.as_str()), STONE]),
        None,
    );
    let changes = compare_reports(&old, &new);
    assert_eq!(
        changes,
        [Change::LightChanged {
            block: "mossholm:lamp".to_owned(),
            states: 1,
        }]
    );
    assert!(!changes[0].is_risk());
}

/// So is what it takes from the light entering it, printed on the state's line.
#[test]
fn a_dampening_changed_is_a_note() {
    let old = ContentReport::of_pack(&load_pack(&[AIR, LAMP, STONE]), None);
    let shaded = LAMP.1.replace(
        "[light(level: 15, color: (255, 170, 90))]",
        "[light(level: 15, color: (255, 170, 90)), dampens(level: 2, red: 0)]",
    );
    assert_ne!(shaded, LAMP.1);
    let new = ContentReport::of_pack(
        &load_pack(&[AIR, ("lamp.ron", shaded.as_str()), STONE]),
        None,
    );
    assert!(
        new.to_text()
            .contains("; emits light 15 10 5; dampens light 0 2 2\n")
    );
    let changes = compare_reports(&old, &new);
    // Three bytes for each of its two states, then the change itself.
    assert_eq!(
        changes,
        [
            Change::Total {
                what: "preimage bytes",
                old: 298,
                new: 304,
            },
            Change::LightChanged {
                block: "mossholm:lamp".to_owned(),
                states: 1,
            }
        ]
    );
    assert!(!changes[1].is_risk());
}

/// What a block leaves in its place is printed, and a change of it is a note.
#[test]
fn what_a_block_leaves_is_a_note() {
    let old = ContentReport::of_pack(&load_pack(&[AIR, LAMP, STONE]), None);
    let leaving = LAMP.1.replace(
        r#"default: { "lit": "true" },"#,
        r#"default: { "lit": "true" }, components: [becomes(on_break: "mossholm:stone")],"#,
    );
    assert_ne!(leaving, LAMP.1);
    let new = ContentReport::of_pack(
        &load_pack(&[AIR, ("lamp.ron", leaving.as_str()), STONE]),
        None,
    );
    assert!(new.to_text().contains("  leaves: broken mossholm:stone\n"));
    let changes = compare_reports(&old, &new);
    // Three options, a name of fourteen bytes with its length, and whether it keeps.
    assert_eq!(
        changes,
        [
            Change::Total {
                what: "preimage bytes",
                old: 298,
                new: 317,
            },
            Change::LeavesChanged {
                block: "mossholm:lamp".to_owned(),
                old: None,
                new: Some("broken mossholm:stone".to_owned()),
            }
        ]
    );
    assert_eq!(
        changes[1].to_string(),
        "mossholm:lamp: leaves nothing -> broken mossholm:stone"
    );
    assert!(!changes[1].is_risk());
}

/// ADR 0056: where the cells of a block lie is printed, and a change of it is a risk, since the
/// ones placed before miss a part; how it is placed is a note.
#[test]
fn the_cells_of_a_block_changed_are_a_risk() {
    let tall = |component: &str| {
        let src = format!("(color: (1, 1, 1), components: [{component}])");
        ContentReport::of_pack(&load_pack(&[AIR, STONE, ("tall.ron", src.as_str())]), None)
    };
    let up = tall("multi_cell(cells: [(0, 1, 0)])");
    let placing = "part 0, the others over air and replaceable blocks";
    assert!(
        up.to_text()
            .contains(&format!("  other cells: (0, 1, 0); placed by {placing}\n"))
    );
    assert_eq!(ContentReport::from_ron(&up.to_ron().unwrap()).unwrap(), up);
    let aside = compare_reports(&up, &tall("multi_cell(cells: [(1, 0, 0)])"));
    let moved = Change::CellsChanged {
        block: "mossholm:tall".to_owned(),
        old: vec![[0, 1, 0]],
        new: vec![[1, 0, 0]],
    };
    assert_eq!(aside, [moved]);
    assert!(aside[0].is_risk());
    assert_eq!(
        aside[0].to_string(),
        "mossholm:tall: other cells (0, 1, 0) -> (1, 0, 0); those placed before break when loaded"
    );
    // Told once: a block of one cell is placed by nothing in particular.
    let single = compare_reports(&up, &tall("light(level: 1)"));
    assert!(
        single
            .iter()
            .any(|change| matches!(change, Change::CellsChanged { new, .. } if new.is_empty()))
    );
    assert!(
        !single
            .iter()
            .any(|change| matches!(change, Change::PlacingChanged { .. }))
    );
    let either = compare_reports(
        &up,
        &tall("multi_cell(cells: [(0, 1, 0)], anchors: [0, 1], replaces: false)"),
    );
    // One more part tried: a byte.
    assert_eq!(either.len(), 2);
    assert_eq!(
        either[1].to_string(),
        format!("mossholm:tall: placed by {placing} -> part 0 then 1, the others over air alone")
    );
    assert!(!either[1].is_risk());
}

/// Review of T1: a sky cap changed is a note (light is derived), and the cap is printed, so
/// `--against` sees a change that moves the content hash.
#[test]
fn a_sky_cap_changed_is_a_note() {
    // A per-type component: the root list.
    let capped = LAMP.1.replace(
        r#"default: { "lit": "true" },"#,
        r#"default: { "lit": "true" }, components: [sky_cap(level: 9)],"#,
    );
    assert_ne!(capped, LAMP.1);
    let old = ContentReport::of_pack(&load_pack(&[AIR, LAMP, STONE]), None);
    let new = ContentReport::of_pack(
        &load_pack(&[AIR, ("lamp.ron", capped.as_str()), STONE]),
        None,
    );
    assert!(new.to_text().contains("  sky cap: 9\n"));
    let changes = compare_reports(&old, &new);
    // The cap's byte in the preimage, then the cap itself.
    assert_eq!(
        changes,
        [
            Change::Total {
                what: "preimage bytes",
                old: 298,
                new: 299,
            },
            Change::SkyCapChanged {
                block: "mossholm:lamp".to_owned(),
                old: None,
                new: Some(9),
            }
        ]
    );
    assert!(!changes[1].is_risk());
    assert_eq!(changes[1].to_string(), "mossholm:lamp: sky cap none -> 9");
}

/// A type becoming branching is printed with its `solid_from` and noted
/// (its stored rows take radius 8, the cube they were), the report reads back with it, and a
/// changed `solid_from` is a note beside the shapes' risk it brings.
#[test]
fn a_branching_changed_is_a_note() {
    const VINE: (&str, &str) = ("vine.ron", "(color: (1, 1, 1))");
    let branching = "(color: (1, 1, 1), components: [branching(solid_from: 3)])";
    let old = ContentReport::of_pack(&load_pack(&[AIR, STONE, VINE]), None);
    let new = ContentReport::of_pack(&load_pack(&[AIR, STONE, ("vine.ron", branching)]), None);
    assert!(
        new.to_text()
            .contains("  branching: collides from radius 3\n")
    );
    assert_eq!(
        ContentReport::from_ron(&new.to_ron().unwrap()).unwrap(),
        new
    );
    let changes = compare_reports(&old, &new);
    let change = changes
        .iter()
        .find(|change| matches!(change, Change::BranchingChanged { .. }))
        .unwrap();
    assert_eq!(
        change,
        &Change::BranchingChanged {
            block: "mossholm:vine".to_owned(),
            old: None,
            new: Some(3),
        }
    );
    assert!(!change.is_risk());
    assert_eq!(
        change.to_string(),
        "mossholm:vine: branching none -> collides from radius 3"
    );
    // Thinner branches that collided no longer do: the shapes change under placed blocks.
    let later = ContentReport::of_pack(
        &load_pack(&[
            AIR,
            STONE,
            (
                "vine.ron",
                "(color: (1, 1, 1), components: [branching(solid_from: 5)])",
            ),
        ]),
        None,
    );
    let changes = compare_reports(&new, &later);
    assert!(
        changes.iter().any(
            |change| matches!(change, Change::CollisionChanged { states: 2, .. })
                && change.is_risk()
        ),
        "{changes:#?}"
    );
    assert!(changes.contains(&Change::BranchingChanged {
        block: "mossholm:vine".to_owned(),
        old: Some(3),
        new: Some(5),
    }));
}

/// Audit 2, COMPOSANTS-05: what the server alone reads is reported too. Each edit below was "no
/// change since the old report" before, or was said to change shapes.
#[test]
fn a_component_only_the_server_reads_is_compared() {
    let report = |components: &str| {
        let block = format!(
            r#"(color: (1, 1, 1), properties: {{ "lit": bool, "age": int(0, 2) }},
                components: [{components}])"#
        );
        let mut files: Vec<(&str, &str)> = GAME_BLOCK_FILES.to_vec();
        files.push(("probe.ron", &block));
        ContentReport::of_packs(&shipped_with(&files).unwrap(), None)
    };
    let changed = |old: &str, new: &str| -> Vec<String> {
        let (old, new) = (report(old), report(new));
        let changes = compare_reports(&old, &new);
        assert!(
            changes.iter().all(|change| !change.is_risk()),
            "{changes:?}"
        );
        changes.iter().map(ToString::to_string).collect()
    };
    let probe = "mossholm_survival:probe: component";
    assert_eq!(changed("falls()", ""), [format!("{probe} falls removed")]);
    assert_eq!(changed("", "falls()"), [format!("{probe} falls added")]);
    assert_eq!(
        changed(
            r#"script(id: "mossholm_survival:a", params: { "every": 2 })"#,
            "script( // Slower.\n id: \"mossholm_survival:a\", params: { \"every\": 3 }, )",
        ),
        [format!(
            r#"{probe} script: script(id: "mossholm_survival:a", params: {{"every": 2}}) -> script(id: "mossholm_survival:a", params: {{"every": 3}})"#
        )]
    );
    // Long texts are cut to what differs.
    let timed = |minutes: u8| {
        format!(
            r#"timed(property: "age", stages: [min(4), min({minutes})], needs: [sky_open], on_complete: stops)"#
        )
    };
    let said = changed(&timed(5), &timed(50));
    assert_eq!(said.len(), 1, "{said:?}");
    assert!(
        said[0].starts_with(&format!("{probe} timed: ...")) && said[0].contains("min(50)"),
        "{said:?}"
    );
    // The answer to a press is no shape.
    assert_eq!(
        changed(
            r#"interact(property: "lit", action: toggle, sneaking: either)"#,
            r#"interact(property: "lit", action: toggle, sneaking: required)"#,
        ),
        [format!(
            r#"{probe} interact: interact(property: "lit", action: toggle, sneaking: either) -> interact(property: "lit", action: toggle, sneaking: required)"#
        )]
    );
    // Comments and layout say nothing.
    assert!(changed("falls()", "\n    // Loose.\n    falls( ),\n").is_empty());
}

/// Value by value, in the author's units; another value of the same length changes no total.
#[test]
fn what_a_body_says_is_written_and_compared() {
    let with = |height: i32, more: Option<&str>, players| {
        let body = crate::bodies::Body {
            height: Some(height),
            ..Default::default()
        };
        let mut bodies = vec![("a:a".to_owned(), body)];
        bodies.extend(more.map(|name| (name.to_owned(), crate::bodies::Body::default())));
        let mut packs = crate::test_support::shipped();
        packs.bodies = PackBodies::new(bodies, players).unwrap();
        ContentReport::of_packs(&packs, None)
    };
    let (old, new) = (with(4096, None, None), with(4097, None, None));
    assert!(new.to_text().contains("\nbody a:a\n  height: 1.0002\n"));
    assert_eq!(old.preimage_bytes, new.preimage_bytes);
    let changes = compare_reports(&old, &new);
    assert_eq!(
        changes,
        [Change::BodyChanged {
            body: "a:a".to_owned(),
            value: "height".to_owned(),
            old: Some("1".to_owned()),
            new: Some("1.0002".to_owned()),
        }]
    );
    assert!(!changes[0].is_risk());
    assert_eq!(changes[0].to_string(), "a:a: height 1 -> 1.0002");

    let more = with(4096, Some("a:b"), Some(1));
    assert!(
        more.to_text()
            .contains("\nbody a:b\n  the players' body\n  the engine's own in everything\n")
    );
    let told = |old, new| -> Vec<String> {
        let changes = compare_reports(old, new);
        // The first is the preimage's size.
        changes.iter().skip(1).map(ToString::to_string).collect()
    };
    assert_eq!(
        told(&old, &more),
        ["players' body: the engine's -> a:b", "body added: a:b"]
    );
    assert_eq!(
        told(&more, &old),
        ["players' body: a:b -> the engine's", "body removed: a:b"]
    );
}

/// As the bodies: value by value, and which one worlds have.
#[test]
fn what_a_sky_says_is_written_and_compared() {
    let with = |starts_at: u16, world| {
        let rules = crate::skies::SkyRules {
            starts_at,
            ..Default::default()
        };
        let mut packs = crate::test_support::shipped();
        packs.skies = PackSkies::new(vec![("a:a".to_owned(), rules)], world).unwrap();
        ContentReport::of_packs(&packs, None)
    };
    let (old, new) = (with(12_000, None), with(13_500, Some(0)));
    let text = new.to_text();
    assert!(text.contains("\nsky a:a\n  the sky of worlds\n  starts_at: 13.5\n"));
    let changes = compare_reports(&old, &new);
    let told: Vec<String> = changes.iter().map(ToString::to_string).collect();
    assert_eq!(
        told[1..],
        ["worlds' sky: none -> a:a", "a:a: starts_at 12 -> 13.5"]
    );
    assert!(!changes.iter().any(Change::is_risk));
    let mut without = new.clone();
    without.skies.clear();
    let told: Vec<String> = (compare_reports(&new, &without).iter())
        .map(ToString::to_string)
        .collect();
    assert_eq!(told, ["worlds' sky: a:a -> none", "sky removed: a:a"]);
}

/// The blocks of the engine pack and `file`, compared with those and `later`.
fn compared(file: (&str, &str), later: (&str, &str)) -> Vec<Change> {
    let report = |file| ContentReport::of_pack(&load_pack(&[AIR, STONE, file]), None);
    let (old, new) = (report(file), report(later));
    assert_eq!(
        ContentReport::from_ron(&new.to_ron().unwrap()).unwrap(),
        new
    );
    compare_reports(&old, &new)
        .into_iter()
        .filter(|change| !matches!(change, Change::Total { .. } | Change::LongestKey { .. }))
        .collect()
}

/// The lines of `changes`, each marked as the report does.
fn marked(changes: &[Change]) -> Vec<String> {
    render_changes(changes)
        .lines()
        .skip(1)
        .map(str::to_owned)
        .collect()
}

/// A property renamed with its alias is no risk and changes no state; without it, its values are lost.
#[test]
fn a_property_renamed_is_no_risk_when_its_alias_says_so() {
    let door = |property: &str, aliases: &str| {
        format!(
            r#"(color: (1, 1, 1), properties: {{ "{property}": bool }}, {aliases}
                permutations: [(when: {{ "{property}": true }}, components: [light(level: 3)])])"#
        )
    };
    let old = door("open", "");
    let new = door("opened", r#"property_aliases: { "open": "opened" },"#);
    assert_eq!(
        marked(&compared(("door.ron", &old), ("door.ron", &new))),
        ["note  mossholm:door: property renamed: open -> opened; stored keys keep its value"]
    );
    let report = ContentReport::of_pack(&load_pack(&[AIR, ("door.ron", &new)]), None);
    assert!(
        report
            .to_text()
            .contains("  property alias: open -> opened\n")
    );
    // Both are placed closed, and one of them was open.
    assert_eq!(
        marked(&compared(
            ("door.ron", &old),
            ("door.ron", &door("opened", ""))
        )),
        [
            "note  mossholm:door: property added: opened; stored keys take its default false",
            "risk  mossholm:door: property removed: open; stored keys lose its value",
            "note  mossholm:door: 1 state(s) fewer among those placed: mossholm:door[open=false] \
             is mossholm:door[opened=false] now",
            "note  mossholm:door: light changed on 1 state(s)",
        ]
    );
    // The next version forgets the oldest name: worlds not opened since lose it.
    assert_eq!(
        marked(&compared(
            ("door.ron", &new),
            ("door.ron", &door("opened", ""))
        )),
        ["risk  mossholm:door: property alias removed: open; keys that write it lose its value"]
    );
}

/// A block renamed is compared with the one that claims it, state by state.
#[test]
fn a_renamed_block_is_compared_with_the_one_that_claims_it() {
    let plate = |height: u8, alias: &str| {
        format!(
            r#"(color: (1, 1, 1), aliases: [{alias}], properties: {{ "wet": bool }}, components: [
                shape(collision: boxes([(0, 0, 0, 16, 8, 16)]))], permutations: [(when: {{ "wet": true }},
                components: [shape(collision: boxes([(0, 0, 0, 16, {height}, 16)]))])])"#
        )
    };
    let claims = r#""mossholm:plate", "core:plate""#;
    let old = plate(8, "");
    let same = compared(("plate.ron", &old), ("tile.ron", &plate(8, claims)));
    assert_eq!(
        marked(&same),
        [
            "note  block type removed: mossholm:plate; its rows resolve to mossholm:tile through \
             an alias",
            "note  block type added: mossholm:tile",
        ]
    );
    let lower = compared(("plate.ron", &old), ("tile.ron", &plate(4, claims)));
    let block = "mossholm:tile (was mossholm:plate)".to_owned();
    assert!(
        lower.contains(&Change::CollisionChanged {
            block: block.clone(),
            states: 1,
            first: "mossholm:plate[wet=true]".to_owned(),
        }),
        "{lower:#?}"
    );
    assert!(lower.iter().any(Change::is_risk));
    // The names the old one answered to are to be claimed too.
    let forgets = compared(
        ("plate.ron", &old),
        ("tile.ron", &plate(8, r#""mossholm:plate""#)),
    );
    assert!(forgets.contains(&Change::AliasRemoved {
        block,
        alias: "core:plate".to_owned(),
    }));
}

/// A former value that comes to another one than it did is a risk; one that follows its target is not.
#[test]
fn an_alias_that_moves_is_a_risk() {
    let lamp = |values: &str, pink: &str, more: &str| {
        format!(
            r#"(color: (1, 1, 1), properties: {{ "tint": enum([{values}]), "lit": bool, "wet": bool }},
                value_aliases: {{ "tint": {{ "pink": "{pink}"{more} }} }})"#
        )
    };
    let old = lamp(r#""red", "blue""#, "red", "");
    let moved = compared(
        ("lamp.ron", &old),
        ("lamp.ron", &lamp(r#""red", "blue""#, "blue", "")),
    );
    assert_eq!(
        marked(&moved),
        ["risk  mossholm:lamp: alias moved: tint=pink came to red, and comes to blue now"]
    );
    // The value it came to is gone, and comes to the same one.
    let follows = lamp(r#""green", "blue""#, "blue", r#", "red": "blue""#);
    let followed = compared(("lamp.ron", &old), ("lamp.ron", &follows));
    assert!(!followed.iter().any(Change::is_risk), "{followed:#?}");
    // The same of a property.
    let named = |target: &str| {
        old.replace(
            "value_aliases",
            &format!(r#"property_aliases: {{ "on": "{target}" }}, value_aliases"#),
        )
    };
    let moved = compared(("lamp.ron", &named("lit")), ("lamp.ron", &named("wet")));
    assert_eq!(
        marked(&moved),
        ["risk  mossholm:lamp: alias moved: on came to lit, and comes to wet now"]
    );
}

/// A value alias taken away is a risk, unless the value is back.
#[test]
fn a_value_alias_removed_is_a_risk() {
    let lamp = |values: &str, aliases: &str| {
        format!(
            r#"(color: (1, 1, 1), properties: {{ "tint": enum([{values}]) }},
                value_aliases: {{ {aliases} }})"#
        )
    };
    let old = lamp(r#""red", "blue""#, r#""tint": { "pink": "red" }"#);
    let removed = |later: &str| {
        compared(("lamp.ron", &old), ("lamp.ron", later))
            .iter()
            .any(|change| matches!(change, Change::ValueAliasRemoved { .. }) && change.is_risk())
    };
    assert!(removed(&lamp(r#""red", "blue""#, "")));
    assert!(!removed(&lamp(r#""red", "blue", "pink""#, "")));
}

/// Less room in a block is a risk that says how much is over, more is a note, and none left leaves what was
/// there out of reach.
#[test]
fn a_smaller_store_says_what_is_over() {
    let report = |components: &str| {
        let block =
            format!("(color: (1, 1, 1), components: [push(reaction: stays), {components}])");
        let mut files: Vec<(&str, &str)> = GAME_BLOCK_FILES.to_vec();
        files.push(("probe.ron", &block));
        ContentReport::of_packs(&shipped_with(&files).unwrap(), None)
    };
    let changed = |old: &str, new: &str| -> Vec<String> {
        let changes = compare_reports(&report(old), &report(new));
        let stores = changes
            .iter()
            .filter(|change| matches!(change, Change::CapacityChanged { .. }))
            .cloned()
            .collect::<Vec<_>>();
        marked(&stores)
    };
    let (large, small) = ("reservoir(holds: 8000)", "reservoir(holds: 4000)");
    let probe = "mossholm_survival:probe";
    assert_eq!(
        changed(large, small),
        [format!(
            "risk  {probe}: reservoir: 8000 -> 4000 thousandths of a source; a full one keeps 4000 \
             too many, and takes no more before it has room"
        )]
    );
    assert_eq!(
        changed(small, large),
        [format!(
            "note  {probe}: reservoir: 4000 -> 8000 thousandths of a source"
        )]
    );
    assert_eq!(
        changed(small, ""),
        [format!(
            "risk  {probe}: reservoir: 4000 -> none thousandths of a source; what those placed hold \
             stays stored, out of reach"
        )]
    );
    let chest = r#"interact(action: use), container(screen: "mossholm_survival:chest")"#;
    let dropper = r#"interact(action: use), container(screen: "mossholm_survival:dropper")"#;
    let slots = |components: &str| {
        let report = report(components);
        let probe = report.blocks.iter().find(|block| block.name == probe);
        probe.unwrap().slots.unwrap()
    };
    let (many, few) = (slots(chest), slots(dropper));
    assert!(many > few, "{many} {few}");
    assert_eq!(
        changed(chest, dropper),
        [format!(
            "risk  {probe}: container: {many} -> {few} slots; what lies in the last {} is kept and \
             not shown, until the block is broken",
            many - few
        )]
    );
}
