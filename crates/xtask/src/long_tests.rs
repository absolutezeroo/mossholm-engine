//! `cargo xtask long-tests`: the tests the ordinary run leaves out, by what they need. An
//! `#[ignore = "..."]` nothing starts is a test that has stopped (audit A38), so each one's
//! reason begins with a word this file knows, and says who runs it; a test here checks it.
//!
//! - `long:` takes minutes; `needs a GPU` and `needs a local network` depend on the machine: the
//!   groups `long`, `gpu` and `lan`.
//! - `measurement:` prints times of one machine and checks nothing: by hand, in release, with the
//!   command of its doc comment. `the child process of` is started by its parent test.
//!
//! The group `damaged` runs tests that are not ignored: the property tests that damage messages,
//! chunks and registries (`damaged_*`), with many more cases than the ordinary run gives them.

use std::fs;
use std::path::Path;
use std::process::Command;

use crate::env_check::{relative_path, rust_files};
use crate::{Result, workspace_root};

pub const USAGE: &str = "long-tests [long] [damaged] [gpu] [lan] [--cases N]\n  the tests the ordinary run leaves out, by group (default: long and damaged): `long` takes\n  minutes, `damaged` reads N damaged messages per test (default 20000), `gpu` needs a graphics\n  card and `lan` a local network";

const DEFAULT_CASES: u32 = 20_000;

/// How an ignored test's reason begins, and the group that runs it, if one does.
const REASONS: &[(&str, Option<&str>)] = &[
    ("long:", Some("long")),
    ("needs a GPU", Some("gpu")),
    ("needs a local network", Some("lan")),
    ("measurement:", None),
    ("the child process of", None),
];

const DAMAGED: &str = "damaged";

#[derive(Debug, PartialEq, Eq)]
struct Options {
    groups: Vec<String>,
    cases: u32,
}

impl Options {
    fn parse(args: &[String]) -> Result<Self> {
        let mut options = Self {
            groups: Vec::new(),
            cases: DEFAULT_CASES,
        };
        let mut args = args.iter();
        while let Some(arg) = args.next() {
            match arg.as_str() {
                "--cases" => {
                    options.cases = args
                        .next()
                        .and_then(|value| value.parse().ok())
                        .filter(|cases| *cases > 0)
                        .ok_or(format!("long-tests: --cases needs a number\n{USAGE}"))?;
                }
                group
                    if group == DAMAGED
                        || REASONS.iter().any(|(_, known)| *known == Some(group)) =>
                {
                    options.groups.push(group.to_owned());
                }
                other => return Err(format!("long-tests: unknown argument `{other}`\n{USAGE}")),
            }
        }
        if options.groups.is_empty() {
            options.groups = vec!["long".to_owned(), DAMAGED.to_owned()];
        }
        Ok(options)
    }
}

/// An `#[ignore]` test of the workspace.
#[derive(Debug, PartialEq, Eq)]
struct Ignored {
    /// Its file, from the workspace root.
    file: String,
    name: String,
    /// Empty without one.
    reason: String,
}

impl Ignored {
    fn group(&self) -> Option<&'static (&'static str, Option<&'static str>)> {
        REASONS
            .iter()
            .find(|(start, _)| self.reason.starts_with(start))
    }

    /// The nextest filter that names this test alone.
    fn filter(&self) -> String {
        let package = self.file.split('/').nth(1).unwrap_or_default();
        format!("(package({package}) & test(/(^|::){}$/))", self.name)
    }
}

pub fn run(args: &[String]) -> Result<()> {
    let options = Options::parse(args)?;
    let ignored = ignored_tests(&workspace_root())?;
    let mut failed = Vec::new();
    for group in &options.groups {
        println!("== {group}");
        let done = if group == DAMAGED {
            let cases = options.cases.to_string();
            nextest(&["-E", "test(/(^|::)damaged_/)"], &cases)
        } else {
            let filters: Vec<String> = ignored
                .iter()
                .filter(|test| test.group().is_some_and(|(_, runs)| *runs == Some(group)))
                .map(Ignored::filter)
                .collect();
            let filter = filters.join(" | ");
            nextest(&["--run-ignored", "only", "-E", &filter], "")
        };
        // The next groups still run: a long run says everything it found.
        if let Err(error) = done {
            failed.push(format!("{group}: {error}"));
        }
    }
    if failed.is_empty() {
        Ok(())
    } else {
        Err(failed.join("\n"))
    }
}

/// Every feature set as the ordinary run builds it (`--workspace`), so that nothing is built
/// twice; a test that fails does not stop the others.
fn nextest(args: &[&str], cases: &str) -> Result<()> {
    let mut command = Command::new("cargo");
    command
        .args([
            "nextest",
            "run",
            "--workspace",
            "--locked",
            "--no-fail-fast",
        ])
        .args(args)
        .current_dir(workspace_root());
    if !cases.is_empty() {
        command.env("PROPTEST_CASES", cases);
        println!(
            "$ PROPTEST_CASES={cases} cargo nextest run {}",
            args.join(" ")
        );
    }
    let status = command
        .status()
        .map_err(|e| format!("failed to run `cargo nextest`: {e}"))?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("cargo nextest failed ({status})"))
    }
}

fn ignored_tests(root: &Path) -> Result<Vec<Ignored>> {
    let mut files = Vec::new();
    rust_files(&root.join("crates"), &mut files)?;
    files.sort();
    let mut found = Vec::new();
    for file in &files {
        let text =
            fs::read_to_string(file).map_err(|e| format!("reading {}: {e}", file.display()))?;
        found.extend(ignored_in(&relative_path(root, file), &text));
    }
    Ok(found)
}

/// The ignored tests of one file: an attribute on its line, then the next function's name.
fn ignored_in(file: &str, text: &str) -> Vec<Ignored> {
    let mut found = Vec::new();
    let mut waiting: Option<String> = None;
    for line in text.lines().map(str::trim) {
        if let Some(rest) = line.strip_prefix("#[ignore") {
            let reason = rest.split('"').nth(1).unwrap_or_default();
            waiting = Some(reason.to_owned());
        } else if let Some((_, after)) = line.split_once("fn ")
            && !line.starts_with("//")
            && let Some(reason) = waiting.take()
        {
            let name = after.split(['(', '<']).next().unwrap_or_default().trim();
            found.push(Ignored {
                file: file.to_owned(),
                name: name.to_owned(),
                reason,
            });
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The finding itself: no ignored test without someone to run it.
    #[test]
    fn every_ignored_test_of_the_workspace_says_who_runs_it() {
        let ignored = ignored_tests(&workspace_root()).unwrap();
        assert!(ignored.len() >= 10, "{ignored:#?}");
        let unknown: Vec<_> = ignored.iter().filter(|t| t.group().is_none()).collect();
        assert!(
            unknown.is_empty(),
            "a reason begins with one of {REASONS:?}: {unknown:#?}"
        );
        for (_, group) in REASONS {
            let Some(group) = group else { continue };
            assert!(
                ignored
                    .iter()
                    .any(|t| t.group().is_some_and(|(_, runs)| *runs == Some(*group))),
                "nothing in the group {group}: nextest would fail on an empty filter"
            );
        }
    }

    #[test]
    fn an_ignored_test_is_found_with_its_reason_and_named_alone() {
        let text = "#[test]\n#[ignore = \"long: 300 kills\"]\n// fn not_this()\nfn kills_at_many() {}\n\
                    #[test]\nfn ordinary() {}\n    #[ignore]\n    #[expect(x)]\n    fn bare<T>() {}\n";
        let found = ignored_in("crates/game_a/tests/kill.rs", text);
        let names: Vec<_> = found.iter().map(|t| (&*t.name, &*t.reason)).collect();
        assert_eq!(names, [("kills_at_many", "long: 300 kills"), ("bare", "")]);
        assert_eq!(
            found[0].filter(),
            "(package(game_a) & test(/(^|::)kills_at_many$/))"
        );
        assert!(found[1].group().is_none(), "no reason is not one");
    }

    #[test]
    fn the_groups_and_the_cases_are_read() {
        let parse = |args: &[&str]| {
            let args: Vec<String> = args.iter().map(|a| (*a).to_owned()).collect();
            Options::parse(&args)
        };
        let default = parse(&[]).unwrap();
        assert_eq!(default.groups, ["long", "damaged"]);
        let some = parse(&["gpu", "damaged", "--cases", "5"]).unwrap();
        assert_eq!((some.groups.len(), some.cases), (2, 5));
        assert!(parse(&["measure"]).is_err());
        assert!(parse(&["--cases", "0"]).is_err());
        assert!(parse(&["--cases"]).is_err());
    }
}
