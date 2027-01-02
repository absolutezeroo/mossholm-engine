//! What a realm's file may say, and every way it is refused, with the file it is wrong in.

use super::*;
use crate::pack::parse_manifest;
use crate::test_support::shipped;

const LAND: &str = include_str!("../../../../content/mossholm_survival/world/worldgen.ron");

/// The realms of one pack, `mymod`, among the shipped ones: `files` of `world/realms/`, `lands` of `world/realm_lands/`.
fn load(files: &[(&str, &str)], lands: &[(&str, &str)]) -> Result<PackRealms, Vec<String>> {
    load_with(files, lands, &[])
}

/// The same, with these `plans` of `world/realm_plans/`.
fn load_plans(files: &[(&str, &str)], plans: &[(&str, &str)]) -> Result<PackRealms, Vec<String>> {
    load_all(files, (&[], plans), &[])
}

/// `mymod:heavy`, and `mymod:winged`, which lets fly.
fn statuses() -> PackStatuses {
    let status = |text| ron::from_str(text).unwrap();
    let all = [
        ("mymod:heavy", status("()")),
        ("mymod:winged", status("(allows: [fly])")),
        ("mymod:far", status("(hands: (reach: 2))")),
        ("mymod:near", status("(hands: (reach: -2))")),
        ("mymod:firm", status(r#"(resists: {"mymod:fall": 60})"#)),
        ("mymod:sturdy", status(r#"(resists: {"mymod:fall": 40})"#)),
    ];
    PackStatuses(all.map(|(name, rules)| (name.to_owned(), rules)).into())
}

/// The same, with these `changes` of `world/worldgen/`.
fn load_with(
    files: &[(&str, &str)],
    lands: &[(&str, &str)],
    changes: &[(&str, &str)],
) -> Result<PackRealms, Vec<String>> {
    load_all(files, (lands, &[]), changes)
}

fn load_all(
    files: &[(&str, &str)],
    (lands, plans): (&[(&str, &str)], &[(&str, &str)]),
    changes: &[(&str, &str)],
) -> Result<PackRealms, Vec<String>> {
    let manifest = parse_manifest(
        r#"(id: "mymod", version: "1.0.0", api_version: 1,
            depends: [(id: "mossholm_survival", version: "*")])"#,
    )
    .unwrap();
    let loaded = shipped();
    let dangers = crate::dangers::load_dangers(&[crate::dangers::DangerSource {
        dir: "content/mymod",
        manifest: &manifest,
        files: &[("grim.ron", "(strikes: 200)")],
    }])
    .unwrap();
    let names = RealmNames {
        registry: &loaded.registry,
        skies: &loaded.skies,
        dangers: &dangers,
        modes: &loaded.modes,
        statuses: &statuses(),
        scripts: &scripts(),
    };
    let source = RealmSource {
        dir: "content/mymod",
        manifest: &manifest,
        files,
        lands,
        plans,
        changes,
    };
    load_realms(&[source], names).map_err(|error| match error {
        LoadError::Invalid(errors) => errors.iter().map(ToString::to_string).collect(),
        error => vec![error.to_string()],
    })
}

/// Those of the packs of these tests: one that says `realms: true`, and a block whose script does not hear of them.
fn scripts() -> RealmScripts {
    RealmScripts {
        packs: BTreeSet::from(["mossholm_survival".to_owned()]),
        lone: BTreeSet::from(["mossholm_survival:oak_door".to_owned()]),
    }
}

/// What is wrong with a pack of the one file `text`.
fn refused(text: &str) -> Vec<String> {
    load(&[("x.ron", text)], &[]).unwrap_err()
}

#[test]
fn a_realm_says_its_land_and_what_it_changes() {
    let sky = shipped().skies.iter().next().unwrap().0.to_owned();
    let depths = format!(
        r#"(generation: land("deep"), sky: "{sky}", hour: 24, danger: "mymod:grim", players_harm: true, on_death: Drop)"#
    );
    let all = load(
        &[
            ("arena.ron", r#"(generation: flat(top: 10, layers: [(block: "mossholm_survival:stone", thick: 3)]))"#),
            ("depths.ron", depths.as_str()),
            ("void.ron", "(generation: empty, arrival: (0, 64, -3))"),
        ],
        &[("deep.ron", LAND)],
    )
    .unwrap();
    let names: Vec<_> = all.iter().map(|(name, _)| name).collect();
    assert_eq!(names, ["mymod:arena", "mymod:depths", "mymod:void"]);
    assert_eq!(all.named("void"), Some("mymod:void"));
    assert_eq!(all.named("nothing"), None);

    let depths = all.get("mymod:depths").unwrap();
    let Generation::Land(land) = &depths.generation else {
        panic!("{:?}", depths.generation);
    };
    assert_eq!(&*land.text, LAND);
    assert_eq!(all.lands().count(), 1);
    assert_eq!(depths.hour, Some(0), "24 is 0 of the next day");
    assert_eq!(depths.danger.as_deref(), Some("mymod:grim"));
    assert_eq!(depths.sky, Some(sky));
    assert_eq!(depths.players_harm, Some(true));
    assert_eq!(depths.on_death, Some(OnDeath::Drop));

    // What is left out is the world's.
    let void = RealmDef {
        generation: Generation::Empty,
        edge: LandEdge::WORLD,
        arrival: Some(BlockPos::new(0, 64, -3)),
        sky: None,
        hour: None,
        danger: None,
        players_harm: None,
        on_death: None,
        comes_back: ComesBack::Main,
        mode: None,
        inventory: None,
        lends_slots: false,
        statuses: Vec::new(),
        changes: RuleSet::default(),
        guards: Vec::new(),
        ends: None,
    };
    assert_eq!(all.get("mymod:void"), Some(&void));
}

#[test]
fn what_nothing_has_is_refused_with_its_file() {
    for (text, why) in [
        (
            r#"(generation: land("deep"))"#,
            "`generation`: no land `deep`, a file of `world/realm_lands/`",
        ),
        (
            r#"(generation: empty, arrival: (0, 0, 0), sky: "mymod:none")"#,
            "`sky`: no sky `mymod:none`",
        ),
        (
            r#"(generation: empty, arrival: (0, 0, 0), danger: "other:calm")"#,
            "`danger`: danger `other:calm`: pack `mymod` does not depend on `other`",
        ),
        (
            r#"(generation: empty, arrival: (0, 0, 0), danger: "mymod:calm")"#,
            "`danger`: no danger `mymod:calm`",
        ),
        (
            r#"(generation: flat(layers: [(block: "mymod:none", thick: 1)]))"#,
            "`layers`: no block `mymod:none`",
        ),
    ] {
        let why = format!("content/mymod/world/realms/x.ron: {why}");
        assert_eq!(refused(text), [why], "{text}");
    }
}

#[test]
fn what_cannot_be_is_refused() {
    let flat = |top: i32, block: &str, thick: u16| {
        format!(
            r#"(generation: flat(top: {top}, layers: [(block: "mossholm_survival:{block}", thick: {thick})]))"#
        )
    };
    for (text, why) in [
        ("(generation: empty)".to_owned(), "`arrival`: an `empty`"),
        (
            "(generation: empty, arrival: (0, 600, 0))".to_owned(),
            "past the edge of the world",
        ),
        (
            "(generation: empty, arrival: (0, 0, 0), hour: 25)".to_owned(),
            "`hour`: expected 0 to 24",
        ),
        ("(generation: flat(layers: []))".to_owned(), "1 to 32"),
        (flat(0, "stone", 0), "0 blocks thick"),
        (flat(0, "water", 1), "is a fluid"),
        (flat(0, "bluebell", 1), "does not hold by itself"),
        (flat(0, "stone", 514), "past the world"),
        (flat(510, "stone", 1), "past the world"),
    ] {
        let errors = refused(&text);
        assert!(
            errors.len() == 1 && errors[0].contains(why),
            "{text}: {errors:?}"
        );
    }
    // To the edges of the world, and no further.
    for (top, thick) in [(0, 513), (509, 1)] {
        let text = flat(top, "stone", thick);
        assert!(load(&[("x.ron", text.as_str())], &[]).is_ok(), "{text}");
    }
}

/// An entry that nothing applies is a mistake, and not a promise.
#[test]
fn an_entry_that_does_nothing_is_unknown() {
    for entry in ["unclaimed: members", "guard: []", "key: \"red\""] {
        let errors = refused(&format!("(generation: empty, arrival: (0, 0, 0), {entry})"));
        assert!(errors[0].contains("x.ron:1:"), "{errors:?}");
    }
}

/// No author loses what players brought by leaving something out, nor writes an end that never comes.
#[test]
fn a_realm_that_ends_says_what_becomes_of_what_was_brought() {
    let with = |says: &str| format!("(generation: empty, arrival: (0, 0, 0), {says})");
    for (says, ends) in [
        ("kept: true", None),
        ("kept: false, on_end: destroy", Some((300, OnEnd::Destroy))),
        (
            "kept: false, on_end: hold(days: 1), ends_after_s: 0",
            Some((0, OnEnd::Hold { days: 1 })),
        ),
        (
            "kept: false, on_end: way_back(days: 365), ends_after_s: 604800",
            Some((604_800, OnEnd::WayBack { days: 365 })),
        ),
        (
            r#"kept: false, on_end: destroy, mode: "mossholm_survival:creative""#,
            Some((300, OnEnd::Destroy)),
        ),
    ] {
        let realms = load(&[("x.ron", with(says).as_str())], &[]).unwrap();
        let (_, realm) = realms.iter().next().unwrap();
        let ends = ends.map(|(after_s, brought)| RealmEnd { after_s, brought });
        assert_eq!(realm.ends, ends, "{says}");
    }
    for (says, why) in [
        ("kept: false", "`on_end`: a realm that is not kept"),
        ("on_end: destroy", "`on_end`: one that is kept"),
        ("ends_after_s: 5", "`ends_after_s`: one that is kept"),
        ("kept: false, on_end: hold(days: 0)", "1 to 365"),
        // What is given there for nothing would come out.
        (
            r#"kept: false, on_end: hold(days: 1), inventory: "mymod:set""#,
            "say `destroy`",
        ),
        (
            r#"kept: false, on_end: way_back(days: 1), mode: "mossholm_survival:creative""#,
            "say `destroy`",
        ),
        ("kept: false, on_end: way_back(days: 366)", "1 to 365"),
        (
            "kept: false, on_end: destroy, ends_after_s: 604801",
            "0 to 604800",
        ),
    ] {
        let errors = refused(&with(says));
        assert!(
            errors.len() == 1 && errors[0].contains(why),
            "{says}: {errors:?}"
        );
    }
}

#[test]
fn a_land_is_held_to_the_rules_of_the_worlds() {
    let named = [("x.ron", r#"(generation: land("deep"))"#)];
    let broken = LAND.replace("\"mossholm_survival:stone\"", "\"mossholm_survival:none\"");
    let errors = load(&named, &[("deep.ron", broken.as_str())]).unwrap_err();
    let file = "content/mymod/world/realm_lands/deep.ron: ";
    assert!(!errors.is_empty());
    assert!(
        errors.iter().all(|error| error.starts_with(file)),
        "the realm that names it is not told again: {errors:?}"
    );
    let errors = load(&named, &[("deep.ron", "(")]).unwrap_err();
    assert!(
        errors.len() == 1 && errors[0].starts_with(file),
        "{errors:?}"
    );
    // One nobody names would be read for nothing, or its realm be misspelt.
    let errors = load(&[], &[("deep.ron", LAND)]).unwrap_err();
    assert_eq!(errors, [format!("{file}no realm of this pack names it")]);
}

#[test]
fn a_file_is_named_as_every_other() {
    let empty = "(generation: empty, arrival: (0, 0, 0))";
    let errors = load(&[("Void.ron", empty), ("void.txt", empty)], &[]).unwrap_err();
    assert_eq!(errors.len(), 2, "{errors:?}");
    let long = format!("{}.ron", "a".repeat(MAX_REALM_NAME_BYTES));
    let errors = load(&[(long.as_str(), empty)], &[]).unwrap_err();
    assert!(errors[0].contains("at most 64 bytes"), "{errors:?}");
}

/// What a world keeps is read back as it was, quotes and line ends of a whole land included, and judged by the blocks there
/// are: a pack may have taken one away since.
#[test]
fn a_land_is_kept_and_read_back() {
    let files = [
        ("deep.ron", r#"(generation: land("deep"))"#),
        (
            "flat.ron",
            r#"(generation: flat(top: 10, layers: [(block: "mossholm_survival:stone", thick: 3)]))"#,
        ),
        ("void.ron", "(generation: empty, arrival: (0, 64, 0))"),
    ];
    let all = load(&files, &[("deep.ron", LAND)]).unwrap();
    let registry = &shipped().registry;
    for (name, realm) in all.iter() {
        for edge in [LandEdge::WORLD, LandEdge::at(4).unwrap()] {
            let kept = realm.generation.to_kept(edge).unwrap();
            let read = Generation::of_kept(&kept, registry).unwrap();
            assert_eq!(read, (realm.generation.clone(), edge), "{name}");
        }
    }
    // What worlds have by now: another text would be another land to them.
    let empty = |edge| Generation::Empty.to_kept(edge).unwrap();
    assert_eq!(empty(LandEdge::WORLD), "empty");
    let edge = LandEdge::at(4).unwrap();
    assert_eq!(empty(edge), "within(chunks:4,land:empty)");
    let flat = &all.get("mymod:flat").unwrap().generation;
    let flat = flat.to_kept(LandEdge::WORLD);
    assert_eq!(
        flat.unwrap(),
        r#"flat(top:10,layers:[(block:"mossholm_survival:stone",thick:3)])"#
    );
    for (text, why) in [
        (
            r#"flat(top:10,layers:[(block:"mymod:gone",thick:3)])"#,
            "no block `mymod:gone`",
        ),
        ("flat(top:10,layers:[])", "`layers`: expected 1 to 32"),
        (r#"land(text:"()",changes:[])"#, "the land the world keeps"),
        ("plan", "the land the world keeps"),
    ] {
        let error = Generation::of_kept(text, registry).unwrap_err().to_string();
        assert!(error.contains(why), "{error}\nexpected: {why}");
    }
}

/// A file of `world/worldgen/` changes the realms it names and no other, and a world keeps it with the land.
#[test]
fn a_realm_has_what_packs_change_of_its_land() {
    let files = [
        ("deep.ron", r#"(generation: land("deep"))"#),
        ("other.ron", r#"(generation: land("deep"))"#),
        ("void.ron", "(generation: empty, arrival: (0, 64, 0))"),
    ];
    let lands = [("deep.ron", LAND)];
    let low = r#"(realms: ["main", "deep"], surface_depth: Some(3))"#;
    let of_the_main_one = "(surface_depth: Some(7))";
    let changes = [("low.ron", low), ("more.ron", of_the_main_one)];
    let all = load_with(&files, &lands, &changes).unwrap();
    let land = |name: &str| match &all.get(name).unwrap().generation {
        Generation::Land(land) => land.clone(),
        other => panic!("{other:?}"),
    };
    let (deep, other) = (land("mymod:deep"), land("mymod:other"));
    assert_eq!(deep.settings.surface_depth, 3);
    assert_eq!(deep.changes.len(), 1);
    assert_eq!(&*deep.text, LAND);
    assert_ne!(other.settings.surface_depth, 3);
    assert!(other.changes.is_empty());
    let kept = Generation::Land(deep.clone()).to_kept(LandEdge::WORLD);
    let (read, _) = Generation::of_kept(&kept.unwrap(), &shipped().registry).unwrap();
    assert_eq!(read, Generation::Land(deep));

    for (text, why) in [
        (
            r#"(realms: ["gone"])"#,
            "`realms`: no pack has the realm `mymod:gone`",
        ),
        (
            r#"(realms: ["void"])"#,
            "`realms`: `mymod:void` is not generated as the game's own land",
        ),
        (
            r#"(realms: ["other:deep"])"#,
            "pack `mymod` does not depend on `other`",
        ),
        (
            r#"(realms: ["deep"], default_block: Some("mossholm_survival:none"))"#,
            "mossholm_survival:none",
        ),
    ] {
        let errors = load_with(&files, &lands, &[("x.ron", text)]).unwrap_err();
        assert!(errors.iter().any(|error| error.contains(why)), "{errors:?}");
    }
}

/// Written down: the land of every realm there is hangs on it.
#[test]
fn each_realm_has_a_seed_of_its_own() {
    let seeds = [
        realm_seed(7, "ns:deep", ""),
        realm_seed(7, "ns:deep", "a"),
        realm_seed(7, "ns:deepa", ""),
        realm_seed(8, "ns:deep", ""),
    ];
    let different: BTreeSet<u64> = seeds.into_iter().collect();
    assert_eq!(different.len(), 4);
    assert_eq!(seeds[0], realm_seed(7, "ns:deep", ""));
}

/// What a realm lends is named as anywhere else, and a mode that gives things for nothing keeps them somewhere.
#[test]
fn a_realm_lends_what_the_packs_have() {
    let lends = |what: &str| format!("(generation: empty, arrival: (0, 0, 0), {what})");
    let text = lends(
        r#"comes_back: way_back, mode: "mossholm_survival:creative", inventory: "mymod:depths",
            statuses: ["mymod:winged", "mymod:heavy"]"#,
    );
    let all = load(&[("x.ron", text.as_str())], &[]).unwrap();
    let realm = all.get("mymod:x").unwrap();
    assert_eq!(realm.comes_back, ComesBack::WayBack);
    assert_eq!(realm.mode.as_deref(), Some("mossholm_survival:creative"));
    assert_eq!(realm.inventory.as_deref(), Some("mymod:depths"));
    assert_eq!(realm.statuses, ["mymod:winged", "mymod:heavy"]);
    for changed in ["fly", "catalogue", "harmed"] {
        let one = RuleSet::default().and(changed).unwrap();
        assert_eq!(realm.changes.first_shared(one), Some(changed));
    }

    for (what, why) in [
        (r#"mode: "mymod:none""#, "`mode`: no mode `mymod:none`"),
        (
            r#"mode: "other:one""#,
            "`mode`: mode `other:one`: pack `mymod` does not depend on `other`",
        ),
        (
            r#"inventory: "depths""#,
            "`inventory`: `depths` is no `pack:name` of at most 64 bytes",
        ),
        (
            r#"inventory: "other:set""#,
            "`inventory`: set of slots `other:set`: pack `mymod` does not depend on `other`",
        ),
        (
            r#"statuses: ["mymod:heavy", "mymod:heavy"]"#,
            "`statuses`: `mymod:heavy` twice",
        ),
        (
            r#"statuses: ["mymod:none"]"#,
            "`statuses`: no status `mymod:none`",
        ),
    ] {
        let why = format!("content/mymod/world/realms/x.ron: {why}");
        assert_eq!(refused(&lends(what)), [why], "{what}");
    }
    let many: Vec<_> = (0..9).map(|n| format!(r#""mymod:s{n}""#)).collect();
    let many = refused(&lends(&format!("statuses: [{}]", many.join(", "))));
    assert!(many[0].ends_with("`statuses`: at most 8"), "{many:?}");
}

/// A pack that guards knows of realms and has a script to guard with, and this one sees to it that it is there.
#[test]
fn a_realm_is_guarded_by_packs_that_can() {
    let guarded =
        |guards: &str| format!("(generation: empty, arrival: (0, 0, 0), guards: [{guards}])");
    let one = load(&[("x.ron", &guarded("\"mossholm_survival\""))], &[]).unwrap();
    assert_eq!(one.get("mymod:x").unwrap().guards, ["mossholm_survival"]);
    for (guards, why) in [
        (
            r#""mymod""#,
            "`mymod` has no script, or does not say `realms: true`",
        ),
        (r#""other""#, "pack `mymod` does not depend on `other`"),
        (
            r#""mossholm_survival", "mossholm_survival""#,
            "`mossholm_survival` twice",
        ),
    ] {
        let wrong = refused(&guarded(guards));
        assert_eq!(wrong.len(), 1, "{wrong:?}");
        assert!(wrong[0].ends_with(why), "{wrong:?}");
    }
    let many = refused(&guarded(&["\"mossholm_survival\""; 9].join(", ")));
    assert!(many[0].ends_with("`guards`: at most 8"), "{many:?}");
}

const ROOMS: &str = r#"(
    keys: { "S": "mossholm_survival:stone" },
    rooms: { "hall": [["SSS"], ["   "]] },
    lays: [(room: "hall", at: (-1, 64, 0)), (room: "hall", at: (30, 64, 0))],
)"#;

/// A plan is a file of the pack of who names it, held to the realm it is of, and kept whole with it.
#[test]
fn a_realm_is_laid_by_a_plan() {
    let of = |rest: &str| format!(r#"(generation: plan("rooms"), {rest})"#);
    let load = |text: &str, rooms: &str| load_plans(&[("x.ron", text)], &[("rooms.ron", rooms)]);
    let whole = of("arrival: (0, 65, 0)");
    let realms = load(&whole, ROOMS).unwrap();
    let realm = realms.get("mymod:x").unwrap();
    let Generation::Plan(plan) = &realm.generation else {
        panic!("{:?}", realm.generation);
    };
    assert_eq!((plan.rooms.len(), plan.lays.len()), (1, 2));
    let registry = &shipped().registry;
    let text = realm.generation.to_kept(realm.edge).unwrap();
    let (kept, _) = Generation::of_kept(&text, registry).unwrap();
    assert_eq!(kept, realm.generation);

    let door = r#"(
        keys: { "d": "mossholm_survival:oak_door", "D": "mossholm_survival:oak_door[part=1]" },
        rooms: { "way": [["d"], ["D"]] },
        lays: [(room: "way", at: (0, 64, 0))],
    )"#;
    let other = ROOMS.replace("mossholm_survival", "elsewhere");
    for (text, rooms, why) in [
        (of("extent: 64"), ROOMS, "`arrival`: a `plan` does not say"),
        (
            of("extent: 32, arrival: (0, 65, 0)"),
            ROOMS,
            "the room at (30, 64, 0) goes past the edge of the realm",
        ),
        (whole.clone(), &*other, "no block `elsewhere:stone`"),
        // Its script does not hear of realms.
        (whole.clone(), door, "its script would hear nothing there"),
        (
            whole.replace("rooms", "halls"),
            ROOMS,
            "no plan `halls`, a file of `world/realm_plans/`",
        ),
        (
            whole.replace("rooms", "halls"),
            ROOMS,
            "no realm of this pack names it",
        ),
    ] {
        let wrong = load(&text, rooms).unwrap_err();
        assert!(
            wrong.iter().any(|one| one.contains(why)),
            "{why}: {wrong:?}"
        );
    }
}

/// A lock whose script hears nothing of the realm would lock nothing there.
#[test]
fn no_layer_is_of_a_block_whose_script_knows_the_main_realm_alone() {
    let wrong = refused(
        r#"(generation: flat(top: 10, layers: [(block: "mossholm_survival:oak_door[half=lower]", thick: 1)]))"#,
    );
    assert!(
        wrong
            .iter()
            .any(|why| why.contains("its script would hear nothing there")),
        "{wrong:?}"
    );
}

/// Blocks that are free there would be carried out of it.
#[test]
fn a_mode_that_gives_for_nothing_needs_a_set_of_slots() {
    let manifest = parse_manifest(r#"(id: "mymod", version: "1.0.0", api_version: 1)"#).unwrap();
    let free = crate::modes::ModeRules {
        free_blocks: true,
        ..crate::modes::ModeRules::PLAIN
    };
    let kept = crate::modes::ModeRules {
        inventory: Some("mymod:free".to_owned()),
        ..free.clone()
    };
    let modes = [("mymod:free", free), ("mymod:kept", kept)];
    let modes = modes.map(|(name, rules)| (name.to_owned(), rules));
    let modes = ModeTable::new(modes.into(), Some(0)).unwrap();
    let loaded = shipped();
    let names = RealmNames {
        registry: &loaded.registry,
        skies: &loaded.skies,
        dangers: &loaded.rules.dangers,
        modes: &modes,
        statuses: &loaded.rules.statuses,
        scripts: &RealmScripts::default(),
    };
    let wrong = |mode, set| {
        let changes = changes_of(&manifest, (Some(mode), set, &[]), names);
        changes.err().unwrap_or_default()
    };
    assert_eq!(
        wrong("mymod:free", None),
        ["`mode`: `mymod:free` gives things for nothing, say the `inventory` they stay in"]
    );
    assert!(wrong("mymod:free", Some("mymod:own")).is_empty());
    assert!(wrong("mymod:kept", None).is_empty());
}

/// What statuses do as a mode would counts as that, had together: a server that lets no realm do it is not gone around.
#[test]
fn a_status_changes_the_rules_a_mode_would() {
    let changes = |given: &str| {
        let text = format!("(generation: empty, arrival: (0, 0, 0), statuses: [{given}])");
        let all = load(&[("x.ron", text.as_str())], &[]).unwrap();
        let changes = all.get("mymod:x").unwrap().changes;
        let rules = ["fly", "more_reach", "harmed"];
        rules.map(|rule| (changes.first_shared(RuleSet::NONE.and(rule).unwrap())).is_some())
    };
    assert_eq!(changes(r#""mymod:winged""#), [true, false, false]);
    assert_eq!(changes(r#""mymod:far""#), [false, true, false]);
    assert_eq!(changes(r#""mymod:far", "mymod:near""#), [false; 3]);
    assert_eq!(changes(r#""mymod:firm""#), [false; 3]);
    let both = changes(r#""mymod:firm", "mymod:sturdy""#);
    assert_eq!(both, [false, false, true]);
}

/// A land ends where its file says, at a whole number of chunks, and nobody comes past it.
#[test]
fn a_land_may_end_before_the_world_does() {
    let empty = |extent: i32, x: i32| {
        format!("(generation: empty, arrival: ({x}, 64, 0), extent: {extent})")
    };
    let all = load(&[("x.ron", empty(64, -64).as_str())], &[]).unwrap();
    assert_eq!(all.get("mymod:x").unwrap().edge, LandEdge::at(2).unwrap());
    for extent in [0, -32, 33, 32_768, i32::MIN] {
        let wrong = refused(&empty(extent, 0));
        assert!(wrong[0].contains("`extent`: a multiple of 32"), "{wrong:?}");
    }
    let wrong = refused(&empty(64, 64));
    assert!(
        wrong[0].ends_with("past the edge of the realm"),
        "{wrong:?}"
    );
}
