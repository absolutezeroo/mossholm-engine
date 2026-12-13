//! Which folders `target-gc` picks, on a fake `target/` in a temporary folder: units no build
//! touched before the cutoff, never a fresh one, never a folder of results.

use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use super::stale_artifacts;

struct TempDir(PathBuf);

impl TempDir {
    fn new(name: &str) -> Self {
        let dir =
            std::env::temp_dir().join(format!("xtask-target-gc-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// A file of `bytes` bytes at `path`, modified at `when`.
fn file(path: &Path, bytes: usize, when: SystemTime) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, vec![0u8; bytes]).unwrap();
    File::options()
        .write(true)
        .open(path)
        .unwrap()
        .set_modified(when)
        .unwrap();
}

#[test]
fn only_units_untouched_since_the_cutoff_are_picked() {
    let temp = TempDir::new("pick");
    let target = temp.0.join("target");
    let now = SystemTime::now();
    let later = now + Duration::from_secs(2 * 86_400);
    // The cutoff is tomorrow: what only has today's times is stale; a unit with a file from the
    // day after (a build "touched" it) is not.
    let cutoff = now + Duration::from_secs(86_400);
    let build = target.join("debug/build/game_server");
    file(&build.join("old/fingerprint/x"), 10, now);
    file(&build.join("old/out/y"), 90, now);
    file(&build.join("fresh/fingerprint/x"), 10, later);
    file(&target.join("debug/incremental/game_server-old/s"), 5, now);
    // An external dependency's units, however old: left alone.
    file(&target.join("debug/build/bevy_pbr/old/out/z"), 7, now);
    file(&target.join("debug/incremental/bevy_pbr-old/s"), 7, now);
    // Results, never artifacts: whatever their age.
    file(&target.join("fly-bench/run.jsonl"), 3, now);
    file(&target.join("load-test/runs/a.jsonl"), 3, now);
    let crates = ["game_server".to_owned(), "game".to_owned()];
    let picked = stale_artifacts(&target, &crates, cutoff).unwrap();
    let names: Vec<String> = picked
        .iter()
        .map(|(path, _)| {
            path.strip_prefix(&target)
                .unwrap()
                .to_string_lossy()
                .replace('\\', "/")
        })
        .collect();
    assert_eq!(
        names,
        [
            "debug/build/game_server/old",
            "debug/incremental/game_server-old",
        ]
    );
    let old = picked
        .iter()
        .find(|(path, _)| path.ends_with("old") && path.parent().unwrap().ends_with("game_server"))
        .unwrap();
    assert_eq!(old.1, 100, "the whole folder's bytes");
}

#[test]
fn nothing_is_picked_when_everything_is_recent() {
    let temp = TempDir::new("recent");
    let target = temp.0.join("target");
    let now = SystemTime::now();
    file(&target.join("debug/build/game/unit/fingerprint/x"), 1, now);
    let cutoff = now - Duration::from_secs(86_400);
    assert!(
        stale_artifacts(&target, &["game".to_owned()], cutoff)
            .unwrap()
            .is_empty()
    );
    // No target folder at all: nothing, no error.
    assert!(
        stale_artifacts(&temp.0.join("missing"), &["game".to_owned()], cutoff)
            .unwrap()
            .is_empty()
    );
}
