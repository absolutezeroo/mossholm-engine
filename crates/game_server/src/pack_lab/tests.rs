//! The lab on a small pack that is right, on holes, and on what goes wrong in the lab itself. Nothing here reads a
//! world: the packs are those of this repository, and one more beside them.

use game_content::blocks::PackChoice;
use game_content::items::Mend;
use game_content::modes::{ModeRules, ModeTable};
use game_sim::PlayerMode;

use super::bench::{Lies, paying_mode};
use super::items::{Asked, Case};
use super::*;
use crate::test_support::{TempDir, copied_content, shipped_content};

const MANIFEST: &str = r#"(id: "m", version: "0.1.0", api_version: 1,
    depends: [(id: "mossholm", version: "*")])"#;

/// The content of this repository, with the pack `m` of these files.
struct Packs {
    blocks: BlockRegistry,
    content: PackWorldgen,
    lab: PackLab,
    _dir: TempDir,
}

impl Packs {
    fn new(test: &str, files: &[(&str, &str)]) -> Self {
        let dir = TempDir::new("pack-lab", test);
        let content_dir = copied_content(&dir.0);
        let folder = content_dir.join("m");
        for (name, text) in [("pack.ron", MANIFEST)].iter().chain(files) {
            let path = folder.join(name);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        }
        let choice = PackChoice {
            add_ons: ["m".to_owned()].into(),
            ..PackChoice::default()
        };
        let (blocks, content) = crate::load_content(&content_dir, &choice).unwrap();
        let lab = PackLab {
            pack: Some("m".to_owned()),
            content_dir,
        };
        Self {
            blocks,
            content,
            lab,
            _dir: dir,
        }
    }

    fn bench(&self) -> Bench {
        Bench::new(&self.blocks, &self.content).unwrap()
    }

    fn ledger(&self) -> Ledger {
        run_pack_lab(&self.blocks, &self.content, &self.lab).unwrap()
    }

    /// How each check of `section` ended, by item.
    fn checked(&self, section: &str) -> Vec<(String, String, Outcome)> {
        let entries = self.ledger().entries().to_vec().into_iter();
        let of_it = |entry: &Entry| {
            (entry.check.strip_prefix(section))
                .is_some_and(|rest| rest.is_empty() || rest.starts_with('.'))
        };
        let entries = entries.filter(of_it);
        entries
            .map(|entry| (entry.thing, entry.check, entry.outcome))
            .collect()
    }

    fn item(&self, name: &str) -> ItemType {
        let items = &self.content.content.items;
        items.get(items.id_of(name).unwrap()).unwrap().clone()
    }

    /// Writes a file of the pack's `tests/`.
    fn write(&self, name: &str, text: &str) {
        let path = self.lab.content_dir.join("m/tests").join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
}

fn entry(thing: &str, check: &str, outcome: Outcome) -> Entry {
    Entry {
        thing: thing.to_owned(),
        check: check.to_owned(),
        outcome,
    }
}

fn wrong() -> Outcome {
    Outcome::Failed {
        expected: "2".to_owned(),
        found: "3 uses".to_owned(),
    }
}

fn lies(slot: u16, name: &str, count: u16) -> Lies {
    Lies {
        slot,
        name: name.to_owned(),
        count,
        wear: 0,
    }
}

fn passed(thing: &str, check: &str) -> (String, String, Outcome) {
    (thing.to_owned(), check.to_owned(), Outcome::Passed)
}

#[test]
fn a_hole_is_neither_exercised_nor_passed() {
    let why = || Outcome::Blocked("no block".to_owned());
    let mut entries: Vec<Entry> = (0..6)
        .map(|number| entry(&format!("m:good_{number}"), "a", Outcome::Passed))
        .collect();
    entries.push(entry("m:bad", "a", wrong()));
    entries.push(entry("m:stuck", "a", why()));
    entries.push(entry("m:stuck_too", "a", why()));
    entries.push(entry("m:hole", "b", Outcome::Missing));
    let ledger = Ledger::new(entries);
    let all = Count {
        applicable: 10,
        exercised: 7,
        passed: 6,
    };
    assert_eq!(ledger.count(None), all);
    let text = ledger.to_text();
    assert!(text.contains("7/10 exercised, 6/10 passed"), "{text}");
    assert!(text.contains("0/1 exercised, 0/1 passed"), "{text}");
    let json = ledger.to_json();
    assert_eq!(json["applicable"], 10);
    assert_eq!(json["checks"].as_array().unwrap().len(), 10);
}

#[test]
fn nothing_to_check_is_not_all_checked() {
    let out = || Outcome::Excluded("a name".to_owned());
    let ledger = Ledger::new(vec![
        entry("m:a", "tags", out()),
        entry("m:b", "tags", out()),
    ]);
    assert_eq!(ledger.count(None), Count::default());
    let text = ledger.to_text();
    // The check, and all of them.
    assert_eq!(text.matches("N/A").count(), 2, "{text}");
    assert!(!text.contains("0/0") && !text.contains("passed"), "{text}");
    assert_eq!(Ledger::default().count(None), Count::default());
}

#[test]
fn only_a_failure_fails() {
    let holes = vec![
        entry("m:a", "a", Outcome::Blocked("no block".to_owned())),
        entry("m:b", "a", Outcome::Missing),
        entry("m:c", "a", Outcome::Elsewhere("wand".to_owned())),
    ];
    assert!(!Ledger::new(holes.clone()).failed());
    let mut all = holes;
    all.push(entry("m:d", "a", wrong()));
    assert!(Ledger::new(all).failed());
}

#[test]
fn the_text_tells_what_to_look_at() {
    let ledger = Ledger::new(vec![
        entry("m:saw", "durability.mine", wrong()),
        entry("m:fine", "durability.mine", Outcome::Passed),
        entry(
            "m:wand",
            "durability.use",
            Outcome::Elsewhere("wand".to_owned()),
        ),
        entry("m:named", "tags", Outcome::Excluded("a name".to_owned())),
    ]);
    let text = ledger.to_text();
    assert!(
        text.contains("  FAILED    m:saw: 3 uses, expected 2\n"),
        "{text}"
    );
    assert!(
        text.contains("  ELSEWHERE m:wand: the scenario `wand`\n"),
        "{text}"
    );
    // Counted, and nothing to look at.
    assert!(
        !text.contains("m:fine") && !text.contains("m:named"),
        "{text}"
    );
}

#[test]
fn a_note_on_nothing_is_an_error() {
    let checks: BTreeSet<(String, String)> = [("m:saw", "stack"), ("m:saw", "glows")]
        .map(|(thing, check)| (thing.to_owned(), check.to_owned()))
        .into();
    let scenarios: BTreeSet<String> = ["saw".to_owned()].into();
    let read = |text: &str| {
        let files = [("tools.ron".to_owned(), text.to_owned())];
        Notes::read("content/m", &files, &scenarios, &checks)
    };
    let notes = read(
        r#"(excludes: [(thing: "m:saw", check: "stack", why: "a reason")],
            scenarios: [(thing: "m:saw", check: "glows", is: "saw")])"#,
    )
    .unwrap();
    let reason = Outcome::Excluded("a reason".to_owned());
    assert_eq!(notes.of("m:saw", "stack"), Some(&reason));
    let scenario = Outcome::Elsewhere("saw".to_owned());
    assert_eq!(notes.of("m:saw", "glows"), Some(&scenario));
    assert_eq!(notes.of("m:saw", "tool"), None);

    for (text, problem) in [
        (
            r#"(excludes: [(thing: "m:axe", check: "stack", why: "a")])"#,
            "no such check",
        ),
        (
            r#"(excludes: [(thing: "m:saw", check: "fuel", why: "a")])"#,
            "no such check",
        ),
        (
            r#"(excludes: [(thing: "m:saw", check: "stack", why: " ")])"#,
            "a `why`",
        ),
        (
            r#"(scenarios: [(thing: "m:saw", check: "glows", is: "axe")])"#,
            "no scenario `content/m/tests/axe.ron`",
        ),
        (
            r#"(excludes: [(thing: "m:saw", check: "stack", why: "a"), (thing: "m:saw", check: "stack", why: "b")])"#,
            "noted twice",
        ),
        ("(leaves_out: [])", "leaves_out"),
    ] {
        let wrong = read(text).unwrap_err();
        let [told] = &wrong[..] else {
            panic!("{wrong:?}");
        };
        assert!(
            told.starts_with("content/m/tests/lab/tools.ron: "),
            "{told}"
        );
        assert!(told.contains(problem), "{told}");
    }
}

/// The whole server runs with a player that no client plays, whose inventory is its own.
#[test]
fn the_bench_gives_and_reads_a_stack() {
    let packs = Packs::new("gives", &[("items/coin.ron", "(stack: (max: 4))")]);
    let mut bench = packs.bench();
    assert!(bench.stacks().is_empty());
    assert_eq!(bench.give("m:coin", 5), 5);
    let five = [lies(0, "m:coin", 4), lies(1, "m:coin", 1)];
    assert_eq!(bench.stacks(), five);
    // Nothing takes them back as time passes.
    bench.tick(60);
    assert_eq!(bench.stacks(), five);
    assert_eq!(bench.give("m:none", 1), 0);

    bench.someone_new().unwrap();
    assert!(bench.stacks().is_empty(), "one who is new has nothing");
}

#[test]
fn a_pack_is_checked_and_its_holes_are_told() {
    let packs = Packs::new(
        "holes",
        &[
            ("items/coin.ron", "(stack: (max: 4))"),
            ("items/stick.ron", "()"),
            (
                "items/bell.ron",
                "(cooldown: (lasts_s: 1), spares_blocks: true)",
            ),
        ],
    );
    let told = [
        entry("m:bell", "cooldown", Outcome::Missing),
        entry("m:bell", "spares_blocks", Outcome::Missing),
        entry("m:coin", "stack", Outcome::Passed),
    ];
    assert_eq!(packs.ledger().entries(), told);

    packs.write("ring.ron", "[]");
    packs.write(
        "lab/all.ron",
        r#"(excludes: [(thing: "m:coin", check: "stack", why: "not now")],
            scenarios: [(thing: "m:bell", check: "cooldown", is: "ring")])"#,
    );
    let told = [
        entry("m:bell", "cooldown", Outcome::Elsewhere("ring".to_owned())),
        entry("m:bell", "spares_blocks", Outcome::Missing),
        entry("m:coin", "stack", Outcome::Excluded("not now".to_owned())),
    ];
    assert_eq!(packs.ledger().entries(), told);

    let unknown = PackLab {
        pack: Some("other".to_owned()),
        ..packs.lab.clone()
    };
    assert_eq!(
        run_pack_lab(&packs.blocks, &packs.content, &unknown),
        Err(PackLabError::NoPack("other".to_owned()))
    );
}

/// What mends a tool is promised by its file: until it is played, it is told.
#[test]
fn what_mends_an_item_is_a_hole() {
    let mut item = ItemType::plain("m:saw");
    let mut wears = Durability::of(9);
    item.durability = Some(wears.clone());
    assert_eq!(checks_of(&item, &["durability"], None), ["durability"]);
    wears.mends = vec![Mend {
        with: "m:blade".to_owned(),
        percent: 25,
        at: vec!["m:bench".to_owned()],
    }];
    item.durability = Some(wears);
    let both = ["durability", "durability.mends"];
    assert_eq!(checks_of(&item, &["durability"], None), both);
    assert!(items::case_of("durability.mends").is_none());
}

/// A section written tomorrow is a check that nobody plays, not one nobody hears of.
#[test]
fn a_section_the_lab_does_not_know_is_missing() {
    let item = ItemType::plain("m:lamp");
    assert_eq!(
        checks_of(&item, &["glows", "stack"], None),
        ["glows", "stack"]
    );
    assert!(items::case_of("glows").is_none());
}

#[test]
fn a_panic_is_one_failure() {
    let (blocks, content) = shipped_content();
    let mut bench = None;
    let mut made = 0;
    let mut play = |case: fn(&mut Bench) -> Result<(), Outcome>| {
        played(
            &mut bench,
            || {
                made += 1;
                Bench::new(&blocks, &content)
            },
            case,
        )
    };
    assert_eq!(play(|_| Ok(())), Outcome::Passed);
    let Outcome::Failed { found, .. } = play(|_| panic!("a gear broke")) else {
        panic!("a panic is a failure");
    };
    assert_eq!(found, "a panic (a gear broke)");
    assert_eq!(play(|_| Ok(())), Outcome::Passed);
    assert_eq!(made, 2, "the bench it broke is not used again");
}

/// Without a mode where things are paid for, nothing can be said of what they cost.
#[test]
fn without_a_mode_that_pays_all_is_blocked() {
    let table = |modes: &[(&str, ModeRules)]| {
        let modes = modes
            .iter()
            .map(|(name, rules)| ((*name).to_owned(), rules.clone()));
        ModeTable::new(modes.collect(), None).unwrap()
    };
    let free = || ModeRules {
        free_items: true,
        ..ModeRules::default()
    };
    let only_free = paying_mode(&table(&[("a:free", free())]));
    assert!(only_free.is_err());
    let both = table(&[("a:free", free()), ("a:plain", ModeRules::default())]);
    assert_eq!(paying_mode(&both), Ok(Some(PlayerMode(1))));
    assert_eq!(paying_mode(&table(&[])), Ok(None));

    let mut bench = None;
    let outcome = played(&mut bench, || Err("no mode".to_owned()), |_| Ok(()));
    assert_eq!(outcome, Outcome::Blocked("no mode".to_owned()));
}

const ROCK: (&str, &str) = (
    "blocks/rock.ron",
    r#"(color: (90, 90, 90), mining: (ticks: 10, tool: "m:cut", tier: 1))"#,
);

const SAW: (&str, &str) = (
    "items/saw.ron",
    r#"(durability: (max: 3), tool: (class: "m:cut", tier: 1, speed: 200))"#,
);

#[test]
fn tools_mine_in_their_time_and_wear_to_their_end() {
    let tool = r#"tool: (class: "m:cut", tier: 1, speed: 300)"#;
    let heavy = format!("(durability: (max: 5, costs: (mine: 2)), {tool})");
    let kept = format!("(durability: (max: 1, at_end: broken), {tool})");
    let turns = format!(r#"(durability: (max: 2, at_end: becomes("m:stub")), {tool})"#);
    let idle = format!("(durability: (max: 2, costs: (mine: 0)), {tool})");
    let packs = Packs::new(
        "tools",
        &[
            ROCK,
            SAW,
            ("items/heavy.ron", &heavy),
            ("items/kept.ron", &kept),
            ("items/turns.ron", &turns),
            ("items/idle.ron", &idle),
            ("items/stub.ron", "(stack: (max: 1))"),
        ],
    );
    let all = ["m:heavy", "m:idle", "m:kept", "m:saw", "m:turns"];
    let tools = all.map(|item| passed(item, "tool.m:cut"));
    assert_eq!(packs.checked("tool"), tools);
    // What costs nothing wears by nothing: no check of `m:idle` plays it.
    let worn = ["m:heavy", "m:kept", "m:saw", "m:turns"];
    let mut expected = vec![(
        "m:idle".to_owned(),
        "durability".to_owned(),
        Outcome::Missing,
    )];
    expected.extend(worn.map(|item| passed(item, "durability.mine")));
    assert_eq!(packs.checked("durability"), expected);
}

/// A tool that no block asks for, or none it is good enough for, is a hole with its reason.
#[test]
fn a_tool_without_a_block_is_blocked() {
    let packs = Packs::new(
        "lost",
        &[
            ROCK,
            (
                "items/lost.ron",
                r#"(durability: (max: 3), tool: (class: "m:none", tier: 1, speed: 200))"#,
            ),
            (
                "items/weak.ron",
                r#"(tool: (class: "m:cut", tier: 0, speed: 200))"#,
            ),
        ],
    );
    let why = |why: &str| Outcome::Blocked(why.to_owned());
    let (lost, weak) = (
        why("no block asks for the class `m:none`"),
        why("no block that a tier of 0 is enough for asks for the class `m:cut`"),
    );
    let mut ends = packs.checked("tool");
    ends.extend(packs.checked("durability"));
    let row =
        |thing: &str, check: &str, end: &Outcome| (thing.to_owned(), check.to_owned(), end.clone());
    assert_eq!(
        ends,
        [
            row("m:weak", "tool.m:cut", &weak),
            row("m:lost", "tool.m:none", &lost),
            row("m:lost", "durability.mine", &lost),
        ]
    );
}

/// How the check `check` of `item` ends on a new player, `wrongly` changing what the lab expects of it and not what the
/// server does.
fn played_wrongly(
    packs: &Packs,
    (item, check): (&str, &str),
    wrongly: impl FnOnce(&mut ItemType, &mut Option<ConsumedRules>),
) -> Outcome {
    let mut item = packs.item(item);
    let asked = Asked::new(&item, check, &packs.content.rules);
    let mut consumed = asked.consumed.cloned();
    wrongly(&mut item, &mut consumed);
    let asked = Asked {
        item: &item,
        check,
        rules: &packs.content.rules,
        consumed: consumed.as_ref(),
    };
    let case: Case = items::case_of(check).unwrap();
    let mut bench = Some(Ok(packs.bench()));
    played(
        &mut bench,
        || Err("the bench is there".to_owned()),
        |bench| case(bench, &asked),
    )
}

/// The lab can fail: a case that is told something else than what the server was finds it.
#[test]
fn a_wrong_expectation_is_found() {
    let packs = Packs::new("wrong", &[ROCK, SAW]);
    let wears = |by: u16| {
        played_wrongly(&packs, ("m:saw", "durability.mine"), |item, _| {
            item.durability.as_mut().unwrap().max += by;
        })
    };
    assert_eq!(wears(0), Outcome::Passed);
    let found = wears(1);
    assert!(matches!(found, Outcome::Failed { .. }), "{found:?}");
    for speed in [199, 300] {
        let found = played_wrongly(&packs, ("m:saw", "tool.m:cut"), |item, _| {
            item.tools[0].speed = speed;
        });
        assert!(
            matches!(found, Outcome::Failed { .. }),
            "{speed}: {found:?}"
        );
    }
}

const LIFE: (&str, &str) = ("rules/gauges/life.ron", "(max: 20, at_min: die)");
const WARM: (&str, &str) = ("rules/statuses/warm.ron", "(lasts_s: 9)");
const COLD: (&str, &str) = ("rules/statuses/cold.ron", "()");

#[test]
fn what_is_consumed_does_what_its_file_says() {
    let packs = Packs::new(
        "consumed",
        &[
            LIFE,
            WARM,
            COLD,
            ("rules/harms/bane.ron", r#"(takes_from: "m:life")"#),
            ("items/bowl.ron", "()"),
            (
                "items/broth.ron",
                r#"(consumed: (takes_s: 1, while_under: [(gauge: "m:life", value: 15)],
                    gauges: [(gauge: "m:life", by: 5)], leaves: "m:bowl"))"#,
            ),
            // It kills who drinks it, and the next is played by someone else.
            (
                "items/bane.ron",
                r#"(stack: (max: 1), consumed: (takes_s: 0.5,
                    gauges: [(gauge: "m:life", by: -50, harm: "m:bane")]))"#,
            ),
            (
                "items/sure.ron",
                r#"(consumed: (takes_s: 0.5, ends: ["m:cold"],
                    gives: [(status: "m:warm", lasts_s: 3)]))"#,
            ),
            (
                "items/clean.ron",
                "(stack: (max: 1), consumed: (takes_s: 0.5, ends_all: true))",
            ),
        ],
    );
    let expected = [
        ("m:bane", "consumed"),
        ("m:broth", "consumed"),
        ("m:clean", "consumed"),
        ("m:sure", "consumed"),
        ("m:clean", "consumed.ends"),
        ("m:sure", "consumed.ends"),
        ("m:broth", "consumed.while_under"),
    ];
    let expected = expected.map(|(item, check)| passed(item, check));
    assert_eq!(packs.checked("consumed"), expected);
}

/// Gauges that go up or down by themselves, fast: what an item does to them, and when it may begin, is seen all the same.
#[test]
fn gauges_that_move_by_themselves_are_judged_too() {
    let dish = |gauge: &str, value: u8| {
        format!(
            r#"(consumed: (takes_s: 1, while_under: [(gauge: "{gauge}", value: {value})],
                gauges: [(gauge: "{gauge}", by: 2)]))"#
        )
    };
    let (up, down, full) = (dish("m:up", 20), dish("m:down", 10), dish("m:down", 20));
    let packs = Packs::new(
        "drift",
        &[
            ("rules/gauges/up.ron", "(max: 20, changes: [(each_s: 1)])"),
            (
                "rules/gauges/down.ron",
                "(max: 20, changes: [(each_s: -1)])",
            ),
            ("items/up.ron", &up),
            ("items/down.ron", &down),
            ("items/full.ron", &full),
        ],
    );
    let ends = packs.checked("consumed");
    let [down, full, up, begins_down, begins_full, begins_up] = &ends[..] else {
        panic!("{ends:?}");
    };
    for (end, item) in [(down, "m:down"), (full, "m:full"), (up, "m:up")] {
        assert_eq!(*end, passed(item, "consumed"));
    }
    for (end, item) in [(begins_down, "m:down"), (begins_up, "m:up")] {
        assert_eq!(*end, passed(item, "consumed.while_under"));
    }
    // Nobody stays full of what goes down: that one who is full is refused cannot be seen.
    assert!(
        matches!(begins_full.2, Outcome::Blocked(_)),
        "{begins_full:?}"
    );
}

/// What ends every status is tried on one that it does not give itself, and what it gives again is not seen to end.
#[test]
fn an_end_that_cannot_be_seen_is_told() {
    let packs = Packs::new(
        "ends",
        &[
            WARM,
            COLD,
            (
                "items/fresh.ron",
                r#"(consumed: (takes_s: 0.5, ends_all: true, gives: [(status: "m:cold")]))"#,
            ),
            (
                "items/again.ron",
                r#"(consumed: (takes_s: 0.5, ends: ["m:warm"], gives: [(status: "m:warm")]))"#,
            ),
        ],
    );
    let ends = packs.checked("consumed.ends");
    let [(_, _, again), fresh] = &ends[..] else {
        panic!("{ends:?}");
    };
    assert!(matches!(again, Outcome::Blocked(why) if why.contains("m:warm")));
    assert_eq!(*fresh, passed("m:fresh", "consumed.ends"));
}

/// A tool that gives a status in hand that makes it mine faster: its time is not for the file of the tool alone to say.
#[test]
fn a_tool_that_changes_the_hands_is_blocked() {
    let packs = Packs::new(
        "deft",
        &[
            ROCK,
            ("rules/statuses/deft.ron", "(hands: (mine: 50))"),
            (
                "items/deft.ron",
                r#"(tool: (class: "m:cut", tier: 1, speed: 200), held: (gives: ["m:deft"]))"#,
            ),
        ],
    );
    let ends = packs.checked("tool");
    let [(_, _, Outcome::Blocked(why))] = &ends[..] else {
        panic!("{ends:?}");
    };
    assert!(why.contains("m:deft"), "{why}");
    // What its tier is for is a hole of its own.
    let tier = (
        "m:deft".to_owned(),
        "tier.m:cut".to_owned(),
        Outcome::Missing,
    );
    assert_eq!(packs.checked("tier"), [tier]);
}

/// What comes out of the block that one mined, which is taken from afar, is not for the next one.
#[test]
fn nothing_is_left_to_the_next_player() {
    let packs = Packs::new(
        "sweep",
        &[
            (
                "blocks/rock.ron",
                r#"(color: (90, 90, 90), drops: [(item: "m:pebble")],
                    mining: (ticks: 10, tool: "m:cut", tier: 1))"#,
            ),
            SAW,
            (
                "items/pebble.ron",
                "(lies: (taken_after_s: 0.5, taken_within: 4))",
            ),
        ],
    );
    let mut bench = packs.bench();
    let target = bench.target("m:cut", 1, &packs.content.rules).unwrap();
    for stays in [true, false] {
        bench.hold("m:saw", 0).unwrap();
        assert!(bench.mine(&target, 5));
        if !stays {
            bench.someone_new().unwrap();
        }
        bench.tick(60);
        // Who mined it does take it.
        let taken = (bench.stacks().iter()).any(|lies| lies.name == "m:pebble");
        assert_eq!(taken, stays);
    }
}

#[test]
fn what_is_consumed_little_by_little_wears() {
    let packs = Packs::new(
        "flask",
        &[
            ("items/bowl.ron", "()"),
            (
                "items/flask.ron",
                "(durability: (max: 2), consumed: (takes_s: 1))",
            ),
            (
                "items/jar.ron",
                r#"(durability: (max: 3), consumed: (takes_s: 0.5, leaves: "m:bowl"))"#,
            ),
        ],
    );
    let all = ["m:flask", "m:jar"];
    assert_eq!(
        packs.checked("consumed"),
        all.map(|item| passed(item, "consumed"))
    );
    assert_eq!(
        packs.checked("durability"),
        all.map(|item| passed(item, "durability.consumed"))
    );
}

/// What comes now and then is not judged: the same check never passes one day and fails the next.
#[test]
fn a_chance_is_not_judged() {
    let maybe = r#"(consumed: (takes_s: 0.1, gives: [(status: "m:warm", chance: 50)]))"#;
    let packs = Packs::new("chance", &[WARM, ("items/maybe.ron", maybe)]);
    let item = packs.item("m:maybe");
    let asked = Asked::new(&item, "consumed", &packs.content.rules);
    let case = items::case_of("consumed").unwrap();
    let mut bench = packs.bench();
    for _ in 0..20 {
        assert_eq!(case(&mut bench, &asked), Ok(()));
    }
    // Nor told as if it was.
    let hole = (
        "m:maybe".to_owned(),
        "consumed.chance".to_owned(),
        Outcome::Missing,
    );
    assert_eq!(packs.checked("consumed.chance"), [hole]);
}

/// A status that moves a gauge at once, beside what the item does to it: the two cannot be told apart.
#[test]
fn a_gauge_moved_twice_is_blocked() {
    let burst = r#"(lasts_s: 9, gauges: [(gauge: "m:life", once: 2)])"#;
    let packs = Packs::new(
        "twice",
        &[
            LIFE,
            ("rules/statuses/burst.ron", burst),
            (
                "items/cake.ron",
                r#"(consumed: (takes_s: 0.5, gauges: [(gauge: "m:life", by: 1)],
                    gives: [(status: "m:burst")]))"#,
            ),
        ],
    );
    let ends = packs.checked("consumed");
    let [(_, _, Outcome::Blocked(why))] = &ends[..] else {
        panic!("{ends:?}");
    };
    assert!(why.contains("m:burst") && why.contains("m:life"), "{why}");
}

#[test]
fn a_wrong_effect_is_found() {
    let packs = Packs::new(
        "effects",
        &[
            LIFE,
            WARM,
            COLD,
            ("rules/statuses/hot.ron", "()"),
            ("items/bowl.ron", "()"),
            (
                "items/stew.ron",
                r#"(consumed: (takes_s: 1, while_under: [(gauge: "m:life", value: 15)],
                    gauges: [(gauge: "m:life", by: 5)], gives: [(status: "m:warm", lasts_s: 3)],
                    ends: ["m:cold"], leaves: "m:bowl"))"#,
            ),
        ],
    );
    let stew = |check: &str, wrongly: fn(&mut ConsumedRules)| {
        played_wrongly(&packs, ("m:stew", check), |_, does| {
            wrongly(does.as_mut().unwrap());
        })
    };
    for check in ["consumed", "consumed.while_under", "consumed.ends"] {
        assert_eq!(stew(check, |_| ()), Outcome::Passed, "{check}");
    }
    let wrong: [(&str, fn(&mut ConsumedRules)); 9] = [
        ("sooner", |does| does.takes_s = 1100),
        ("later", |does| does.takes_s = 900),
        ("begins under less", |does| {
            does.while_under[0].value = 14_000;
        }),
        ("begins under more", |does| {
            does.while_under[0].value = 16_000;
        }),
        ("another amount", |does| does.gauges[0].by = 5001),
        ("another status", |does| {
            does.gives[0].status = "m:cold".to_owned();
        }),
        ("for longer", |does| does.gives[0].lasts_s = Some(4000)),
        ("leaves nothing", |does| does.leaves = None),
        ("ends another", |does| does.ends[0] = "m:hot".to_owned()),
    ];
    for (what, wrongly) in wrong {
        let check = match what {
            "begins under less" | "begins under more" => "consumed.while_under",
            "ends another" => "consumed.ends",
            _ => "consumed",
        };
        let found = stew(check, wrongly);
        assert!(matches!(found, Outcome::Failed { .. }), "{what}: {found:?}");
    }
}

/// What the packs of this repository promise, they keep. A failure here is a mistake of a file, of the server or of the lab:
/// it is looked into, never left out.
#[test]
fn the_shipped_items_keep_what_their_files_say() {
    let content_dir = PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/../../content"));
    let ledger = |pack: Option<&str>| {
        let pack = pack.map(str::to_owned);
        let choice = PackChoice {
            add_ons: pack.iter().cloned().collect(),
            ..PackChoice::default()
        };
        let (blocks, content) = crate::load_content(&content_dir, &choice).unwrap();
        let content_dir = content_dir.clone();
        run_pack_lab(&blocks, &content, &PackLab { pack, content_dir }).unwrap()
    };
    let game = ledger(None);
    let hands = ledger(Some("examples_hands"));
    assert!(!game.failed(), "{}", game.to_text());
    assert!(!hands.failed(), "{}", hands.to_text());
    // Not all of them holes.
    for check in [
        "stack",
        "durability.mine",
        "consumed",
        "consumed.while_under",
    ] {
        let passed = game.count(Some(check)).passed;
        assert!(passed > 0, "{check}\n{}", game.to_text());
    }

    let of = |thing: &str, check: &str| {
        let found = (hands.entries().iter())
            .filter(|entry| entry.thing == thing && entry.check.starts_with(check));
        found.map(|entry| entry.outcome.clone()).collect::<Vec<_>>()
    };
    // A tool of two classes is two promises.
    let both = [Outcome::Passed, Outcome::Passed];
    assert_eq!(of("examples_hands:auger", "tool."), both);
    let told = [Outcome::Elsewhere("snare".to_owned())];
    assert_eq!(of("examples_hands:snare_wand", "drawn"), told);
}
