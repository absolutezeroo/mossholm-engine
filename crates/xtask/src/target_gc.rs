//! `cargo xtask target-gc`: removes build artifacts no build has used for a while, so `target/`
//! stops growing for good. Cargo keeps one artifact folder per variant it ever built (lib, test,
//! bench, each feature set, each change of a dependency: `target/<profile>/build/<crate>/<hash>/`
//! and the incremental caches `target/<profile>/incremental/<crate>-<hash>/`) and never removes
//! an old one: hundreds of GB after a few weeks of `nextest`, `clippy` and feature builds. This
//! removes those that no build touched for `--keep-days` days (default 3), like `cargo sweep`,
//! with std only. A build running meanwhile is never hurt: it touches the folders it uses, and
//! anything removed that is needed again is rebuilt. `--dry-run` lists without removing.
//!
//! Only the workspace's own crates (the folders of `crates/`), whose variants are what grows:
//! hundreds of test binaries linking all of Bevy. Their units are rewritten whenever their
//! sources change, so a unit not written for days is a variant no build uses any more. External
//! dependencies are left alone (small next to them, and costly to rebuild). In
//! `target/<profile>/` for every profile folder found (debug, release, profiling...):
//! `build/<crate>/<hash>` and `incremental/<crate>-<hash>`. Never a folder of results
//! (`fly-bench`, `load-test/runs`, `debug-captures`, `codemap`).

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use crate::{Result, workspace_root};

pub const USAGE: &str = "target-gc [--keep-days N] [--dry-run]\n  removes the workspace crates' build artifacts no build wrote for N days (default 3), in\n  every profile folder of target/ (build/<crate>/<hash>, incremental/<crate>-<hash>)";

/// Days a folder no build touched is kept, by default.
const DEFAULT_KEEP_DAYS: u64 = 3;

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
    let candidates = stale_artifacts(&root.join("target"), &crates, cutoff)?;
    let mut freed = 0u64;
    for (path, bytes) in &candidates {
        freed += bytes;
        if dry_run {
            println!("would remove {} ({})", path.display(), human(*bytes));
        } else if let Err(e) = remove(path) {
            // One folder in use (a running test binary on Windows) never stops the rest.
            eprintln!("xtask: target-gc: kept {}: {e}", path.display());
            freed -= bytes;
        }
    }
    println!(
        "xtask: target-gc: {} {} in {} folders or files not used for {keep_days} days",
        if dry_run { "would free" } else { "freed" },
        human(freed),
        candidates.len()
    );
    Ok(())
}

/// Every unit of a workspace crate (`crates`) under `target`'s profile folders whose newest
/// write (its own or anything's inside it) is before `cutoff`, with its size.
pub(crate) fn stale_artifacts(
    target: &Path,
    crates: &[String],
    cutoff: SystemTime,
) -> Result<Vec<(PathBuf, u64)>> {
    let ours = |name: &str| crates.iter().any(|krate| krate == name);
    let name_of = |path: &Path| {
        path.file_name()
            .and_then(|name| name.to_str())
            .map(str::to_owned)
    };
    let mut found = Vec::new();
    for profile in subfolders(target)? {
        let mut units = Vec::new();
        // `build/<crate>/<hash>`: cargo's per-unit artifact folders.
        for krate in subfolders(&profile.join("build"))? {
            if name_of(&krate).is_some_and(|name| ours(&name)) {
                units.extend(subfolders(&krate)?);
            }
        }
        // `incremental/<crate>-<hash>`: the crate's name before the last `-`.
        units.extend(
            subfolders(&profile.join("incremental"))?
                .into_iter()
                .filter(|unit| {
                    name_of(unit)
                        .and_then(|name| name.rsplit_once('-').map(|(krate, _)| ours(krate)))
                        .unwrap_or(false)
                }),
        );
        for unit in units {
            let (bytes, newest) = walk(&unit);
            if newest < cutoff {
                found.push((unit, bytes));
            }
        }
    }
    found.sort();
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
