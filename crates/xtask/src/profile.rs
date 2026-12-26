//! `cargo xtask profile`: a capture of the profiler read from a terminal (ADR 0077): its summary,
//! two of them side by side ([`compare`]), and questions in SQL through Perfetto's `trace_processor_shell`. The questions asked most are files of
//! `perf/queries/`, by name.
//!
//! `trace_processor_shell` is not part of the repository: it is looked for in `target/tools/`, then in the
//! `PATH`. The summary needs nothing.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use crate::{Result, workspace_root};

mod compare;

pub const USAGE: &str = "cargo xtask profile [<capture.pftrace>] [options]
  Prints the summary of a capture of the profiler (`game/capture`, or `cargo xtask fly-bench
  --capture`); without a file, of the last one in target/debug-captures. To see its timeline, open
  the file in https://ui.perfetto.dev (it is read in the browser, never sent).
  --compare BEFORE AFTER  answers instead what changed between two captures, by their summaries
                     (`.txt` or `.pftrace`; older ones are read too)
  --query NAME|SQL   answers instead a question of perf/queries/ (scopes, frames, threads,
                     journeys, again, queues) or one of yours; may be given several times. Needs
                     Perfetto's `trace_processor_shell` (https://github.com/google/perfetto/releases)
                     in target/tools/ or in the PATH";

/// Where the game writes its captures (`RemoteSettings::capture_dir`'s default).
const CAPTURES: &str = "target/debug-captures";
const QUERIES: &str = "perf/queries";
const TOOL: &str = "trace_processor_shell";

#[derive(Debug, Default, PartialEq, Eq)]
struct Options {
    capture: Option<PathBuf>,
    queries: Vec<String>,
    /// The capture before and the one after.
    compare: Option<[PathBuf; 2]>,
}

pub fn run(args: &[String]) -> Result<()> {
    let options = parse_args(args)?;
    if let Some([before, after]) = &options.compare {
        let read = |capture: &Path| {
            compare::Summary::read(&summary_of(capture)?)
                .map_err(|e| format!("{}: {e}", capture.display()))
        };
        println!("before: {}\nafter:  {}", before.display(), after.display());
        print!("{}", compare::Comparison(&read(before)?, &read(after)?));
        return Ok(());
    }
    let root = workspace_root();
    let capture = match options.capture {
        Some(capture) => capture,
        None => last_capture(&root.join(CAPTURES))?,
    };
    if !capture.is_file() {
        return Err(format!("no capture at {}", capture.display()));
    }
    println!("{}", capture.display());
    if options.queries.is_empty() {
        println!();
        print!("{}", summary_of(&capture)?);
        return Ok(());
    }
    let tool = root.join("target").join("tools").join(TOOL);
    let tool = if tool.is_file() {
        tool
    } else {
        PathBuf::from(TOOL)
    };
    for query in &options.queries {
        let sql = sql_of(&root.join(QUERIES), query)?;
        println!("\n{}", sql.trim());
        // Through its input: a question may begin with a comment, which an argument would make a flag.
        let mut child = Command::new(&tool)
            .args(["query", "--format", "markdown"])
            .arg(&capture)
            .stdin(Stdio::piped())
            .spawn()
            .map_err(|e| format!("cannot run {}: {e}\n\n{USAGE}", tool.display()))?;
        if let Some(mut input) = child.stdin.take() {
            input
                .write_all(sql.as_bytes())
                .map_err(|e| format!("{TOOL}: {e}"))?;
        }
        let status = child.wait().map_err(|e| format!("{TOOL}: {e}"))?;
        if !status.success() {
            return Err(format!("{TOOL} failed ({status})"));
        }
    }
    Ok(())
}

fn parse_args(args: &[String]) -> Result<Options> {
    let mut options = Options::default();
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        if arg == "--query" {
            let query = args
                .next()
                .ok_or_else(|| format!("--query needs a name or some SQL\n\n{USAGE}"))?;
            options.queries.push(query.clone());
        } else if arg == "--compare" {
            let mut capture = || args.next().map(PathBuf::from);
            let (Some(before), Some(after)) = (capture(), capture()) else {
                return Err(format!("--compare needs two captures\n\n{USAGE}"));
            };
            options.compare = Some([before, after]);
        } else if arg.starts_with("--") {
            return Err(format!("unknown option {arg}\n\n{USAGE}"));
        } else if options.capture.replace(PathBuf::from(arg)).is_some() {
            return Err(format!("one capture only\n\n{USAGE}"));
        }
    }
    Ok(options)
}

/// The text written beside a capture.
pub(crate) fn summary_of(capture: &Path) -> Result<String> {
    let summary = capture.with_extension("txt");
    fs::read_to_string(&summary).map_err(|e| format!("reading {}: {e}", summary.display()))
}

/// The last capture of `folder`: their names hold their time, all of one length.
fn last_capture(folder: &Path) -> Result<PathBuf> {
    fs::read_dir(folder)
        .map_err(|e| format!("reading {}: {e}\n\n{USAGE}", folder.display()))?
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|kind| kind == "pftrace"))
        .max()
        .ok_or_else(|| format!("no capture in {}\n\n{USAGE}", folder.display()))
}

/// The SQL of `query`: a file of `folder` by its name, else the text itself.
fn sql_of(folder: &Path, query: &str) -> Result<String> {
    let is_name = query.chars().all(|c| c.is_ascii_lowercase() || c == '_');
    if !is_name {
        return Ok(query.to_owned());
    }
    let file = folder.join(format!("{query}.sql"));
    fs::read_to_string(&file)
        .map_err(|e| format!("no question `{query}` ({}: {e})", file.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(list: &[&str]) -> Vec<String> {
        list.iter().map(|&s| s.to_owned()).collect()
    }

    #[test]
    fn a_capture_and_questions_are_read_from_the_command_line() {
        let options = parse_args(&args(&["a.pftrace", "--query", "frames"])).unwrap();
        assert_eq!(options.capture, Some(PathBuf::from("a.pftrace")));
        assert_eq!(options.queries, ["frames"]);
        assert_eq!(parse_args(&[]).unwrap(), Options::default());
        let options = parse_args(&args(&["--compare", "a.txt", "b.txt"])).unwrap();
        let both = ["a.txt", "b.txt"].map(PathBuf::from);
        assert_eq!(options.compare, Some(both));
        for wrong in [
            &["--query"][..],
            &["--compare", "a"],
            &["--frames"],
            &["a", "b"],
        ] {
            assert!(parse_args(&args(wrong)).is_err(), "{wrong:?}");
        }
    }

    #[test]
    fn a_question_is_a_file_or_its_own_sql() {
        let folder = workspace_root().join(QUERIES);
        assert!(sql_of(&folder, "frames").unwrap().contains("client frame"));
        assert_eq!(sql_of(&folder, "SELECT 1").unwrap(), "SELECT 1");
        assert!(sql_of(&folder, "nothing").is_err());
        // Those the usage names are there, and no other.
        let mut names: Vec<String> = fs::read_dir(&folder)
            .unwrap()
            .map(|file| file.unwrap().path())
            .map(|path| path.file_stem().unwrap().to_string_lossy().into_owned())
            .collect();
        names.sort();
        for name in &names {
            assert!(USAGE.contains(name.as_str()), "{name}");
        }
        assert_eq!(names.len(), 6);
    }
}
