//! Which folders `target-gc` picks, on a fake `target/` in a temporary folder: units no build
//! touched before the cutoff, never a fresh one, never a folder of results; every unit of an
//! abandoned side folder; and which build folders are swept.

use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use super::{BuildFolder, Kind, build_folders, stale_artifacts, trees};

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
    let picked = stale_artifacts(&target, &crates, cutoff, false).unwrap();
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
        stale_artifacts(&target, &["game".to_owned()], cutoff, false)
            .unwrap()
            .is_empty()
    );
    // No target folder at all: nothing, no error.
    assert!(
        stale_artifacts(&temp.0.join("missing"), &["game".to_owned()], cutoff, true)
            .unwrap()
            .is_empty()
    );
}

/// The picked paths, relative to `folder`, with `/`.
fn relative(picked: &[(PathBuf, u64)], folder: &Path) -> Vec<String> {
    picked
        .iter()
        .map(|(path, _)| {
            path.strip_prefix(folder)
                .unwrap()
                .to_string_lossy()
                .replace('\\', "/")
        })
        .collect()
}

#[test]
fn an_abandoned_side_folder_loses_every_unit_but_keeps_its_results() {
    let temp = TempDir::new("abandoned");
    let side = temp.0.join("target/load-test");
    let now = SystemTime::now();
    let cutoff = now + Duration::from_secs(86_400);
    file(&side.join("profiling/build/game_server/a/out/x"), 4, now);
    file(&side.join("profiling/build/bevy_ecs/b/out/y"), 6, now);
    file(&side.join("profiling/incremental/game_server-c/s"), 1, now);
    file(&side.join("runs/run-1/verdict.json"), 2, now);
    let crates = ["game_server".to_owned()];
    let picked = stale_artifacts(&side, &crates, cutoff, true).unwrap();
    assert_eq!(
        relative(&picked, &side),
        [
            "profiling/build/bevy_ecs/b",
            "profiling/build/game_server/a",
            "profiling/incremental/game_server-c",
        ]
    );
    // The same folder as the main one: its dependencies stay, however old.
    let main = stale_artifacts(&side, &crates, cutoff, false).unwrap();
    assert_eq!(
        relative(&main, &side),
        [
            "profiling/build/game_server/a",
            "profiling/incremental/game_server-c",
        ]
    );
}

#[test]
fn a_side_folder_still_built_in_keeps_its_dependencies() {
    let temp = TempDir::new("side-in-use");
    let side = temp.0.join("target-agents");
    let now = SystemTime::now();
    let later = now + Duration::from_secs(2 * 86_400);
    let cutoff = now + Duration::from_secs(86_400);
    file(&side.join("debug/build/game/old/out/x"), 1, now);
    file(&side.join("debug/build/game/fresh/out/x"), 1, later);
    file(&side.join("debug/build/bevy_ecs/old/out/y"), 1, now);
    let picked = stale_artifacts(&side, &["game".to_owned()], cutoff, true).unwrap();
    assert_eq!(relative(&picked, &side), ["debug/build/game/old"]);
}

/// A build folder Cargo made at `dir` (its `CACHEDIR.TAG`).
fn build_folder(dir: &Path) {
    file(&dir.join("CACHEDIR.TAG"), 1, SystemTime::now());
}

#[test]
fn the_build_folders_are_the_main_one_then_every_tagged_side_one() {
    let temp = TempDir::new("folders");
    let root = temp.0.join("repo");
    build_folder(&root.join("target"));
    build_folder(&root.join("target/load-test"));
    build_folder(&root.join("target-agents"));
    // Results and plain folders, without a tag: never build folders.
    file(
        &root.join("target/fly-bench/run.jsonl"),
        1,
        SystemTime::now(),
    );
    file(&root.join("crates/game/Cargo.toml"), 1, SystemTime::now());
    let rel = |folders: Vec<BuildFolder>| {
        folders
            .into_iter()
            .map(|folder| {
                let path = folder
                    .path
                    .strip_prefix(&temp.0)
                    .unwrap()
                    .to_string_lossy()
                    .replace('\\', "/");
                (path, folder.kind)
            })
            .collect::<Vec<_>>()
    };
    let mut found = rel(build_folders(&root, None).unwrap());
    // The main folder first; the side ones in any order.
    assert_eq!(found.remove(0), ("repo/target".to_owned(), Kind::Main));
    found.sort();
    assert_eq!(
        found,
        [
            ("repo/target-agents".to_owned(), Kind::Side),
            ("repo/target/load-test".to_owned(), Kind::Side),
        ]
    );

    // `$CARGO_TARGET_DIR` names the main folder: a shared one elsewhere (a worktree's builds
    // going to the main checkout's target) makes this checkout's own `target/` a side folder,
    // and the shared folder's tagged subfolders are swept too.
    let shared = temp.0.join("shared");
    build_folder(&shared);
    build_folder(&shared.join("trace"));
    let mut found = rel(build_folders(&root, Some(&shared)).unwrap());
    assert_eq!(found.remove(0), ("shared".to_owned(), Kind::Main));
    found.sort();
    assert_eq!(
        found,
        [
            ("repo/target".to_owned(), Kind::Side),
            ("repo/target-agents".to_owned(), Kind::Side),
            ("repo/target/load-test".to_owned(), Kind::Side),
            ("shared/trace".to_owned(), Kind::Side),
        ]
    );

    // The main folder named in full is still found once, as the main one.
    let found = rel(build_folders(&root, Some(&root.join("target"))).unwrap());
    assert_eq!(found.len(), 3);
    assert_eq!(found[0], ("repo/target".to_owned(), Kind::Main));

    // No main folder yet: only the side ones.
    let found = rel(build_folders(&root, Some(Path::new("missing"))).unwrap());
    assert!(found.iter().all(|(_, kind)| *kind == Kind::Side));
}

/// The folder a build of the tree at `tree` leaves under `base`: its tag, a dependency's unit and
/// xtask's, whose dep-info names the tree.
fn tree_folder(base: &Path, hash: &str, tree: &Path) -> PathBuf {
    let folder = base.join(hash);
    build_folder(&folder);
    let now = SystemTime::now();
    file(&folder.join("debug/build/bevy_ecs/a/out/x"), 10, now);
    let unit = folder.join("debug/build/xtask/b/out");
    file(&unit.join("xtask.exe"), 1, now);
    let manifest = tree.join("crates").join("xtask");
    let escaped = manifest.to_string_lossy().replace('\\', "\\\\");
    let dep_info = format!("x.d: src/main.rs\n\n# env-dep:CARGO_MANIFEST_DIR={escaped}\n");
    fs::write(unit.join("xtask.d"), dep_info).unwrap();
    folder
}

/// Failed before (a removed worktree left 27 GB that nothing would ever build in again, and
/// `target-gc` did not see the folder at all).
#[test]
fn the_folder_of_a_removed_tree_goes_and_a_strangers_stays() {
    let temp = TempDir::new("trees");
    let main = temp.0.join("repo");
    let this = main.join(".claude/worktrees/this");
    let other = main.join(".claude/worktrees/other");
    // Its name starts as the repository's: not inside it.
    let stranger = temp.0.join("repo-of-another");
    for tree in [&main, &this, &other] {
        fs::create_dir_all(tree).unwrap();
    }
    let base = temp.0.join("build");
    let of_main = tree_folder(&base, "00/a", &main);
    let of_this = tree_folder(&base, "11/b", &this);
    let of_other = tree_folder(&base, "22/c", &other);
    let of_gone = tree_folder(&base, "33/d", &main.join(".claude/worktrees/gone"));
    let of_stranger = tree_folder(&base, "44/e", &stranger);
    // No unit of ours says whose it is.
    let nameless = base.join("55/f");
    build_folder(&nameless);
    // Not a folder Cargo made.
    fs::create_dir_all(base.join("66/g")).unwrap();

    let crates = ["game".to_owned(), "xtask".to_owned()];
    let found = trees::sort_out(&base, &this, &main, &crates).unwrap();
    let kinds: Vec<(PathBuf, Kind)> = found
        .swept
        .into_iter()
        .map(|folder| (folder.path, folder.kind))
        .collect();
    assert_eq!(
        kinds,
        [
            (of_main, Kind::Main),
            (of_this, Kind::Main),
            (of_other, Kind::Side),
            (of_gone, Kind::Gone),
        ]
    );
    assert_eq!(found.unknown, [of_stranger, nameless]);
}

#[test]
fn only_a_template_ending_with_the_trees_hash_is_followed() {
    let temp = TempDir::new("template");
    let base = temp.0.join("build");
    tree_folder(&base, "00/a", &temp.0);
    let crates = ["xtask".to_owned()];
    let found = |template: &str| {
        let found = trees::folders(template, &temp.0, &crates).unwrap();
        found.swept.len() + found.unknown.len()
    };
    let base = base.display();
    assert_eq!(found(&format!("{base}/{{workspace-path-hash}}")), 1);
    // Another layout, a folder of its own, a name that only ends with the hash.
    assert_eq!(found(&format!("{base}/{{workspace-path-hash}}/x")), 0);
    assert_eq!(found(&base.to_string()), 0);
    assert_eq!(found(&format!("{base}/a-{{workspace-path-hash}}")), 0);
}

#[test]
fn the_tree_is_read_from_a_crates_own_dep_info() {
    let windows = "a.d: b\n# env-dep:CARGO_MANIFEST_DIR=D:\\\\repo\\\\crates\\\\game\n";
    if cfg!(windows) {
        assert_eq!(
            trees::tree_in(windows, "game"),
            Some(PathBuf::from("D:\\repo"))
        );
    }
    let unix = "a.d: b\n# env-dep:CARGO_MANIFEST_DIR=/repo/crates/game\n";
    assert_eq!(trees::tree_in(unix, "game"), Some(PathBuf::from("/repo")));
    assert_eq!(trees::tree_in(unix, "xtask"), None, "another crate's");
    assert_eq!(trees::tree_in("a.d: b\n", "game"), None);
}
