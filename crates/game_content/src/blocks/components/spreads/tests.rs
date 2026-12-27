//! What a `spreads` is read as, and what a pack is told of one that could not be.

use super::*;
use crate::test_support::{GAME_BLOCK_FILES, shipped_with};

/// The shipped packs, with these blocks of the game's.
fn with(blocks: &[(&str, &str)]) -> Result<crate::blocks::LoadedPacks, crate::LoadError> {
    let mut files = GAME_BLOCK_FILES.to_vec();
    files.extend(blocks);
    files.sort_unstable();
    shipped_with(&files)
}

/// A block with this `spreads`, on its third line.
fn cover(spreads: &str) -> String {
    format!(
        "(color: (1, 1, 1), components: [\n  orientable(family: horizontal),\n  \
         spreads({spreads}),\n])"
    )
}

/// The covers of the packs, `mossholm_survival:one` among them with this `spreads`.
fn read(spreads: &str) -> Spreads {
    let loaded = with(&[("one.ron", &cover(spreads))]);
    loaded
        .unwrap_or_else(|error| panic!("{error}"))
        .rules
        .spreads
}

/// That of `mossholm_survival:one`.
fn rule(spreads: &str) -> SpreadRule {
    let mut all = read(spreads);
    all.types.remove("mossholm_survival:one").unwrap()
}

/// The error of packs with these blocks.
fn refused(blocks: &[(&str, &str)]) -> String {
    match with(blocks) {
        Ok(_) => panic!("taken: {blocks:?}"),
        Err(error) => error.to_string(),
    }
}

/// What a file leaves out is the cells that touch the cover, by a side, an edge or a corner.
#[test]
fn a_cover_takes_what_it_says() {
    let one = rule(r#"onto: ["mossholm_survival:stone"], after: min(5)"#);
    assert_eq!(
        one.onto,
        BTreeSet::from(["mossholm_survival:stone".to_owned()])
    );
    assert_eq!(one.reach.cells(), 26);
    assert_eq!((one.at_least, one.after_ms, one.jitter), (1, 300_000, 50));
    assert!(one.needs.is_empty() && one.target_needs.is_empty() && one.keeps);
    assert_eq!(one.turns.len(), 4);

    let one = rule(
        r#"onto: ["mossholm_survival:stone", "mossholm_survival:dirt"], within: 2, up: 0, down: 3,
           at_least: 3, after: s(1), jitter: 0, keeps: false, needs: [sky_open],
           target_needs: [not(beside(blocks: ["mossholm_survival:stone"], sides: [up]))]"#,
    );
    let SpreadReach { within, up, down } = one.reach;
    assert_eq!((within, up, down), (2, 0, 3));
    assert_eq!(one.reach.cells(), 5 * 5 * 4 - 1);
    assert_eq!((one.at_least, one.jitter, one.keeps), (3, 0, false));
    assert_eq!((one.needs.len(), one.target_needs.len()), (1, 1));
}

/// A tag stands for its members, but for those no cover takes; its tests' own are kept for the server.
#[test]
fn a_cover_takes_the_blocks_of_a_tag() {
    let member = |more: &str| {
        format!(r#"(color: (1, 1, 1), tags: ["mossholm_survival:stone"], components: [{more}])"#)
    };
    let spreads = r##"onto: ["#mossholm_survival:stone"], after: min(5),
        needs: [beside(blocks: ["#mossholm_survival:wood"])]"##;
    let all = with(&[
        ("one.ron", &cover(spreads)),
        ("whole.ron", &member("")),
        ("held.ron", &member(r#"collapse(structure: "a:b", cap: 8)"#)),
    ]);
    let all = all.unwrap_or_else(|error| panic!("{error}")).rules.spreads;
    let one = &all.types["mossholm_survival:one"];
    for member in ["whole", "stone_wall"] {
        let name = format!("mossholm_survival:{member}");
        assert!(one.onto.contains(&name), "{:?}", one.onto);
    }
    assert!(!one.onto.contains("mossholm_survival:held"));
    assert!(one.onto.iter().all(|name| !name.starts_with('#')));
    let tags: Vec<&str> = all.tags.names().collect();
    assert_eq!(tags, ["mossholm_survival:wood"]);
}

/// Nothing of a cover is sent or hashed: a pack may have its blocks spread without a client knowing.
#[test]
fn a_cover_changes_nothing_of_the_registry() {
    let plain = "(color: (1, 1, 1), components: [\n  orientable(family: horizontal),\n])";
    let covers = cover(r#"onto: ["mossholm_survival:stone"], after: min(5)"#);
    let [plain, covers] = [plain, covers.as_str()].map(|text| with(&[("one.ron", text)]).unwrap());
    assert_eq!(
        crate::content_hash(
            &plain.registry,
            &plain.items,
            &plain.bodies,
            &plain.screens,
            &plain.skies,
            &crate::gauges::GaugeTable::default(),
            &Default::default(),
            &crate::modes::ModeTable::default(),
        ),
        crate::content_hash(
            &covers.registry,
            &covers.items,
            &covers.bodies,
            &covers.screens,
            &covers.skies,
            &crate::gauges::GaugeTable::default(),
            &Default::default(),
            &crate::modes::ModeTable::default(),
        )
    );
}

#[test]
fn what_no_cover_can_do_is_refused_and_said() {
    let stone = r#"onto: ["mossholm_survival:stone"]"#;
    for (spreads, said) in [
        ("onto: [], after: s(1)".to_owned(), "lists 0 names"),
        (
            r#"onto: ["mossholm_survival:stone", "mossholm_survival:stone"], after: s(1)"#
                .to_owned(),
            "twice",
        ),
        (
            r#"onto: ["mossholm_survival:nowhere"], after: s(1)"#.to_owned(),
            "no block of the packs",
        ),
        (
            r#"onto: ["mossholm:air"], after: s(1)"#.to_owned(),
            "which is nothing",
        ),
        (
            r#"onto: ["mossholm_survival:one"], after: s(1)"#.to_owned(),
            "the block itself",
        ),
        (
            r#"onto: ["mossholm_survival:oak_branch"], after: s(1)"#.to_owned(),
            "stands and falls with a structure",
        ),
        (
            r#"onto: ["mossholm_survival:water"], after: s(1)"#.to_owned(),
            "a fluid",
        ),
        (
            r##"onto: ["#mossholm_survival:nothing"], after: s(1)"##.to_owned(),
            "mossholm_survival:nothing",
        ),
        (format!("{stone}, after: ms(999)"), "from a second to a day"),
        (format!("{stone}, after: h(25)"), "from a second to a day"),
        (format!("{stone}, after: s(1), jitter: 51"), "`jitter: 51`"),
        (format!("{stone}, after: s(1), within: 5"), "`within: 5`"),
        (
            format!("{stone}, after: s(1), within: 0, up: 0, down: 0"),
            "0 cells",
        ),
        (
            format!("{stone}, after: s(1), within: 4, up: 4, down: 4"),
            "728 cells",
        ),
        (
            format!("{stone}, after: s(1), at_least: 27"),
            "`at_least: 27`",
        ),
        (
            format!("{stone}, after: s(1), at_least: 0"),
            "`at_least: 0`",
        ),
        (
            format!("{stone}, after: s(1), needs: [occupied]"),
            "`occupied`",
        ),
        (
            format!("{stone}, after: s(1), target_needs: [not(chance(percent: 5))]"),
            "`chance`",
        ),
        (
            // 26 cells, each with 485 around it.
            format!(
                r#"{stone}, after: s(1),
                   needs: [near(blocks: ["mossholm_survival:stone"], within: 4, up: 2, down: 3)]"#
            ),
            "4096 at most",
        ),
        (
            // The sides of a cover count too: 485 cells, each with six around it and twice more.
            format!(
                r#"{stone}, after: s(1), within: 4, up: 4, down: 1,
                   needs: [any([beside(blocks: ["mossholm_survival:stone"]),
                                beside(blocks: ["mossholm_survival:dirt"])])]"#
            ),
            "4096 at most",
        ),
        (
            format!("{stone}, after: s(1), target_needs: [all([filled(by: [])])]"),
            "it needs `holds_fluid`",
        ),
    ] {
        let error = refused(&[("one.ron", &cover(&spreads))]);
        assert!(error.contains(said), "{spreads}: {error}");
        assert!(error.contains("one.ron"), "{spreads}: {error}");
    }
    // The one that fills a cell with others, whichever is written first.
    let half = r#"(color: (1, 1, 1), components: [
        collapse(structure: "a:b", cap: 8),
        spreads(onto: ["mossholm_survival:stone"], after: s(1))])"#;
    let error = refused(&[("one.ron", half)]);
    assert!(
        error.contains("spreads") && error.contains("collapse"),
        "{error}"
    );
}

/// Blocks that take each other, however many between them, would never stop.
#[test]
fn covers_never_go_round() {
    let onto = |name: &str| {
        cover(&format!(
            r#"onto: ["mossholm_survival:{name}"], after: s(1)"#
        ))
    };
    // One after the other is a front that ends.
    assert!(with(&[("one.ron", &onto("stone")), ("two.ron", &onto("one"))]).is_ok());
    let (one, two, three) = (onto("three"), onto("one"), onto("two"));
    let error = refused(&[("one.ron", &one), ("two.ron", &two), ("tri.ron", &three)]);
    assert!(error.contains("no block of the packs"), "{error}");
    let error = refused(&[("one.ron", &one), ("two.ron", &two), ("three.ron", &three)]);
    assert!(error.contains("go on for ever"), "{error}");

    // Nor by a tag, the cover's own or another's.
    let tagged =
        |spreads: &str| cover(spreads).replacen('(', r#"(tags: ["mossholm_survival:stone"], "#, 1);
    let of_tag = r##"onto: ["#mossholm_survival:stone"], after: s(1)"##;
    let error = refused(&[("one.ron", &tagged(of_tag))]);
    assert!(error.contains("the block itself"), "{error}");
    let onto_one = r#"onto: ["mossholm_survival:one"], after: s(1)"#;
    let error = refused(&[("one.ron", &cover(of_tag)), ("two.ron", &tagged(onto_one))]);
    assert!(error.contains("go on for ever"), "{error}");
}

/// All that is wrong is said at once, and once.
#[test]
fn every_mistake_is_said_once() {
    let both = r#"onto: ["mossholm_survival:nowhere", "mossholm_survival:one"], after: s(1)"#;
    let error = refused(&[("one.ron", &cover(both))]);
    assert!(
        error.contains("no block of the packs") && error.contains("the block itself"),
        "{error}"
    );
    for nothing in ["", r##""#mossholm_survival:nothing""##] {
        let error = refused(&[(
            "one.ron",
            &cover(&format!("onto: [{nothing}], after: s(1)")),
        )]);
        assert!(!error.contains("stands for no block"), "{error}");
    }
}

/// Each cover of a block is looked for around it: so many at most.
#[test]
fn a_block_has_so_many_covers() {
    let text = cover(r#"onto: ["mossholm_survival:stone"], after: s(1)"#);
    let names: Vec<String> = (0..=MAX_COVERS)
        .map(|at| format!("cover_{at}.ron"))
        .collect();
    let files: Vec<(&str, &str)> = names.iter().map(|name| (name.as_str(), &*text)).collect();
    assert!(with(&files[..MAX_COVERS]).is_ok());
    let error = refused(&files);
    assert!(
        error.contains("spread onto `mossholm_survival:stone`"),
        "{error}"
    );
}
