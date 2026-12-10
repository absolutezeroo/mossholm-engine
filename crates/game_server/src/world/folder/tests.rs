//! The world folder on a real file system, in a temporary folder per test: creation, reopening,
//! every refusal, the lock, the atomic write. Plus the pure helpers (names, hash, date).

use std::fs;
use std::path::{Path, PathBuf};

use game_content::config::{ConfigOrigin, Sourced};
use game_voxel::{BlockRegistry, ChunkPos};
use game_worldgen::{GENERATOR_VERSION, WorldGenerator};

use super::meta::{fnv1a64, format_utc};
use super::*;
use crate::env;

/// A fresh folder under the system's temporary folder, removed when dropped. One per test
/// (named after it): `cargo test` runs the tests of a binary on threads of one process.
struct TempDir(PathBuf);

impl TempDir {
    fn new(test: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("voxel-world-{test}-{}", std::process::id()));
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

const NAME: &str = "test_world";
const NOW: &str = "2026-12-10T12:00:00Z";

/// The repository's core pack, read from disk like the servers do.
fn core_pack() -> (BlockRegistry, PackWorldgen) {
    crate::load_core_pack(Path::new(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../content"
    )))
    .unwrap()
}

/// The core pack's world generator with `text` instead of the shipped file.
fn pack_with(registry: &BlockRegistry, text: String) -> PackWorldgen {
    PackWorldgen {
        path: PathBuf::from("content/core/worldgen.ron"),
        settings: game_content::load_worldgen(&text, registry).unwrap(),
        text,
    }
}

fn default_seed(value: u64) -> Sourced<u64> {
    Sourced::new(value, ConfigOrigin::Default)
}

fn open(
    dir: &Path,
    seed: &Sourced<u64>,
    pack: &PackWorldgen,
    registry: &BlockRegistry,
) -> Result<OpenedWorld, WorldFolderError> {
    open_or_create(&WorldRequest {
        worlds_dir: dir,
        name: NAME,
        seed,
        pack,
        registry,
        now_utc: NOW.to_owned(),
    })
}

fn mismatches(result: Result<OpenedWorld, WorldFolderError>) -> Vec<Mismatch> {
    match result {
        Err(WorldFolderError::Refused { mismatches, .. }) => mismatches,
        other => panic!("expected a refusal, got {other:?}"),
    }
}

fn world_file(dir: &Path) -> PathBuf {
    dir.join(NAME).join(WORLD_FILE)
}

#[test]
fn create_then_reopen_gives_the_same_world() {
    let temp = TempDir::new("reopen");
    let (registry, pack) = core_pack();
    let seed = Sourced::new(42, ConfigOrigin::file("server.ron"));
    let created = open(&temp.0, &seed, &pack, &registry).unwrap();
    assert!(created.created);
    assert_eq!(created.meta.seed, 42);
    assert_eq!(created.meta.name, NAME);
    assert_eq!(created.meta.created_utc, NOW);
    assert_eq!(created.meta.worldgen_algorithm, GENERATOR_VERSION);
    assert_eq!(created.meta.worldgen, pack.text);
    assert_eq!(created.meta.worldgen_hash, snapshot_hash(&pack.text));
    let written = fs::read_to_string(world_file(&temp.0)).unwrap();
    drop(created);

    // The default seed is not a request: the world's own wins.
    let reopened = open(&temp.0, &default_seed(7), &pack, &registry).unwrap();
    assert!(!reopened.created);
    assert_eq!(reopened.meta.seed, 42);
    assert_eq!(reopened.worldgen, pack.settings);
    // Written once: opening never rewrites it.
    assert_eq!(fs::read_to_string(world_file(&temp.0)).unwrap(), written);

    // Same seed and settings, same chunks.
    let pos = ChunkPos::new(0, 0, 0);
    let reopened = WorldGenerator::new(reopened.meta.seed, &reopened.worldgen, &registry).unwrap();
    let fresh = WorldGenerator::new(42, &pack.settings, &registry).unwrap();
    assert_eq!(reopened.generate_chunk(pos), fresh.generate_chunk(pos));
}

#[test]
fn tuning_the_pack_does_not_change_an_existing_world() {
    let temp = TempDir::new("tuning");
    let (registry, pack) = core_pack();
    drop(open(&temp.0, &default_seed(1), &pack, &registry).unwrap());
    // A comment only: same settings, the world opens with its own snapshot.
    let commented = pack_with(&registry, format!("// tuned\n{}", pack.text));
    let world = open(&temp.0, &default_seed(1), &commented, &registry).unwrap();
    assert_eq!(world.meta.worldgen, pack.text);
    assert_eq!(world.worldgen, pack.settings);
}

#[test]
fn every_mismatch_is_listed() {
    let temp = TempDir::new("mismatch");
    let (registry, pack) = core_pack();
    drop(open(&temp.0, &default_seed(1), &pack, &registry).unwrap());
    let tuned = pack_with(
        &registry,
        pack.text.replacen("sea_level: 0,", "sea_level: 1,", 1),
    );
    assert_ne!(tuned.settings, pack.settings);
    let seed = Sourced::new(2, ConfigOrigin::Env { name: env::SEED });
    let result = open(&temp.0, &seed, &tuned, &registry);
    let message = result.as_ref().unwrap_err().to_string();
    assert_eq!(
        mismatches(result),
        [
            Mismatch::Seed {
                world: 1,
                requested: 2,
                origin: ConfigOrigin::Env { name: env::SEED },
            },
            Mismatch::Worldgen {
                world_version: pack.settings.version,
                world_hash: snapshot_hash(&pack.text),
                pack_path: tuned.path.clone(),
                pack_version: tuned.settings.version,
                pack_hash: snapshot_hash(&tuned.text),
            },
        ]
    );
    for expected in [
        NAME,
        "seed",
        "not this world's seed",
        "env VOXEL_SEED asks for 2",
        "worldgen",
    ] {
        assert!(
            message.contains(expected),
            "`{expected}` missing: {message}"
        );
    }
    // Nothing was changed: the world still opens with its own settings.
    assert_eq!(
        open(&temp.0, &default_seed(9), &pack, &registry)
            .unwrap()
            .meta
            .seed,
        1
    );
}

#[test]
fn an_unsupported_algorithm_version_is_refused() {
    let temp = TempDir::new("algorithm");
    let (registry, pack) = core_pack();
    drop(open(&temp.0, &default_seed(1), &pack, &registry).unwrap());
    let path = world_file(&temp.0);
    let text = fs::read_to_string(&path).unwrap();
    let edited = text.replacen(
        &format!("worldgen_algorithm: {GENERATOR_VERSION},"),
        "worldgen_algorithm: 999,",
        1,
    );
    assert_ne!(edited, text);
    fs::write(&path, edited).unwrap();
    let result = open(&temp.0, &default_seed(1), &pack, &registry);
    assert_eq!(mismatches(result), [Mismatch::Algorithm { found: 999 }]);
}

#[test]
fn an_edited_snapshot_is_detected() {
    let temp = TempDir::new("snapshot");
    let (registry, pack) = core_pack();
    drop(open(&temp.0, &default_seed(1), &pack, &registry).unwrap());
    let path = world_file(&temp.0);
    let text = fs::read_to_string(&path).unwrap();
    fs::write(&path, text.replacen("sea_level: 0,", "sea_level: 1,", 1)).unwrap();
    let found = mismatches(open(&temp.0, &default_seed(1), &pack, &registry));
    assert!(
        matches!(
            found.as_slice(),
            [Mismatch::SnapshotHash { .. }, Mismatch::Worldgen { .. }]
        ),
        "{found:?}"
    );
}

#[test]
fn another_format_version_is_refused_by_its_version() {
    let temp = TempDir::new("format");
    let (registry, pack) = core_pack();
    fs::create_dir_all(temp.0.join(NAME)).unwrap();
    fs::write(world_file(&temp.0), "(version: 2, regions: [(1, 2)])").unwrap();
    let result = open(&temp.0, &default_seed(1), &pack, &registry);
    assert_eq!(mismatches(result), [Mismatch::FormatVersion { found: 2 }]);
}

#[test]
fn an_invalid_world_file_is_refused_with_its_position() {
    let temp = TempDir::new("invalid");
    let (registry, pack) = core_pack();
    fs::create_dir_all(temp.0.join(NAME)).unwrap();
    fs::write(world_file(&temp.0), "(\n    version: 1,\n    bogus: 3,\n)").unwrap();
    let error = open(&temp.0, &default_seed(1), &pack, &registry).unwrap_err();
    assert!(
        matches!(error, WorldFolderError::Unreadable(_)),
        "{error:?}"
    );
    let message = error.to_string();
    assert!(message.contains("world.ron:3:"), "{message}");
    assert!(message.contains("bogus"), "{message}");
}

#[test]
fn a_locked_world_does_not_open_twice() {
    let temp = TempDir::new("lock");
    let (registry, pack) = core_pack();
    let first = open(&temp.0, &default_seed(1), &pack, &registry).unwrap();
    // A second handle on the same file, as a second process would have: refused.
    let error = open(&temp.0, &default_seed(1), &pack, &registry).unwrap_err();
    assert!(
        matches!(error, WorldFolderError::Locked { .. }),
        "{error:?}"
    );
    assert!(error.to_string().contains(NAME), "{error}");
    assert_eq!(first.lock.path(), temp.0.join(NAME).join(LOCK_FILE));
    // Released with the first handle.
    drop(first);
    assert!(
        !open(&temp.0, &default_seed(1), &pack, &registry)
            .unwrap()
            .created
    );
}

#[test]
fn a_crash_mid_creation_leaves_no_partial_world_file() {
    let temp = TempDir::new("atomic");
    let (registry, pack) = core_pack();
    // What a crash while writing leaves: a partial temporary file, no world.ron.
    let dir = temp.0.join(NAME);
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join(TEMP_FILE), "(\n    version: 1,\n    na").unwrap();
    let world = open(&temp.0, &default_seed(3), &pack, &registry).unwrap();
    assert!(world.created);
    assert!(!dir.join(TEMP_FILE).exists());
    let text = fs::read_to_string(dir.join(WORLD_FILE)).unwrap();
    assert_eq!(WorldMeta::parse(&text, WORLD_FILE).unwrap(), world.meta);
    let mut names: Vec<_> = fs::read_dir(&dir)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    assert_eq!(names, [LOCK_FILE, WORLD_FILE]);
}

#[test]
fn a_folder_of_other_files_is_not_made_a_world() {
    let temp = TempDir::new("foreign");
    let (registry, pack) = core_pack();
    let dir = temp.0.join(NAME);
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("notes.txt"), "mine").unwrap();
    let error = open(&temp.0, &default_seed(1), &pack, &registry).unwrap_err();
    assert!(
        matches!(&error, WorldFolderError::NotAWorld { entry, .. } if entry == "notes.txt"),
        "{error:?}"
    );
    assert!(!dir.join(WORLD_FILE).exists());
}

#[test]
fn an_invalid_name_creates_nothing() {
    let temp = TempDir::new("name");
    let (registry, pack) = core_pack();
    let result = open_or_create(&WorldRequest {
        worlds_dir: &temp.0,
        name: "../escape",
        seed: &default_seed(1),
        pack: &pack,
        registry: &registry,
        now_utc: NOW.to_owned(),
    });
    assert!(
        matches!(result, Err(WorldFolderError::InvalidName(_))),
        "{result:?}"
    );
    assert_eq!(fs::read_dir(&temp.0).unwrap().count(), 0);
}

#[test]
fn world_names() {
    let (longest, too_long) = (
        "a".repeat(MAX_WORLD_NAME_LEN),
        "a".repeat(MAX_WORLD_NAME_LEN + 1),
    );
    for name in ["default", "a", "my_world-2", "0", longest.as_str()] {
        assert_eq!(validate_world_name(name), Ok(()), "{name}");
    }
    for name in [
        "",
        too_long.as_str(),
        "World",
        "my world",
        "a.b",
        "../x",
        "a/b",
        "a\\b",
        "-a",
        "_a",
        "é",
        "con",
        "nul",
        "com1",
        "lpt9",
    ] {
        assert!(validate_world_name(name).is_err(), "{name:?} accepted");
    }
}

#[test]
fn world_file_round_trips_any_snapshot_text() {
    let snapshot = "// \"quoted\" \\ back\\slash, é, tab\t\r\n(\n    version: 1,\n)\n";
    let meta = WorldMeta::new("w", u64::MAX, snapshot, NOW.to_owned());
    let text = meta.render().unwrap();
    assert_eq!(WorldMeta::parse(&text, WORLD_FILE).unwrap(), meta);
    assert_eq!(meta.worldgen_hash, snapshot_hash(snapshot));
}

#[test]
fn snapshot_hash_is_fnv1a_64() {
    // Reference values of the FNV test suite.
    assert_eq!(fnv1a64(b""), 0xCBF2_9CE4_8422_2325);
    assert_eq!(fnv1a64(b"a"), 0xAF63_DC4C_8601_EC8C);
    assert_eq!(fnv1a64(b"foobar"), 0x8594_4171_F739_67E8);
    assert_eq!(snapshot_hash(""), "fnv1a64:cbf29ce484222325");
}

#[test]
fn utc_dates() {
    assert_eq!(format_utc(0), "1970-01-01T00:00:00Z");
    // A leap day, and the well-known 1.7 billionth second.
    assert_eq!(format_utc(951_782_400), "2000-02-29T00:00:00Z");
    assert_eq!(format_utc(1_700_000_000), "2023-11-14T22:13:20Z");
    // 2100 is not a leap year: the last second of 2099, then March 1st after February 28th.
    assert_eq!(format_utc(4_102_444_799), "2099-12-31T23:59:59Z");
    assert_eq!(format_utc(4_107_542_400), "2100-03-01T00:00:00Z");
}
