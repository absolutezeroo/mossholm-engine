//! The lab on a small pack that is right, on holes, and on what goes wrong in the lab itself. Nothing here reads a
//! world: the packs are those of this repository, and one more beside them.

use game_content::blocks::PackChoice;
use game_content::modes::{ModeRules, ModeTable};
use game_sim::PlayerMode;

use super::bench::{Lies, paying_mode};
use super::*;
use crate::test_support::{TempDir, copied_content, shipped_content};

const MANIFEST: &str = r#"(id: "m", version: "0.1.0", api_version: 1,
    depends: [(id: "mossholm", version: "*")])"#;

/// The content of this repository, with the pack `m` of these item files.
struct Packs {
    blocks: BlockRegistry,
    content: PackWorldgen,
    lab: PackLab,
    _dir: TempDir,
}

impl Packs {
    fn new(test: &str, items: &[(&str, &str)]) -> Self {
        let dir = TempDir::new("pack-lab", test);
        let content_dir = copied_content(&dir.0);
        let folder = content_dir.join("m/items");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(content_dir.join("m/pack.ron"), MANIFEST).unwrap();
        for (name, text) in items {
            std::fs::write(folder.join(name), text).unwrap();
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
    }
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
    let packs = Packs::new("gives", &[("coin.ron", "(stack: (max: 4))")]);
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
            ("coin.ron", "(stack: (max: 4))"),
            ("stick.ron", "()"),
            ("bell.ron", "(cooldown: (lasts_s: 1), spares_blocks: true)"),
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

/// A section written tomorrow is a check that nobody plays, not one nobody hears of.
#[test]
fn a_section_the_lab_does_not_know_is_missing() {
    let item = ItemType::plain("m:lamp");
    assert_eq!(checks_of(&item, &["glows", "stack"]), ["glows", "stack"]);
    assert!(items::case_of("glows").is_none());
}

#[test]
fn a_panic_is_one_failure() {
    let (blocks, content) = shipped_content();
    let mut bench = None;
    let mut made = 0;
    let mut play = |case: fn(&mut Bench) -> Outcome| {
        played(
            &mut bench,
            || {
                made += 1;
                Bench::new(&blocks, &content)
            },
            case,
        )
    };
    assert_eq!(play(|_| Outcome::Passed), Outcome::Passed);
    let Outcome::Failed { found, .. } = play(|_| panic!("a gear broke")) else {
        panic!("a panic is a failure");
    };
    assert_eq!(found, "a panic (a gear broke)");
    assert_eq!(play(|_| Outcome::Passed), Outcome::Passed);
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
    let outcome = played(
        &mut bench,
        || Err("no mode".to_owned()),
        |_| Outcome::Passed,
    );
    assert_eq!(outcome, Outcome::Blocked("no mode".to_owned()));
}
