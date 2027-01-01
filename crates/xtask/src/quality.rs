//! `cargo xtask quality diff`: what a change does to the shape of the code, against the revision it started from
//! (`docs/specs/quality-report.md`). It is a report to read: it judges nothing and fails for nothing it finds.
//! What must hold is checked elsewhere (`deps-check`, clippy, the tests), and stays there.
//!
//! It reads the two revisions ([`revision`]) with one text scan ([`scan`]), compares their functions
//! ([`compare`]), what grew over the last days ([`week`]) and the ways their domains lead round ([`cycles`]), and prints the lot ([`report`]).

mod compare;
mod cycles;
mod report;
mod revision;
mod scan;
mod week;

use std::collections::BTreeSet;
use std::fs;

use crate::deps_check::domains;
use crate::protocol_check::{MAIN_BRANCH, has_base};
use crate::{Result, output, workspace_root};
use cycles::Domains;
use report::{Others, Report};
use revision::{Dependency, Revision};

/// Where the report is written, and what it needs meanwhile.
const FOLDER: &str = "target/quality";

pub const USAGE: &str = "quality diff [--base REVISION] [--head REVISION]
  What a change does to the shape of the code: functions and files that get long, in this
  change or little by little over seven days, blocks deep in one another, structs that get wide, the same code twice, whole or a run of it, new links between domains and the ways round they close, what
  to test. To read: it fails for nothing it finds. Everything is in target/quality/diff.json.
  --base REVISION    what it goes to (default origin/mossholm/foundation); compared from the
                     last commit they share
  --head REVISION    a commit (default: the working tree, with what is not committed)";

/// Files a command writes: what changed is what they are written from.
const GENERATED: &[&str] = &[
    ".claude/skills/",
    "Cargo.lock",
    "config/client.ron.example",
    "config/server.ron.example",
    "crates/game_script/guest/mossholm.wasm",
    "docs/CODEMAP.md",
    "docs/pack-reference/",
    "docs/script-api/",
    "wit/",
];

#[derive(Debug, PartialEq, Eq)]
struct Options {
    base: String,
    head: Option<String>,
}

pub fn run(args: &[String]) -> Result<()> {
    match args.split_first() {
        Some((command, rest)) if command == "diff" => diff(&parse(rest)?),
        _ => Err(format!("quality: diff\n{USAGE}")),
    }
}

fn parse(args: &[String]) -> Result<Options> {
    let mut options = Options {
        base: MAIN_BRANCH.to_owned(),
        head: None,
    };
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        let mut value = || {
            let value = args.next().filter(|value| !value.starts_with('-'));
            value.cloned().ok_or(format!("{arg} needs a revision"))
        };
        match arg.as_str() {
            "--base" => options.base = value()?,
            "--head" => options.head = Some(value()?),
            _ => return Err(format!("unknown option `{arg}`\n{USAGE}")),
        }
    }
    Ok(options)
}

fn diff(options: &Options) -> Result<()> {
    let head = options.head.as_deref();
    let from = match shared_with(&options.base, head.unwrap_or("HEAD")) {
        Ok(from) => from,
        Err(why) => {
            // Said in the file too: one of an earlier run would pass for this one's.
            write(&report::incomplete(&options.base, &why))?;
            return Err(format!("incomplete, nothing was compared: {why}"));
        }
    };
    let after = match head {
        Some(head) => Revision::committed(&commit(head)?, None)?,
        None => Revision::working_tree()?,
    };
    let before = Revision::committed(&from, Some(&after))?;
    let mut comparison = compare::compare(&before, &after);
    let days = week::read(&from, &week::files(&comparison))?;
    week::tell(&mut comparison, &days);
    comparison.rank();
    let (cycles, opened) = cycles::compare(&domains_of(&before), &domains_of(&after));
    let gone = |one: &Revision, other: &Revision| -> Vec<Dependency> {
        let gone = one.dependencies.difference(&other.dependencies);
        gone.cloned().collect()
    };
    let report = Report {
        base: options.base.clone(),
        head: head.unwrap_or("the working tree").to_owned(),
        comparison,
        cycles,
        opened,
        new_dependencies: gone(&after, &before),
        gone_dependencies: gone(&before, &after),
        packages: to_test(&before, &after),
        others: others(&changed_files(&from, head)?),
        from,
    };
    print!("{report}");
    write(&report.to_json())?;
    println!("\nAll of it: {FOLDER}/diff.json");
    Ok(())
}

/// The last commit that `base` and `head` share.
fn shared_with(base: &str, head: &str) -> Result<String> {
    for revision in [base, head] {
        if !has_base(revision) {
            return Err(format!("git does not know `{revision}`"));
        }
    }
    let shared = output("git", &["merge-base", base, head])
        .map_err(|_| format!("`{base}` and `{head}` share no commit here"))?;
    Ok(shared.trim().to_owned())
}

fn commit(revision: &str) -> Result<String> {
    let commit = format!("{revision}^{{commit}}");
    let commit = output("git", &["rev-parse", "--verify", &commit])?;
    Ok(commit.trim().to_owned())
}

fn write(json: &str) -> Result<()> {
    let folder = workspace_root().join(FOLDER);
    fs::create_dir_all(&folder)
        .and_then(|()| fs::write(folder.join("diff.json"), json))
        .map_err(|error| format!("writing {FOLDER}/diff.json: {error}"))
}

fn domains_of(revision: &Revision) -> Domains {
    let all = (revision.map.modules.iter())
        .filter_map(domains::domain)
        .map(|(krate, domain)| (krate.to_owned(), domain.to_owned()))
        .collect();
    Domains {
        all,
        links: domains::links(&revision.map),
    }
}

/// Every file that is not as it was in the commit `from`.
fn changed_files(from: &str, head: Option<&str>) -> Result<BTreeSet<String>> {
    let mut args = vec!["diff", "--name-only", "-z", "--no-renames", from];
    args.extend(head);
    let mut listed = output("git", &args)?;
    if head.is_none() {
        listed.push_str(&output(
            "git",
            &["ls-files", "-z", "--others", "--exclude-standard"],
        )?);
    }
    let files = listed.split('\0').filter(|path| !path.is_empty());
    Ok(files.map(str::to_owned).collect())
}

/// Those of `files` that are not measured: the generated ones, and how many of each other kind.
fn others(files: &BTreeSet<String>) -> Others {
    let mut others = Others::default();
    for file in files {
        let generated = |known: &&str| {
            if known.ends_with('/') {
                file.starts_with(known)
            } else {
                file == known
            }
        };
        let kind = file
            .rsplit('/')
            .next()
            .and_then(|name| name.rsplit_once('.'));
        let kind = kind.map_or("no extension", |(_, kind)| kind);
        if GENERATED.iter().any(generated) || kind == "snap" {
            others.generated.push(file.clone());
        } else if kind != "rs" || !file.starts_with("crates/") {
            *others.unread.entry(kind.to_owned()).or_default() += 1;
        }
    }
    others
}

/// The packages whose Rust files changed, and all that depend on them, in their tests included.
fn to_test(before: &Revision, after: &Revision) -> Vec<String> {
    let mut changed = BTreeSet::new();
    for file in before.files.keys().chain(after.files.keys()) {
        let [old, new] = [before, after].map(|revision| {
            let source = revision.files.get(file);
            source.map(|source| &source.text)
        });
        if old != new
            && let Some(package) = file.split('/').nth(1)
        {
            changed.insert(package.to_owned());
        }
    }
    dependents(changed, &after.dependencies)
}

fn dependents(mut packages: BTreeSet<String>, dependencies: &BTreeSet<Dependency>) -> Vec<String> {
    loop {
        let more: Vec<String> = (dependencies.iter())
            .filter(|(from, to, _)| packages.contains(to) && !packages.contains(from))
            .map(|(from, ..)| from.clone())
            .collect();
        if more.is_empty() {
            return packages.into_iter().collect();
        }
        packages.extend(more);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn options(args: &[&str]) -> Result<Options> {
        let args: Vec<String> = args.iter().map(|&arg| arg.to_owned()).collect();
        parse(&args)
    }

    #[test]
    fn a_change_is_compared_with_the_main_branch_unless_told_otherwise() {
        let default = options(&[]).unwrap();
        assert_eq!((default.base.as_str(), default.head), (MAIN_BRANCH, None));
        let told = options(&["--base", "a", "--head", "b"]).unwrap();
        assert_eq!((told.base.as_str(), told.head.as_deref()), ("a", Some("b")));
        for wrong in [&["--base"][..], &["--base", "--head"], &["a"]] {
            assert!(options(wrong).is_err(), "{wrong:?}");
        }
    }

    /// It is said, and an earlier file does not pass for its answer.
    #[test]
    fn a_base_git_does_not_know_compares_nothing() {
        let why = shared_with("no-such-branch", "HEAD").unwrap_err();
        assert!(why.contains("no-such-branch"), "{why}");
        let told = crate::json::Json::parse(&report::incomplete("no-such-branch", &why)).unwrap();
        let complete = told.get("complete").and_then(crate::json::Json::as_bool);
        assert_eq!(complete, Some(false));
        assert!(told.get("signals").is_none(), "nothing found is not told");
    }

    #[test]
    fn what_is_not_measured_is_named_or_counted() {
        let files = [
            "crates/a/src/lib.rs",
            "crates/a/tests/snapshots/a.snap",
            "crates/a/migrations/1.up.sql",
            "content/a.ron",
            "content/b.ron",
            "docs/CODEMAP.md",
            "wit/a.wit",
            "tools/a/src/main.rs",
            "LICENSE",
        ];
        let others = others(&files.map(str::to_owned).into());
        assert_eq!(
            others.generated,
            [
                "crates/a/tests/snapshots/a.snap",
                "docs/CODEMAP.md",
                "wit/a.wit"
            ]
        );
        let unread: Vec<(&str, usize)> = (others.unread.iter())
            .map(|(kind, &count)| (kind.as_str(), count))
            .collect();
        assert_eq!(
            unread,
            [("no extension", 1), ("ron", 2), ("rs", 1), ("sql", 1)]
        );
    }

    #[test]
    fn who_depends_on_a_package_is_tested_with_it() {
        let link = |from: &str, to: &str| (from.to_owned(), to.to_owned(), "normal".to_owned());
        let dependencies = BTreeSet::from([link("b", "a"), link("c", "b"), link("d", "e")]);
        let packages = dependents(BTreeSet::from(["a".to_owned()]), &dependencies);
        assert_eq!(packages, ["a", "b", "c"]);
    }
}
