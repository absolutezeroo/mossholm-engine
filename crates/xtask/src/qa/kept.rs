//! One run of a playtest case as its test wrote it: the folder, read whole or refused with what is wrong in it.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

use crate::Result;
use crate::json::Json;

/// The version of the files read here: `FORMAT` in the server's `tests/connection/support/evidence.rs`.
const FORMAT: f64 = 1.0;

/// What one replay of a run found, a line each time.
pub const REPLAYS: &str = "replays.jsonl";

#[derive(Clone, PartialEq, Debug)]
pub struct Kept {
    pub folder: PathBuf,
    pub at_ms: u64,
    pub verdict: String,
    /// The name of what went wrong, `None` for a run that passed.
    pub issue: Option<String>,
    pub commit: String,
    pub protocol: u64,
    /// The hash of the content the server announced, `None` when the case never went so far.
    pub content: Option<String>,
    /// The test that played it: its package, its binary, its name.
    pub test: [String; 3],
    pub trace: Vec<Json>,
}

impl Kept {
    pub fn read(folder: &Path) -> Result<Self> {
        let at = |what: String| format!("{}: {what}", folder.display());
        let text = |file: &str| {
            fs::read_to_string(folder.join(file)).map_err(|e| at(format!("reading {file}: {e}")))
        };
        let json = |file: &str| {
            let value = Json::parse(&text(file)?).map_err(|e| at(format!("{file}: {e}")))?;
            if value.get("format").and_then(Json::as_f64) != Some(FORMAT) {
                return Err(at(format!("{file} is not of format {FORMAT}")));
            }
            Ok(value)
        };
        let (manifest, report) = (json("manifest.json")?, json("report.json")?);
        let word = |of: &Json, key: &str| {
            let word = of.get(key).and_then(Json::as_str).map(str::to_owned);
            word.ok_or_else(|| at(format!("no `{key}`")))
        };
        let number = |of: &Json, key: &str| {
            let number = of.get(key).and_then(Json::as_f64);
            number
                .map(|number| number as u64)
                .ok_or_else(|| at(format!("no `{key}`")))
        };
        let trace = text("trace.jsonl")?;
        let trace = (trace.lines().enumerate())
            .map(|(i, line)| {
                Json::parse(line).map_err(|e| at(format!("trace.jsonl line {}: {e}", i + 1)))
            })
            .collect::<Result<Vec<Json>>>()?;
        let verdict = word(&report, "verdict")?;
        let issue = word(&report, "issue").ok();
        if issue.is_none() && verdict != "passed" {
            return Err(at(format!("{verdict}, and no `issue`")));
        }
        Ok(Self {
            folder: folder.to_owned(),
            at_ms: number(&report, "at_ms")?,
            verdict,
            issue,
            commit: word(&manifest, "commit")?,
            protocol: number(&manifest, "protocol")?,
            content: word(&manifest, "content").ok(),
            test: [
                word(&manifest, "package")?,
                word(&manifest, "binary")?,
                word(&manifest, "test")?,
            ],
            trace,
        })
    }

    /// The name its test gives to folders.
    pub fn name(&self) -> String {
        folder_name(&self.test[2])
    }
}

/// The name the test `test` gives to its folders, its time and numbers left out.
pub fn folder_name(test: &str) -> String {
    test.replace("::", "-")
}

/// The folders of the runs kept under `root`, by name; none before the first.
pub fn run_folders(root: &Path) -> Result<Vec<PathBuf>> {
    let runs = root.join("runs");
    if !runs.exists() {
        return Ok(Vec::new());
    }
    let read = |e: std::io::Error| format!("reading {}: {e}", runs.display());
    let mut folders = Vec::new();
    for entry in fs::read_dir(&runs).map_err(read)? {
        let path = entry.map_err(read)?.path();
        if path.is_dir() {
            folders.push(path);
        }
    }
    folders.sort();
    Ok(folders)
}

/// The names of the runs that replays of the run in `folder` left: they are no new occurrence of anything.
pub fn left_by_replays(folder: &Path) -> Result<BTreeSet<String>> {
    let file = folder.join(REPLAYS);
    if !file.exists() {
        return Ok(BTreeSet::new());
    }
    let text = fs::read_to_string(&file).map_err(|e| format!("reading {}: {e}", file.display()))?;
    let mut names = BTreeSet::new();
    for line in text.lines() {
        let line = Json::parse(line).map_err(|e| format!("{}: {e}", file.display()))?;
        let runs = line.get("runs").and_then(Json::as_array);
        names.extend(
            runs.into_iter()
                .flatten()
                .filter_map(Json::as_str)
                .map(str::to_owned),
        );
    }
    Ok(names)
}

#[cfg(test)]
pub mod test_support {
    //! Folders written by hand, as a test of the server writes them.

    use super::*;

    /// A folder of its own under the system's temporary one, removed when dropped.
    pub struct Root(pub PathBuf);

    impl Root {
        pub fn new(name: &str) -> Self {
            let root = std::env::temp_dir().join(format!("xtask-qa-{name}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&root);
            fs::create_dir_all(&root).unwrap();
            Self(root)
        }
    }

    impl Drop for Root {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    /// How a run written by [`write`] ended, and in what.
    #[derive(Clone, Copy)]
    pub struct Written<'a> {
        pub at_ms: u64,
        pub issue: Option<&'a str>,
        pub commit: &'a str,
        pub content: &'a str,
        pub trace: &'a [&'a str],
    }

    impl Default for Written<'_> {
        fn default() -> Self {
            Self {
                at_ms: 1_000,
                issue: Some("rule/act/ns:item/lost"),
                commit: "aaa",
                content: "c1",
                trace: &[],
            }
        }
    }

    /// The run of the test `case::plays`, in `folder`.
    pub fn write(folder: &Path, run: Written<'_>) {
        let Written {
            at_ms,
            issue,
            commit,
            content,
            trace,
        } = run;
        let verdict = if issue.is_some() { "failed" } else { "passed" };
        let issue = issue.map_or("null".to_owned(), |issue| format!("\"{issue}\""));
        fs::create_dir_all(folder).unwrap();
        let manifest = format!(
            r#"{{"format": 1, "package": "p", "binary": "b", "test": "case::plays", "commit": "{commit}",
            "protocol": 72, "content": "{content}"}}"#
        );
        let report = format!(
            r#"{{"format": 1, "at_ms": {at_ms}, "verdict": "{verdict}", "issue": {issue}}}"#
        );
        fs::write(folder.join("manifest.json"), manifest).unwrap();
        fs::write(folder.join("report.json"), report).unwrap();
        fs::write(folder.join("trace.jsonl"), trace.join("\n")).unwrap();
    }
}

#[cfg(test)]
mod tests {
    use super::test_support::{Root, Written, write};
    use super::*;

    #[test]
    fn a_folder_is_read_whole_or_named_with_what_is_wrong() {
        let root = Root::new("kept");
        let folder = root.0.join("runs/a");
        let trace = [r#"{"tick": 1, "who": "a", "did": "sent", "what": 1}"#];
        write(
            &folder,
            Written {
                trace: &trace,
                ..Written::default()
            },
        );
        let run = Kept::read(&folder).unwrap();
        assert_eq!(run.issue.as_deref(), Some("rule/act/ns:item/lost"));
        assert_eq!((run.at_ms, run.protocol, run.trace.len()), (1_000, 72, 1));
        assert_eq!(run.name(), "case-plays");

        let refused = |file: &str, text: &str, says: &str| {
            write(&folder, Written::default());
            fs::write(folder.join(file), text).unwrap();
            let error = Kept::read(&folder).unwrap_err();
            assert!(error.contains("runs") && error.contains(says), "{error}");
        };
        refused("report.json", "{\"format\": 1,", "report.json");
        refused("report.json", "{\"format\": 2}", "not of format 1");
        refused("report.json", "{\"format\": 1}", "no `verdict`");
        refused(
            "report.json",
            r#"{"format": 1, "verdict": "failed", "at_ms": 1}"#,
            "no `issue`",
        );
        refused("trace.jsonl", "{}\nnot json", "line 2");
        fs::remove_file(folder.join("manifest.json")).unwrap();
        assert!(Kept::read(&folder).unwrap_err().contains("manifest.json"));
    }
}
