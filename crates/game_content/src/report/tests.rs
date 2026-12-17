//! The content report on small hand-written packs and on the shipped one: the preimage bytes
//! add up to the encoder's, states are the product of the properties, the text is pinned, the
//! RON form reads back, and a comparison lists each edit of a pack.

use game_voxel::{BlockId, BlockNameRow, BlockRegistry};

use super::*;
use crate::test_support::{
    CORE_APPEARANCE_FILES, CORE_BLOCK_FILES, CORE_DIR, CORE_MANIFEST, CORE_TEXTURE_FILES,
};
use crate::{assign_block_ids, encode_preimage, load_core_appearances, load_core_pack};

const AIR: (&str, &str) = ("air.ron", "(solid: false, color: (0, 0, 0))");
const STONE: (&str, &str) = ("stone.ron", "(color: (1, 1, 1))");
const LAMP: (&str, &str) = (
    "lamp.ron",
    r#"(color: (1, 1, 1), properties: { "lit": bool }, default: { "lit": "true" })"#,
);

fn load(files: &[(&str, &str)]) -> BlockRegistry {
    load_core_pack(CORE_DIR, CORE_MANIFEST, files).unwrap()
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
            r#"(color: (1, 1, 1), properties: { "age": int(0, 3), "lit": bool })"#,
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
    let report = ContentReport::new(&load(&[AIR, LAMP, STONE]), None);
    let mut text = report.to_text();
    for block in &report.blocks {
        assert_eq!(block.shapes_digest.len(), 12);
        text = text.replace(&block.shapes_digest, "<digest>");
    }
    let expected = "\
content report, format 1
ids: 4 / 65536
block types: 3
preimage: 212 / 4194304 bytes (shared 4, shape tables 29)
longest key: 24 / 96 bytes, mossholm:lamp[lit=false]
shape tables: 2 shapes, 0 footprints, 2 sets
texture layers: not checked

block mossholm:air
  states: 1
  ids: 1
  longest key: 12 bytes, mossholm:air
  preimage: 38 bytes
  shape sets: 1, from flags, digest <digest>
  support: none
  alias: core:air

block mossholm:lamp
  states: 2 = lit 2
  property lit: false true (default true)
  ids: 2
  longest key: 24 bytes, mossholm:lamp[lit=false]
  preimage: 99 bytes
  shape sets: 1, from flags, digest <digest>
  support: none
  alias: core:lamp

block mossholm:stone
  states: 1
  ids: 1
  longest key: 14 bytes, mossholm:stone
  preimage: 42 bytes
  shape sets: 1, from flags, digest <digest>
  support: none
  alias: core:stone
";
    assert_eq!(text, expected);
    // Deterministic: the same files give the same text.
    assert_eq!(
        ContentReport::new(&load(&[STONE, LAMP, AIR]), None).to_text(),
        report.to_text()
    );
}

#[test]
fn the_ron_form_reads_back_and_another_format_is_refused() {
    let report = ContentReport::new(&load(CORE_BLOCK_FILES), None);
    let ron = report.to_ron().unwrap();
    assert!(!ron.contains('\r'));
    assert_eq!(ContentReport::from_ron(&ron).unwrap(), report);
    let other = ron.replacen("format: 1,", "format: 2,", 1);
    assert_eq!(
        ContentReport::from_ron(&other),
        Err(ReportError::Format { found: 2 })
    );
    assert!(matches!(
        ContentReport::from_ron("(format: 1)"),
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
            old: 7,
            new: 6,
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
    let registry = load(CORE_BLOCK_FILES);
    let appearances = load_core_appearances(
        CORE_DIR,
        &registry,
        CORE_APPEARANCE_FILES,
        CORE_TEXTURE_FILES,
    )
    .unwrap();
    let report = ContentReport::new(&registry, Some(&appearances));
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
    assert_eq!(log.states, 3);
    assert_eq!(log.properties[0].default, "y");
    assert!(
        report
            .to_text()
            .contains(&format!("texture layers: {layers} / 256\n"))
    );
}
