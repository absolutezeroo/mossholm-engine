//! The build folders of the working trees: `$CARGO_BUILD_BUILD_DIR` =
//! `<base>/{workspace-path-hash}` gives each tree `<base>/<2 digits>/<14 digits>/`. The hash cannot
//! be turned back into a path, but a crate that reads `CARGO_MANIFEST_DIR` (xtask does) has it
//! written in its dep-info file: that names the tree.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use super::{BuildFolder, CACHEDIR_TAG, Kind, entries, subfolders};
use crate::Result;

/// Cargo's placeholder for the tree's hash.
const PATH_HASH: &str = "{workspace-path-hash}";

/// How dep-info names the crate's folder.
const MANIFEST_DIR: &str = "# env-dep:CARGO_MANIFEST_DIR=";

/// The build folders found under the template's base.
#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct Trees {
    pub swept: Vec<BuildFolder>,
    /// Of another repository, or of a tree that cannot be told: never touched.
    pub unknown: Vec<PathBuf>,
}

/// The trees' folders of `template` (`$CARGO_BUILD_BUILD_DIR`), seen from the tree at `root`
/// whose crates are `crates`. None for a template that does not end with the tree's hash.
pub(super) fn folders(template: &str, root: &Path, crates: &[String]) -> Result<Trees> {
    match template.strip_suffix(PATH_HASH) {
        Some(base) if base.ends_with(['/', '\\']) && !base.contains('{') => {
            sort_out(&root.join(base), root, &main_checkout(root), crates)
        }
        _ => Ok(Trees::default()),
    }
}

/// The main checkout of the repository `root` is a tree of; `root` itself if git cannot say.
fn main_checkout(root: &Path) -> PathBuf {
    Command::new("git")
        .args(["rev-parse", "--path-format=absolute", "--git-common-dir"])
        .current_dir(root)
        .output()
        .ok()
        .filter(|output| output.status.success())
        .and_then(|output| String::from_utf8(output.stdout).ok())
        .and_then(|git_dir| Path::new(git_dir.trim()).parent().map(Path::to_path_buf))
        .unwrap_or_else(|| root.to_path_buf())
}

/// Every Cargo build folder two levels under `base`, by its tree: `this` one, the `main`
/// checkout, another tree inside the main checkout (where this repository's worktrees are), or
/// neither.
pub(super) fn sort_out(base: &Path, this: &Path, main: &Path, crates: &[String]) -> Result<Trees> {
    let mut trees = Trees::default();
    for prefix in subfolders(base)? {
        for path in subfolders(&prefix)? {
            if !path.join(CACHEDIR_TAG).is_file() {
                continue;
            }
            let kind = match tree_of(&path, crates)? {
                Some(tree) if same(&tree, this) || same(&tree, main) => Kind::Main,
                Some(tree) if is_inside(&tree, main) => match fs::metadata(&tree) {
                    Ok(_) => Kind::Side,
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => Kind::Gone,
                    // A drive that does not answer says nothing about the tree.
                    Err(_) => {
                        trees.unknown.push(path);
                        continue;
                    }
                },
                _ => {
                    trees.unknown.push(path);
                    continue;
                }
            };
            trees.swept.push(BuildFolder { path, kind });
        }
    }
    trees.swept.sort_by(|a, b| a.path.cmp(&b.path));
    trees.unknown.sort();
    Ok(trees)
}

/// The working tree that built in `folder`, from the first dep-info file of a workspace crate that
/// names its folder, `<tree>/crates/<crate>`.
fn tree_of(folder: &Path, crates: &[String]) -> Result<Option<PathBuf>> {
    for profile in subfolders(folder)? {
        for krate in crates {
            for unit in subfolders(&profile.join("build").join(krate))? {
                for file in entries(&unit.join("out"))? {
                    if file.extension().is_some_and(|extension| extension == "d")
                        && let Ok(text) = fs::read_to_string(&file)
                        && let Some(tree) = tree_in(&text, krate)
                    {
                        return Ok(Some(tree));
                    }
                }
            }
        }
    }
    Ok(None)
}

/// The tree in a dep-info file of `krate`: its `CARGO_MANIFEST_DIR` without `crates/<krate>`.
pub(super) fn tree_in(dep_info: &str, krate: &str) -> Option<PathBuf> {
    let written = dep_info
        .lines()
        .find_map(|line| line.strip_prefix(MANIFEST_DIR))?;
    // dep-info escapes the backslashes.
    let manifest = PathBuf::from(written.replace("\\\\", "\\"));
    let crates = manifest.parent()?;
    let named = manifest.file_name()? == krate && crates.file_name()? == "crates";
    named.then(|| crates.parent().map(Path::to_path_buf))?
}

/// Whether two paths name the same folder, one that may be gone: compared as text.
fn same(a: &Path, b: &Path) -> bool {
    key(a) == key(b)
}

/// Whether `path` is somewhere under `folder`.
fn is_inside(path: &Path, folder: &Path) -> bool {
    key(path).starts_with(&format!("{}/", key(folder)))
}

/// A path as text to compare: one separator, and one case where the system ignores it.
fn key(path: &Path) -> String {
    let text = path.to_string_lossy().replace('\\', "/");
    let text = text.trim_end_matches('/');
    if cfg!(windows) {
        text.to_lowercase()
    } else {
        text.to_owned()
    }
}
