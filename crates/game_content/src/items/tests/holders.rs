//! What goes into an item that holds stacks: named, looked up, and judged.

use super::consumed::{problems, with_items};
use super::*;
use crate::pack_rules::{ItemTagSource, load_holders, load_item_tags};

/// The holders of these items, the tag `mymod:round` being one, with what is wrong with their names.
fn holders(items: &[(&str, &str)]) -> Result<HolderItems, String> {
    let loaded = with_items(items).unwrap();
    let manifest = crate::pack::parse_manifest(MOD_MANIFEST).unwrap();
    let source = ItemTagSource {
        dir: MOD_DIR,
        manifest: &manifest,
        files: &[("round.ron", "()")],
    };
    let tags = load_item_tags(&[source], &loaded).unwrap();
    load_holders(&loaded, &tags).map_err(|error| match error {
        LoadError::Invalid(errors) => {
            let lines: Vec<String> = errors.iter().map(ToString::to_string).collect();
            lines.join("\n")
        }
        other => panic!("{other}"),
    })
}

const THINGS: [(&str, &str); 3] = [
    ("ball.ron", r#"(tags: ["mymod:round"])"#),
    ("bomb.ron", r#"(tags: ["mymod:round"])"#),
    ("stick.ron", "()"),
];

/// Which of the things go into `mymod:pouch`, whose `holds` says also `says`.
fn go_in(says: &str) -> Vec<&'static str> {
    let pouch = format!("(holds: (slots: 2, per_slot: 9, {says}))");
    let mut items = THINGS.to_vec();
    items.push(("pouch.ron", &*pouch));
    let holders = holders(&items).unwrap();
    let names = ["mymod:ball", "mymod:bomb", "mymod:stick"];
    (names.into_iter())
        .filter(|name| holders.accepts("mymod:pouch", name))
        .collect()
}

#[test]
fn what_goes_in_is_what_is_accepted_and_not_rejected() {
    let all = ["mymod:ball", "mymod:bomb", "mymod:stick"];
    assert_eq!(go_in(""), all);
    assert_eq!(go_in("collects: true"), all);
    assert_eq!(go_in(r##"accepts: ["#mymod:round"]"##), all[..2]);
    assert_eq!(
        go_in(r##"accepts: ["#mymod:round", "mymod:stick"], rejects: ["mymod:bomb"]"##),
        ["mymod:ball", "mymod:stick"]
    );
    // Rejected wins over the same name accepted.
    assert_eq!(
        go_in(r##"accepts: ["mymod:ball"], rejects: ["#mymod:round"]"##),
        [""; 0]
    );
    assert_eq!(go_in(r##"rejects: ["#mymod:round"]"##), all[2..]);
}

#[test]
fn only_what_says_so_collects() {
    let found = holders(&[
        (
            "pouch.ron",
            "(holds: (slots: 2, per_slot: 9, collects: true))",
        ),
        ("box.ron", "(holds: (slots: 2, per_slot: 9))"),
    ])
    .unwrap();
    assert!(found.any_collects());
    assert!(found.collects("mymod:pouch"));
    assert!(!found.collects("mymod:box") && !found.collects("mymod:none"));
    assert_eq!(found.count(), 1);
}

#[test]
fn before_its_names_are_looked_up_nothing_goes_in() {
    let pouch = r#"(holds: (slots: 2, per_slot: 9, rejects: ["mymod:stick"]))"#;
    let mut items = THINGS.to_vec();
    items.push(("pouch.ron", pouch));
    let holders = with_items(&items).unwrap().rules.holders;
    assert!(!holders.accepts("mymod:pouch", "mymod:ball"));
}

#[test]
fn every_wrong_name_is_told_with_its_file() {
    let pouch = r##"(holds: (slots: 2, per_slot: 9, accepts: ["mymod:none", "#mymod:square"],
        rejects: ["other:thing", "stick"]))"##;
    let found = holders(&[("pouch.ron", pouch)]).unwrap_err();
    for said in [
        "mymod/items/pouch.ron",
        "`accepts`: no loaded pack has the item `mymod:none`",
        "`accepts`: no loaded pack has the tag `mymod:square`",
        "does not depend on `other`",
        "`stick` is no name of a item",
    ] {
        assert!(found.contains(said), "{said}: {found}");
    }
}

#[test]
fn a_list_is_bounded_and_names_each_once() {
    let many: Vec<String> = (0..65).map(|n| format!(r#""mymod:i{n}""#)).collect();
    let many = many.join(", ");
    for says in [
        "accepts: []".to_owned(),
        r#"accepts: ["mymod:a", "mymod:a"]"#.to_owned(),
        r#"rejects: ["mymod:a", "mymod:a"]"#.to_owned(),
        format!("rejects: [{many}]"),
    ] {
        let pouch = format!("(holds: (slots: 2, per_slot: 9, {says}))");
        let found = problems(&[("pouch.ron", &*pouch)]);
        assert!(found.contains("each once"), "{says}: {found}");
    }
}

/// What is wrong with `mymod:pouch`, of two slots, whose `holds` says `screen: "mymod:inside"`, beside the screen
/// of these slot groups and with these other sections.
fn shown_by(groups: &str, sections: &str) -> String {
    let pouch = format!(r#"(holds: (slots: 2, per_slot: 9, screen: "mymod:inside"){sections})"#);
    let screen = format!("(slots: [{groups}])");
    let engine = PackSource {
        dir: ENGINE_DIR,
        manifest: ENGINE_MANIFEST,
        block_files: &ENGINE_BLOCK_FILES[..],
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
        dir: MOD_DIR,
        manifest: MOD_MANIFEST,
        block_files: &[],
        item_files: &[("pouch.ron", &*pouch)],
        item_change_files: &[],
        screen_files: &[("inside.ron", &*screen)],
        ..engine
    };
    match crate::blocks::load_packs(&[engine, pack]) {
        Ok(loaded) => {
            let screen = loaded.rules.holders.screen("mymod:pouch");
            assert_eq!(screen, Some("mymod:inside"));
            String::new()
        }
        Err(LoadError::Invalid(errors)) => {
            let lines: Vec<String> = errors.iter().map(ToString::to_string).collect();
            lines.join("\n")
        }
        Err(other) => panic!("{other}"),
    }
}

#[test]
fn its_screen_shows_what_is_held_and_no_more_than_it_holds() {
    let held = |count: u16| format!(r#"(name: "in", count: {count}, from: Held)"#);
    let mine = r#"(name: "mine", count: 9)"#;
    assert_eq!(shown_by(&format!("{}, {mine}", held(2)), ""), "");
    assert_eq!(shown_by(&held(1), ""), "", "the other slot is kept unseen");
    assert!(shown_by(&held(3), "").contains("shows 3 slots `from: Held`, and it holds 2"));
    assert!(shown_by(mine, "").contains("no screen with a `from: Held` slot group"));
    let both = format!(r#"{}, (name: "block", count: 1, from: Block)"#, held(2));
    assert!(shown_by(&both, "").contains("not both"));
    for section in [
        ", consumed: (takes_s: 1)",
        r#", worn: (slot: "mymod:back", by_use: true)"#,
        r#", places: "mossholm:air""#,
    ] {
        let found = shown_by(&held(2), section);
        assert!(found.contains("one use for one item"), "{section}: {found}");
    }
    // Worn otherwise, it is both.
    let worn = shown_by(&held(2), r#", worn: (slot: "mymod:back")"#);
    assert!(!worn.contains("one use"), "{worn}");
}
