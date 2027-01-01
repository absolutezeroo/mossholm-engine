//! What packs change of the tables of others: what it comes to, whatever order they are loaded in, and every way it is
//! refused.

use super::*;

/// A pack of a test: what it depends on beside the engine's, and its files.
#[derive(Clone, Copy, Default)]
struct Mod<'a> {
    id: &'a str,
    needs: &'a [&'a str],
    blocks: &'a [(&'a str, &'a str)],
    loot: &'a [(&'a str, &'a str)],
    groups: &'a [(&'a str, &'a str)],
}

/// The pack whose tables the others change.
const BASE: Mod<'static> = Mod {
    id: "base",
    needs: &[],
    blocks: &[
        (
            "bush.ron",
            r#"(color: (1, 1, 1), drops: table("base:pods"))"#,
        ),
        (
            "tall.ron",
            r#"(color: (1, 1, 1), drops: [(table: "base:pods", count: 4), (item: "base:gem", count: 1000)])"#,
        ),
    ],
    loot: &[
        (
            "pods.ron",
            r#"(entries: [
                (name: "whole", itself: true, when: (by: [washed]), last: true),
                (name: "seed", item: "base:gem", chance: 50),
                (item: "base:gem", chance: 7),
            ])"#,
        ),
        ("sack.ron", r#"(entries: [(table: "base:pods")])"#),
    ],
    groups: &[],
};

/// A pack `id` that depends on `needs`, with these files in `crafting/loot/`.
fn changing<'a>(id: &'a str, needs: &'a [&'a str], loot: &'a [(&'a str, &'a str)]) -> Mod<'a> {
    Mod {
        id,
        needs,
        loot,
        ..Mod::default()
    }
}

/// `mods`, each with an item `gem`; every error, one a line.
fn load_as_listed(mods: &[Mod<'_>]) -> Result<PackLoot, String> {
    let told = |error: LoadError| match error {
        LoadError::Invalid(errors) => {
            let errors: Vec<String> = errors.iter().map(ToString::to_string).collect();
            errors.join("\n")
        }
        other => panic!("{other:?}"),
    };
    let engine = PackSource {
        dir: ENGINE_DIR,
        manifest: ENGINE_MANIFEST,
        block_files: &ENGINE_BLOCK_FILES,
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
    let manifests: Vec<String> = (mods.iter())
        .map(|one| {
            let needs: String = (one.needs.iter())
                .map(|id| format!(r#", (id: "{id}", version: "*")"#))
                .collect();
            format!(
                r#"(id: "{}", version: "0.1.0", api_version: 1, depends: [(id: "mossholm", version: "^0.1"){needs}])"#,
                one.id
            )
        })
        .collect();
    let dirs: Vec<String> = (mods.iter())
        .map(|one| format!("content/{}", one.id))
        .collect();
    let sources =
        (mods.iter().zip(&manifests).zip(&dirs)).map(|((one, manifest), dir)| PackSource {
            dir,
            manifest,
            block_files: one.blocks,
            item_files: &[("gem.ron", "()")],
            item_change_files: &[],
            ..engine
        });
    let sources: Vec<_> = std::iter::once(engine).chain(sources).collect();
    let loaded = load_packs(&sources).map_err(told)?;
    let manifests: Vec<PackManifest> = (manifests.iter())
        .map(|text| parse_manifest(text).unwrap())
        .collect();
    let sources: Vec<_> = (mods.iter().zip(&manifests).zip(&dirs))
        .map(|((one, manifest), dir)| LootSource {
            dir,
            manifest,
            files: one.loot,
            tags: one.groups,
        })
        .collect();
    load_loot(&sources, &loaded, ItemTags::default()).map_err(told)
}

/// The same, whatever order they are listed in.
fn load_mods(mods: &[Mod<'_>]) -> Result<PackLoot, String> {
    let loot = load_as_listed(mods);
    let mut reversed = mods.to_vec();
    reversed.reverse();
    assert_eq!(loot, load_as_listed(&reversed));
    loot
}

/// Each entry of a table: its name, or what it gives, and its chance.
fn entries(loot: &PackLoot, table: &str) -> Vec<(String, u16)> {
    let table = loot.tables.get(table).unwrap();
    let entries = table.entries.iter().map(|entry| {
        let what = entry.name.as_ref().or(entry.item.as_ref());
        (what.unwrap().clone(), entry.chance)
    });
    entries.collect()
}

fn listed(entries: &[(&str, u16)]) -> Vec<(String, u16)> {
    let entries = entries.iter();
    entries
        .map(|(name, chance)| ((*name).to_owned(), *chance))
        .collect()
}

const ADDS: &str = r#"(changes: ["base:pods"], entries: [(item: "one:gem", chance: 10)])"#;

/// Two packs add to one table and all of it holds, before what is there, whose `last` would hide it.
#[test]
fn several_packs_add_to_one_table() {
    let one = changing("one", &["base"], &[("more.ron", ADDS)]);
    let two = r#"(changes: ["base:pods"], entries: [(item: "two:gem", chance: 20), (item: "two:gem", chance: 21)])"#;
    let its = [("more.ron", two)];
    let two = changing("two", &["base"], &its);
    let loot = load_mods(&[BASE, one, two]).unwrap();
    let expected = [
        ("two:gem", 20),
        ("two:gem", 21),
        ("one:gem", 10),
        ("whole", 1_000),
        ("seed", 50),
        ("base:gem", 7),
    ];
    assert_eq!(entries(&loot, "base:pods"), listed(&expected));
    // A file that changes others is no table, and says which it changed.
    let names: Vec<&String> = loot.tables.keys().collect();
    assert_eq!(names, ["base:pods", "base:sack"]);
    let files = ["one", "two"].map(|id| format!("content/{id}/crafting/loot/more.ron"));
    let changed = BTreeMap::from([("base:pods".to_owned(), files.to_vec())]);
    assert_eq!(loot.changed, changed);
    // Alone, the table is as its file says.
    let loot = load_mods(&[BASE]).unwrap();
    assert_eq!(entries(&loot, "base:pods"), listed(&expected[3..]));
    assert!(loot.changed.is_empty());
}

/// What a pack adds with a `last` does not hide what another adds without: it is read after it, whatever their names.
#[test]
fn a_last_that_is_added_hides_nothing_that_another_adds() {
    let last = r#"(changes: ["base:pods"], entries: [(item: "base:gem", chance: 1, last: true)])"#;
    let expected = [("one:gem", 10), ("base:gem", 1), ("whole", 1_000)];
    for id in ["a", "z"] {
        let its = [("stop.ron", last)];
        let stops = changing(id, &["base"], &its);
        let one = changing("one", &["base"], &[("more.ron", ADDS)]);
        let loot = load_mods(&[BASE, one, stops]).unwrap();
        let found = entries(&loot, "base:pods");
        assert_eq!(found[..3], listed(&expected), "{id}");
    }
}

/// Which of two files that add a `last` is read first would hang on how their packs are named: refused, unless one
/// depends on the other, which then comes first.
#[test]
fn two_packs_that_add_a_last_are_refused() {
    let last = |chance: u16| {
        format!(
            r#"(changes: ["base:pods"], entries: [(item: "base:gem", chance: {chance}, last: true)])"#
        )
    };
    let (first, second) = (last(1), last(2));
    let (first, second) = ([("x.ron", &*first)], [("x.ron", &*second)]);
    let one = changing("one", &["base"], &first);
    let error = load_mods(&[BASE, one, changing("two", &["base"], &second)]).unwrap_err();
    assert!(error.contains("have a `last`"), "{error}");
    for file in ["one", "two"].map(|id| format!("content/{id}/crafting/loot/x.ron")) {
        assert!(error.contains(&file), "{error}");
    }
    assert_eq!(error.lines().count(), 1, "{error}");
    for id in ["two", "a"] {
        let depends = changing(id, &["base", "one"], &second);
        let loot = load_mods(&[BASE, one, depends]).unwrap();
        let expected = listed(&[("base:gem", 2), ("base:gem", 1)]);
        assert_eq!(entries(&loot, "base:pods")[..2], expected, "{id}");
    }
    // The same said by both is the same in any order.
    let alike = changing("two", &["base"], &first);
    assert!(load_mods(&[BASE, one, alike]).is_ok());
    // One that both add alike is there once, before the `last` of one of them or after it.
    let new = r#"(changes: ["base:pods"], entries: [(name: "new", item: "base:gem")])"#;
    let both = r#"(changes: ["base:pods"], entries: [(item: "base:gem", chance: 1, last: true), (name: "new", item: "base:gem")])"#;
    let (new, both) = ([("x.ron", new)], [("x.ron", both)]);
    let one = changing("one", &["base"], &new);
    let error = load_mods(&[BASE, one, changing("two", &["base"], &both)]).unwrap_err();
    assert!(error.contains("have a `last`"), "{error}");
}

/// A file may change several tables: an entry takes a place in those that have it, and is added to none.
#[test]
fn an_entry_takes_a_place_only_where_there_is_one() {
    let again = r#"(changes: ["base:pods", "base:sack"], instead: [(name: "seed", item: "one:gem", chance: 9)])"#;
    let its = [("x.ron", again)];
    let one = changing("one", &["base"], &its);
    let loot = load_mods(&[BASE, one]).unwrap();
    let expected = listed(&[("whole", 1_000), ("seed", 9), ("base:gem", 7)]);
    assert_eq!(entries(&loot, "base:pods"), expected);
    assert_eq!(loot.tables["base:sack"].entries.len(), 1);
    // One that a pack it depends on took away leaves no place, and the entry would be lost unsaid.
    let gone = r#"(changes: ["base:pods"], without: ["seed"])"#;
    let its = [("x.ron", gone)];
    let one = changing("one", &["base"], &its);
    let again = r#"(changes: ["base:pods"], instead: [(name: "seed", item: "two:gem")])"#;
    let its = [("x.ron", again)];
    let two = changing("two", &["base", "one"], &its);
    let error = load_mods(&[BASE, one, two]).unwrap_err();
    assert!(error.contains("has an entry named `seed`"), "{error}");
}

/// A pack changes the tables of those it depends on directly alone; who has the last word counts the others too.
#[test]
fn what_a_pack_depends_on_through_another() {
    let says = |chance: u16| {
        format!(
            r#"(changes: ["base:pods"], instead: [(name: "seed", item: "base:gem", chance: {chance})])"#
        )
    };
    let (first, second) = (says(1), says(2));
    let (first, second) = ([("x.ron", &*first)], [("x.ron", &*second)]);
    let one = changing("one", &["base"], &first);
    let between = changing("between", &["one"], &[]);
    let far = changing("far", &["between"], &second);
    let error = load_mods(&[BASE, one, between, far]).unwrap_err();
    assert!(error.contains("does not depend on `base`"), "{error}");
    let far = changing("far", &["base", "between"], &second);
    let loot = load_mods(&[BASE, one, between, far]).unwrap();
    assert_eq!(entries(&loot, "base:pods")[1], ("seed".to_owned(), 2));
}

/// An entry is said again where it is, or taken away, by its name; the others stay.
#[test]
fn an_entry_is_changed_by_its_name() {
    let again =
        r#"(changes: ["base:pods"], instead: [(name: "seed", item: "one:gem", chance: 100)])"#;
    let its = [("again.ron", again)];
    let one = changing("one", &["base"], &its);
    let gone = r#"(changes: ["base:pods"], without: ["whole"])"#;
    let its = [("gone.ron", gone)];
    let two = changing("two", &["base"], &its);
    let loot = load_mods(&[BASE, one, two]).unwrap();
    let expected = listed(&[("seed", 100), ("base:gem", 7)]);
    assert_eq!(entries(&loot, "base:pods"), expected);
    let seed = &loot.tables["base:pods"].entries[0];
    assert_eq!(seed.item.as_deref(), Some("one:gem"));
    // Taken away and said again by one file, it is what the file says, before the others.
    let both = r#"(changes: ["base:pods"], without: ["seed"], entries: [(name: "seed", item: "one:gem", chance: 9)])"#;
    let its = [("both.ron", both)];
    let one = changing("one", &["base"], &its);
    let loot = load_mods(&[BASE, one]).unwrap();
    let expected = listed(&[("seed", 9), ("whole", 1_000), ("base:gem", 7)]);
    assert_eq!(entries(&loot, "base:pods"), expected);
}

/// A table is replaced, or emptied by a file that says nothing else; what gives from it still does.
#[test]
fn a_table_is_replaced_or_emptied() {
    let whole = r#"(replaces: ["base:pods"], entries: [(item: "one:gem", chance: 3)])"#;
    let its = [("pods.ron", whole)];
    let one = changing("one", &["base"], &its);
    let loot = load_mods(&[BASE, one]).unwrap();
    assert_eq!(entries(&loot, "base:pods"), listed(&[("one:gem", 3)]));
    let pods = Drops::Table("base:pods".to_owned());
    assert_eq!(loot.blocks.get("base:bush"), Some(&pods));
    let empty = r#"(replaces: ["base:pods", "base:sack"])"#;
    let its = [("none.ron", empty)];
    let one = changing("one", &["base"], &its);
    let loot = load_mods(&[BASE, one]).unwrap();
    assert!(entries(&loot, "base:pods").is_empty());
    assert!(entries(&loot, "base:sack").is_empty());
}

/// A pack with a group of tables, `herd:beasts`: two of its own are in it, one is not.
const HERD: Mod<'static> = Mod {
    id: "herd",
    needs: &[],
    blocks: &[],
    loot: &[
        (
            "goat.ron",
            r#"(tags: ["herd:beasts"], entries: [(name: "horn", item: "herd:gem"), (name: "hide", item: "herd:gem", chance: 7)])"#,
        ),
        (
            "ox.ron",
            r#"(tags: ["herd:beasts"], entries: [(name: "hide", item: "herd:gem", chance: 8)])"#,
        ),
        ("egg.ron", r#"(entries: [(item: "herd:gem")])"#),
    ],
    groups: &[("beasts.ron", r#"(description: "What walks.")"#)],
};

/// A table that gives nothing is read as often as one that does: how often is bounded too.
#[test]
fn a_table_that_was_emptied_is_not_read_without_end() {
    let b = ("b.ron", r#"(entries: [(table: "base:c", count: 1000)])"#);
    let c = ("c.ron", r#"(entries: [(item: "base:gem")])"#);
    let empties = [("x.ron", r#"(replaces: ["base:c"])"#)];
    let one = changing("one", &["base"], &empties);
    let base = Mod {
        blocks: &[],
        loot: &[b, c],
        ..BASE
    };
    assert!(load_mods(&[base, one]).is_ok());
    let a = ("a.ron", r#"(entries: [(table: "base:b", count: 1000)])"#);
    let base = Mod {
        loot: &[a, b, c],
        ..base
    };
    let error = load_mods(&[base, one]).unwrap_err();
    assert!(error.contains("it may give 1000000 items"), "{error}");
}

/// A change of a group is one of each of its tables, those of a pack that its own knows nothing of too, and of no other.
#[test]
fn a_change_of_a_group_reaches_every_table_in_it() {
    let tooth = r##"(changes: ["#herd:beasts", "herd:ox"], entries: [(name: "tooth", item: "one:gem", chance: 5)])"##;
    let its = [("teeth.ron", tooth)];
    let one = changing("one", &["herd"], &its);
    let boar = r#"(tags: ["herd:beasts"], entries: [(item: "late:gem")])"#;
    let its = [("boar.ron", boar)];
    let late = changing("late", &["herd"], &its);
    let loot = load_mods(&[HERD, one, late]).unwrap();
    // Once, one that is named beside its group too.
    let goat = listed(&[("tooth", 5), ("horn", 1_000), ("hide", 7)]);
    assert_eq!(entries(&loot, "herd:goat"), goat);
    assert_eq!(
        entries(&loot, "herd:ox"),
        listed(&[("tooth", 5), ("hide", 8)])
    );
    let boar = listed(&[("tooth", 5), ("late:gem", 1_000)]);
    assert_eq!(entries(&loot, "late:boar"), boar);
    assert_eq!(entries(&loot, "herd:egg"), listed(&[("herd:gem", 1_000)]));
    let beasts = ["herd:goat", "herd:ox", "late:boar"].map(str::to_owned);
    let groups = BTreeMap::from([("herd:beasts".to_owned(), BTreeSet::from(beasts))]);
    assert_eq!(loot.groups, groups);

    // What takes a place or goes does in those that have it; a table is emptied with the others.
    let rest = r##"(changes: ["#herd:beasts"], without: ["horn"], instead: [(name: "hide", item: "one:gem", chance: 1)])"##;
    let its = [("x.ron", rest)];
    let loot = load_mods(&[HERD, changing("one", &["herd"], &its), late]).unwrap();
    assert_eq!(entries(&loot, "herd:goat"), listed(&[("hide", 1)]));
    assert_eq!(entries(&loot, "late:boar"), listed(&[("late:gem", 1_000)]));
    let none = [("x.ron", r##"(replaces: ["#herd:beasts"])"##)];
    let loot = load_mods(&[HERD, changing("one", &["herd"], &none), late]).unwrap();
    assert!(entries(&loot, "herd:ox").is_empty() && entries(&loot, "late:boar").is_empty());
}

/// Two packs that know nothing of each other may choose one name for an entry: both give, and neither is refused. A pack
/// that knows the table is.
#[test]
fn a_name_that_a_strangers_table_has_already_refuses_nobody() {
    let tooth =
        r##"(changes: ["#herd:beasts"], entries: [(name: "tooth", item: "one:gem", chance: 5)])"##;
    let its = [("teeth.ron", tooth)];
    let boar =
        r#"(tags: ["herd:beasts"], entries: [(name: "tooth", item: "late:gem", chance: 9)])"#;
    let boar = [("boar.ron", boar)];
    let late = changing("late", &["herd"], &boar);
    // Said by two packs alike, it is there once.
    let one = changing("one", &["herd"], &its);
    let loot = load_mods(&[HERD, one, late]).unwrap();
    let both = listed(&[("one:gem", 5), ("tooth", 9)]);
    assert_eq!(entries(&loot, "late:boar"), both);
    let again = changing("two", &["herd", "one"], &its);
    let loot = load_mods(&[HERD, one, again, late]).unwrap();
    assert_eq!(entries(&loot, "late:boar"), both);
    let error = load_mods(&[HERD, changing("one", &["herd", "late"], &its), late]).unwrap_err();
    assert!(
        error.contains("`late:boar` has an entry named `tooth` already"),
        "{error}"
    );
}

/// A pack puts the tables of another in a group, its own or that of a third, without touching what they give.
#[test]
fn a_change_puts_tables_in_a_group() {
    let joins = r#"(changes: ["base:pods"], tags: ["one:greens"])"#;
    let its = [("joins.ron", joins)];
    let one = Mod {
        groups: &[("greens.ron", "()")],
        ..changing("one", &["base"], &its)
    };
    let adds = [(
        "x.ron",
        r##"(changes: ["#one:greens"], entries: [(item: "two:gem", chance: 3)])"##,
    )];
    let loot = load_mods(&[BASE, one, changing("two", &["one"], &adds)]).unwrap();
    assert_eq!(entries(&loot, "base:pods")[0], ("two:gem".to_owned(), 3));
    assert_eq!(entries(&loot, "base:pods").len(), 4);
}

#[test]
fn each_mistake_about_a_group_is_told() {
    for (text, said) in [
        (
            r##"(changes: ["#herd:birds"], entries: [(item: "one:gem")])"##,
            "`changes`: no loaded pack has the group of tables `herd:birds`",
        ),
        (
            r##"(changes: ["#beasts"], entries: [(item: "one:gem")])"##,
            "`beasts` is no name of a group of tables",
        ),
        (
            r##"(replaces: ["#base:greens"])"##,
            "does not depend on `base`",
        ),
        (
            r##"(changes: ["#herd:beasts"], without: ["hid"])"##,
            "no table it changes has an entry named `hid`",
        ),
        (
            r#"(tags: ["herd:birds"], entries: [(item: "one:gem")])"#,
            "`tags`: no loaded pack has the group of tables `herd:birds`",
        ),
        (
            r#"(tags: ["herd:beasts", "herd:beasts"], entries: [(item: "one:gem")])"#,
            "`tags` names `herd:beasts` twice",
        ),
        (
            r#"(replaces: ["herd:ox"], tags: ["herd:beasts"])"#,
            "`tags` is for a table",
        ),
        (
            r##"(changes: ["#herd:beasts"], tags: ["herd:beasts"])"##,
            "are named one by one",
        ),
    ] {
        let its = [("x.ron", text)];
        let error = load_mods(&[HERD, changing("one", &["herd"], &its)]).unwrap_err();
        assert!(error.contains(said), "{text}: {error}");
    }
    // A group whose file is wrong is there all the same: what names it is not at fault.
    let broken = Mod {
        groups: &[("beasts.ron", "(what: 1)")],
        ..HERD
    };
    let error = load_mods(&[broken]).unwrap_err();
    assert!(
        error.contains("content/herd/tags/loot/beasts.ron"),
        "{error}"
    );
    assert_eq!(
        error
            .lines()
            .filter(|line| line.contains("content/"))
            .count(),
        1,
        "{error}"
    );
}

/// The same thing said otherwise by two packs is refused, both files named, unless one depends on the other: it then
/// has the last word.
#[test]
fn two_packs_that_say_one_thing_otherwise_are_refused() {
    let seed =
        r#"(changes: ["base:pods"], instead: [(name: "seed", item: "base:gem", chance: 1)])"#;
    let other =
        r#"(changes: ["base:pods"], instead: [(name: "seed", item: "base:gem", chance: 2)])"#;
    let gone = r#"(changes: ["base:pods"], without: ["seed"])"#;
    let whole = r#"(replaces: ["base:pods"], entries: [(item: "base:gem", chance: 4)])"#;
    let empty = r#"(replaces: ["base:pods"])"#;
    let named = "the entry `seed` of `base:pods` is changed by";
    let all = "`base:pods` is changed by";
    let seeds = |chance| listed(&[("whole", 1_000), ("seed", chance), ("base:gem", 7)]);
    let without = || listed(&[("whole", 1_000), ("base:gem", 7)]);
    let four = || listed(&[("base:gem", 4)]);
    for (first, second, said, last) in [
        (seed, other, named, seeds(2)),
        (seed, gone, named, without()),
        (ADDS, whole, all, four()),
        (seed, empty, all, Vec::new()),
        (whole, empty, all, Vec::new()),
        (empty, whole, all, four()),
    ] {
        // `ADDS` gives an item of the pack `one`.
        let one = [("x.ron", first)];
        let one = changing("one", &["base"], &one);
        let two = [("x.ron", second)];
        let error = load_mods(&[BASE, one, changing("two", &["base"], &two)]).unwrap_err();
        assert!(error.contains(said), "{first} {second}: {error}");
        let files = ["one", "two"].map(|id| format!("content/{id}/crafting/loot/x.ron"));
        assert!(files.iter().all(|file| error.contains(file)), "{error}");
        assert_eq!(error.lines().count(), 1, "{error}");
        // Whatever their names say of an order.
        for id in ["two", "a"] {
            let depends = changing(id, &["base", "one"], &two);
            let loot = load_mods(&[BASE, one, depends]).unwrap();
            assert_eq!(entries(&loot, "base:pods"), last, "{first} {second}");
        }
    }
    // What both say alike is no clash.
    for (both, count) in [(gone, 2), (whole, 1), (empty, 0), (seed, 3)] {
        let both = [("x.ron", both)];
        let (one, two) = (
            changing("one", &["base"], &both),
            changing("two", &["base"], &both),
        );
        let loot = load_mods(&[BASE, one, two]).unwrap();
        assert_eq!(entries(&loot, "base:pods").len(), count);
    }
    // One that adds what another adds too, of the same name, says it alike or is refused; alike, it is there once.
    let new = |chance: u16| {
        format!(
            r#"(changes: ["base:pods"], entries: [(name: "new", item: "base:gem", chance: {chance})])"#
        )
    };
    let (first, second) = (new(5), new(6));
    for (other, said) in [(&first, None), (&second, Some("the entry `new`"))] {
        let (one, two) = ([("x.ron", &*first)], [("x.ron", &**other)]);
        let one = changing("one", &["base"], &one);
        let loot = load_mods(&[BASE, one, changing("two", &["base"], &two)]);
        match said {
            None => assert_eq!(entries(&loot.unwrap(), "base:pods").len(), 4),
            Some(said) => {
                let error = loot.unwrap_err();
                assert!(error.contains(said), "{error}");
                assert_eq!(error.lines().count(), 1, "{error}");
            }
        }
    }
    // Two files of one pack may not either: none comes after the other.
    let both = [("x.ron", seed), ("y.ron", other)];
    let error = load_mods(&[BASE, changing("one", &["base"], &both)]).unwrap_err();
    assert!(error.contains(named), "{error}");
}

/// A pack that depends on another changes what that one added, and adds to what it replaced.
#[test]
fn a_pack_changes_what_one_it_depends_on_changed() {
    let adds = r#"(changes: ["base:pods"], entries: [(name: "extra", item: "one:gem")])"#;
    let its = [("x.ron", adds)];
    let one = changing("one", &["base"], &its);
    let gone = r#"(changes: ["base:pods"], without: ["extra", "whole", "seed"])"#;
    let its = [("x.ron", gone)];
    let two = changing("two", &["base", "one"], &its);
    let loot = load_mods(&[BASE, one, two]).unwrap();
    assert_eq!(entries(&loot, "base:pods"), listed(&[("base:gem", 7)]));
    let whole = r#"(replaces: ["base:pods"], entries: [(item: "one:gem", chance: 3)])"#;
    let its = [("x.ron", whole)];
    let one = changing("one", &["base"], &its);
    let adds = r#"(changes: ["base:pods"], entries: [(item: "two:gem")])"#;
    let its = [("x.ron", adds)];
    let two = changing("two", &["base", "one"], &its);
    let loot = load_mods(&[BASE, one, two]).unwrap();
    let expected = listed(&[("two:gem", 1_000), ("one:gem", 3)]);
    assert_eq!(entries(&loot, "base:pods"), expected);
}

/// Each mistake of a file that changes tables is told, with the file.
#[test]
fn each_mistake_of_a_change_is_told() {
    let many = |field: &str| {
        let names: String = (0..65).map(|n| format!("\"base:t{n}\",")).collect();
        format!(r#"({field}: [{names}], entries: [(item: "one:gem")])"#)
    };
    let (changes, replaces) = (many("changes"), many("replaces"));
    let gem = r#"entries: [(item: "one:gem")]"#;
    let with = |rest: &str| format!(r#"(changes: ["base:pods"], {rest})"#);
    for (text, said) in [
        (
            format!(r#"(changes: ["base:none"], {gem})"#),
            "`changes`: no loaded pack has the table `base:none`",
        ),
        (
            r#"(replaces: ["base:none"])"#.to_owned(),
            "`replaces`: no loaded pack has the table `base:none`",
        ),
        (
            format!(r#"(changes: ["one:own"], {gem})"#),
            "`one:own` is of this pack itself",
        ),
        (
            r#"(replaces: ["one:own"])"#.to_owned(),
            "`one:own` is of this pack itself",
        ),
        (
            format!(r#"(changes: ["apart:table"], {gem})"#),
            "does not depend on `apart`",
        ),
        (
            format!(r#"(changes: ["pods"], {gem})"#),
            "`pods` is no name of a table",
        ),
        (
            format!(r#"(changes: ["base:pods", "base:pods"], {gem})"#),
            "`changes` names `base:pods` twice",
        ),
        (changes, "`changes`: 65 names, at most 64"),
        (replaces, "`replaces`: 65 names, at most 64"),
        (with(""), "it says nothing"),
        (with(r#"replaces: ["base:sack"]"#), "one of the two"),
        (
            with(r#"without: ["sed"]"#),
            "no table it changes has an entry named `sed`",
        ),
        (
            format!(r#"(without: ["seed"], {gem})"#),
            "`without` is for the tables that it `changes`",
        ),
        (
            with(r#"entries: [(item: "apart:gem")]"#),
            "does not depend on `apart`",
        ),
        (
            with(r#"entries: [(item: "one:none")]"#),
            "has the item `one:none`",
        ),
        (
            with(r#"entries: [(name: "Seed", item: "one:gem")]"#),
            "the name `Seed` is not 1 to 32",
        ),
        (
            with(r#"entries: [(name: "", item: "one:gem")]"#),
            "the name `` is not 1 to 32",
        ),
        (
            with(
                r#"entries: [(name: "a", item: "one:gem"), (name: "a", item: "one:gem", chance: 2)]"#,
            ),
            "entry 2: another is named `a` too",
        ),
        (with(r#"adds: []"#), "adds"),
        // What is added is not what takes a place: a name that is there, or is not, tells which was meant.
        (
            with(r#"entries: [(name: "seed", item: "one:gem")]"#),
            "`base:pods` has an entry named `seed` already: what takes its place goes in `instead`",
        ),
        (
            r#"(changes: ["base:sack", "base:pods"], entries: [(name: "seed", item: "one:gem")])"#
                .to_owned(),
            "`base:pods` has an entry named `seed` already",
        ),
        (
            with(r#"instead: [(name: "sed", item: "one:gem")]"#),
            "`instead`: no table it changes has an entry named `sed`",
        ),
        (
            with(r#"instead: [(item: "one:gem")]"#),
            "`instead`: entry 1: it has no `name`",
        ),
        (
            with(r#"instead: [(name: "seed", item: "one:none")]"#),
            "`instead`: entry 1: no loaded pack has the item `one:none`",
        ),
        (
            with(r#"instead: [(name: "seed", item: "one:gem", chance: 0)]"#),
            "`instead`: entry 1: `chance: 0`",
        ),
        (
            with(r#"without: ["seed"], instead: [(name: "seed", item: "one:gem")]"#),
            "`without` takes `seed` away",
        ),
        (
            with(
                r#"entries: [(name: "a", item: "one:gem")], instead: [(name: "a", item: "one:gem")]"#,
            ),
            "`instead`: entry 1: another is named `a` too",
        ),
        (
            r#"(replaces: ["base:pods"], instead: [(name: "seed", item: "one:gem")])"#.to_owned(),
            "`instead` is for the tables that it `changes`",
        ),
        // Such a file is no table.
        (
            with(r#"entries: [(table: "one:x")]"#),
            "`one:x` is no table",
        ),
    ] {
        let one = [
            ("own.ron", r#"(entries: [(item: "one:gem")])"#),
            ("x.ron", &*text),
        ];
        let one = changing("one", &["base"], &one);
        let apart = [("table.ron", r#"(entries: [(item: "apart:gem")])"#)];
        let apart = changing("apart", &[], &apart);
        let error = load_mods(&[BASE, one, apart]).unwrap_err();
        assert!(error.contains(said), "{text}: {error}");
        assert!(
            error.contains("content/one/crafting/loot/x.ron"),
            "{text}: {error}"
        );
    }
    // Nor may a pack change what another changes with.
    let one = changing("one", &["base"], &[("more.ron", ADDS)]);
    let two = r#"(replaces: ["one:more"])"#;
    let its = [("x.ron", two)];
    let two = changing("two", &["base", "one"], &its);
    let error = load_mods(&[BASE, one, two]).unwrap_err();
    assert!(error.contains("`one:more` is no table"), "{error}");
}

/// The `drops` of a block are its own file's: no entry of them has a name to be changed by.
#[test]
fn an_entry_of_a_block_has_no_name() {
    let error = drops(r#"[(name: "seed", item: "m:gem")]"#).unwrap_err();
    assert!(error.contains("entry 1: a `name`"), "{error}");
}

/// A table whose file is not read is that file's fault alone.
#[test]
fn what_changes_a_table_that_is_not_read_is_not_at_fault() {
    let base = Mod {
        blocks: &[],
        loot: &[("pods.ron", "(entries: [")],
        ..BASE
    };
    let gone = r#"(changes: ["base:pods"], without: ["seed"])"#;
    let its = [("x.ron", gone)];
    let one = changing("one", &["base"], &its);
    let error = load_mods(&[base, one]).unwrap_err();
    assert_eq!(error.matches("content/").count(), 1, "{error}");
    assert!(
        error.contains("content/base/crafting/loot/pods.ron"),
        "{error}"
    );
}

/// How deep tables name tables is judged of what they come to, and the files that changed them are named.
#[test]
fn an_addition_may_neither_close_a_circle_nor_go_too_deep() {
    let circle = r#"(changes: ["base:pods"], entries: [(table: "base:sack")])"#;
    let its = [("x.ron", circle)];
    let one = changing("one", &["base"], &its);
    let error = load_mods(&[BASE, one]).unwrap_err();
    for file in ["base/crafting/loot/pods.ron", "base/crafting/loot/sack.ron"] {
        let line = error.lines().find(|line| line.contains(file)).unwrap();
        assert!(line.contains("leads back to it"), "{error}");
        assert!(line.contains("content/one/crafting/loot/x.ron"), "{error}");
    }
    // `base:sack` names `base:pods`, which gives from three more.
    let deep = [
        (
            "x.ron",
            r#"(changes: ["base:pods"], entries: [(table: "one:a")])"#,
        ),
        ("a.ron", r#"(entries: [(table: "one:b")])"#),
        ("b.ron", r#"(entries: [(table: "one:c")])"#),
        ("c.ron", r#"(entries: [(item: "one:gem")])"#),
    ];
    let error = load_mods(&[BASE, changing("one", &["base"], &deep)]).unwrap_err();
    assert_eq!(error.lines().count(), 1, "{error}");
    assert!(error.contains("base/crafting/loot/sack.ron"), "{error}");
    assert!(error.contains("content/one/crafting/loot/x.ron"), "{error}");
    // A circle that a pack breaks is none.
    let round = Mod {
        blocks: &[],
        loot: &[("a.ron", r#"(entries: [(name: "a", table: "base:a")])"#)],
        ..BASE
    };
    assert!(load_mods(&[round]).is_err());
    let breaks = r#"(changes: ["base:a"], without: ["a"])"#;
    let its = [("x.ron", breaks)];
    let one = changing("one", &["base"], &its);
    assert!(load_mods(&[round, one]).is_ok());
}

/// What a table and a block give at most counts what was added, and so do the entries and the files of one table.
#[test]
fn what_is_added_is_bounded() {
    // `base:tall` gives 1,000 beside four times the table, which gives three at most: twenty more are too many.
    let twenty = r#"(changes: ["base:pods"], entries: [(item: "one:gem", count: 20)])"#;
    let its = [("x.ron", twenty)];
    let one = changing("one", &["base"], &its);
    let error = load_mods(&[BASE, one]).unwrap_err();
    assert!(error.contains("content/base/blocks/tall.ron"), "{error}");
    assert!(error.contains("it may give 1092 items"), "{error}");
    assert!(error.contains("content/one/crafting/loot/x.ron"), "{error}");
    assert_eq!(error.lines().count(), 1, "{error}");

    let plain = Mod {
        blocks: &[],
        ..BASE
    };
    let many = r#"(item: "one:gem"),"#.repeat(64);
    let many = format!(r#"(changes: ["base:pods"], entries: [{many}])"#);
    let files: Vec<String> = (0..65).map(|n| format!("x{n:02}.ron")).collect();
    let of = |text: &str, count: usize| {
        let files: Vec<(&str, &str)> = (files.iter().take(count))
            .map(|file| (file.as_str(), text))
            .collect();
        load_mods(&[plain, changing("one", &["base"], &files)])
    };
    // Three of its own and three times 64, then once more.
    assert_eq!(entries(&of(&many, 3).unwrap(), "base:pods").len(), 195);
    let error = of(&many, 4).unwrap_err();
    assert!(error.contains("has 259 entries with these"), "{error}");
    assert!(error.contains("x03.ron"), "{error}");
    let one = r#"(changes: ["base:pods"], entries: [(item: "one:gem")])"#;
    assert_eq!(entries(&of(one, 64).unwrap(), "base:pods").len(), 67);
    let error = of(one, 65).unwrap_err();
    assert!(error.contains("65 files change it, at most 64"), "{error}");
}

/// A biome that the land has not is told with the table, and the files it may be of.
#[test]
fn a_biome_that_a_change_names_is_told_with_its_file() {
    let cold =
        r#"(changes: ["base:pods"], entries: [(item: "one:gem", when: (biomes: ["one:cold"]))])"#;
    let its = [("x.ron", cold)];
    let one = changing("one", &["base"], &its);
    let loot = load_mods(&[BASE, one]).unwrap();
    let errors = unknown_biomes(&loot, &[]);
    let [error] = &errors[..] else {
        panic!("{errors:?}");
    };
    let error = error.to_string();
    assert!(error.contains("table `base:pods`"), "{error}");
    assert!(error.contains("content/one/crafting/loot/x.ron"), "{error}");
}
