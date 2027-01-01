//! `cargo xtask all`: what follows a change, in one command: the lint, every generated file written again,
//! the checks that read text, the tests and the content report. A step that fails does not hide the next ones: all of
//! them are told together at the end, with the files that changed. What the compiler, the tests and the programs of
//! `game_content` say is kept in [`LOG`] too, without its colours, with why a step failed and the summary, for who reads
//! it later.
//!
//! The quality report comes last (`target/quality/diff.json`), which fails nothing.
//!
//! [`ci`](crate::ci) checks and writes nothing, as the CI does; this is for the working tree one is in.

use std::fs::{self, File};
use std::io::{BufRead as _, BufReader, Read, Write};
use std::process::{Command, Stdio};
use std::sync::{Mutex, PoisonError};
use std::thread;

use crate::ci::has_cargo_subcommand;
use crate::config_template::config_template;
use crate::deps_check::deps_check;
use crate::sync_skills::sync_skills;
use crate::{
    Result, cargo, codemap, engine_names, env_check, modding_surface, output, pack_reference, perf,
    protocol_check, quality, workspace_root,
};

pub const USAGE: &str = "all\n  what follows a change: format, lint, every generated file written again (skills, families,\n  programs, configuration examples, code map, pack reference, script API, the pins of a new\n  protocol), the checks, the tests, the content report and the quality report. Goes on after a\n  step that fails, and sums up at the end; what was said, why a step failed and the\n  summary are in target/all.log too";

/// Where the output of the long steps is kept, from the root of the repository.
const LOG: &str = "target/all.log";

/// What became of the steps, in order, and the log that is told of them.
struct Steps<'log> {
    done: Vec<(&'static str, Result<()>)>,
    log: &'log Mutex<File>,
}

impl<'log> Steps<'log> {
    fn new(log: &'log Mutex<File>) -> Self {
        let done = Vec::new();
        Self { done, log }
    }

    fn step(&mut self, name: &'static str, does: impl FnOnce() -> Result<()>) {
        println!("\nxtask: {name}");
        write_log(self.log, &format!("\nxtask: {name}\n"));
        let done = does();
        if let Err(error) = &done {
            eprintln!("xtask: {name}: {error}");
            write_log(self.log, &format!("xtask: {name}: {error}\n"));
        }
        self.done.push((name, done));
    }

    /// A step that is a program of `game_content` (this crate is std only), as its own command runs it.
    fn program(&mut self, name: &'static str, example: &str) {
        let log = self.log;
        let args = format!("run --quiet -p game_content --example {example} --");
        self.step(name, || kept(&args, log)?.0);
    }

    /// A line a step, and whether none failed.
    fn summary(&self) -> (String, bool) {
        let lines = self.done.iter().map(|(name, done)| match done {
            Ok(()) => format!("  ok      {name}\n"),
            // Its first line: the whole is above.
            Err(error) => format!(
                "  FAILED  {name}: {}\n",
                error.lines().next().unwrap_or_default()
            ),
        });
        (
            lines.collect(),
            self.done.iter().all(|(_, done)| done.is_ok()),
        )
    }
}

pub fn run(args: &[String]) -> Result<()> {
    if let Some(unknown) = args.first() {
        return Err(format!("all: unknown argument `{unknown}`\n{USAGE}"));
    }
    let root = workspace_root();
    fs::create_dir_all(root.join("target")).map_err(|e| format!("creating target/: {e}"))?;
    let log = File::create(root.join(LOG)).map_err(|e| format!("writing {LOG}: {e}"))?;
    let log = Mutex::new(log);
    let before = changed_files()?;

    let mut steps = Steps::new(&log);
    steps.step("format", || cargo(&["fmt", "--all"]));
    let mut builds = true;
    steps.step("lint", || {
        // Past a crate that fails, those that do not need it: all there is to mend is told at once.
        let lint = "clippy --workspace --all-targets --locked --keep-going -- -D warnings";
        let (done, said) = kept(lint, &log)?;
        builds = done.is_ok() || !has_compile_error(&said);
        done
    });
    if builds {
        write_generated(&mut steps);
        check(&mut steps);
        test(&mut steps, &log);
        steps.program("content report", "content_report");
        report_quality();
    }

    let (summary, all_well) = steps.summary();
    println!("\nxtask: summary\n{summary}");
    write_log(&log, &format!("\nxtask: summary\n{summary}"));
    if !builds {
        println!("It does not compile: nothing else was run.\n");
    }
    let after = changed_files()?;
    let wrote: Vec<&str> = after
        .lines()
        .filter(|line| !before.contains(line))
        .collect();
    if !wrote.is_empty() {
        println!("Files it changed, to commit:\n{}\n", wrote.join("\n"));
    }
    if all_well {
        println!("xtask: all well");
        Ok(())
    } else {
        Err(format!("something failed; why is above and in {LOG}"))
    }
}

/// Every file that a command writes from others. Those of the packs first, which the others may read.
fn write_generated(steps: &mut Steps<'_>) {
    steps.program("block families", "families");
    steps.program("grown programs", "grow_programs");
    steps.step("skills", || sync_skills(false));
    steps.step("configuration examples", || config_template(false));
    steps.step("code map", || codemap::run(false));
    steps.step("pack reference", || pack_reference::run(false));
    steps.program("script API", "script_api");
    // Refused when bytes changed at the same version.
    steps.step("protocol pins", || protocol_check::pins::run(true));
}

/// The checks that read text, in seconds.
fn check(steps: &mut Steps<'_>) {
    steps.step("layers", deps_check);
    steps.step("environment", env_check::run);
    steps.step("names of the engine", engine_names::run);
    steps.step("modding surface", modding_surface::run);
    steps.step("performance budgets", perf::check_budgets);
}

fn test(steps: &mut Steps<'_>, log: &Mutex<File>) {
    steps.step("tests", || {
        let tests = if has_cargo_subcommand("nextest") {
            "nextest run --workspace --locked --no-fail-fast"
        } else {
            "test --workspace --all-targets --locked --no-fail-fast"
        };
        kept(tests, log)?.0
    });
    steps.step("tests in the documentation", || {
        kept("test --doc --workspace --locked --no-fail-fast", log)?.0
    });
}

/// What the branch does to the shape of the code, for who reviews it: it judges nothing, so that nothing here makes the
/// command fail, not even a base that git does not know.
fn report_quality() {
    println!("\nxtask: quality report");
    if let Err(why) = quality::run(&["diff".to_owned()]) {
        println!("xtask: no quality report: {why}");
    }
}

/// The files that git sees changed, one a line, each with how.
fn changed_files() -> Result<String> {
    output("git", &["status", "--porcelain"])
}

/// Whether what the compiler `said` is an error of its own rather than a lint's. One it takes for a lint costs only
/// the time of the tests, which say it again.
fn has_compile_error(said: &str) -> bool {
    said.lines().any(|line| {
        // A lint that is denied has no code, as some errors of the syntax.
        line.starts_with("error[E") || line.starts_with("error: expected")
    })
}

/// Runs `cargo` with `args`, shown as it comes and kept in `log`; whether it went well, and all it said.
fn kept(args: &str, log: &Mutex<File>) -> Result<(Result<()>, String)> {
    println!("$ cargo {args}");
    write_log(log, &format!("$ cargo {args}\n"));
    let failed = |e: std::io::Error| format!("failed to run `cargo {args}`: {e}");
    let mut child = Command::new("cargo")
        .args(args.split(' '))
        // Not a terminal any more: without this it has no colours.
        .env("CARGO_TERM_COLOR", "always")
        .current_dir(workspace_root())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(failed)?;
    let (out, err) = (child.stdout.take(), child.stderr.take());
    // Both at once: one that is not read fills up and stops the child.
    let said = thread::scope(|scope| {
        let out =
            scope.spawn(|| out.map_or_else(String::new, |from| copy(from, std::io::stdout(), log)));
        let err = err.map_or_else(String::new, |from| copy(from, std::io::stderr(), log));
        out.join().unwrap_or_default() + &err
    });
    let status = child.wait().map_err(failed)?;
    let done = if status.success() {
        Ok(())
    } else {
        Err(format!("`cargo {args}` failed ({status})"))
    };
    Ok((done, said))
}

/// Copies each line of `from` to `to`, and without its colours to `log`; all of them, without their colours.
fn copy(from: impl Read, mut to: impl Write, log: &Mutex<File>) -> String {
    let mut from = BufReader::new(from);
    let mut said = String::new();
    let mut line = Vec::new();
    // Bytes, not text: a test may print anything.
    while from.read_until(b'\n', &mut line).is_ok_and(|read| read > 0) {
        // A terminal that is gone stops neither the command nor the log.
        let _ = to.write_all(&line).and_then(|()| to.flush());
        let plain = without_colors(&String::from_utf8_lossy(&line));
        write_log(log, &plain);
        said.push_str(&plain);
        line.clear();
    }
    said
}

fn write_log(log: &Mutex<File>, text: &str) {
    let mut log = log.lock().unwrap_or_else(PoisonError::into_inner);
    let _ = log.write_all(text.as_bytes());
}

/// `text` without the sequences that colour a terminal (`ESC [ ... letter`).
fn without_colors(text: &str) -> String {
    let mut plain = String::with_capacity(text.len());
    let mut parts = text.split("\u{1b}[");
    plain.push_str(parts.next().unwrap_or_default());
    for part in parts {
        let end = part.find(|letter: char| letter.is_ascii_alphabetic());
        plain.push_str(end.and_then(|end| part.get(end + 1..)).unwrap_or_default());
    }
    plain
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colours_are_taken_out() {
        let text = "\u{1b}[1m\u{1b}[91merror[E0433]\u{1b}[0m: no `x`\n";
        assert_eq!(without_colors(text), "error[E0433]: no `x`\n");
        assert_eq!(without_colors("as it is [1m]"), "as it is [1m]");
        assert_eq!(without_colors("cut \u{1b}[38;5"), "cut ");
    }

    /// A lint that is denied stops nothing: the tests still run.
    #[test]
    fn a_lint_is_no_error_of_the_compiler() {
        assert!(has_compile_error(
            "warning: x\nerror[E0308]: mismatched types\n"
        ));
        assert!(has_compile_error("error: expected `;`, found `}`\n"));
        let lint = "error: used `unwrap()` on a `Result` value\nerror: could not compile `a`\n";
        assert!(!has_compile_error(lint));
    }

    /// Nor is it hidden from who reads the log alone: whole there, where the summary has its first line.
    #[test]
    fn a_step_that_fails_hides_none() {
        let path = std::env::temp_dir().join(format!("xtask-all-{}.log", std::process::id()));
        let log = Mutex::new(File::create(&path).unwrap());
        let mut steps = Steps::new(&log);
        steps.step("one", || Ok(()));
        steps.step("two", || Err("no\nmore".to_owned()));
        steps.step("three", || Ok(()));
        let (summary, all_well) = steps.summary();
        assert_eq!(
            summary,
            "  ok      one\n  FAILED  two: no\n  ok      three\n"
        );
        assert!(!all_well);
        let kept = fs::read_to_string(&path).unwrap();
        fs::remove_file(&path).unwrap();
        assert_eq!(
            kept,
            "\nxtask: one\n\nxtask: two\nxtask: two: no\nmore\n\nxtask: three\n"
        );
    }

    #[test]
    fn it_takes_no_argument() {
        assert!(run(&["--fast".to_owned()]).is_err());
    }
}
