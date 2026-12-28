//! What is found and in which order, without any interface.

use std::time::{Duration, SystemTime};

use super::super::NewLandSummary;
use super::*;

/// A world named `name`, played `played` seconds after the beginning of time.
fn world(name: &str, played: Option<u64>) -> WorldEntry {
    WorldEntry {
        id: name.to_owned(),
        name: name.to_owned(),
        last_played: played.map(|after| SystemTime::UNIX_EPOCH + Duration::from_secs(after)),
        status: WorldStatus::Ready,
        packs: Vec::new(),
        mode: None,
        allow_cheats: false,
        cheats_used: false,
        preview: None,
    }
}

/// The names shown of `worlds` in `order`, once `typed` is looked for.
fn shown(worlds: &[WorldEntry], order: Order, typed: &str) -> Vec<String> {
    let mut view = WorldView::default();
    view.read(worlds, &Texts::default(), order);
    view.look_for(typed);
    let found = view.found().worlds;
    found.iter().map(|at| worlds[*at].name.clone()).collect()
}

const PLAYED: Order = (WorldOrder::Played, false);

/// Turned round, the latest is last, but a world without a date stays after those that have one.
#[test]
fn the_latest_played_is_first_and_what_has_no_date_is_last_both_ways() {
    let worlds = [
        world("never", None),
        world("old", Some(10)),
        world("new", Some(30)),
        world("same", Some(10)),
        world("nor", None),
    ];
    assert_eq!(
        shown(&worlds, PLAYED, ""),
        ["new", "old", "same", "never", "nor"]
    );
    assert_eq!(
        shown(&worlds, (WorldOrder::Played, true), ""),
        ["old", "same", "new", "never", "nor"]
    );
}

#[test]
fn names_are_in_the_order_of_a_reader() {
    let worlds = ["World 10", "élan", "world 2", "Zoo", "Eland"].map(|name| world(name, None));
    let mut names = ["élan", "Eland", "world 2", "World 10", "Zoo"];
    assert_eq!(shown(&worlds, (WorldOrder::Name, false), ""), names);
    names.reverse();
    assert_eq!(shown(&worlds, (WorldOrder::Name, true), ""), names);
}

/// Those in the same case are the last played first, whichever way the cases are.
#[test]
fn trouble_is_first_or_last() {
    let mut worlds = [
        world("ready", Some(10)),
        world("locked", Some(5)),
        world("asks", Some(1)),
        world("ready later", Some(20)),
    ];
    worlds[1].status = WorldStatus::Locked;
    worlds[2].status = WorldStatus::NewLand(NewLandSummary {
        token: "t".to_owned(),
    });
    assert_eq!(
        shown(&worlds, (WorldOrder::Trouble, false), ""),
        ["locked", "asks", "ready later", "ready"]
    );
    assert_eq!(
        shown(&worlds, (WorldOrder::Trouble, true), ""),
        ["ready later", "ready", "asks", "locked"]
    );
}

/// The name, the mode as it is read, and the packs; the words anywhere among them, but none across two.
#[test]
fn a_world_is_found_by_its_name_its_mode_and_its_packs() {
    let mut worlds = [world("Été à la mer", None), world("Hiver", None)];
    worlds[0].mode = Some("ns:very_hard".to_owned());
    worlds[0].packs = vec!["Forêts".to_owned(), "Rivers".to_owned()];
    for typed in [
        "ete",
        "ÉTÉ",
        "  mer   ete ",
        "hard mer",
        "foret",
        "river hard",
    ] {
        assert_eq!(shown(&worlds, PLAYED, typed), ["Été à la mer"], "{typed}");
    }
    for typed in ["ete hiver", "mervery", "foretsrivers", "ns:very", "e.e"] {
        assert!(shown(&worlds, PLAYED, typed).is_empty(), "{typed}");
    }
    assert_eq!(shown(&worlds, PLAYED, "   ").len(), 2, "nothing typed");
}

/// Spaces alone search nothing; the same words typed otherwise are no other search.
#[test]
fn only_other_words_are_another_search() {
    let worlds = [world("a", None)];
    let mut view = WorldView::default();
    view.read(&worlds, &Texts::default(), PLAYED);
    assert!(!view.look_for("  "));
    assert!(!view.found().searching);
    assert!(view.look_for("Été"));
    assert!(!view.look_for(" ete "));
    assert!(view.found().searching);
    assert!(view.look_for(""));
    // A world that is not in the list any more is not found.
    view.read(&[], &Texts::default(), PLAYED);
    assert_eq!(view.found(), Built::default());
}
