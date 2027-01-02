use super::*;
use crate::LoadError;
use crate::blocks::{PackSource, load_packs};
use crate::harms::PackHarms;
use crate::pack::parse_manifest;
use crate::pack_rules::{HarmSource, load_harms};
use crate::statuses::StatusGauge;
use crate::test_support::{GAME_DIR, GAME_HARM_FILES, GAME_MANIFEST, GAME_STATUS_FILES, shipped};

const MANIFEST: &str = r#"(id: "m", version: "0.1.0", api_version: 1,
    depends: [(id: "mossholm", version: "*")])"#;

/// The statuses of a pack with the gauges `m:life` and `m:calm` and these harms, or every error, one a
/// line.
fn load(harms: &[(&str, &str)], files: &[(&str, &str)]) -> Result<PackStatuses, String> {
    let gauges = [("life.ron", "(max: 20)"), ("calm.ron", "(max: 1)")];
    load_beside(&gauges, harms, files)
}

/// As [`load`], beside these gauges.
fn load_beside(
    gauges: &[(&str, &str)],
    harms: &[(&str, &str)],
    files: &[(&str, &str)],
) -> Result<PackStatuses, String> {
    let engine = PackSource {
        dir: crate::test_support::ENGINE_DIR,
        manifest: crate::test_support::ENGINE_MANIFEST,
        block_files: &crate::test_support::ENGINE_BLOCK_FILES,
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
        dir: "content/m",
        manifest: MANIFEST,
        block_files: &[],
        gauge_files: gauges,
        ..engine
    };
    let loaded = load_packs(&[engine, pack]).expect("the packs load");
    let manifest = parse_manifest(MANIFEST).unwrap();
    let harms = HarmSource {
        dir: "content/m",
        manifest: &manifest,
        files: harms,
    };
    let harms = load_harms(&[harms], &loaded).expect("the harms load");
    let source = StatusSource {
        dir: "content/m",
        manifest: &manifest,
        files,
        changes: &[],
    };
    load_statuses(&[source], &loaded, &harms).map_err(|error| match error {
        LoadError::Invalid(errors) => {
            let errors: Vec<String> = errors.iter().map(ToString::to_string).collect();
            errors.join("\n")
        }
        other => panic!("{other:?}"),
    })
}

const COLD: (&str, &str) = ("cold.ron", r#"(takes_from: "m:life")"#);

#[test]
fn a_file_is_a_status_and_what_it_leaves_out_does_nothing() {
    let numb = r#"(lasts_s: 2.5, again: stack(3), gauges: [(gauge: "m:life", each_s: -0.5, once: -1,
        harm: "m:cold")], body: (walk: -20, jump: 100), cannot: [sprint, fly],
        resists: {"m:cold": 50}, survives_death: true, then: "m:tired")"#;
    let statuses = load(&[COLD], &[("numb.ron", numb), ("tired.ron", "()")]).unwrap();
    let statuses: Vec<_> = statuses.iter().collect();
    let (name, numb) = statuses[0];
    assert_eq!((name, numb.lasts_s), ("m:numb", Some(2_500)));
    assert_eq!(numb.again, Again::Stack(3));
    let moved = StatusGauge {
        gauge: "m:life".to_owned(),
        each_s: -500,
        once: -1_000,
        max: 0,
        harm: Some("m:cold".to_owned()),
    };
    assert_eq!(numb.gauges, [moved]);
    let body = StatusBody {
        walk: -20,
        jump: 100,
        ..StatusBody::default()
    };
    assert_eq!(numb.body, body);
    assert_eq!(numb.cannot, [Cannot::Sprint, Cannot::Fly]);
    assert_eq!(numb.resists.get("m:cold"), Some(&50));
    assert!(numb.survives_death);
    assert_eq!(numb.then.as_deref(), Some("m:tired"));
    let (name, tired) = statuses[1];
    assert_eq!(
        (name, tired.lasts_s, tired.again),
        ("m:tired", None, Again::Replace)
    );
    assert!(tired.gauges.is_empty() && !tired.survives_death);
}

/// How far a gauge goes is enough for a status to say of it.
#[test]
fn a_status_may_only_move_the_highest_value_of_a_gauge() {
    let hearty = r#"(gauges: [(gauge: "m:life", max: 4.5)])"#;
    let statuses = load(&[], &[("hearty.ron", hearty)]).unwrap();
    let (_, hearty) = statuses.iter().next().unwrap();
    let moved = &hearty.gauges[0];
    assert_eq!((moved.max, moved.each_s, moved.once), (4_500, 0, 0));
}

#[test]
fn what_cannot_be_is_told_all_at_once() {
    let odd = r#"(lasts_s: 0, again: stack(1), gauges: [(gauge: "m:life"),
        (gauge: "m:calm", each_s: 1, harm: "m:cold"), (gauge: "x:life", once: 1),
        (gauge: "m:none", once: -1, harm: "m:none")], body: (walk: -101, swim: 401, fly: 1),
        resists: {"m:cold": 0, "m:heat": 100}, then: "m:nothing")"#;
    let error = load(&[COLD], &[("odd.ron", odd), ("Odd.ron", "()")]).unwrap_err();
    for expected in [
        "`lasts_s` is from 0.001",
        "`stack(1)`",
        "`m:life`: give it",
        "`m:calm`: a `harm` is for what goes down",
        "does not depend on `x`",
        "no loaded pack has the gauge `m:none`",
        "no loaded pack has the harm `m:none`",
        "harm `m:cold` takes from `m:life`",
        "`body.walk: -101`",
        "`body.swim: 401`",
        "`body.fly: 1`",
        "`resists` `m:cold`: 0",
        "no loaded pack has the harm `m:heat`",
        "no loaded pack has the status `m:nothing`",
        "Odd.ron",
    ] {
        assert!(error.contains(expected), "{expected}: {error}");
    }
    let endless = r#"(again: extend, then: "m:endless")"#;
    let error = load(&[], &[("endless.ron", endless)]).unwrap_err();
    assert!(error.contains("nothing follows it"), "{error}");
    assert!(error.contains("cannot last longer"), "{error}");
    // Misspelt: never a silent default.
    assert!(load(&[], &[("odd.ron", "(last_s: 1)")]).is_err());
}

/// What gives a status is checked with them: a harm here, and the shipped fluids below.
#[test]
fn a_harm_gives_a_status_there_is() {
    let gives = ("cold.ron", r#"(takes_from: "m:life", gives: "m:numb")"#);
    let error = load(&[gives], &[]).unwrap_err();
    assert!(error.contains("harm `m:cold`"), "{error}");
    assert!(
        error.contains("no loaded pack has the status `m:numb`"),
        "{error}"
    );
    assert!(load(&[gives], &[("numb.ron", "(lasts_s: 1)")]).is_ok());
}

/// And a gauge, for as long as it says: a status that ends by itself is none of those.
#[test]
fn a_gauge_gives_a_status_there_is_and_that_lasts() {
    let life = r#"(max: 20, gives: [(status: "m:weak", when: still)])"#;
    let load = |files: &[(&str, &str)]| load_beside(&[("life.ron", life)], &[], files);
    let error = load(&[]).unwrap_err();
    assert!(error.contains("gauge `m:life`"), "{error}");
    assert!(
        error.contains("no loaded pack has the status `m:weak`"),
        "{error}"
    );
    let error = load(&[("weak.ron", "(lasts_s: 3)")]).unwrap_err();
    assert!(error.contains("it has no `lasts_s`"), "{error}");
    // It is not saved with its player, whose value would be cut as it comes back.
    let less = r#"(gauges: [(gauge: "m:life", max: -4)])"#;
    let error = load(&[("weak.ron", less)]).unwrap_err();
    assert!(error.contains("it moves no gauge's `max`"), "{error}");
    assert!(load(&[("weak.ron", "()")]).is_ok());
}

#[test]
fn the_shipped_statuses_load() {
    let loaded = shipped();
    let manifest = parse_manifest(GAME_MANIFEST).unwrap();
    let harms = HarmSource {
        dir: GAME_DIR,
        manifest: &manifest,
        files: &GAME_HARM_FILES,
    };
    let harms = load_harms(&[harms], &loaded).unwrap();
    let source = StatusSource {
        dir: GAME_DIR,
        manifest: &manifest,
        files: &GAME_STATUS_FILES,
        changes: &[],
    };
    let statuses = load_statuses(&[source], &loaded, &harms).unwrap();
    assert_eq!(statuses.iter().len(), GAME_STATUS_FILES.len());
    // None that a gauge gives goes on and off by itself.
    let notes = statuses.swing_notes(&loaded.gauges, &harms);
    assert_eq!(notes, Vec::<String>::new());
}

/// The shipped fluids ask for a status that is there, and long enough not to be given many times a
/// second.
#[test]
fn a_fluid_gives_a_status_of_a_second_at_least() {
    let mut loaded = shipped();
    // Those name other statuses.
    loaded.rules.consumed = Default::default();
    loaded.rules.responds = Default::default();
    loaded.rules.held = Default::default();
    loaded.gauges = Default::default();
    let manifest = parse_manifest(GAME_MANIFEST).unwrap();
    let load = |burning: Option<&str>| {
        let files: Vec<(&str, &str)> = burning
            .map(|text| ("burning.ron", text))
            .into_iter()
            .collect();
        let source = StatusSource {
            dir: GAME_DIR,
            manifest: &manifest,
            files: &files,
            changes: &[],
        };
        load_statuses(&[source], &loaded, &PackHarms::default())
            .map_err(|error| format!("{error:?}"))
    };
    let error = load(None).unwrap_err();
    assert!(error.contains("mossholm_survival:burning"), "{error}");
    let error = load(Some("(lasts_s: 0.9)")).unwrap_err();
    assert!(error.contains("a second at least"), "{error}");
    assert!(load(Some("(lasts_s: 1)")).is_ok() && load(Some("()")).is_ok());
}

#[test]
fn a_status_allows_what_it_does_not_forbid() {
    let winged = "(allows: [glide, fly], body: (glide: 25, glide_fall: -40))";
    let statuses = load(&[], &[("winged.ron", winged)]).unwrap();
    let winged = statuses.iter().next().unwrap().1;
    assert_eq!(winged.allows, [Allows::Glide, Allows::Fly]);
    assert_eq!((winged.body.glide, winged.body.glide_fall), (25, -40));
    for (file, said) in [
        (
            "(allows: [fly], cannot: [sprint, fly])",
            "`fly` is in both `allows` and `cannot`",
        ),
        (
            "(allows: [glide], cannot: [glide])",
            "`glide` is in both `allows` and `cannot`",
        ),
        (
            "(body: (glide_fall: -91))",
            "`body.glide_fall: -91` is not from -90 to 400",
        ),
        ("(body: (glide: 401))", "`body.glide: 401`"),
    ] {
        let error = load(&[], &[("odd.ron", file)]).unwrap_err();
        assert!(error.contains(said), "{file}: {error}");
    }
    assert!(load(&[], &[("odd.ron", "(allows: [noclip])")]).is_err());
}

#[test]
fn a_status_changes_the_hands_within_bounds() {
    let deft = "(hands: (mine: 30, reach: 1.5, strike: -100, recover: 400), resists_push: 100)";
    let statuses = load(&[], &[("deft.ron", deft)]).unwrap();
    let deft = statuses.iter().next().unwrap().1;
    let hands = deft.hands;
    assert_eq!((hands.mine, hands.reach_units()), (30, 6_144));
    assert_eq!((hands.strike, hands.recover), (-100, 400));
    assert_eq!(deft.resists_push, 100);
    for (hands, said) in [
        ("mine: -91", "`hands.mine: -91` is not from -90 to 400"),
        ("mine: 401", "`hands.mine: 401`"),
        (
            "strike: -101",
            "`hands.strike: -101` is not from -100 to 400",
        ),
        ("strike: 401", "`hands.strike: 401`"),
        (
            "recover: -91",
            "`hands.recover: -91` is not from -90 to 400",
        ),
        ("reach: 8.5", "`hands.reach` is from -4 to 8"),
        ("reach: -5", "`hands.reach` is from -4 to 8"),
    ] {
        let error = load(&[], &[("deft.ron", &*format!("(hands: ({hands}))"))]).unwrap_err();
        assert!(error.contains(said), "{hands}: {error}");
    }
    let error = load(&[], &[("firm.ron", "(resists_push: 101)")]).unwrap_err();
    assert!(error.contains("`resists_push: 101`"), "{error}");
}

/// A pack that depends on `m` changes its statuses: one field, an entry by its gauge, one more; and what it comes to is
/// judged as any status, with who changed it in the message.
#[test]
fn a_pack_changes_the_statuses_of_another() {
    const CHANGER: &str = r#"(id: "changer", version: "0.1.0", api_version: 1,
        depends: [(id: "mossholm", version: "*"), (id: "m", version: "*")])"#;
    let numb = r#"(lasts_s: 2, gauges: [(gauge: "m:life", each_s: -0.5, harm: "m:cold")],
        body: (walk: -20, jump: 100), cannot: [sprint], resists: {"m:cold": 50}, then: "m:tired")"#;
    let engine = PackSource {
        dir: crate::test_support::ENGINE_DIR,
        manifest: crate::test_support::ENGINE_MANIFEST,
        block_files: &crate::test_support::ENGINE_BLOCK_FILES,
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
    let m = PackSource {
        dir: "content/m",
        manifest: MANIFEST,
        block_files: &[],
        gauge_files: &[("life.ron", "(max: 20)")],
        ..engine
    };
    let changer = PackSource {
        dir: "content/changer",
        manifest: CHANGER,
        gauge_files: &[("glow.ron", "(max: 5)")],
        ..m
    };
    let loaded = load_packs(&[engine, m, changer]).unwrap();
    let (m, changer) = (
        loaded.manifest("m").unwrap(),
        loaded.manifest("changer").unwrap(),
    );
    let harms = HarmSource {
        dir: "content/m",
        manifest: m,
        files: &[COLD],
    };
    let harms = load_harms(&[harms], &loaded).unwrap();
    let change = |says: &str| {
        let text = format!(r#"(statuses: ["m:numb"], changes: ({says}))"#);
        let own = StatusSource {
            dir: "content/m",
            manifest: m,
            files: &[("numb.ron", numb), ("tired.ron", "()")],
            changes: &[],
        };
        let changing = StatusSource {
            dir: "content/changer",
            manifest: changer,
            files: &[("bright.ron", "()")],
            changes: &[("numb.ron", &*text)],
        };
        load_statuses(&[changing, own], &loaded, &harms).map_err(|error| error.to_string())
    };
    let statuses = change(
        r#"without: ["resists.m:cold"], lasts_s: 9, body: (walk: -40), cannot: [jump],
        gauges: [(gauge: "m:life", each_s: -1), (gauge: "changer:glow", each_s: 1)],
        then: "changer:bright""#,
    )
    .unwrap();
    let all: BTreeMap<&str, &StatusRules> = statuses.iter().collect();
    let numb = all["m:numb"];
    assert_eq!(numb.lasts_s, Some(9_000));
    assert_eq!((numb.body.walk, numb.body.jump), (-40, 100));
    assert_eq!(numb.cannot, [Cannot::Sprint, Cannot::Jump]);
    assert!(numb.resists.is_empty());
    assert_eq!(numb.then.as_deref(), Some("changer:bright"));
    let moved: Vec<_> = (numb.gauges.iter())
        .map(|moved| (moved.gauge.as_str(), moved.each_s, moved.harm.as_deref()))
        .collect();
    let expected = [
        ("m:life", -1_000, Some("m:cold")),
        ("changer:glow", 1_000, None),
    ];
    assert_eq!(moved, expected);

    for (says, why) in [
        // Nothing follows what is never over.
        (r#"without: ["lasts_s"]"#, "nothing follows it"),
        (r#"then: "changer:gone""#, "no loaded pack has the status"),
        (r#"gauges: [(gauge: "m:life", each_s: 0)]"#, "not 0"),
    ] {
        let wrong = change(says).unwrap_err();
        let at = "statuses/numb.ron, changed by content/changer/rules/status_changes/numb.ron: ";
        assert!(wrong.contains(at) && wrong.contains(why), "{says}: {wrong}");
    }
    let wrong = change("lasts: 3").unwrap_err();
    assert!(
        wrong.contains("changer/rules/status_changes/numb.ron:1:"),
        "{wrong}"
    );
}

/// What a realm gives is held to what an item that is worn gives: it comes and goes with the player.
#[test]
fn a_realm_gives_what_it_alone_decides_of() {
    let mut loaded = shipped();
    loaded.rules.statuses = load(
        &[],
        &[
            ("light.ron", "(body: (gravity: -50))"),
            ("short.ron", r#"(lasts_s: 5, then: "m:after")"#),
            ("after.ron", "()"),
            ("fed.ron", r#"(gauges: [(gauge: "m:life", once: 5)])"#),
        ],
    )
    .unwrap();
    let manifest = parse_manifest(MANIFEST).unwrap();
    let wrong = |status: &str| {
        let file = format!(r#"(generation: empty, arrival: (0, 0, 0), statuses: ["{status}"])"#);
        let source = crate::realms::RealmSource {
            dir: "content/m",
            manifest: &manifest,
            files: &[("moon.ron", file.as_str())],
            lands: &[],
            plans: &[],
            changes: &[],
        };
        let names = crate::realms::RealmNames {
            registry: &loaded.registry,
            skies: &loaded.skies,
            dangers: &loaded.rules.dangers,
            modes: &loaded.modes,
            statuses: &loaded.rules.statuses,
            scripts: &crate::realms::RealmScripts::default(),
        };
        let realms = crate::realms::load_realms(&[source], names).unwrap();
        let found = given_by_realms(&realms, &loaded);
        let found: Vec<_> = found.iter().map(ToString::to_string).collect();
        found.join("\n")
    };
    assert_eq!(wrong("m:light"), "");
    for (status, at, expected) in [
        ("m:short", "realm `m:moon`", "it has no `lasts_s`"),
        ("m:fed", "realm `m:moon`", "it moves no gauge at `once`"),
        (
            "m:after",
            "status `m:short`",
            "it gives `m:after`, which realm `m:moon` gives to whoever is there",
        ),
    ] {
        let told = wrong(status);
        assert!(
            told.contains(at) && told.contains(expected),
            "{status}: {told}"
        );
    }
}
