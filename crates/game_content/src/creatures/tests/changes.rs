//! What packs change of the creatures of others, and of where they come from: what it comes to, and every way it is
//! refused.

use super::*;

/// A pack of a test: what it depends on beside the engine's, and its files.
#[derive(Clone, Copy, Default)]
struct Mod<'a> {
    id: &'a str,
    needs: &'a [&'a str],
    creatures: &'a [(&'a str, &'a str)],
    changes: &'a [(&'a str, &'a str)],
    spawns: &'a [(&'a str, &'a str)],
}

/// The pack whose creatures the others change.
const FARM: Mod<'static> = Mod {
    id: "farm",
    needs: &[],
    creatures: &[
        (
            "ewe.ron",
            r#"(body: "walker", tags: ["quiet"],
                gauges: { "fear": (max: 100), "milk": (max: 50) },
                senses: (sees: (range: 9)), group: (within: 9),
                feels: [(of: player, gauge: "fear", within: 4, each_s: 1)],
                does: [
                    (name: "run", rank: 5, do: flee(from: cause("fear"), to: 9)),
                    (name: "sleep", do: sleep(s: 9)),
                    (name: "eat", do: stand(s: 3)),
                ])"#,
        ),
        (
            "lamb.ron",
            r#"(based_on: "ewe", without: ["gauges.milk"], does: [(name: "eat", weight: 3, do: stand(s: 1))])"#,
        ),
        ("post.ron", r#"(body: "walker")"#),
    ],
    changes: &[],
    spawns: &[
        ("ewe.ron", r#"(creature: "ewe", with_land: (one_in: 9))"#),
        ("post.ron", r#"(creature: "post", with_land: (one_in: 9))"#),
    ],
};

/// A pack `id` that depends on the first and changes its creatures as `changes` says.
fn changing<'a>(id: &'a str, changes: &'a [(&'a str, &'a str)]) -> Mod<'a> {
    Mod {
        id,
        needs: &["farm"],
        changes,
        ..Mod::default()
    }
}

/// The same with where creatures come from.
fn bringing<'a>(id: &'a str, spawns: &'a [(&'a str, &'a str)]) -> Mod<'a> {
    Mod {
        id,
        needs: &["farm"],
        spawns,
        ..Mod::default()
    }
}

fn load_mods(mods: &[Mod<'_>]) -> Result<PackCreatures, String> {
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
    let dirs: Vec<String> = mods
        .iter()
        .map(|one| format!("content/{}", one.id))
        .collect();
    let sources = manifests
        .iter()
        .zip(&dirs)
        .map(|(manifest, dir)| PackSource {
            dir,
            manifest,
            block_files: &[],
            body_files: &[("walker.ron", "()")],
            ..engine
        });
    let sources: Vec<_> = std::iter::once(engine).chain(sources).collect();
    let loaded = load_packs(&sources).expect("the packs load");
    let manifests: Vec<PackManifest> = manifests
        .iter()
        .map(|text| parse_manifest(text).unwrap())
        .collect();
    let sources: Vec<_> = (mods.iter().zip(&manifests).zip(&dirs))
        .map(|((one, manifest), dir)| CreatureSource {
            dir,
            manifest,
            files: one.creatures,
            changes: one.changes,
            tags: &[("quiet.ron", "()")],
            spawns: one.spawns,
        })
        .collect();
    let items = load_item_tags::<&str>(&[], &loaded).expect("the tags load");
    load_creatures(&sources, &loaded, &items).map_err(|error| match error {
        LoadError::Invalid(errors) => {
            let errors: Vec<String> = errors.iter().map(ToString::to_string).collect();
            errors.join("\n")
        }
        other => panic!("{other:?}"),
    })
}

fn deeds<'a>(creatures: &'a PackCreatures, name: &str) -> Vec<&'a str> {
    let creature = creatures.get(name).unwrap();
    creature
        .does
        .iter()
        .map(|deed| deed.name.as_str())
        .collect()
}

fn spawn_names(creatures: &PackCreatures) -> Vec<&str> {
    creatures.spawns().map(|(name, _)| name).collect()
}

/// A deed gone, one of the same name in its place, a new one after them; the fields a change does not name stay.
#[test]
fn a_pack_changes_a_creature_of_another() {
    let calm = changing(
        "calm",
        &[(
            "ewe.ron",
            r#"(creatures: ["farm:ewe"], changes: (
                without: ["does.run"],
                does: [(name: "doze", do: stand(s: 4)), (name: "sleep", weight: 2, do: sleep(s: 5))],
                group: (within: 12),
            ))"#,
        )],
    );
    let before = load_mods(&[FARM]).unwrap();
    let after = load_mods(&[FARM, calm]).unwrap();
    assert_eq!(deeds(&before, "farm:ewe"), ["run", "sleep", "eat"]);
    assert_eq!(deeds(&after, "farm:ewe"), ["sleep", "eat", "doze"]);
    let (was, is) = (
        before.get("farm:ewe").unwrap(),
        after.get("farm:ewe").unwrap(),
    );
    assert_ne!(was.does[1], is.does[0], "its sleep is the other's");
    assert_eq!(is.group.as_ref().unwrap().within, 12.0);
    assert_eq!(
        (&was.body, &was.gauges, &was.senses, &was.feels),
        (&is.body, &is.gauges, &is.senses, &is.feels)
    );
    assert_eq!(before.get("farm:post"), after.get("farm:post"));
}

/// What is based on the changed one has the change, but for what its own file says otherwise.
#[test]
fn a_change_goes_down_to_those_based_on_the_changed_one() {
    let calm = changing(
        "calm",
        &[(
            "ewe.ron",
            r#"(creatures: ["farm:ewe"], changes: (
                without: ["does.run", "gauges.farm:milk"], does: [(name: "eat", do: stand(s: 60))],
            ))"#,
        )],
    );
    let before = load_mods(&[FARM]).unwrap();
    // The young one leaves out the milk that is gone already: neither file is at fault.
    let after = load_mods(&[FARM, calm]).unwrap();
    assert_eq!(deeds(&after, "farm:lamb"), ["sleep", "eat"]);
    let eats = |creatures: &PackCreatures, name: &str| {
        let creature = creatures.get(name).unwrap();
        let eats = creature.does.iter().find(|deed| deed.name == "eat");
        eats.unwrap().clone()
    };
    assert_ne!(eats(&before, "farm:ewe"), eats(&after, "farm:ewe"));
    assert_eq!(eats(&before, "farm:lamb"), eats(&after, "farm:lamb"));
    assert_eq!(after.get("farm:ewe").unwrap().gauges.iter().len(), 1);
}

/// What has no name of its own is added once; `without` first, and only what the change says is left.
#[test]
fn what_has_no_name_is_added_to_what_is_there() {
    let more = r#"(creatures: ["farm:ewe"], changes: (gauges: { "trust": (max: 9) }, feels: [
        (of: player, gauge: "farm:fear", within: 4, each_s: 1),
        (of: player, gauge: "trust", within: 2, each_s: 1)]))"#;
    let creatures = load_mods(&[FARM, changing("calm", &[("a.ron", more)])]).unwrap();
    let feels = &creatures.get("farm:ewe").unwrap().feels;
    let gauges: Vec<&str> = feels.iter().map(|feeling| &*feeling.gauge).collect();
    // The first was there already; the gauge without its pack is of the pack that changes.
    assert_eq!(gauges, ["farm:fear", "calm:trust"]);
    let own = r#"(creatures: ["farm:ewe"], changes: (
        without: ["feels", "does.run"], gauges: { "trust": (max: 9) },
        feels: [(of: player, gauge: "trust", within: 2, each_s: 1)]))"#;
    let creatures = load_mods(&[FARM, changing("calm", &[("a.ron", own)])]).unwrap();
    let ewe = creatures.get("farm:ewe").unwrap();
    assert_eq!(ewe.feels.len(), 1);
    assert_eq!(ewe.feels[0].gauge, "calm:trust");
}

/// The body and the group of the pack that changes are its own to name, which the changed pack knows nothing of.
#[test]
fn a_change_names_what_its_own_pack_has() {
    let calm = changing(
        "calm",
        &[(
            "ewe.ron",
            r#"(creatures: ["farm:ewe"], changes: (body: "walker", tags: ["quiet"]))"#,
        )],
    );
    let creatures = load_mods(&[FARM, calm]).unwrap();
    assert_eq!(creatures.get("farm:ewe").unwrap().body, "calm:walker");
    // The one based on it as well.
    assert_eq!(creatures.get("farm:lamb").unwrap().body, "calm:walker");
    let groups: Vec<_> = creatures.tags_of("farm:ewe").collect();
    assert_eq!(groups, ["calm:quiet", "farm:quiet"]);
}

/// A group is those of the packs that this one depends on which are in it by their own files.
#[test]
fn a_change_of_a_group_is_for_those_its_pack_knows_of() {
    let doze = |creatures: &str| {
        format!(
            r#"(creatures: ["{creatures}"], changes: (does: [(name: "doze", do: stand(s: 4))]))"#
        )
    };
    let (group, post) = (doze("#farm:quiet"), doze("farm:post"));
    let joins = [
        ("one.ron", group.as_str()),
        // Another file puts one more in the group: the first is not for it.
        (
            "two.ron",
            r#"(creatures: ["farm:post"], changes: (tags: ["farm:quiet"]))"#,
        ),
    ];
    let calm = changing("calm", &joins);
    let stranger = Mod {
        id: "wild",
        needs: &["farm"],
        creatures: &[("yak.ron", r#"(body: "walker", tags: ["farm:quiet"])"#)],
        ..Mod::default()
    };
    let creatures = load_mods(&[FARM, calm, stranger]).unwrap();
    let dozes = |name: &str| deeds(&creatures, name).contains(&"doze");
    assert!(dozes("farm:ewe") && dozes("farm:lamb"));
    assert!(!dozes("farm:post") && !dozes("wild:yak"));
    let alone = load_mods(&[FARM, changing("calm", &[("a.ron", &post)])]).unwrap();
    assert_eq!(deeds(&alone, "farm:post"), ["doze"]);
}

/// The two files that say one thing otherwise, whose packs know nothing of each other, are both named; whatever else two
/// packs change holds, in any order of the packs.
#[test]
fn two_packs_change_one_creature_unless_they_disagree() {
    let of = |changes: &str| format!(r#"(creatures: ["farm:ewe"], changes: ({changes}))"#);
    let both = |one: &str, two: &str| {
        let (one, two) = (of(one), of(two));
        let (one, two) = ([("a.ron", one.as_str())], [("b.ron", two.as_str())]);
        let (one, two) = (changing("one", &one), changing("two", &two));
        let loaded = load_mods(&[FARM, one, two]);
        assert_eq!(loaded, load_mods(&[FARM, two, one]), "the order decides");
        loaded
    };
    let sleep = |s: u8| format!(r#"does: [(name: "sleep", do: sleep(s: {s}))]"#);
    let feels = |within: u8| {
        format!(r#"feels: [(of: player, gauge: "farm:fear", within: {within}, each_s: 1)]"#)
    };
    for (one, two) in [
        (sleep(4), r#"without: ["does.run"]"#.to_owned()),
        // They agree.
        (sleep(4), sleep(4)),
        (
            r#"without: ["does.run"]"#.to_owned(),
            r#"without: ["does.run"]"#.to_owned(),
        ),
        // Both only take away.
        (
            r#"without: ["does"]"#.to_owned(),
            r#"without: ["does.run"]"#.to_owned(),
        ),
        // Each adds to the list.
        (feels(2), feels(3)),
        (
            format!(r#"without: ["feels"], {}"#, feels(2)),
            format!(r#"without: ["feels"], {}"#, feels(2)),
        ),
    ] {
        let loaded = both(&one, &two);
        assert!(loaded.is_ok(), "{one} and {two}: {loaded:?}");
    }
    for (one, two, part) in [
        (sleep(4), sleep(5), "does.sleep"),
        (
            sleep(4),
            r#"without: ["does.sleep"]"#.to_owned(),
            "does.sleep",
        ),
        (sleep(4), r#"without: ["does"]"#.to_owned(), "does"),
        (
            "group: (within: 12)".to_owned(),
            r#"without: ["group"]"#.to_owned(),
            "group",
        ),
        (
            feels(2),
            r#"without: ["feels", "does.run"]"#.to_owned(),
            "feels",
        ),
        (
            format!(r#"without: ["feels"], {}"#, feels(2)),
            format!(r#"without: ["feels"], {}"#, feels(3)),
            "feels",
        ),
    ] {
        let error = both(&one, &two).unwrap_err();
        for said in [
            "content/one/creature_changes/a.ron",
            "content/two/creature_changes/b.ron",
            "farm:ewe",
            part,
            "too, otherwise",
        ] {
            assert!(error.contains(said), "{one} and {two}, {said}: {error}");
        }
        assert_eq!(error.lines().count(), 1, "{error}");
    }
}

/// One that depends on the other knows what it said, and has the last word.
#[test]
fn a_pack_that_depends_on_another_changes_after_it() {
    let of = |s: u8| {
        format!(
            r#"(creatures: ["farm:ewe"], changes: (does: [(name: "sleep", do: sleep(s: {s}))]))"#
        )
    };
    let (four, five) = (of(4), of(5));
    // The later by its name comes first.
    let (first, last) = ([("a.ron", four.as_str())], [("a.ron", five.as_str())]);
    let first = changing("zeal", &first);
    let last = Mod {
        needs: &["farm", "zeal"],
        ..changing("art", &last)
    };
    let alone = [("a.ron", five.as_str())];
    let alone = load_mods(&[FARM, changing("art", &alone)]).unwrap();
    for order in [[FARM, first, last], [last, first, FARM]] {
        let both = load_mods(&order).unwrap();
        assert_eq!(both.get("farm:ewe"), alone.get("farm:ewe"));
    }
}

#[test]
fn a_change_that_is_not_sound_is_refused() {
    let yak = [("yak.ron", r#"(body: "walker")"#)];
    for (creatures, changes, said) in [
        (
            "farm:goat",
            r#"does: []"#,
            "no pack has the creature `farm:goat`",
        ),
        (
            "#farm:loud",
            "resists_push: 5",
            "no pack has the group `farm:loud`",
        ),
        ("calm:yak", "resists_push: 5", "is of this pack itself"),
        ("yak", "resists_push: 5", "is of this pack itself"),
        ("wild:yak", "resists_push: 5", "does not depend on `wild`"),
        ("farm:ewe", "", "it says nothing"),
        ("farm:ewe", r#"based_on: "farm:post""#, "`changes.based_on`"),
        (
            "farm:ewe",
            r#"without: ["does.fly"]"#,
            "no creature it changes has `does.fly`",
        ),
        // Without its pack, the gauge would be of the one that changes.
        (
            "farm:ewe",
            r#"without: ["gauges.milk"]"#,
            "no creature it changes has `gauges.calm:milk`",
        ),
        ("farm:ewe", r#"without: ["body"]"#, "has `body`"),
        (
            "farm:ewe",
            r#"does: [(name: "a", do: stand(s: 1)), (name: "a", do: stand(s: 2))]"#,
            "two are named `a`",
        ),
        ("farm:ewe", r#"legs: 4"#, "legs"),
        ("#quiet", "resists_push: 5", "`calm:quiet` has no creature"),
        (
            "farm:ewe",
            r#"gauges: { "trust": (max: 9), "calm:trust": (max: 50) }"#,
            "two are named `calm:trust`",
        ),
        (
            "farm:ewe",
            r#"group: (of: ["wild:yak"])"#,
            "pack `calm` does not depend on `wild`",
        ),
        // What the changed creature comes to is judged as any other.
        ("farm:ewe", "resists_push: 101", "is not from 0 to 100"),
        (
            "farm:ewe",
            r#"without: ["gauges.farm:fear"]"#,
            "it has no gauge `farm:fear`",
        ),
    ] {
        let text = format!(r#"(creatures: ["{creatures}"], changes: ({changes}))"#);
        let changes = [("a.ron", text.as_str())];
        let calm = Mod {
            creatures: &yak,
            ..changing("calm", &changes)
        };
        let error = load_mods(&[FARM, calm]).unwrap_err();
        assert!(error.contains(said), "{text}, {said}: {error}");
        assert!(
            error.contains("content/calm/creature_changes/a.ron"),
            "{text}: {error}"
        );
    }
    let none = [("a.ron", "(creatures: [], changes: (resists_push: 5))")];
    let error = load_mods(&[FARM, changing("calm", &none)]).unwrap_err();
    assert!(error.contains("`creatures`: 0 entries"), "{error}");
}

/// A part that none of them has is told, though the change is made twice of the one that is based on the other.
#[test]
fn a_part_that_is_nowhere_is_told_of_a_whole_family() {
    for creatures in [r##""#farm:quiet""##, r#""farm:ewe", "farm:lamb""#] {
        let text = format!(r#"(creatures: [{creatures}], changes: (without: ["does.fly"]))"#);
        let changes = [("a.ron", text.as_str())];
        let error = load_mods(&[FARM, changing("calm", &changes)]).unwrap_err();
        assert!(error.contains("has `does.fly`"), "{creatures}: {error}");
        // One that they have is taken from both.
        let text = text.replace("does.fly", "does.run");
        let changes = [("a.ron", text.as_str())];
        let creatures = load_mods(&[FARM, changing("calm", &changes)]).unwrap();
        assert_eq!(deeds(&creatures, "farm:lamb"), ["sleep", "eat"]);
    }
}

/// The first that fits is done, so that a new rule comes before those there; one of the same name keeps its place.
#[test]
fn a_new_rule_of_what_is_done_to_it_comes_first() {
    let herd = Mod {
        creatures: &[(
            "ewe.ron",
            r#"(body: "walker", takes: [(name: "fed", trust: 1), (name: "not_hungry")])"#,
        )],
        spawns: &[],
        ..FARM
    };
    let tame = [(
        "a.ron",
        r#"(creatures: ["farm:ewe"], changes: (takes: [
            (name: "tame", trusts: 20), (name: "fed", trust: 2), (name: "led")]))"#,
    )];
    let creatures = load_mods(&[herd, changing("calm", &tame)]).unwrap();
    let takes = &creatures.get("farm:ewe").unwrap().takes;
    let names: Vec<&str> = takes.iter().map(|rule| rule.name.as_str()).collect();
    assert_eq!(names, ["tame", "led", "fed", "not_hungry"]);
    assert_eq!(takes[2].trust, 2000);
}

/// The first that holds is shown: a new one comes before those there too, and one goes by its name.
#[test]
fn a_new_name_that_is_shown_comes_first() {
    let herd = Mod {
        creatures: &[(
            "ewe.ron",
            r#"(body: "walker", shows: [(name: "wet", when: in_fluid), (name: "up", when: holds_on)])"#,
        )],
        spawns: &[],
        ..FARM
    };
    let marked = [(
        "a.ron",
        r#"(creatures: ["farm:ewe"], changes: (without: ["shows.up"], shows: [
            (name: "out", when: under_sky)]))"#,
    )];
    let creatures = load_mods(&[herd, changing("calm", &marked)]).unwrap();
    let shows = &creatures.get("farm:ewe").unwrap().shows;
    let names: Vec<&str> = shows.iter().map(|shows| shows.name.as_str()).collect();
    assert_eq!(names, ["out", "wet"]);
}

/// Taken away, or another in its place; what replaces is replaced in turn by a pack that knows of it.
#[test]
fn a_pack_changes_where_the_creatures_of_another_come_from() {
    let gone = [("no_posts.ron", r#"(replaces: ["farm:post"])"#)];
    let creatures = load_mods(&[FARM, bringing("calm", &gone)]).unwrap();
    assert_eq!(spawn_names(&creatures), ["farm:ewe"]);

    let fewer = [(
        "few.ron",
        r#"(replaces: ["farm:ewe"], creature: "farm:ewe", with_land: (one_in: 90))"#,
    )];
    let fewer = bringing("calm", &fewer);
    let creatures = load_mods(&[FARM, fewer]).unwrap();
    assert_eq!(spawn_names(&creatures), ["calm:few", "farm:post"]);

    let none = [("none.ron", r#"(replaces: ["calm:few"])"#)];
    let none = Mod {
        needs: &["farm", "calm"],
        ..bringing("empty", &none)
    };
    let creatures = load_mods(&[FARM, fewer, none]).unwrap();
    assert_eq!(spawn_names(&creatures), ["farm:post"]);
    // Two that only take the same one away agree, and with one that puts another in its place.
    let away = [("away.ron", r#"(replaces: ["farm:ewe"])"#)];
    let two = [bringing("one", &away), bringing("two", &away)];
    let creatures = load_mods(&[FARM, two[0], two[1], fewer]).unwrap();
    assert_eq!(spawn_names(&creatures), ["calm:few", "farm:post"]);
}

#[test]
fn a_replacement_that_is_not_sound_is_refused() {
    let few = r#"(replaces: ["farm:ewe"], creature: "farm:ewe", with_land: (one_in: 90))"#;
    let few = [("few.ron", few)];
    let error = load_mods(&[FARM, bringing("one", &few), bringing("two", &few)]).unwrap_err();
    for said in [
        "content/one/world/spawns/few.ron",
        "content/two/world/spawns/few.ron",
        "only one may",
    ] {
        assert!(error.contains(said), "{said}: {error}");
    }
    for (text, said) in [
        (r#"(replaces: ["farm:goat"])"#, "no pack has `farm:goat`"),
        (r#"(replaces: ["a"])"#, "one of this pack itself"),
        (r#"(replaces: ["wild:yak"])"#, "does not depend on `wild`"),
        ("()", "it says none that comes"),
        (
            r#"(replaces: ["farm:ewe"], with_land: (one_in: 9))"#,
            "it says none that comes",
        ),
        (
            r#"(replaces: ["farm:ewe"], creature: "farm:ewe")"#,
            "none ever comes",
        ),
    ] {
        let files = [("a.ron", text)];
        let error = load_mods(&[FARM, bringing("calm", &files)]).unwrap_err();
        assert!(error.contains(said), "{text}, {said}: {error}");
    }
    // One that cannot be read is told by its own file alone.
    let broken = Mod {
        spawns: &[("ewe.ron", "(creature: ")],
        ..FARM
    };
    let away = [("away.ron", r#"(replaces: ["farm:ewe"])"#)];
    let error = load_mods(&[broken, bringing("calm", &away)]).unwrap_err();
    assert!(!error.contains("content/calm"), "{error}");
}
