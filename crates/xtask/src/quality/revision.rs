//! The sources of one revision: the working tree as it is, or a commit written beside it, in a folder of
//! `target/quality/` that goes with what was read. The repository's own index and worktrees are not touched.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use super::FOLDER;
use super::scan::{Scan, scan};
use crate::codemap::{self, CodeMap};
use crate::json::Json;
use crate::{Result, output, workspace_root};

/// A dependency that a package declares: the package, what it depends on, and how (`normal`, `build`, `dev`).
pub type Dependency = (String, String, String);

pub struct Revision {
    pub map: CodeMap,
    /// Those of the workspace and those of crates.io.
    pub dependencies: BTreeSet<Dependency>,
    /// Each Rust file of `crates/`, by its path.
    pub files: BTreeMap<String, Source>,
}

pub struct Source {
    pub text: String,
    pub scan: Scan,
}

impl Revision {
    /// The files as they are now, those git does not know yet included.
    pub fn working_tree() -> Result<Self> {
        let listed = output(
            "git",
            &[
                "ls-files",
                "-z",
                "--cached",
                "--others",
                "--exclude-standard",
                "--",
                "crates",
            ],
        )?;
        let root = workspace_root();
        // One deleted and not committed is still listed.
        let there = |path: &&str| root.join(path).is_file();
        let files = listed.split('\0').filter(|path| is_rust(path));
        Self::read(&root, files.filter(there), None)
    }

    /// The commit `commit`. `known`: another revision, whose files that are the same are not read again.
    pub fn committed(commit: &str, known: Option<&Self>) -> Result<Self> {
        let listed = output(
            "git",
            &["ls-tree", "-r", "-z", "--name-only", "--full-tree", commit],
        )?;
        let files: Vec<&str> = (listed.split('\0'))
            .filter(|path| is_rust(path) || path.ends_with("Cargo.toml"))
            .collect();
        let written = Written::of(commit, &files)?;
        let rust = files.iter().copied().filter(|path| is_rust(path));
        Self::read(&written.0, rust, known)
    }

    fn read<'a>(
        root: &Path,
        paths: impl Iterator<Item = &'a str>,
        known: Option<&Self>,
    ) -> Result<Self> {
        let metadata = codemap::metadata(root)?;
        let mut files = BTreeMap::new();
        for path in paths {
            let text = fs::read_to_string(root.join(path))
                .map_err(|error| format!("reading {path}: {error}"))?;
            let same = (known.and_then(|known| known.files.get(path)))
                .filter(|source| source.text == text)
                .map(|source| source.scan.clone());
            let scan = same.unwrap_or_else(|| scan(&text));
            files.insert(path.to_owned(), Source { text, scan });
        }
        Ok(Self {
            map: codemap::of(&metadata, root)?,
            dependencies: dependencies(&metadata),
            files,
        })
    }
}

/// Whether `path` is a file the report measures.
fn is_rust(path: &str) -> bool {
    path.starts_with("crates/") && path.ends_with(".rs")
}

fn dependencies(metadata: &Json) -> BTreeSet<Dependency> {
    let list = |json: &Json, key: &str| -> Vec<Json> {
        let items = json.get(key).and_then(Json::as_array);
        items.unwrap_or_default().to_vec()
    };
    let name = |json: &Json| json.get("name").and_then(Json::as_str).map(str::to_owned);
    let mut found = BTreeSet::new();
    for package in list(metadata, "packages") {
        for dependency in list(&package, "dependencies") {
            // `null` for a normal one.
            let kind = dependency.get("kind").and_then(Json::as_str);
            if let (Some(from), Some(to)) = (name(&package), name(&dependency)) {
                found.insert((from, to, kind.unwrap_or("normal").to_owned()));
            }
        }
    }
    found
}

/// A commit's files in a folder of their own, which goes with this.
struct Written(PathBuf);

impl Written {
    fn of(commit: &str, files: &[&str]) -> Result<Self> {
        let short = commit.get(..12).unwrap_or(commit);
        let folder = workspace_root()
            .join(FOLDER)
            .join(format!("at-{short}-{}", std::process::id()));
        fs::create_dir_all(&folder)
            .map_err(|error| format!("creating {}: {error}", folder.display()))?;
        // From here on, whatever fails takes the folder away.
        let written = Self(folder);
        let index = written.0.join("index");
        git(&index, &["read-tree", commit], "")?;
        let prefix = format!("--prefix={}/", written.0.display());
        let listed = files.join("\0");
        git(
            &index,
            &["checkout-index", "-z", "--stdin", &prefix],
            &listed,
        )?;
        Ok(written)
    }
}

impl Drop for Written {
    fn drop(&mut self) {
        if let Err(error) = fs::remove_dir_all(&self.0) {
            eprintln!("xtask: {} is left behind: {error}", self.0.display());
        }
    }
}

/// `git` with an index of its own, given `input`.
fn git(index: &Path, args: &[&str], input: &str) -> Result<()> {
    let told = |error: &dyn std::fmt::Display| format!("`git {}`: {error}", args.join(" "));
    let mut child = Command::new("git")
        .args(args)
        .env("GIT_INDEX_FILE", index)
        .current_dir(workspace_root())
        .stdin(Stdio::piped())
        .spawn()
        .map_err(|error| told(&error))?;
    // Closed once written, which ends the list.
    let given = (child.stdin.take()).map_or(Ok(()), |mut stdin| stdin.write_all(input.as_bytes()));
    let status = child.wait().map_err(|error| told(&error))?;
    given.map_err(|error| told(&error))?;
    if status.success() {
        Ok(())
    } else {
        Err(told(&status))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_dependencies_of_every_kind_are_read() {
        let metadata = r#"{"packages": [
            {"name": "a", "dependencies": [
                {"name": "b", "kind": null},
                {"name": "serde", "kind": "dev"}]},
            {"name": "b", "dependencies": []}]}"#;
        let found = dependencies(&Json::parse(metadata).unwrap());
        let one = |to: &str, kind: &str| ("a".to_owned(), to.to_owned(), kind.to_owned());
        assert_eq!(
            found,
            BTreeSet::from([one("b", "normal"), one("serde", "dev")])
        );
    }

    #[test]
    fn only_the_rust_files_of_the_crates_are_measured() {
        assert!(is_rust("crates/a/src/lib.rs"));
        for path in ["tools/a/src/main.rs", "crates/a/Cargo.toml", ""] {
            assert!(!is_rust(path), "{path}");
        }
    }
}
