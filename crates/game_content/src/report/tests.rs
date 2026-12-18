//! The content report on small hand-written packs and on the shipped one: the preimage bytes
//! add up to the encoder's, states are the product of the properties, the text is pinned (with
//! its provenance and per-state lines), the RON form reads back, and a comparison lists each
//! edit of a pack.

use game_voxel::{BlockId, BlockNameRow, BlockRegistry};

use super::*;
use crate::test_support::{
    CORE_APPEARANCE_FILES, CORE_BLOCK_FILES, CORE_DIR, CORE_MANIFEST, CORE_TEXTURE_FILES,
};
use crate::{
    LoadedPack, assign_block_ids, encode_preimage, load_core_appearances, load_core_pack,
    load_core_pack_with_sources,
};

const AIR: (&str, &str) = ("air.ron", "(solid: false, color: (0, 0, 0))");
// Without halves (ADR 0036): these tests pin the report of small packs, not halves.
const STONE: (&str, &str) = ("stone.ron", "(color: (1, 1, 1), halves: false)");
const LAMP: (&str, &str) = (
    "lamp.ron",
    r#"(color: (1, 1, 1), halves: false, properties: { "lit": bool }, default: { "lit": "true" })"#,
);

fn load(files: &[(&str, &str)]) -> BlockRegistry {
    load_core_pack(CORE_DIR, CORE_MANIFEST, files).unwrap()
}

/// [`load`] with the manifest and each type's file.
fn load_pack(files: &[(&str, &str)]) -> LoadedPack {
    load_core_pack_with_sources(CORE_DIR, CORE_MANIFEST, files).unwrap()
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
    assert_eq!(report.preimage_bytes, encode_preimage(registry).len());
    let blocks: usize = report.blocks.iter().map(|b| b.preimage_bytes).sum();
    assert_eq!(
        report.shared_bytes + report.untyped_bytes + report.shape_table_bytes + blocks,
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
            "(color: (1, 1, 1), components: [slab, shape(collision: boxes([(0, 0, 0, 16, 8, 16)]))])",
        ),
        STONE,
    ]);
    let report = assert_attributed(&shaped);
    assert!(report.footprints > 0, "{report:?}");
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
    // The shipped pack.
    assert_attributed(&load(CORE_BLOCK_FILES));
}

#[test]
fn states_are_the_product_of_the_properties_and_the_longest_key_is_kept() {
    let registry = load(&[
        AIR,
        (
            "crop.ron",
            r#"(color: (1, 1, 1), halves: false, properties: { "age": int(0, 3), "lit": bool })"#,
        ),
        (
            "slab.ron",
            "(color: (1, 1, 1), components: [slab, shape(collision: boxes([(0, 0, 0, 16, 8, 16)]))])",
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
    assert_eq!(report.longest_key, crop.longest_key);
    assert!(report.to_text().contains("  states: 8 = age 4 x lit 2\n"));
    let slab = report
        .blocks
        .iter()
        .find(|b| b.name == "mossholm:slab")
        .unwrap();
    assert_eq!(slab.states, 3);
    assert!(slab.declared_shapes);
    // Bottom, top, and the double slab's full cube.
    assert_eq!(slab.shape_sets, 3);
    assert_eq!(
        slab.properties,
        [PropertyReport {
            name: "slab".to_owned(),
            values: ["bottom", "top", "double"].map(str::to_owned).to_vec(),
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
content report, format 3
packs: mossholm 0.1.0 (single-pack loader: no load order)
ids: 4 / 65536
block types: 3
preimage: 219 / 4194304 bytes (shared 4, shape tables 33)
longest key: 24 / 96 bytes, mossholm:lamp[lit=false]
shape tables: 2 shapes, 0 footprints, 2 sets
texture layers: not checked

block mossholm:air
  defined in mossholm/blocks/air.ron
  states: 1
  ids: 1
  longest key: 12 bytes, mossholm:air
  preimage: 39 bytes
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
  preimage: 100 bytes
  shape sets: 1, from flags, digest <digest>
  support: none
  alias: core:lamp
  state 1 mossholm:lamp[lit=false]: SOLID OPAQUE BREAKABLE; offers full on every face
  state 2 mossholm:lamp[lit=true]: SOLID OPAQUE BREAKABLE PLACEABLE; offers full on every face

block mossholm:stone
  defined in mossholm/blocks/stone.ron
  states: 1
  ids: 1
  longest key: 14 bytes, mossholm:stone
  preimage: 43 bytes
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
        .replace(
            "packs: mossholm 0.1.0 (single-pack loader: no load order)",
            "packs: not recorded",
        )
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
    let report = ContentReport::of_pack(&load_pack(CORE_BLOCK_FILES), None);
    let ron = report.to_ron().unwrap();
    assert!(!ron.contains('\r'));
    assert_eq!(ContentReport::from_ron(&ron).unwrap(), report);
    let other = ron.replacen("format: 3,", "format: 1,", 1);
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
            .starts_with("report format 1, this build reads format 3: write a new one with --out")
    );
    assert!(matches!(
        ContentReport::from_ron("(format: 3)"),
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
            ("brick.ron", "(color: (1, 1, 1), halves: false)"),
            ("granite.ron", "(color: (1, 1, 1), halves: false)"),
            (
                "lamp.ron",
                r#"(color: (1, 1, 1), halves: false, properties: { "power": int(0, 2) })"#,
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
            (
                "brick.ron",
                "(breakable: false, color: (1, 1, 1), halves: false)",
            ),
            (
                "lamp.ron",
                r#"(color: (1, 1, 1), halves: false, properties: { "power": int(0, 1) })"#,
            ),
            (
                "marble.ron",
                r#"(color: (1, 1, 1), halves: false, aliases: ["mossholm:granite"])"#,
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
    // The lamp's states changed, not its shapes (states are compared one by one only when
    // their number is kept).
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
    let pack = load_pack(CORE_BLOCK_FILES);
    let registry = pack.registry.clone();
    let appearances = load_core_appearances(
        CORE_DIR,
        &registry,
        CORE_APPEARANCE_FILES,
        CORE_TEXTURE_FILES,
    )
    .unwrap();
    let report = ContentReport::of_pack(&pack, Some(&appearances));
    assert_eq!(report.ids, registry.len());
    assert_eq!(report.preimage_bytes, encode_preimage(&registry).len());
    let layers = report.texture_layers.unwrap();
    assert_eq!(
        layers,
        1 + appearances.textures.len() + appearances.overlaid.len()
    );
    assert!(layers <= MAX_TEXTURE_LAYERS);
    let log = report
        .blocks
        .iter()
        .find(|b| b.name == "mossholm:oak_log")
        .unwrap();
    // Three axes, each whole or one of six halves (ADR 0036).
    assert_eq!(log.states, 21);
    assert_eq!(log.properties[0].default, "y");
    assert_eq!(log.properties[1].name, "part");
    assert_eq!(log.properties[1].default, "whole");
    let text = report.to_text();
    assert!(text.contains(&format!("texture layers: {layers} / 256\n")));
    // Provenance and per-state lines (O01-b).
    assert!(text.starts_with(
        "content report, format 3\npacks: mossholm 0.1.0 (single-pack loader: no load order)\n"
    ));
    assert!(text.contains(
        "\nblock mossholm:cobblestone_slab\n  defined in mossholm/blocks/cobblestone_slab.ron\n"
    ));
    let bottom = registry
        .id_of("mossholm:cobblestone_slab[slab=bottom]")
        .unwrap();
    assert!(
        text.contains(&format!(
            "  state {} mossholm:cobblestone_slab[slab=bottom]: SOLID OPAQUE BREAKABLE \
             PLACEABLE; offers west footprint, east footprint, down full, up none, north \
             footprint, south footprint\n",
            bottom.0
        )),
        "{text}"
    );
    // Every type has its file and one line per state.
    for block in &report.blocks {
        let file = block.name.replacen("mossholm:", "mossholm/blocks/", 1) + ".ron";
        assert_eq!(block.defined_in.as_deref(), Some(file.as_str()));
        assert_eq!(block.state_details.len(), block.states, "{}", block.name);
    }
    // D12.2: built twice (another file order), the reports are equal and compare as no change.
    let mut reversed = CORE_BLOCK_FILES.to_vec();
    reversed.reverse();
    let again = ContentReport::of_pack(&load_pack(&reversed), Some(&appearances));
    assert_eq!(again, report);
    assert!(compare_reports(&report, &again).is_empty());
}
