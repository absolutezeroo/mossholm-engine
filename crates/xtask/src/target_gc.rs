//! `cargo xtask target-gc`: removes build artifacts no build has used for a while, so `target/`
//! stops growing for good. The repository's other build folders are swept too (below). Cargo
//! keeps one artifact folder per variant it ever built (lib, test, bench, each feature set, each
//! change of a dependency: `<profile>/build/<crate>/<hash>/` and the incremental caches
//! `<profile>/incremental/<crate>-<hash>/`) and never removes an old one: hundreds of GB after a
//! few weeks of `nextest`, `clippy` and feature builds. This removes those that no build touched
//! for `--keep-days` days (default 3), like `cargo sweep`, with std only. A build running meanwhile is never hurt: it touches the folders it uses, and anything
//! removed that is needed again is rebuilt. `--dry-run` lists without removing.
//!
//! Every Cargo build folder of the repository is swept (a folder Cargo made holds a
//! `CACHEDIR.TAG`):
//! - the **main** one, where builds go: `$CARGO_TARGET_DIR` when set (one folder shared by every
//!   worktree, `AGENTS.md`), otherwise `target/`. Only the workspace's own crates (the folders of
//!   `crates/`) are swept there: their variants are what grows (hundreds of test binaries linking
//!   all of Bevy), and their units are rewritten whenever their sources change, so a unit not
//!   written for days is a variant no build uses any more. External dependencies are left alone:
//!   a dependency's unit is written once and then only read, so its age says nothing about its
//!   use, and rebuilding Bevy is costly.
//! - the **side** ones: every other build folder directly in the repository root (`target/` when
//!   the main one is elsewhere, `target-agents/`) or directly in a scanned `target/`
//!   (`target/load-test`, folders opened with their own `CARGO_TARGET_DIR`). Their own crates are
//!   swept the same way; and a side folder no build wrote anything in for the whole period is
//!   abandoned: its dependencies' units and incremental caches go too.
//! - the **trees'** ones (`trees.rs`): with `$CARGO_BUILD_BUILD_DIR` =
//!   `<base>/{workspace-path-hash}` (`AGENTS.md`), the units of each working tree are in a folder
//!   of its own under `<base>`. Those of this tree and of the main checkout are swept as the main
//!   folder, those of another worktree as a side one; the folder of a worktree that is no more is
//!   removed whole, at once: nothing will ever build there again. A folder whose tree is unknown,
//!   or is another repository's (the variable is the user's, for every project), is left alone.
//!
//! Only units go, never a folder of results (`fly-bench`, `load-test/runs`, `debug-captures`,
//! `codemap`) nor the build folders themselves, but for the tree that is no more.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use crate::{Result, workspace_root};

mod trees;

pub const USAGE: &str = "target-gc [--keep-days N] [--dry-run]\n  removes the build artifacts no build wrote for N days (default 3) in every Cargo build folder\n  of the repository: $CARGO_TARGET_DIR or target/ (the workspace crates' units), and the side\n  folders target/<name>/, target-agents/ (also every unit once nothing was built there for N days);\n  with $CARGO_BUILD_BUILD_DIR, the folder of each working tree, whole once the tree is removed";

/// Days a folder no build touched is kept, by default.
const DEFAULT_KEEP_DAYS: u64 = 3;

/// The file Cargo writes at the root of every build folder it makes.
const CACHEDIR_TAG: &str = "CACHEDIR.TAG";

pub fn run(args: &[String]) -> Result<()> {
    let mut keep_days = DEFAULT_KEEP_DAYS;
    let mut dry_run = false;
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--dry-run" => dry_run = true,
            "--keep-days" => {
                keep_days = args
                    .next()
                    .and_then(|value| value.parse().ok())
                    .ok_or("--keep-days needs a whole number of days")?;
            }
            other => return Err(format!("target-gc: unknown argument `{other}`\n{USAGE}")),
        }
    }
    let cutoff = SystemTime::now()
        .checked_sub(Duration::from_secs(keep_days * 86_400))
        .ok_or("--keep-days reaches before 1970")?;
    let root = workspace_root();
    let crates: Vec<String> = subfolders(&root.join("crates"))?
        .iter()
        .filter_map(|dir| dir.file_name()?.to_str().map(str::to_owned))
        .collect();
    // xtask is outside INV-22's configuration layers (`env_check`): the variables are Cargo's own,
    // read so that the folders builds really go to are the ones swept.
    let shared = std::env::var_os("CARGO_TARGET_DIR").map(PathBuf::from);
    let mut folders = build_folders(&root, shared.as_deref())?;
    if let Some(template) = std::env::var_os("CARGO_BUILD_BUILD_DIR") {
        let found = trees::folders(&template.to_string_lossy(), &root, &crates)?;
        for path in &found.unknown {
            println!(
                "xtask: target-gc: {} left alone (no tree of this repository)",
                path.display()
            );
        }
        folders.extend(found.swept);
    }
    let mut freed = 0u64;
    let mut count = 0usize;
    for folder in folders {
        let candidates = match folder.kind {
            Kind::Gone => vec![(folder.path.clone(), walk(&folder.path).0)],
            kind => stale_artifacts(&folder.path, &crates, cutoff, kind == Kind::Side)?,
        };
        let mut folder_freed = 0u64;
        for (path, bytes) in &candidates {
            if dry_run {
                println!("would remove {} ({})", path.display(), human(*bytes));
                folder_freed += bytes;
            } else if let Err(e) = remove(path) {
                // One folder in use (a running test binary on Windows) never stops the rest.
                eprintln!("xtask: target-gc: kept {}: {e}", path.display());
            } else {
                folder_freed += bytes;
            }
        }
        println!(
            "xtask: target-gc: {} ({}): {} in {} units",
            folder.path.display(),
            folder.kind.name(),
            human(folder_freed),
            candidates.len()
        );
        freed += folder_freed;
        count += candidates.len();
    }
    println!(
        "xtask: target-gc: {} {} in {count} folders or files not used for {keep_days} days",
        if dry_run { "would free" } else { "freed" },
        human(freed),
    );
    Ok(())
}

/// How a build folder is swept.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Kind {
    /// Builds go there: the workspace crates' old units.
    Main,
    /// Another one: every unit too, once abandoned.
    Side,
    /// Of a working tree that is no more: the folder itself.
    Gone,
}

impl Kind {
    fn name(self) -> &'static str {
        match self {
            Self::Main => "main",
            Self::Side => "side",
            Self::Gone => "its working tree is no more",
        }
    }
}

/// A Cargo build folder to sweep.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct BuildFolder {
    pub path: PathBuf,
    pub kind: Kind,
}

/// The build folders of the repository at `root`, the main one first: `shared`
/// (`$CARGO_TARGET_DIR`, relative to `root` when relative) or `root/target`; then every other
/// folder holding a `CACHEDIR.TAG` directly in `root`, in `root/target` or in the main folder.
/// A main folder that does not exist yet is left out.
pub(crate) fn build_folders(root: &Path, shared: Option<&Path>) -> Result<Vec<BuildFolder>> {
    let main = shared.map_or_else(|| root.join("target"), |path| root.join(path));
    let mut folders = Vec::new();
    let mut seen = Vec::new();
    let mut add = |path: PathBuf, kind: Kind, folders: &mut Vec<BuildFolder>| {
        // The same folder by two names (`target` and `$CARGO_TARGET_DIR` spelled in full) once.
        let key = fs::canonicalize(&path).unwrap_or_else(|_| path.clone());
        if !seen.contains(&key) {
            seen.push(key);
            folders.push(BuildFolder { path, kind });
        }
    };
    if main.is_dir() {
        add(main.clone(), Kind::Main, &mut folders);
    }
    for parent in [root.to_path_buf(), root.join("target"), main] {
        for dir in subfolders(&parent)? {
            if dir.join(CACHEDIR_TAG).is_file() {
                add(dir, Kind::Side, &mut folders);
            }
        }
    }
    Ok(folders)
}

/// One unit of a build folder: `<profile>/build/<crate>/<hash>` or
/// `<profile>/incremental/<crate>-<hash>`.
struct Unit {
    path: PathBuf,
    /// A workspace crate's unit (its crate is one of `crates/`).
    ours: bool,
    bytes: u64,
    /// The newest write of the unit or of anything inside it.
    newest: SystemTime,
}

/// The units of `folder` to remove, with their sizes: the workspace crates' (`crates`) units
/// whose newest write is before `cutoff`; and, in a `side` folder where no unit at all was
/// written since `cutoff`, every unit.
pub(crate) fn stale_artifacts(
    folder: &Path,
    crates: &[String],
    cutoff: SystemTime,
    side: bool,
) -> Result<Vec<(PathBuf, u64)>> {
    let units = units(folder, crates)?;
    let abandoned = side && units.iter().all(|unit| unit.newest < cutoff);
    let mut found: Vec<(PathBuf, u64)> = units
        .into_iter()
        .filter(|unit| unit.newest < cutoff && (unit.ours || abandoned))
        .map(|unit| (unit.path, unit.bytes))
        .collect();
    found.sort();
    Ok(found)
}

/// Every unit in the profile folders (debug, release, profiling...) of `folder`.
fn units(folder: &Path, crates: &[String]) -> Result<Vec<Unit>> {
    let ours = |name: &str| crates.iter().any(|krate| krate == name);
    let name_of = |path: &Path| {
        path.file_name()
            .and_then(|name| name.to_str())
            .map(str::to_owned)
    };
    let mut found = Vec::new();
    for profile in subfolders(folder)? {
        let mut paths = Vec::new();
        // `build/<crate>/<hash>`: cargo's per-unit artifact folders.
        for krate in subfolders(&profile.join("build"))? {
            let mine = name_of(&krate).is_some_and(|name| ours(&name));
            paths.extend(subfolders(&krate)?.into_iter().map(|unit| (unit, mine)));
        }
        // `incremental/<crate>-<hash>`: the crate's name before the last `-`.
        paths.extend(
            subfolders(&profile.join("incremental"))?
                .into_iter()
                .map(|unit| {
                    let mine = name_of(&unit)
                        .and_then(|name| name.rsplit_once('-').map(|(krate, _)| ours(krate)))
                        .unwrap_or(false);
                    (unit, mine)
                }),
        );
        for (path, mine) in paths {
            let (bytes, newest) = walk(&path);
            found.push(Unit {
                path,
                ours: mine,
                bytes,
                newest,
            });
        }
    }
    Ok(found)
}

/// The folders directly in `dir` (none if it does not exist).
fn subfolders(dir: &Path) -> Result<Vec<PathBuf>> {
    Ok(entries(dir)?
        .into_iter()
        .filter(|path| path.is_dir())
        .collect())
}

/// The entries directly in `dir` (none if it does not exist).
fn entries(dir: &Path) -> Result<Vec<PathBuf>> {
    match fs::read_dir(dir) {
        Ok(read) => Ok(read
            .filter_map(|entry| entry.ok().map(|e| e.path()))
            .collect()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(e) => Err(format!("listing {}: {e}", dir.display())),
    }
}

/// When `path` was last written (the epoch when unknown: an unreadable time is old). Access
/// times are not used: Windows updates them on a mere listing (one `du` makes everything
/// "used"). A workspace crate's units are rewritten whenever its sources change.
fn used(path: &Path) -> SystemTime {
    fs::symlink_metadata(path)
        .and_then(|meta| meta.modified())
        .unwrap_or(SystemTime::UNIX_EPOCH)
}

/// The bytes of `path` and the newest use of it or of anything inside it (a file, or a folder
/// walked whole; links not followed).
fn walk(path: &Path) -> (u64, SystemTime) {
    let Ok(meta) = fs::symlink_metadata(path) else {
        return (0, SystemTime::UNIX_EPOCH);
    };
    let own = used(path);
    if !meta.is_dir() {
        return (meta.len(), own);
    }
    entries(path)
        .unwrap_or_default()
        .iter()
        .map(|entry| walk(entry))
        .fold((0, own), |(bytes, newest), (b, t)| {
            (bytes + b, newest.max(t))
        })
}

fn remove(path: &Path) -> std::io::Result<()> {
    if path.is_dir() {
        fs::remove_dir_all(path)
    } else {
        fs::remove_file(path)
    }
}

/// `bytes` for a person: GB, MB or KB.
fn human(bytes: u64) -> String {
    const KB: u64 = 1024;
    match bytes {
        b if b >= KB * KB * KB => format!("{:.1} GB", b as f64 / (KB * KB * KB) as f64),
        b if b >= KB * KB => format!("{:.1} MB", b as f64 / (KB * KB) as f64),
        b => format!("{:.1} KB", b as f64 / KB as f64),
    }
}

#[cfg(test)]
mod tests;
