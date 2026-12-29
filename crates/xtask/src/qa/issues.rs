//! `cargo xtask qa issues`: the runs kept, grouped by the name of what went wrong. Only read: nothing is closed nor
//! deleted here.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use super::kept::{Kept, left_by_replays, run_folders};
use super::shown;
use crate::Result;
use crate::perf::history::format_utc;

/// The runs that ended the same way.
#[derive(Debug)]
struct Issue {
    name: String,
    /// From the first to the last.
    runs: Vec<Kept>,
    /// How many more were left by replays of a run.
    replayed: usize,
}

pub fn run(root: &Path) -> Result<()> {
    let (issues, unreadable) = read_issues(root)?;
    if issues.is_empty() && unreadable.is_empty() {
        println!("xtask: no playtest run was kept: all passed, or none was played");
        return Ok(());
    }
    for issue in &issues {
        println!("{}", describe(issue));
    }
    if unreadable.is_empty() {
        return Ok(());
    }
    Err(format!(
        "{} not read, and in no group above:\n  {}",
        unreadable.len(),
        unreadable.join("\n  ")
    ))
}

/// Every issue, the most frequent first, and what is wrong with each folder that could not be read.
fn read_issues(root: &Path) -> Result<(Vec<Issue>, Vec<String>)> {
    let mut unreadable = Vec::new();
    let mut runs = Vec::new();
    let mut replays = BTreeSet::new();
    for folder in run_folders(root)? {
        match left_by_replays(&folder) {
            Ok(names) => replays.extend(names),
            Err(error) => unreadable.push(error),
        }
        match Kept::read(&folder) {
            Ok(run) => runs.push(run),
            Err(error) => unreadable.push(error),
        }
    }
    let mut by_name: BTreeMap<String, Issue> = BTreeMap::new();
    for run in runs {
        let Some(name) = run.issue.clone() else {
            unreadable.push(format!("{}: it passed, and was kept", run.folder.display()));
            continue;
        };
        let issue = by_name.entry(name.clone()).or_insert_with(|| Issue {
            name,
            runs: Vec::new(),
            replayed: 0,
        });
        if replays.contains(&shown(&run.folder)) {
            issue.replayed += 1;
        } else {
            issue.runs.push(run);
        }
    }
    let mut issues: Vec<Issue> = by_name.into_values().collect();
    for issue in &mut issues {
        issue.runs.sort_by_key(|run| run.at_ms);
    }
    // Stable: the names' order between two as frequent.
    issues.sort_by_key(|issue| std::cmp::Reverse(issue.runs.len()));
    Ok((issues, unreadable))
}

fn describe(issue: &Issue) -> String {
    let mut text = format!("{}\n  {} run(s)", issue.name, issue.runs.len());
    if issue.replayed > 0 {
        text += &format!(", and {} more in replays", issue.replayed);
    }
    // The commits in the order they were met.
    let mut commits: Vec<&str> = Vec::new();
    for run in &issue.runs {
        let commit = run.commit.get(..12).unwrap_or(&run.commit);
        if !commits.contains(&commit) {
            commits.push(commit);
        }
    }
    if !commits.is_empty() {
        text += &format!(", at {}", commits.join(", "));
    }
    let line = |when: &str, run: &Kept| {
        let date = format_utc(run.at_ms / 1000);
        format!("\n  {when} {date}  {}  {}", run.verdict, shown(&run.folder))
    };
    if let Some(first) = issue.runs.first() {
        text += &line("first", first);
    }
    if let [_, .., last] = issue.runs.as_slice() {
        text += &line("last ", last);
    }
    text
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::super::kept::REPLAYS;
    use super::super::kept::test_support::{Root, Written, write};
    use super::*;

    const DUPLICATED: &str = "rule/act/ns:item/duplicated";

    #[test]
    fn runs_that_ended_the_same_way_are_one_issue() {
        let root = Root::new("issues");
        for (i, commit) in ["aaa", "bbb", "aaa"].into_iter().enumerate() {
            // Written in another order than they were played.
            let at_ms = [3_000, 1_000, 2_000][i];
            let run = Written {
                at_ms,
                commit,
                issue: Some(DUPLICATED),
                ..Written::default()
            };
            write(&root.0.join(format!("runs/case-{i}")), run);
        }
        write(&root.0.join("runs/case-loss"), Written::default());
        // One of the three was left by playing another of them again.
        let replays = root.0.join("runs/case-1").join(REPLAYS);
        fs::write(replays, r#"{"runs": ["case-2", "gone"]}"#).unwrap();

        let (issues, unreadable) = read_issues(&root.0).unwrap();
        assert_eq!(unreadable, Vec::<String>::new());
        let counts: Vec<_> = (issues.iter())
            .map(|issue| (issue.name.as_str(), issue.runs.len(), issue.replayed))
            .collect();
        assert_eq!(
            counts,
            [(DUPLICATED, 2, 1), ("rule/act/ns:item/lost", 1, 0)]
        );
        let text = describe(&issues[0]);
        assert!(
            text.contains("2 run(s), and 1 more in replays, at bbb, aaa"),
            "{text}"
        );
        let (first, last) = (text.find("case-1").unwrap(), text.find("case-0").unwrap());
        assert!(first < last, "{text}");
    }

    #[test]
    fn a_folder_that_cannot_be_read_is_named_and_the_others_are_grouped() {
        let root = Root::new("unreadable");
        assert!(run(&root.0).is_ok(), "nothing kept yet");
        write(&root.0.join("runs/good"), Written::default());
        fs::create_dir_all(root.0.join("runs/empty")).unwrap();
        let passed = Written {
            issue: None,
            ..Written::default()
        };
        write(&root.0.join("runs/passed"), passed);
        let (issues, unreadable) = read_issues(&root.0).unwrap();
        assert_eq!(issues.len(), 1);
        assert_eq!(unreadable.len(), 2, "{unreadable:?}");
        let error = run(&root.0).unwrap_err();
        assert!(
            error.contains("empty") && error.contains("passed"),
            "{error}"
        );
    }
}
