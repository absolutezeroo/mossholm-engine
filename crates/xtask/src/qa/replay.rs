//! `cargo xtask qa replay`: the case of a kept run played again, on a new world each time. The same end counts only
//! if it has the same name: another failure is told apart, and a run that passes takes nothing back.

use std::collections::BTreeSet;
use std::fs;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

use super::kept::{Kept, REPLAYS, folder_name, run_folders};
use super::{USAGE, shown};
use crate::json::Json;
use crate::perf::history::now_utc;
use crate::{Result, output, workspace_root};

const DEFAULT_TIMES: usize = 3;
const MAX_TIMES: usize = 100;

#[derive(PartialEq, Eq, Debug)]
pub struct Options {
    folder: PathBuf,
    times: usize,
    /// The content or the protocol changed on purpose: compared all the same.
    migrated: bool,
}

impl Options {
    pub fn parse(args: &[String]) -> Result<Self> {
        let (mut folder, mut times, mut migrated) = (None, DEFAULT_TIMES, false);
        let mut args = args.iter();
        while let Some(arg) = args.next() {
            match arg.as_str() {
                "--times" => {
                    let given = args.next().and_then(|value| value.parse().ok());
                    times = given
                        .filter(|times| (1..=MAX_TIMES).contains(times))
                        .ok_or(format!("qa: --times takes 1 to {MAX_TIMES}\n{USAGE}"))?;
                }
                "--migrated" => migrated = true,
                other if other.starts_with("--") => {
                    return Err(format!("qa: unknown option `{other}`\n{USAGE}"));
                }
                path => {
                    if folder.replace(PathBuf::from(path)).is_some() {
                        return Err(format!("qa: one run at a time, not `{path}` too\n{USAGE}"));
                    }
                }
            }
        }
        Ok(Self {
            folder: folder.ok_or(format!("qa: which run?\n{USAGE}"))?,
            times,
            migrated,
        })
    }
}

/// How the attempts ended.
#[derive(PartialEq, Eq, Debug, Default)]
struct Count {
    same: usize,
    passed: usize,
    /// What went wrong otherwise.
    other: Vec<String>,
}

impl Count {
    fn of(original: &Kept, attempts: &[Kept]) -> Self {
        let mut count = Self::default();
        for attempt in attempts {
            match &attempt.issue {
                None => count.passed += 1,
                issue if *issue == original.issue => count.same += 1,
                Some(other) => count.other.push(other.clone()),
            }
        }
        count
    }
}

pub fn run(root: &Path, options: &Options) -> Result<()> {
    let folder = find(root, &options.folder)?;
    let original = Kept::read(&folder)?;
    let Some(issue) = &original.issue else {
        return Err(format!(
            "{}: it passed, nothing to find again",
            shown(&folder)
        ));
    };
    let filter = filter(&original.test)?;
    println!("{issue}");
    let before = names(root)?;
    let mut attempts = Vec::new();
    let mut stopped = None;
    for number in 1..=options.times {
        println!("== {number} of {}", options.times);
        let attempt = play(root, &original, &filter).and_then(|attempt| {
            let changed = changed(&original, &attempt).filter(|_| !options.migrated);
            changed.map_or(Ok(attempt), Err)
        });
        match attempt {
            Ok(attempt) => attempts.push(attempt),
            Err(error) => {
                stopped = Some(error);
                break;
            }
        }
    }
    let mine = format!("{}-", original.name());
    let left: Vec<String> = (names(root)?.difference(&before))
        .filter(|name| name.starts_with(&mine))
        .cloned()
        .collect();
    let count = Count::of(&original, &attempts);
    let commit = output("git", &["rev-parse", "HEAD"])?;
    let line = record(
        &count,
        attempts.len(),
        stopped.as_deref(),
        commit.trim(),
        &left,
    );
    append(&folder.join(REPLAYS), &line)?;
    if !attempts.is_empty() {
        println!("{}", summary(&count, attempts.len()));
        // What went well says more of what did not than one more failure.
        let differs = |attempt: &&Kept| attempt.issue != original.issue;
        let compared = attempts.iter().find(differs).or(attempts.first());
        for line in compared.map_or_else(Vec::new, |other| differences(&original, other)) {
            println!("{line}");
        }
    }
    stopped.map_or(Ok(()), Err)
}

/// The run folder `asked` names: a path, or the name `qa issues` shows.
fn find(root: &Path, asked: &Path) -> Result<PathBuf> {
    let kept = root.join("runs").join(asked);
    (asked.is_dir().then(|| asked.to_owned()))
        .or_else(|| kept.is_dir().then_some(kept))
        .ok_or(format!("qa: no run `{}`", asked.display()))
}

/// The names of the runs kept.
fn names(root: &Path) -> Result<BTreeSet<String>> {
    Ok(run_folders(root)?.iter().map(|run| shown(run)).collect())
}

/// The nextest filter that names this test alone. Its three names come from a file: nothing but a name goes in.
fn filter(test: &[String; 3]) -> Result<String> {
    let is_name = |name: &String| {
        let allowed = |c: char| c.is_ascii_alphanumeric() || "_-:".contains(c);
        !name.is_empty() && name.chars().all(allowed)
    };
    if !test.iter().all(is_name) {
        return Err(format!("qa: {test:?} is not the name of a test"));
    }
    let [package, binary, name] = test;
    Ok(format!(
        "package(={package}) & binary(={binary}) & test(={name})"
    ))
}

/// Plays the test once, with the features of the ordinary run so that nothing more is built, and reads what it left.
/// Whether nextest calls it a success says nothing: the report does.
fn play(root: &Path, original: &Kept, filter: &str) -> Result<Kept> {
    let started = now_ms();
    println!("$ cargo nextest run --workspace --locked -E '{filter}'");
    let status = Command::new("cargo")
        .args(["nextest", "run", "--workspace", "--locked", "-E", filter])
        .current_dir(workspace_root())
        .status()
        .map_err(|e| format!("failed to run `cargo nextest`: {e}"))?;
    let last = root.join("last").join(folder_name(&original.test[2]));
    fresh(&last, started).map_err(|why| format!("{why} (cargo nextest: {status})"))
}

/// The run in `last` if it was written since `started`: an older one is another run's.
fn fresh(last: &Path, started: u64) -> Result<Kept> {
    let none = "the test left no report: not built, not found, or killed before its end";
    if !last.exists() {
        return Err(none.to_owned());
    }
    let run = Kept::read(last)?;
    if run.at_ms < started {
        return Err(none.to_owned());
    }
    Ok(run)
}

fn now_ms() -> u64 {
    let since = SystemTime::now().duration_since(UNIX_EPOCH);
    since.map_or(0, |since| since.as_millis() as u64)
}

/// Why the two cannot be compared: they were not played with the same content, or protocol. A run that never heard of
/// the content says nothing of it.
fn changed(original: &Kept, attempt: &Kept) -> Option<String> {
    let contents = original.content.as_ref().zip(attempt.content.as_ref());
    let content = contents.is_some_and(|(then, now)| then != now);
    let protocol = original.protocol != attempt.protocol;
    let what = match (content, protocol) {
        (false, false) => return None,
        (true, false) => "the content",
        (false, true) => "the protocol",
        (true, true) => "the content and the protocol",
    };
    Some(format!(
        "incompatible: {what} changed since that run (--migrated compares all the same)"
    ))
}

fn summary(count: &Count, played: usize) -> String {
    let mut text = format!("ended the same way {} of {played}", count.same);
    if count.passed > 0 {
        text += &format!(", passed {}", count.passed);
    }
    for other in &count.other {
        text += &format!("\n  otherwise: {other}");
    }
    if count.same < played {
        text += "\n  the run that failed stays an issue: a run that passes does not explain it";
    }
    text
}

/// The first thing that went differently for each of those the traces speak of, in the order they come. The order
/// between two of them is not compared, nor the ticks: neither is wrong for being another.
fn differences(original: &Kept, attempt: &Kept) -> Vec<String> {
    let mut whos: Vec<&str> = Vec::new();
    for line in original.trace.iter().chain(&attempt.trace) {
        let who = line.get("who").and_then(Json::as_str).unwrap_or("?");
        if !whos.contains(&who) {
            whos.push(who);
        }
    }
    let of = |run: &Kept, who: &str| -> Vec<String> {
        let lines = run.trace.iter();
        let theirs = lines.filter(|line| line.get("who").and_then(Json::as_str) == Some(who));
        theirs.map(said).collect()
    };
    let mut told = Vec::new();
    for who in whos {
        let (then, now) = (of(original, who), of(attempt, who));
        let ended = || "(nothing more)".to_owned();
        let longest = then.len().max(now.len());
        let first = (0..longest).find(|&i| then.get(i) != now.get(i));
        if let Some(i) = first {
            let then = then.get(i).cloned().unwrap_or_else(ended);
            let now = now.get(i).cloned().unwrap_or_else(ended);
            told.push(format!(
                "{who}, line {} of theirs:\n  then {then}\n  now  {now}",
                i + 1
            ));
        }
    }
    told
}

/// A line of a trace without its tick nor its `who`.
fn said(line: &Json) -> String {
    let did = line.get("did").and_then(Json::as_str).unwrap_or("?");
    let what = line.get("what").map_or_else(String::new, Json::to_json);
    format!("{did} {what}")
}

fn record(
    count: &Count,
    played: usize,
    stopped: Option<&str>,
    commit: &str,
    left: &[String],
) -> Json {
    let text = |text: &str| Json::String(text.to_owned());
    let number = |number: usize| Json::Number(number as f64);
    let texts = |all: &[String]| Json::Array(all.iter().map(|one| text(one)).collect());
    Json::Object(vec![
        ("date".into(), text(&now_utc())),
        ("commit".into(), text(commit)),
        ("played".into(), number(played)),
        ("same".into(), number(count.same)),
        ("passed".into(), number(count.passed)),
        ("other".into(), texts(&count.other)),
        ("stopped".into(), stopped.map_or(Json::Null, text)),
        ("runs".into(), texts(left)),
    ])
}

fn append(file: &Path, line: &Json) -> Result<()> {
    let write = || -> std::io::Result<()> {
        let mut file = fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(file)?;
        writeln!(file, "{}", line.to_json())
    };
    write().map_err(|e| format!("writing {}: {e}", file.display()))
}

#[cfg(test)]
mod tests {
    use super::super::kept::left_by_replays;
    use super::super::kept::test_support::{Root, Written, write};
    use super::*;

    const LOST: Option<&str> = Some("rule/act/ns:item/lost");

    fn kept(root: &Root, name: &str, run: Written<'_>) -> Kept {
        let folder = root.0.join("runs").join(name);
        write(&folder, run);
        Kept::read(&folder).unwrap()
    }

    fn ended(root: &Root, issue: Option<&str>) -> Kept {
        let run = Written {
            issue,
            ..Written::default()
        };
        kept(root, "attempt", run)
    }

    fn strings(args: &[&str]) -> Vec<String> {
        args.iter().map(|&arg| arg.to_owned()).collect()
    }

    #[test]
    fn only_the_same_end_counts() {
        let root = Root::new("count");
        let original = kept(&root, "original", Written::default());
        let [lost, passed, other] =
            [LOST, None, Some("rule/act/ns:item/duplicated")].map(|issue| ended(&root, issue));
        let always = Count::of(&original, &[lost.clone(), lost.clone(), lost.clone()]);
        assert_eq!(summary(&always, 3), "ended the same way 3 of 3");
        let once = Count::of(&original, &[passed.clone(), lost, other]);
        assert_eq!((once.same, once.passed, once.other.len()), (1, 1, 1));
        let text = summary(&once, 3);
        assert!(
            text.starts_with("ended the same way 1 of 3, passed 1"),
            "{text}"
        );
        assert!(
            text.contains("otherwise: rule/act/ns:item/duplicated"),
            "{text}"
        );
        let never = Count::of(&original, &[passed]);
        assert!(summary(&never, 1).contains("stays an issue"));
    }

    #[test]
    fn another_content_or_protocol_is_not_compared() {
        let root = Root::new("changed");
        let original = kept(&root, "original", Written::default());
        assert_eq!(changed(&original, &original), None);
        let mut now = original.clone();
        now.content = Some("c2".to_owned());
        assert!(
            changed(&original, &now)
                .unwrap()
                .contains("the content changed")
        );
        now.protocol += 1;
        assert!(
            changed(&original, &now)
                .unwrap()
                .contains("the content and the protocol")
        );
        // It stopped before it heard of the content.
        now.protocol = original.protocol;
        now.content = None;
        assert_eq!(changed(&original, &now), None);
    }

    #[test]
    fn the_first_difference_of_each_is_told_whatever_the_ticks_and_who_came_first() {
        let root = Root::new("differences");
        let original = kept(
            &root,
            "original",
            Written {
                trace: &[
                    r#"{"tick": 1, "who": "a", "did": "sent", "what": "x"}"#,
                    r#"{"tick": 1, "who": "b", "did": "sent", "what": "y"}"#,
                    r#"{"tick": 2, "who": "a", "did": "told", "what": 1}"#,
                    r#"{"tick": 3, "who": "a", "did": "told", "what": 2}"#,
                ],
                ..Written::default()
            },
        );
        let same = Written {
            trace: &[
                r#"{"tick": 8, "who": "b", "did": "sent", "what": "y"}"#,
                r#"{"tick": 9, "who": "a", "did": "sent", "what": "x"}"#,
                r#"{"tick": 9, "who": "a", "did": "told", "what": 1}"#,
                r#"{"tick": 9, "who": "a", "did": "told", "what": 2}"#,
            ],
            ..Written::default()
        };
        assert_eq!(
            differences(&original, &kept(&root, "same", same)),
            Vec::<String>::new()
        );
        let other = Written {
            trace: &[
                r#"{"tick": 1, "who": "a", "did": "sent", "what": "x"}"#,
                r#"{"tick": 2, "who": "a", "did": "told", "what": 5}"#,
                r#"{"tick": 3, "who": "a", "did": "told", "what": 6}"#,
            ],
            ..Written::default()
        };
        assert_eq!(
            differences(&original, &kept(&root, "other", other)),
            [
                "a, line 2 of theirs:\n  then told 1\n  now  told 5",
                "b, line 1 of theirs:\n  then sent \"y\"\n  now  (nothing more)",
            ]
        );
    }

    #[test]
    fn a_report_from_before_is_not_this_run_s() {
        let root = Root::new("fresh");
        let last = root.0.join("last/case-plays");
        assert!(fresh(&last, 0).unwrap_err().contains("no report"));
        write(&last, Written::default());
        assert!(fresh(&last, 1_001).unwrap_err().contains("no report"));
        assert!(fresh(&last, 1_000).is_ok());
    }

    #[test]
    fn a_test_is_named_exactly_and_nothing_else_goes_in_the_filter() {
        let test = ["p", "b", "case::plays"].map(str::to_owned);
        assert_eq!(
            filter(&test).unwrap(),
            "package(=p) & binary(=b) & test(=case::plays)"
        );
        for wrong in ["", "a) | all(", "a b"] {
            assert!(filter(&["p", "b", wrong].map(str::to_owned)).is_err());
        }
    }

    #[test]
    fn what_a_replay_left_is_read_back_and_an_earlier_one_stays() {
        let root = Root::new("record");
        let folder = root.0.join("runs/original");
        write(&folder, Written::default());
        for name in ["one", "two"] {
            let line = record(&Count::default(), 1, None, "aaa", &strings(&[name]));
            append(&folder.join(REPLAYS), &line).unwrap();
        }
        let left = left_by_replays(&folder).unwrap();
        assert_eq!(left.into_iter().collect::<Vec<_>>(), ["one", "two"]);
    }

    #[test]
    fn a_run_is_asked_by_its_path_or_its_name() {
        let root = Root::new("options");
        write(&root.0.join("runs/case-1"), Written::default());
        let parsed = Options::parse(&strings(&["case-1", "--times", "5", "--migrated"])).unwrap();
        assert_eq!((parsed.times, parsed.migrated), (5, true));
        let path = root.0.join("runs/case-1");
        assert_eq!(find(&root.0, &parsed.folder), Ok(path.clone()));
        assert_eq!(find(&root.0, &path), Ok(path));
        assert!(find(&root.0, Path::new("case-2")).is_err());
        for wrong in [
            &["--times", "3"][..],
            &["a", "b"],
            &["a", "--times", "0"],
            &["a", "--what"],
        ] {
            assert!(Options::parse(&strings(wrong)).is_err(), "{wrong:?}");
        }
    }
}
