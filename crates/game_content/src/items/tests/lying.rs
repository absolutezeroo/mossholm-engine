//! The `lies` section: what it says, and every wrong name or number.

use super::consumed::{problems, with_items};
use super::*;
use crate::pack_rules::{HarmSource, load_harms};

#[test]
fn an_item_says_how_long_it_lies_and_what_it_survives() {
    let anchor = r#"(lies: (lasts: Forever, survives: ["mymod:burn"]))"#;
    let loaded = with_items(&[
        ("anchor.ron", anchor),
        ("leaf.ron", "(lies: (lasts: S(20)))"),
        ("plain.ron", "()"),
    ])
    .unwrap();
    let rules: Vec<_> = loaded.rules.lying.iter().collect();
    let [("mymod:anchor", anchor), ("mymod:leaf", leaf)] = rules[..] else {
        panic!("{rules:?}");
    };
    assert_eq!(anchor.lasts, Some(LiesFor::Forever));
    assert!(anchor.survives.contains("mymod:burn"));
    assert_eq!(leaf.lasts, Some(LiesFor::S(20)));
    assert!(leaf.survives.is_empty());

    // The harm is looked for once the harms are read.
    let manifest = crate::pack::parse_manifest(MOD_MANIFEST).unwrap();
    let harms = |files: &[(&str, &str)]| {
        let source = HarmSource {
            dir: MOD_DIR,
            manifest: &manifest,
            files,
        };
        load_harms(&[source], &loaded).map_err(|error| error.to_string())
    };
    let error = harms(&[]).unwrap_err();
    assert!(error.contains("item `mymod:anchor`"), "{error}");
    harms(&[("burn.ron", r#"(takes_from: "mymod:life")"#)]).unwrap();
}

#[test]
fn what_cannot_be_is_told_with_its_file() {
    for (section, expected) in [
        ("lasts: S(0)", "expected 1 to 86400"),
        ("lasts: S(86401)", "expected 1 to 86400"),
        (r#"survives: ["burn"]"#, "`burn` is no name of a harm"),
        ("for_ever: true", "for_ever"),
    ] {
        let file = format!("(lies: ({section}))");
        let told = problems(&[("thing.ron", &file)]);
        assert!(told.contains(expected), "{section}: {told}");
        assert!(told.contains("items/thing.ron"), "{section}: {told}");
    }
}
