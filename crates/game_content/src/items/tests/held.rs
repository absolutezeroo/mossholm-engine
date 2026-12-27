//! The `held` section: which statuses an item gives while it is in hand, and what else may not.

use super::consumed::{problems, with_items};
use super::*;
use crate::harms::PackHarms;
use crate::statuses::{StatusSource, load_statuses};

/// What is wrong with the statuses `files` beside these items.
fn beside(items: &[(&str, &str)], files: &[(&str, &str)]) -> String {
    of(&with_items(items).unwrap(), files)
}

/// What is wrong with the statuses `files` beside this content.
fn of(loaded: &crate::blocks::LoadedPacks, files: &[(&str, &str)]) -> String {
    let manifest = crate::pack::parse_manifest(MOD_MANIFEST).unwrap();
    let source = StatusSource {
        dir: MOD_DIR,
        manifest: &manifest,
        files,
    };
    match load_statuses(&[source], loaded, &PackHarms::default()) {
        Ok(_) => String::new(),
        Err(LoadError::Invalid(errors)) => {
            let lines: Vec<String> = errors.iter().map(ToString::to_string).collect();
            lines.join("\n")
        }
        Err(other) => panic!("{other}"),
    }
}

const CHARM: (&str, &str) = ("charm.ron", r#"(held: (gives: ["mymod:calm"]))"#);

#[test]
fn an_item_names_what_it_gives() {
    let loaded = with_items(&[CHARM, ("stick.ron", "()")]).unwrap();
    let held: Vec<_> = loaded.rules.held.iter().collect();
    assert_eq!(held.len(), 1);
    assert_eq!(
        (held[0].0, &*held[0].1.gives),
        ("mymod:charm", &["mymod:calm".to_owned()][..])
    );
    let nine: Vec<String> = (0..9).map(|n| format!(r#""mymod:s{n}""#)).collect();
    for (gives, said) in [
        ("", "0 statuses, expected 1 to 8"),
        (&*nine.join(", "), "9 statuses, expected 1 to 8"),
        (r#""mymod:calm", "mymod:calm""#, "`mymod:calm` twice"),
        (r#""calm""#, "is no name of a status"),
        (r#""other:calm""#, "does not depend on `other`"),
    ] {
        let found = problems(&[("charm.ron", &*format!("(held: (gives: [{gives}]))"))]);
        assert!(found.contains(said), "{gives}: {found}");
    }
}

/// What is in hand decides alone of its statuses, and one taken out again does nothing it did already.
#[test]
fn a_status_given_while_held_is_no_other_things_to_give() {
    assert_eq!(beside(&[CHARM], &[("calm.ron", "(hands: (mine: 10))")]), "");
    let life = |moves: &str| format!(r#"(gauges: [(gauge: "mymod:life", {moves})])"#);
    for (calm, said) in [
        ("(lasts_s: 3)".to_owned(), "it has no `lasts_s`"),
        (life("once: 1"), "it moves no gauge at `once`"),
        (life("max: 4"), "it moves no gauge's `max`"),
    ] {
        let found = beside(&[CHARM], &[("calm.ron", &*calm)]);
        assert!(
            found.contains("item `mymod:charm`") && found.contains(said),
            "{found}"
        );
    }
    assert_eq!(beside(&[CHARM], &[("calm.ron", &*life("each_s: 1"))]), "");
    assert!(beside(&[CHARM], &[]).contains("no loaded pack has the status `mymod:calm`"));

    let tea = r#"(consumed: (gives: [(status: "mymod:calm", lasts_s: 3)]))"#;
    let found = beside(&[CHARM, ("tea.ron", tea)], &[("calm.ron", "()")]);
    let said = "item `mymod:tea`: it gives `mymod:calm`, which item `mymod:charm` gives";
    assert!(found.contains(said), "{found}");
    let first = r#"(lasts_s: 1, then: "mymod:calm")"#;
    let found = beside(&[CHARM], &[("calm.ron", "()"), ("first.ron", first)]);
    assert!(found.contains("statuses/first.ron"), "{found}");
}

/// Failed before: the fluid ended it and the hand gave it back, at every tick.
#[test]
fn a_fluid_does_not_end_what_is_given_while_held() {
    let mut loaded = with_items(&[CHARM]).unwrap();
    let fluids = crate::test_support::shipped().rules.fluids;
    let (name, mut rule) = fluids.into_iter().next().unwrap();
    rule.contact.gives = None;
    rule.contact.ends = vec!["mymod:calm".to_owned()];
    loaded.rules.fluids = [(name.clone(), rule)].into();
    let found = of(&loaded, &[("calm.ron", "()")]);
    let said = format!("block `{name}`: it ends `mymod:calm`, which item `mymod:charm` gives");
    assert!(found.contains(&said), "{found}");
}
