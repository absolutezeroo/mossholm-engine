//! What a played case leaves behind it (`docs/specs/playtesting.md`): who asked what, who was told what, what the
//! file held, and the verdict. Written at every run in `target/qa/last/<test>/`, and kept with the world in
//! `target/qa/runs/` when the case did not pass. `cargo xtask qa` reads both.
//!
//! Only a broken rule is a failure. A case that could not be set up is blocked; one that waited in vain or met
//! anything else is inconclusive: a deadline says nothing of the game by itself.

use std::collections::BTreeMap;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use game_protocol::{PROTOCOL_VERSION, WireContentHash};
use serde::Serialize;
use serde_json::{Value, json};

use super::{Expected, Fault, StoredCount, TempDir, WORLD_SEED, faults};

/// The version of the files written here, which `cargo xtask qa` checks before it reads the rest.
const FORMAT: u32 = 1;
/// The lines a trace holds at most: a case that never ends does not fill the disk.
const MAX_LINES: usize = 20_000;

/// How far a case went.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Stage {
    /// Making what the case starts from: a panic here says nothing of what it tests.
    Prepare,
    /// What the case is about.
    Play,
    /// What came of it.
    Settle,
}

impl Stage {
    const fn name(self) -> &'static str {
        match self {
            Self::Prepare => "prepare",
            Self::Play => "play",
            Self::Settle => "settle",
        }
    }
}

/// A rule found broken.
#[derive(Clone, Debug)]
pub(crate) struct Finding {
    pub(crate) rule: &'static str,
    /// The kind of thing it is about: an item's name, never a world's own number.
    pub(crate) item: String,
    /// How it is broken, in one word.
    pub(crate) shape: &'static str,
    /// Which look found it.
    pub(crate) when: String,
    pub(crate) expected: Value,
    pub(crate) found: Value,
}

/// A case being played. Dropped, it writes what it saw, a panic going on or not: declare it before whatever holds
/// the world's files, so that they are closed by then.
pub(crate) struct Case {
    /// `target/qa`, or a test's own folder.
    root: PathBuf,
    /// `module::function`, as nextest names it.
    test: String,
    /// The case of the guide it plays: `CHEST-01`.
    id: &'static str,
    /// What the players do: `container.take`.
    operation: &'static str,
    parameters: Value,
    stage: Stage,
    /// What is waited for, if something is.
    waited: Option<String>,
    finding: Option<Finding>,
    content: Option<String>,
    lines: Vec<String>,
    /// The number of each stack in the trace, by its id: an id depends on what the world gave before.
    stacks: BTreeMap<u64, usize>,
    world: TempDir,
}

impl Case {
    /// The case `id` played by the test `test`, in a new folder for its world.
    pub(crate) fn new(
        test: &str,
        id: &'static str,
        operation: &'static str,
        parameters: Value,
    ) -> Self {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/qa");
        Self::written_in(root, test, id, operation, parameters)
    }

    fn written_in(
        root: PathBuf,
        test: &str,
        id: &'static str,
        operation: &'static str,
        parameters: Value,
    ) -> Self {
        Self {
            root,
            test: test.to_owned(),
            id,
            operation,
            parameters,
            stage: Stage::Prepare,
            waited: None,
            finding: None,
            content: None,
            lines: Vec::new(),
            stacks: BTreeMap::new(),
            world: TempDir::new(&test.replace("::", "-")),
        }
    }

    /// The file of the case's world.
    pub(crate) fn world_file(&self) -> PathBuf {
        self.world.path().join("world.sqlite")
    }

    pub(crate) fn stage(&mut self, stage: Stage) {
        self.stage = stage;
        self.note(None, "case", "stage", &stage.name());
    }

    /// What the case waits for from now on, `None` once it came.
    pub(crate) fn waits_for(&mut self, what: Option<&str>) {
        self.waited = what.map(str::to_owned);
    }

    /// The content the server announced.
    pub(crate) fn content(&mut self, hash: WireContentHash) {
        self.content = Some(hash.0.iter().map(|byte| format!("{byte:02x}")).collect());
    }

    /// One line of the trace: at the server's `tick`, `who` did (`did`) that. A stack is named by its rank among those
    /// the trace speaks of, and the ticks inside `what` are left out: two runs of a case then read the same.
    pub(crate) fn note(&mut self, tick: Option<u32>, who: &str, did: &str, what: &impl Serialize) {
        if self.lines.len() > MAX_LINES {
            return;
        }
        let line = if self.lines.len() == MAX_LINES {
            json!({ "tick": tick, "who": "case", "did": "stage", "what": "the trace stops here: too long" })
        } else {
            let mut what = serde_json::to_value(what).unwrap_or(Value::Null);
            self.make_stable(&mut what);
            json!({ "tick": tick, "who": who, "did": did, "what": what })
        };
        self.lines.push(line.to_string());
    }

    fn make_stable(&mut self, value: &mut Value) {
        match value {
            Value::Object(members) => {
                members.remove("tick");
                // A stack as a client names it, or as it is told: elsewhere `item` is a type.
                if members.contains_key("at") || members.contains_key("kind") {
                    let id = members.get("item").and_then(Value::as_u64);
                    if let Some(id) = id {
                        let next = self.stacks.len() + 1;
                        let rank = *self.stacks.entry(id).or_insert(next);
                        members.insert("item".to_owned(), json!(format!("stack#{rank}")));
                    }
                }
                for member in members.values_mut() {
                    self.make_stable(member);
                }
            }
            Value::Array(values) => {
                for value in values {
                    self.make_stable(value);
                }
            }
            Value::Null | Value::Bool(_) | Value::Number(_) | Value::String(_) => {}
        }
    }

    /// Ends the case here if a rule is broken.
    #[track_caller]
    pub(crate) fn judge(&mut self, finding: Option<Finding>) {
        self.finding = finding;
        assert!(self.finding.is_none(), "{:#?}", self.finding);
    }

    /// Ends the case here unless the closed world holds all that is `expected`, no more and no less. `when` says which
    /// look this is.
    #[track_caller]
    pub(crate) fn check_total(
        &mut self,
        when: &str,
        stored: &[StoredCount],
        expected: &[Expected<'_>],
    ) {
        let rows: Vec<Value> = (stored.iter())
            .map(|stack| json!([stack.item, format!("{:?}", stack.place), stack.count]))
            .collect();
        self.note(None, "file", "holds", &rows);
        let finding = expected.iter().find_map(|expected| {
            let fault = faults(stored, expected)?;
            let place = expected.place.map(|place| format!("{place:?}"));
            Some(Finding {
                rule: "inventory.closed_total",
                item: expected.item.to_owned(),
                shape: fault.shape(),
                when: when.to_owned(),
                expected: json!({ "total": expected.total, "place": place }),
                found: found(&fault),
            })
        });
        self.judge(finding);
    }

    fn verdict(&self, panicking: bool) -> &'static str {
        match (&self.finding, panicking, self.stage) {
            (Some(_), _, _) => "failed",
            (None, false, _) => "passed",
            (None, true, Stage::Prepare) => "blocked",
            (None, true, Stage::Play | Stage::Settle) => "inconclusive",
        }
    }

    /// The name shared by every run that ended the same way: no world, place, tick nor id in it.
    fn issue(&self, verdict: &str) -> Option<String> {
        if let Some(finding) = &self.finding {
            let Finding {
                rule, item, shape, ..
            } = finding;
            return Some(format!("{rule}/{}/{item}/{shape}", self.operation));
        }
        let reached = self.waited.as_deref().unwrap_or(self.stage.name());
        (verdict != "passed").then(|| format!("{verdict}/{}/{reached}", self.operation))
    }

    fn write(&self, panicking: bool) -> std::io::Result<()> {
        static WRITTEN: AtomicU32 = AtomicU32::new(0);
        let at_ms = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |since| since.as_millis() as u64);
        let verdict = self.verdict(panicking);
        let (commit, modified) = revision();
        let manifest = json!({
            "format": FORMAT,
            "case": self.id,
            "operation": self.operation,
            "parameters": self.parameters,
            "package": env!("CARGO_PKG_NAME"),
            "binary": env!("CARGO_CRATE_NAME"),
            "test": self.test,
            "commit": commit,
            "modified": modified,
            "protocol": PROTOCOL_VERSION,
            "content": self.content,
            "seed": WORLD_SEED,
        });
        let file = self.world_file();
        // With its journal beside it, the database is still open: a copy of it could miss the last commits.
        let closed = file.exists() && !file.with_extension("sqlite-wal").exists();
        let mut report = json!({
            "format": FORMAT,
            "at_ms": at_ms,
            "verdict": verdict,
            "issue": self.issue(verdict),
            "stage": self.stage.name(),
            "waited_for": self.waited,
            "world_kept": closed && verdict != "passed",
        });
        if let Some(finding) = &self.finding {
            // The only rules checked here are about items lost, made twice or given to another.
            report["severity"] = json!("P0");
            report["rule"] = json!(finding.rule);
            report["item"] = json!(finding.item);
            report["shape"] = json!(finding.shape);
            report["when"] = json!(finding.when);
            report["expected"] = finding.expected.clone();
            report["found"] = finding.found.clone();
        }
        let name = self.test.replace("::", "-");
        let put = |folder: &Path| -> std::io::Result<()> {
            std::fs::create_dir_all(folder)?;
            std::fs::write(folder.join("manifest.json"), format!("{manifest:#}\n"))?;
            std::fs::write(folder.join("trace.jsonl"), self.lines.join("\n") + "\n")?;
            // The last one: a folder that has it has the others.
            std::fs::write(folder.join("report.json"), format!("{report:#}\n"))
        };
        put(&self.root.join("last").join(&name))?;
        if verdict == "passed" {
            return Ok(());
        }
        let number = WRITTEN.fetch_add(1, Ordering::Relaxed);
        let run = format!("{name}-{at_ms}-{}-{number}", std::process::id());
        let run = self.root.join("runs").join(run);
        put(&run)?;
        if closed {
            std::fs::copy(&file, run.join("world.sqlite"))?;
        }
        writeln!(
            std::io::stderr(),
            "{} {verdict}: {}",
            self.id,
            run.display()
        )
    }
}

impl Drop for Case {
    fn drop(&mut self) {
        // Never a second panic, which would end the process before anything is told.
        if let Err(error) = self.write(std::thread::panicking()) {
            let _ = writeln!(std::io::stderr(), "{}: nothing kept: {error}", self.id);
        }
    }
}

fn found(fault: &Fault) -> Value {
    let places = (fault.found().iter()).map(|(place, count)| json!([format!("{place:?}"), count]));
    let places: Vec<Value> = places.collect();
    let total: i64 = fault.found().iter().map(|(_, count)| count).sum();
    json!({ "total": total, "places": places })
}

/// The commit these tests are run from, and whether files changed since.
fn revision() -> (&'static str, Option<bool>) {
    static REVISION: OnceLock<(String, Option<bool>)> = OnceLock::new();
    let (commit, modified) = REVISION.get_or_init(|| {
        let git = |args: &[&str]| {
            let mut command = Command::new("git");
            command.args(args).current_dir(env!("CARGO_MANIFEST_DIR"));
            let output = command.output().ok().filter(|out| out.status.success())?;
            Some(String::from_utf8_lossy(&output.stdout).trim().to_owned())
        };
        let commit = git(&["rev-parse", "HEAD"]).unwrap_or_else(|| "unknown".to_owned());
        let changed = git(&["status", "--porcelain"]).map(|changes| !changes.is_empty());
        (commit, changed)
    });
    (commit.as_str(), *modified)
}

#[cfg(test)]
mod tests {
    use std::panic::{AssertUnwindSafe, catch_unwind};

    use super::super::Place;
    use super::*;

    const ITEM: &str = "ns:item";

    fn case(root: &TempDir, test: &str) -> Case {
        let root = root.path().to_owned();
        Case::written_in(root, test, "TEST-01", "container.take", json!({ "n": 1 }))
    }

    /// Plays `play` on a case that ends in a panic, and drops it.
    fn ends_badly(root: &TempDir, test: &str, play: impl FnOnce(&mut Case)) {
        let ended = catch_unwind(AssertUnwindSafe(|| {
            let mut case = case(root, test);
            play(&mut case);
        }));
        assert!(ended.is_err(), "the case was to end there");
    }

    fn read(file: &Path) -> Value {
        serde_json::from_str(&std::fs::read_to_string(file).unwrap()).unwrap()
    }

    /// The folders kept, in no order.
    fn runs(root: &TempDir) -> Vec<PathBuf> {
        let Ok(entries) = std::fs::read_dir(root.path().join("runs")) else {
            return Vec::new();
        };
        entries.map(|entry| entry.unwrap().path()).collect()
    }

    /// The issue of each run kept, sorted.
    fn issues(root: &TempDir) -> Vec<String> {
        let mut issues: Vec<String> = (runs(root).iter())
            .map(|run| {
                read(&run.join("report.json"))["issue"]
                    .as_str()
                    .unwrap()
                    .to_owned()
            })
            .collect();
        issues.sort();
        issues
    }

    /// All 64 in one place.
    fn all_in(place: Place) -> [Expected<'static>; 1] {
        [Expected {
            item: ITEM,
            total: 64,
            place: Some(place),
        }]
    }

    fn stored(place: Place, count: i64) -> StoredCount {
        StoredCount {
            item: ITEM.to_owned(),
            place,
            count,
        }
    }

    #[test]
    fn twenty_duplicates_are_one_issue_and_a_loss_there_is_another() {
        let root = TempDir::new("qa-issues");
        for world in 1..=20 {
            ends_badly(&root, "qa::duplicate", |case| {
                // Other players, other cells, other moments: the same thing went wrong.
                let (a, cell) = (Place::Player(world), Place::Cell(world * 100));
                let twice = [stored(a, 64), stored(cell, 64)];
                case.check_total(&format!("look {world}"), &twice, &all_in(a));
            });
        }
        let twice = "inventory.closed_total/container.take/ns:item/duplicated";
        assert_eq!(issues(&root), vec![twice; 20]);
        ends_badly(&root, "qa::duplicate", |case| {
            case.check_total("look 1", &[], &all_in(Place::Player(1)));
        });
        let issues = issues(&root);
        assert_eq!(issues.len(), 21);
        assert!(issues.contains(&"inventory.closed_total/container.take/ns:item/lost".to_owned()));
    }

    #[test]
    fn only_a_broken_rule_is_a_failure() {
        let root = TempDir::new("qa-verdicts");
        // Not `panic!`: what ends the case is any assertion of the harness.
        let give_up = || assert!(std::hint::black_box(false), "never");
        ends_badly(&root, "qa::blocked", |_| give_up());
        ends_badly(&root, "qa::waited", |case| {
            case.stage(Stage::Play);
            case.waits_for(Some("the answer"));
            give_up();
        });
        ends_badly(&root, "qa::ended", |case| {
            case.stage(Stage::Settle);
            case.waits_for(Some("the answer"));
            case.waits_for(None);
            give_up();
        });
        assert_eq!(
            issues(&root),
            [
                "blocked/container.take/prepare",
                "inconclusive/container.take/settle",
                "inconclusive/container.take/the answer",
            ]
        );
    }

    #[test]
    fn a_failure_keeps_its_world_and_a_success_only_its_trace() {
        let root = TempDir::new("qa-kept");
        let a = Place::Player(1);
        {
            let mut case = case(&root, "qa::fine");
            std::fs::write(case.world_file(), "a world").unwrap();
            case.check_total("once closed", &[stored(a, 64)], &all_in(a));
        }
        assert!(runs(&root).is_empty());
        let last = root.path().join("last/qa-fine");
        assert_eq!(read(&last.join("report.json"))["verdict"], "passed");

        ends_badly(&root, "qa::wrong", |case| {
            case.content(WireContentHash([0xab; 32]));
            std::fs::write(case.world_file(), "a world").unwrap();
            case.check_total("once closed", &[stored(Place::Player(2), 64)], &all_in(a));
        });
        let run = runs(&root).pop().unwrap();
        let report = read(&run.join("report.json"));
        assert_eq!(report["verdict"], "failed");
        assert_eq!(report["shape"], "misplaced");
        assert_eq!(report["when"], "once closed");
        assert_eq!(report["found"]["total"], 64);
        assert_eq!(report["world_kept"], true);
        let manifest = read(&run.join("manifest.json"));
        assert_eq!(manifest["test"], "qa::wrong");
        assert_eq!(manifest["binary"], "connection");
        assert_eq!(manifest["content"], "ab".repeat(32));
        assert_eq!(std::fs::read(run.join("world.sqlite")).unwrap(), b"a world");

        // Still open: a copy could miss what its journal holds.
        ends_badly(&root, "qa::open", |case| {
            std::fs::write(case.world_file(), "a world").unwrap();
            std::fs::write(case.world_file().with_extension("sqlite-wal"), "more").unwrap();
            case.check_total("once closed", &[], &all_in(a));
        });
        let mut runs = runs(&root);
        runs.retain(|other| *other != run);
        let open = runs.pop().unwrap();
        assert_eq!(read(&open.join("report.json"))["world_kept"], false);
        assert!(!open.join("world.sqlite").exists());
    }

    /// Two worlds that gave other ids at other ticks write the same trace.
    #[test]
    fn a_trace_names_no_id_and_no_tick() {
        let root = TempDir::new("qa-stable");
        let lines = |id: u64, tick: u32| {
            let mut case = case(&root, "qa::stable");
            let seen = json!({ "at": 0, "item": id, "count": 64 });
            let told = json!([{ "kind": 7, "item": id + 1 }, { "kind": 7, "item": id }]);
            case.note(None, "host", "sent", &json!({ "tick": tick, "from": seen }));
            case.note(None, "host", "told", &told);
            // A type of item is no stack.
            case.note(None, "host", "sent", &json!({ "item": 3, "times": 1 }));
            case.lines.clone()
        };
        let trace = lines(500, 90);
        assert_eq!(trace, lines(12, 7));
        assert!(trace[0].contains("stack#1") && !trace[0].contains("90"));
        assert!(trace[1].contains("stack#2"));
        assert!(trace[2].contains("\"item\":3"));
    }
}
